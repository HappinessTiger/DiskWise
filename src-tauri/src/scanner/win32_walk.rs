use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam_deque::{Injector, Steal, Worker};
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, GetLastError, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW,
    FIND_FIRST_EX_LARGE_FETCH, WIN32_FIND_DATAW,
};

use crate::error::{AppResult, DiskWiseError};
use crate::scanner::attributes::{
    filetime_to_unix_secs, get_file_attributes, is_cloud_placeholder, is_directory,
    is_reparse_point, is_sparse_or_compressed, physical_file_size, to_wide_nul,
};
use crate::scanner::disk_info::{is_elevated, query_drive_info};
use crate::scanner::types::{
    DirSummary, LargeFileCategory, LargeFileEntry, PathStats, ScanProgressEvent, ScanSummary,
};

/// Default threshold kept internally for the Large File Radar (100 MB),
/// so the UI can instantaneously toggle between 100 MB / 500 MB / 1 GB without rescanning.
pub const DEFAULT_LARGE_FILE_MIN_BYTES: u64 = 100 * 1024 * 1024;
const MAX_LARGE_FILES: usize = 200;

#[derive(Debug, Clone)]
struct ScanTask {
    dir_path: String,
    top_bucket_idx: Option<usize>,
}

#[derive(Debug, Clone)]
struct LargeFileHeapItem(LargeFileEntry);

impl PartialEq for LargeFileHeapItem {
    fn eq(&self, other: &Self) -> bool {
        self.0.physical_bytes == other.0.physical_bytes && self.0.path == other.0.path
    }
}
impl Eq for LargeFileHeapItem {}
impl PartialOrd for LargeFileHeapItem {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for LargeFileHeapItem {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0
            .physical_bytes
            .cmp(&other.0.physical_bytes)
            .then_with(|| self.0.path.cmp(&other.0.path))
    }
}

struct TopBucket {
    path: String,
    name: String,
    physical_bytes: AtomicU64,
    file_count: AtomicU64,
    dir_count: AtomicU64,
}

/// Runs a multi-threaded Win32 `FindFirstFileExW` scan of `target_root` (e.g., `C:\`).
///
/// Safety & accuracy guarantees:
/// - Strictly skips `FILE_ATTRIBUTE_REPARSE_POINT` (no junction loops, no double-counting)
/// - Never opens cloud placeholders (`RECALL_ON_DATA_ACCESS` / `RECALL_ON_OPEN` / `OFFLINE`),
///   counting local footprint as 0 B and tracking cloud placeholders separately
/// - Uses `GetCompressedFileSizeW` for sparse / NTFS-compressed files
/// - Reconciles total scanned bytes against `GetDiskFreeSpaceExW` actual used space
pub fn scan_volume<F>(
    scan_id: String,
    target_root: &str,
    cancel_flag: Arc<AtomicBool>,
    large_file_min_bytes: u64,
    on_progress: F,
) -> AppResult<ScanSummary>
where
    F: Fn(ScanProgressEvent) + Send + Sync + 'static,
{
    let start = Instant::now();
    let root_clean = normalize_root_dir(target_root);
    let drive = query_drive_info(&root_clean)?;

    let scanned_files = Arc::new(AtomicU64::new(0));
    let scanned_dirs = Arc::new(AtomicU64::new(0));
    let scanned_bytes = Arc::new(AtomicU64::new(0));
    let cloud_files = Arc::new(AtomicU64::new(0));
    let cloud_bytes = Arc::new(AtomicU64::new(0));
    let skipped_reparse = Arc::new(AtomicU64::new(0));
    let access_denied = Arc::new(AtomicU64::new(0));
    let current_path_shared = Arc::new(Mutex::new(root_clean.clone()));

    let injector = Arc::new(Injector::<ScanTask>::new());
    let pending_tasks = Arc::new(AtomicUsize::new(0));

    // Seed level-1 entries directly so we can attribute every subtree to its top-level directory bucket.
    let mut top_buckets_vec: Vec<TopBucket> = Vec::new();
    let mut root_large_files: BinaryHeap<Reverse<LargeFileHeapItem>> = BinaryHeap::new();
    let mut root_files_bytes: u64 = 0;
    let mut root_files_count: u64 = 0;

    enumerate_dir_entries(
        &root_clean,
        |entry| {
            if is_reparse_point(entry.attrs) {
                skipped_reparse.fetch_add(1, Ordering::Relaxed);
                return;
            }
            if is_directory(entry.attrs) {
                let idx = top_buckets_vec.len();
                top_buckets_vec.push(TopBucket {
                    path: entry.full_path.clone(),
                    name: entry.name.clone(),
                    physical_bytes: AtomicU64::new(0),
                    file_count: AtomicU64::new(0),
                    dir_count: AtomicU64::new(1),
                });
                scanned_dirs.fetch_add(1, Ordering::Relaxed);
                pending_tasks.fetch_add(1, Ordering::AcqRel);
                injector.push(ScanTask {
                    dir_path: entry.full_path,
                    top_bucket_idx: Some(idx),
                });
            } else {
                process_file_entry(
                    &entry,
                    &root_clean,
                    &scanned_files,
                    &scanned_bytes,
                    &cloud_files,
                    &cloud_bytes,
                    large_file_min_bytes,
                    &mut root_large_files,
                    |phys| {
                        root_files_bytes += phys;
                        root_files_count += 1;
                    },
                );
            }
        },
        || {
            access_denied.fetch_add(1, Ordering::Relaxed);
        },
    );

    let top_buckets = Arc::new(top_buckets_vec);

    let worker_count = std::thread::available_parallelism()
        .map(|n| n.get().clamp(4, 10))
        .unwrap_or(6);

    let mut local_workers = Vec::with_capacity(worker_count);
    let mut stealers = Vec::with_capacity(worker_count);
    for _ in 0..worker_count {
        let w = Worker::<ScanTask>::new_fifo();
        stealers.push(w.stealer());
        local_workers.push(w);
    }
    let stealers = Arc::new(stealers);
    let merged_large_files = Arc::new(Mutex::new(root_large_files));

    // Progress emitter thread (throttled every 160ms to keep IPC light)
    let progress_done = Arc::new(AtomicBool::new(false));
    let progress_handle = {
        let done = Arc::clone(&progress_done);
        let cancel = Arc::clone(&cancel_flag);
        let sf = Arc::clone(&scanned_files);
        let sd = Arc::clone(&scanned_dirs);
        let sb = Arc::clone(&scanned_bytes);
        let cf = Arc::clone(&cloud_files);
        let cb = Arc::clone(&cloud_bytes);
        let cp = Arc::clone(&current_path_shared);
        let sid = scan_id.clone();
        std::thread::spawn(move || {
            while !done.load(Ordering::Relaxed) && !cancel.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(160));
                if done.load(Ordering::Relaxed) {
                    break;
                }
                let path_now = cp.lock().map(|g| g.clone()).unwrap_or_default();
                on_progress(ScanProgressEvent {
                    scan_id: sid.clone(),
                    scanned_files: sf.load(Ordering::Relaxed),
                    scanned_dirs: sd.load(Ordering::Relaxed),
                    scanned_bytes: sb.load(Ordering::Relaxed),
                    cloud_placeholder_files: cf.load(Ordering::Relaxed),
                    cloud_placeholder_bytes: cb.load(Ordering::Relaxed),
                    current_path: path_now,
                    elapsed_ms: start.elapsed().as_millis() as u64,
                });
            }
        })
    };

    let mut handles = Vec::with_capacity(worker_count);
    for (worker_idx, local) in local_workers.into_iter().enumerate() {
        let injector = Arc::clone(&injector);
        let stealers = Arc::clone(&stealers);
        let pending = Arc::clone(&pending_tasks);
        let cancel = Arc::clone(&cancel_flag);
        let top_buckets = Arc::clone(&top_buckets);
        let sf = Arc::clone(&scanned_files);
        let sd = Arc::clone(&scanned_dirs);
        let sb = Arc::clone(&scanned_bytes);
        let cf = Arc::clone(&cloud_files);
        let cb = Arc::clone(&cloud_bytes);
        let sr = Arc::clone(&skipped_reparse);
        let ad = Arc::clone(&access_denied);
        let cp = Arc::clone(&current_path_shared);
        let global_large = Arc::clone(&merged_large_files);

        handles.push(std::thread::spawn(move || {
            let mut local_heap: BinaryHeap<Reverse<LargeFileHeapItem>> = BinaryHeap::new();
            let mut dir_counter: u64 = 0;

            loop {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }

                let task_opt = pop_task(&local, &injector, &stealers, worker_idx);
                let Some(task) = task_opt else {
                    if pending.load(Ordering::Acquire) == 0 {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(2));
                    continue;
                };

                dir_counter += 1;
                if dir_counter % 64 == 0 {
                    if let Ok(mut guard) = cp.try_lock() {
                        *guard = task.dir_path.clone();
                    }
                }

                let mut local_bytes: u64 = 0;
                let mut local_files: u64 = 0;
                let mut local_subdirs: u64 = 0;

                enumerate_dir_entries(
                    &task.dir_path,
                    |entry| {
                        if cancel.load(Ordering::Relaxed) {
                            return;
                        }
                        if is_reparse_point(entry.attrs) {
                            sr.fetch_add(1, Ordering::Relaxed);
                            return;
                        }
                        if is_directory(entry.attrs) {
                            local_subdirs += 1;
                            pending.fetch_add(1, Ordering::AcqRel);
                            local.push(ScanTask {
                                dir_path: entry.full_path,
                                top_bucket_idx: task.top_bucket_idx,
                            });
                        } else {
                            process_file_entry(
                                &entry,
                                &task.dir_path,
                                &sf,
                                &sb,
                                &cf,
                                &cb,
                                large_file_min_bytes,
                                &mut local_heap,
                                |phys| {
                                    local_bytes += phys;
                                    local_files += 1;
                                },
                            );
                        }
                    },
                    || {
                        ad.fetch_add(1, Ordering::Relaxed);
                    },
                );

                if local_subdirs > 0 {
                    sd.fetch_add(local_subdirs, Ordering::Relaxed);
                }

                if let Some(bucket_idx) = task.top_bucket_idx {
                    let bucket = &top_buckets[bucket_idx];
                    if local_bytes > 0 {
                        bucket
                            .physical_bytes
                            .fetch_add(local_bytes, Ordering::Relaxed);
                    }
                    if local_files > 0 {
                        bucket.file_count.fetch_add(local_files, Ordering::Relaxed);
                    }
                    if local_subdirs > 0 {
                        bucket.dir_count.fetch_add(local_subdirs, Ordering::Relaxed);
                    }
                }

                pending.fetch_sub(1, Ordering::AcqRel);
            }

            if !local_heap.is_empty() {
                if let Ok(mut guard) = global_large.lock() {
                    for item in local_heap.into_iter() {
                        push_large_file_heap(&mut guard, item.0 .0);
                    }
                }
            }
        }));
    }

    for h in handles {
        let _ = h.join();
    }
    progress_done.store(true, Ordering::Relaxed);
    let _ = progress_handle.join();

    if cancel_flag.load(Ordering::Relaxed) {
        return Err(DiskWiseError::ScanCancelled);
    }

    let mut top_directories: Vec<DirSummary> = top_buckets
        .iter()
        .map(|b| DirSummary {
            path: b.path.clone(),
            name: b.name.clone(),
            physical_bytes: b.physical_bytes.load(Ordering::Relaxed),
            file_count: b.file_count.load(Ordering::Relaxed),
            dir_count: b.dir_count.load(Ordering::Relaxed),
        })
        .collect();

    if root_files_bytes > 0 {
        top_directories.push(DirSummary {
            path: root_clean.clone(),
            name: "(Root Files)".to_string(),
            physical_bytes: root_files_bytes,
            file_count: root_files_count,
            dir_count: 0,
        });
    }
    top_directories.sort_by_key(|a| Reverse(a.physical_bytes));

    let mut large_files: Vec<LargeFileEntry> = merged_large_files
        .lock()
        .map(|g| g.iter().map(|r| r.0 .0.clone()).collect())
        .unwrap_or_default();
    large_files.sort_by_key(|a| Reverse(a.physical_bytes));

    let total_scanned_bytes = scanned_bytes.load(Ordering::Relaxed);
    let unscanned_gap_bytes = (drive.used_bytes as i64) - (total_scanned_bytes as i64);

    Ok(ScanSummary {
        scan_id,
        target_root: root_clean,
        volume_used_bytes: drive.used_bytes,
        drive,
        scanned_physical_bytes: total_scanned_bytes,
        scanned_files: scanned_files.load(Ordering::Relaxed),
        scanned_dirs: scanned_dirs.load(Ordering::Relaxed),
        cloud_placeholder_files: cloud_files.load(Ordering::Relaxed),
        cloud_placeholder_bytes: cloud_bytes.load(Ordering::Relaxed),
        skipped_reparse_points: skipped_reparse.load(Ordering::Relaxed),
        access_denied_dirs: access_denied.load(Ordering::Relaxed),
        unscanned_gap_bytes,
        duration_ms: start.elapsed().as_millis() as u64,
        is_elevated: is_elevated(),
        top_directories,
        large_files,
        large_file_min_bytes,
    })
}

/// Fast single-target recursive measurement using Win32 `FindFirstFileExW`.
/// Strictly enforces ReparsePoint skipping, cloud-placeholder zero-hydration,
/// and sparse/compressed physical byte calculation.
pub fn measure_path_stats(path: &Path) -> PathStats {
    let mut stats = PathStats::default();
    let Some(attrs) = get_file_attributes(path) else {
        return stats;
    };

    if is_reparse_point(attrs) {
        stats.skipped_reparse_points += 1;
        return stats;
    }

    let path_str = path.to_string_lossy().into_owned();
    if !is_directory(attrs) {
        if let Some(entry) = query_single_file_entry(&path_str) {
            if is_cloud_placeholder(entry.attrs) {
                stats.cloud_placeholder_files += 1;
                stats.cloud_placeholder_bytes += entry.logical_size;
            } else {
                let phys = physical_file_size(&path_str, entry.logical_size, entry.attrs);
                stats.physical_bytes += phys;
                stats.logical_bytes += entry.logical_size;
                stats.file_count += 1;
                stats.newest_modified_unix_secs =
                    stats.newest_modified_unix_secs.max(entry.modified_unix_secs);
            }
        }
        return stats;
    }

    let mut stack = vec![path_str];
    while let Some(dir) = stack.pop() {
        enumerate_dir_entries(
            &dir,
            |entry| {
                if is_reparse_point(entry.attrs) {
                    stats.skipped_reparse_points += 1;
                    return;
                }
                if is_directory(entry.attrs) {
                    stats.dir_count += 1;
                    stack.push(entry.full_path);
                } else if is_cloud_placeholder(entry.attrs) {
                    stats.cloud_placeholder_files += 1;
                    stats.cloud_placeholder_bytes += entry.logical_size;
                } else {
                    let phys = physical_file_size(&entry.full_path, entry.logical_size, entry.attrs);
                    stats.physical_bytes += phys;
                    stats.logical_bytes += entry.logical_size;
                    stats.file_count += 1;
                    stats.newest_modified_unix_secs = stats
                        .newest_modified_unix_secs
                        .max(entry.modified_unix_secs);
                }
            },
            || {
                stats.access_denied_dirs += 1;
            },
        );
    }

    stats
}

/// Measures a map of direct subdirectories of a folder (useful for JetBrains / VS Code analyzers).
pub fn list_direct_children(dir: &Path) -> Vec<(String, String, u32, i64)> {
    let mut result = Vec::new();
    let dir_str = dir.to_string_lossy().into_owned();
    enumerate_dir_entries(
        &dir_str,
        |entry| {
            result.push((
                entry.name,
                entry.full_path,
                entry.attrs,
                entry.modified_unix_secs,
            ));
        },
        || {},
    );
    result
}

pub(crate) struct RawDirEntry {
    pub name: String,
    pub full_path: String,
    pub attrs: u32,
    pub logical_size: u64,
    pub modified_unix_secs: i64,
}

fn query_single_file_entry(full_path: &str) -> Option<RawDirEntry> {
    let wide = to_wide_nul(full_path);
    let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    let handle = unsafe {
        FindFirstFileExW(
            wide.as_ptr(),
            FindExInfoBasic,
            &mut data as *mut _ as *mut _,
            FindExSearchNameMatch,
            std::ptr::null_mut(),
            0,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return None;
    }
    unsafe { FindClose(handle) };

    let name = wide_c_str(&data.cFileName);
    let logical_size = ((data.nFileSizeHigh as u64) << 32) | (data.nFileSizeLow as u64);
    let modified_unix_secs = filetime_to_unix_secs(
        data.ftLastWriteTime.dwLowDateTime,
        data.ftLastWriteTime.dwHighDateTime,
    );

    Some(RawDirEntry {
        name,
        full_path: full_path.to_string(),
        attrs: data.dwFileAttributes,
        logical_size,
        modified_unix_secs,
    })
}

pub(crate) fn enumerate_dir_entries<F, E>(dir_path: &str, mut on_entry: F, mut on_access_denied: E)
where
    F: FnMut(RawDirEntry),
    E: FnMut(),
{
    let pattern = if dir_path.ends_with('\\') {
        format!("{}*", dir_path)
    } else {
        format!("{}\\*", dir_path)
    };
    let wide_pattern = to_wide_nul(&pattern);
    let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };

    let handle = unsafe {
        FindFirstFileExW(
            wide_pattern.as_ptr(),
            FindExInfoBasic,
            &mut data as *mut _ as *mut _,
            FindExSearchNameMatch,
            std::ptr::null_mut(),
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };

    if handle == INVALID_HANDLE_VALUE {
        let err = unsafe { GetLastError() };
        if err == ERROR_ACCESS_DENIED {
            on_access_denied();
        }
        return;
    }

    loop {
        let name = wide_c_str(&data.cFileName);
        if name != "." && name != ".." {
            let full_path = if dir_path.ends_with('\\') {
                format!("{}{}", dir_path, name)
            } else {
                format!("{}\\{}", dir_path, name)
            };
            let logical_size = ((data.nFileSizeHigh as u64) << 32) | (data.nFileSizeLow as u64);
            let modified_unix_secs = filetime_to_unix_secs(
                data.ftLastWriteTime.dwLowDateTime,
                data.ftLastWriteTime.dwHighDateTime,
            );
            on_entry(RawDirEntry {
                name,
                full_path,
                attrs: data.dwFileAttributes,
                logical_size,
                modified_unix_secs,
            });
        }

        let next_ok = unsafe { FindNextFileW(handle, &mut data) };
        if next_ok == 0 {
            break;
        }
    }

    unsafe { FindClose(handle) };
}

#[allow(clippy::too_many_arguments)]
fn process_file_entry<F>(
    entry: &RawDirEntry,
    parent_dir: &str,
    scanned_files: &AtomicU64,
    scanned_bytes: &AtomicU64,
    cloud_files: &AtomicU64,
    cloud_bytes: &AtomicU64,
    large_file_min_bytes: u64,
    large_heap: &mut BinaryHeap<Reverse<LargeFileHeapItem>>,
    mut on_local_file: F,
) where
    F: FnMut(u64),
{
    if is_cloud_placeholder(entry.attrs) {
        cloud_files.fetch_add(1, Ordering::Relaxed);
        cloud_bytes.fetch_add(entry.logical_size, Ordering::Relaxed);
        return;
    }

    let phys = physical_file_size(&entry.full_path, entry.logical_size, entry.attrs);
    scanned_files.fetch_add(1, Ordering::Relaxed);
    scanned_bytes.fetch_add(phys, Ordering::Relaxed);
    on_local_file(phys);

    if phys >= large_file_min_bytes {
        let extension = Path::new(&entry.name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let category = LargeFileCategory::from_extension(&extension);
        push_large_file_heap(
            large_heap,
            LargeFileEntry {
                path: entry.full_path.clone(),
                name: entry.name.clone(),
                parent_dir: parent_dir.to_string(),
                extension,
                category,
                physical_bytes: phys,
                logical_bytes: entry.logical_size,
                is_sparse_or_compressed: is_sparse_or_compressed(entry.attrs),
                modified_unix_secs: entry.modified_unix_secs,
            },
        );
    }
}

fn push_large_file_heap(
    heap: &mut BinaryHeap<Reverse<LargeFileHeapItem>>,
    item: LargeFileEntry,
) {
    if heap.len() < MAX_LARGE_FILES {
        heap.push(Reverse(LargeFileHeapItem(item)));
    } else if let Some(smallest) = heap.peek() {
        if item.physical_bytes > smallest.0 .0.physical_bytes {
            heap.pop();
            heap.push(Reverse(LargeFileHeapItem(item)));
        }
    }
}

fn pop_task(
    local: &Worker<ScanTask>,
    injector: &Injector<ScanTask>,
    stealers: &[crossbeam_deque::Stealer<ScanTask>],
    self_idx: usize,
) -> Option<ScanTask> {
    if let Some(t) = local.pop() {
        return Some(t);
    }
    loop {
        match injector.steal_batch_and_pop(local) {
            Steal::Success(t) => return Some(t),
            Steal::Retry => continue,
            Steal::Empty => break,
        }
    }
    for (i, stealer) in stealers.iter().enumerate() {
        if i == self_idx {
            continue;
        }
        loop {
            match stealer.steal_batch_and_pop(local) {
                Steal::Success(t) => return Some(t),
                Steal::Retry => continue,
                Steal::Empty => break,
            }
        }
    }
    None
}

fn wide_c_str(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    OsString::from_wide(&buf[..len])
        .to_string_lossy()
        .into_owned()
}

fn normalize_root_dir(input: &str) -> String {
    let trimmed = input.trim();
    if trimmed.len() == 2 && trimmed.ends_with(':') {
        format!("{}\\", trimmed)
    } else if trimmed.len() == 3 && trimmed.ends_with(":\\") {
        trimmed.to_string()
    } else {
        trimmed.trim_end_matches('\\').to_string()
    }
}

/// Helper to build a normalized quick-lookup map of top-level directory sizes.
#[allow(dead_code)]
pub fn build_top_dir_map(summary: &ScanSummary) -> HashMap<String, u64> {
    summary
        .top_directories
        .iter()
        .map(|d| (d.path.to_ascii_lowercase(), d.physical_bytes))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::process::Command;

    #[test]
    fn test_measure_path_stats_skips_junction_and_prevents_double_count() {
        let base = tempfile::tempdir().unwrap();
        let target_dir = base.path().join("scan_root");
        let outside_dir = base.path().join("outside_secret");
        fs::create_dir_all(&target_dir).unwrap();
        fs::create_dir_all(&outside_dir).unwrap();

        // 4 KiB inside scan_root
        fs::write(target_dir.join("inside.bin"), vec![1u8; 4096]).unwrap();
        // 64 KiB outside scan_root
        fs::write(outside_dir.join("outside.bin"), vec![2u8; 65536]).unwrap();

        // Create an NTFS Junction inside scan_root pointing to outside_dir
        let junction_path = target_dir.join("link_to_outside");
        let status = Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &junction_path.to_string_lossy(),
                &outside_dir.to_string_lossy(),
            ])
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J failed");

        let stats = measure_path_stats(&target_dir);
        assert_eq!(stats.file_count, 1, "must NOT traverse into junction");
        assert_eq!(stats.physical_bytes, 4096);
        assert_eq!(stats.skipped_reparse_points, 1);

        // Cleanup junction safely before tempdir drops
        let _ = fs::remove_dir(&junction_path);
    }

    #[test]
    fn test_measure_sparse_file_uses_physical_size() {
        let base = tempfile::tempdir().unwrap();
        let sparse_path = base.path().join("virtual.vhdx");
        fs::write(&sparse_path, b"header").unwrap();

        // Mark file as sparse and extend logical size to 10 MiB with zero-filled sparse hole
        let p = sparse_path.to_string_lossy().into_owned();
        let s1 = Command::new("fsutil")
            .args(["sparse", "setflag", &p])
            .status();
        let s2 = Command::new("fsutil")
            .args(["file", "seteof", &p, "10485760"])
            .status();

        if s1.map(|s| s.success()).unwrap_or(false) && s2.map(|s| s.success()).unwrap_or(false) {
            let stats = measure_path_stats(&sparse_path);
            assert_eq!(stats.logical_bytes, 10_485_760);
            assert!(
                stats.physical_bytes < stats.logical_bytes,
                "sparse file physical size ({}) should be much smaller than logical size ({})",
                stats.physical_bytes,
                stats.logical_bytes
            );
        }
    }
}
