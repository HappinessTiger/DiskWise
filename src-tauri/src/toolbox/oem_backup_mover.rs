use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Storage::FileSystem::{
    DeleteFileW, RemoveDirectoryW, SetFileAttributesW, FILE_ATTRIBUTE_NORMAL,
    FILE_ATTRIBUTE_READONLY,
};

use crate::error::{AppResult, DiskWiseError};
use crate::preflight::path_guard::normalize_local_windows_path;
use crate::preflight::restart_manager::find_locking_processes_for_dir;
use crate::scanner::attributes::{
    get_file_attributes, is_directory, is_reparse_point, to_wide_nul,
};
use crate::scanner::disk_info::{query_drive_info, system_drive_letter};
use crate::scanner::win32_walk::{enumerate_dir_entries, measure_path_stats};
use crate::toolbox::dev_migrate::suggest_best_non_system_root;
use crate::toolbox::junction_mover::{copy_directory_parallel_pub, MigrationProgressEvent};
use crate::toolbox::system_tools::run_elevated_script_capture;

/// Hardcoded allowlist of offline OEM factory driver backup folders at the system drive root.
const ALLOWED_OEM_BACKUP_NAMES: &[&str] = &["esupport", "drivers", "swsetup", "dell"];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OemBackupMoveResult {
    pub moved_items: Vec<OemMovedFolderInfo>,
    pub total_moved_bytes: u64,
    pub total_files: u64,
    pub source_fully_removed: bool,
    pub note_zh: String,
    pub note_en: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OemMovedFolderInfo {
    pub name: String,
    pub source_path: String,
    pub target_path: String,
    pub bytes: u64,
    pub files: u64,
}

pub fn suggested_oem_backup_target_root() -> String {
    suggest_best_non_system_root("DiskWise\\OEM_Drivers_Backup")
        .unwrap_or_else(|| r"D:\DiskWise\OEM_Drivers_Backup".to_string())
}

/// Strictly validates that `source` is one of the 4 known OEM factory driver backup directories
/// sitting directly at the system drive root (e.g. `C:\eSupport`, `C:\Drivers`, `C:\SWSetup`, `C:\Dell`).
pub fn validate_oem_backup_source(source: &Path, sys_letter: &str) -> AppResult<String> {
    let norm = normalize_local_windows_path(source)?;
    let prefix = format!("{}:\\", sys_letter.to_ascii_lowercase());
    if !norm.starts_with(&prefix) {
        return Err(DiskWiseError::ProtectedPath(format!(
            "仅允许迁移系统盘根目录的出厂驱动备份文件夹：{}",
            source.display()
        )));
    }
    let rel = &norm[prefix.len()..];
    if rel.contains('\\') || !ALLOWED_OEM_BACKUP_NAMES.contains(&rel) {
        return Err(DiskWiseError::ProtectedPath(format!(
            "路径 '{}' 不在允许的品牌机出厂驱动备份白名单中（仅限 eSupport / Drivers / SWSetup / Dell）。",
            source.display()
        )));
    }
    if let Some(attrs) = get_file_attributes(source) {
        if is_reparse_point(attrs) {
            return Err(DiskWiseError::ProtectedPath(format!(
                "拒绝迁移符号链接或目录联接：{}",
                source.display()
            )));
        }
    }
    let display_name = source
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(rel)
        .to_string();
    Ok(display_name)
}

/// Safely migrates one or more OEM factory driver backup directories (e.g. `C:\eSupport`)
/// onto a non-system drive (`D:\DiskWise\OEM_Drivers_Backup\eSupport`):
/// 1. Strict allowlist validation + Restart Manager lock check + free-space pre-check
/// 2. 4-thread chunked copy to `.diskwise_partial` with live progress, pause/resume & cancel
/// 3. Post-copy file count & byte verification BEFORE removing the C: copy
/// 4. Safe read-only-aware deletion of C: source (with on-demand UAC fallback only if ACL-protected)
pub fn migrate_oem_driver_backups<F>(
    source_paths: &[String],
    target_root: &str,
    pause_flag: Arc<AtomicBool>,
    cancel_flag: Arc<AtomicBool>,
    on_progress: F,
) -> AppResult<OemBackupMoveResult>
where
    F: Fn(MigrationProgressEvent) + Send + Sync + 'static,
{
    if source_paths.is_empty() {
        return Err(DiskWiseError::InvalidPath(
            "未选择任何可迁移的品牌机驱动备份目录。".into(),
        ));
    }

    let sys_letter = system_drive_letter();
    let dst_root = Path::new(target_root.trim());
    let dst_norm = normalize_local_windows_path(dst_root)?;
    if dst_norm.len() <= 3 {
        return Err(DiskWiseError::InvalidPath(
            "为防污染目标盘根目录，请指定独立子目录（例如 D:\\DiskWise\\OEM_Drivers_Backup）。"
                .into(),
        ));
    }
    if dst_norm
        .chars()
        .next()
        .map(|c| c.to_ascii_uppercase().to_string() == sys_letter)
        .unwrap_or(true)
    {
        return Err(DiskWiseError::InvalidPath(
            "目标备份目录必须位于非系统盘（如 D:\\...），不能仍放在 C 盘。".into(),
        ));
    }

    // Validate all sources up front and compute aggregate free-space requirement
    let mut validated: Vec<(PathBuf, String)> = Vec::new();
    let mut total_bytes_needed = 0u64;
    for raw in source_paths {
        let src = PathBuf::from(raw);
        let name = validate_oem_backup_source(&src, &sys_letter)?;
        if !src.is_dir() {
            continue;
        }
        let stats = measure_path_stats(&src);
        if stats.cloud_placeholder_files > 0 {
            return Err(DiskWiseError::Other(format!(
                "目录 {} 含云端占位文件，已取消迁移。",
                src.display()
            )));
        }
        total_bytes_needed = total_bytes_needed.saturating_add(stats.physical_bytes);
        validated.push((src, name));
    }

    if validated.is_empty() {
        return Err(DiskWiseError::InvalidPath(
            "目标品牌机出厂驱动备份目录已不存在或已完成迁移。".into(),
        ));
    }

    let target_drive_root = format!(
        "{}:\\",
        (dst_norm.as_bytes()[0] as char).to_ascii_uppercase()
    );
    let drive_info = query_drive_info(&target_drive_root)?;
    let headroom = 512 * 1024 * 1024u64; // 512 MiB safety margin
    if drive_info.free_bytes < total_bytes_needed.saturating_add(headroom) {
        return Err(DiskWiseError::Other(format!(
            "目标盘 {} 剩余空间不足：需要 {:.2} GB（含安全余量），当前仅可用 {:.2} GB。",
            target_drive_root,
            (total_bytes_needed + headroom) as f64 / 1_073_741_824.0,
            drive_info.free_bytes as f64 / 1_073_741_824.0
        )));
    }

    let mut moved_items = Vec::new();
    let mut total_moved_bytes = 0u64;
    let mut total_files = 0u64;
    let mut all_sources_removed = true;

    for (src, name) in validated {
        let (info, removed) = move_oem_folder_core(
            &src,
            &name,
            dst_root,
            true,
            Arc::clone(&pause_flag),
            Arc::clone(&cancel_flag),
            &on_progress,
        )?;
        total_moved_bytes = total_moved_bytes.saturating_add(info.bytes);
        total_files = total_files.saturating_add(info.files);
        if !removed {
            all_sources_removed = false;
        }
        moved_items.push(info);
    }

    let dst_summary: Vec<String> = moved_items
        .iter()
        .map(|m| m.target_path.clone())
        .collect();
    let (note_zh, note_en) = if all_sources_removed {
        (
            format!(
                "已安全无损迁移至 {}，并释放 C 盘原目录空间！",
                dst_summary.join("、")
            ),
            format!(
                "Safely migrated and verified at {}, and reclaimed space on C:!",
                dst_summary.join(", ")
            ),
        )
    } else {
        (
            format!(
                "完整备份已安全保存至 {}，但移除 C 盘原目录时被权限拦截（或取消了 UAC），数据完整无损，可提权后手动删掉原目录。",
                dst_summary.join("、")
            ),
            format!(
                "Full backup verified at {}, but removing the original C: folder required elevation (cancelled). Your files are safe at the destination.",
                dst_summary.join(", ")
            ),
        )
    };

    Ok(OemBackupMoveResult {
        moved_items,
        total_moved_bytes,
        total_files,
        source_fully_removed: all_sources_removed,
        note_zh,
        note_en,
    })
}

pub(crate) fn move_oem_folder_core<F>(
    source: &Path,
    folder_name: &str,
    target_root: &Path,
    allow_uac_source_cleanup: bool,
    pause_flag: Arc<AtomicBool>,
    cancel_flag: Arc<AtomicBool>,
    on_progress: &F,
) -> AppResult<(OemMovedFolderInfo, bool)>
where
    F: Fn(MigrationProgressEvent) + Send + Sync,
{
    on_progress(MigrationProgressEvent {
        operation: "migrate".into(),
        name: folder_name.to_string(),
        phase: "preflight".into(),
        copied_bytes: 0,
        total_bytes: 0,
        speed_bytes_per_sec: 0,
        eta_secs: 0,
        paused: false,
    });

    // 1. Restart Manager lock check (read-only, never kills user apps)
    let lockers = find_locking_processes_for_dir(source);
    if !lockers.is_empty() {
        let labels: Vec<String> = lockers.iter().map(|l| l.display_label()).collect();
        return Err(DiskWiseError::Other(format!(
            "目录 '{}' 正在被运行中的程序占用：{}。请先关闭后再迁移。",
            folder_name,
            labels.join("、")
        )));
    }

    let src_stats = measure_path_stats(source);
    fs::create_dir_all(target_root)?;

    let target_dir = target_root.join(folder_name);
    let partial_dir = target_root.join(format!("{}.diskwise_partial", folder_name));
    if target_dir.exists() {
        return Err(DiskWiseError::InvalidPath(format!(
            "目标目录已存在：{}。请更换目标目录或先清理旧备份。",
            target_dir.display()
        )));
    }

    // 2. Parallel chunked copy into `.diskwise_partial`
    fs::create_dir_all(&partial_dir)?;
    let copy_res = copy_directory_parallel_pub(
        source,
        &partial_dir,
        src_stats.physical_bytes,
        "migrate",
        folder_name,
        pause_flag,
        cancel_flag.clone(),
        on_progress,
    );
    if let Err(e) = copy_res {
        if cancel_flag.load(Ordering::Relaxed) {
            on_progress(MigrationProgressEvent {
                operation: "migrate".into(),
                name: folder_name.to_string(),
                phase: "cancelling".into(),
                copied_bytes: 0,
                total_bytes: src_stats.physical_bytes,
                speed_bytes_per_sec: 0,
                eta_secs: 0,
                paused: false,
            });
            let _ = fs::remove_dir_all(&partial_dir);
        }
        return Err(e);
    }

    // 3. Promote partial to final backup path & verify integrity BEFORE touching C: source!
    on_progress(MigrationProgressEvent {
        operation: "migrate".into(),
        name: folder_name.to_string(),
        phase: "verifying".into(),
        copied_bytes: src_stats.physical_bytes,
        total_bytes: src_stats.physical_bytes,
        speed_bytes_per_sec: 0,
        eta_secs: 0,
        paused: false,
    });

    fs::rename(&partial_dir, &target_dir)?;

    let dst_stats = measure_path_stats(&target_dir);
    let min_expected_bytes = src_stats
        .physical_bytes
        .saturating_sub(src_stats.physical_bytes / 50 + 131_072);
    if dst_stats.file_count < src_stats.file_count
        || (src_stats.physical_bytes > 0 && dst_stats.physical_bytes < min_expected_bytes)
    {
        return Err(DiskWiseError::Other(format!(
            "目标备份完整性校验未通过（源 {} 个文件 / 目标 {} 个文件），为保护数据未删除 C 盘原目录。",
            src_stats.file_count, dst_stats.file_count
        )));
    }

    // 4. Verified! Now safely remove original folder from C:
    on_progress(MigrationProgressEvent {
        operation: "migrate".into(),
        name: folder_name.to_string(),
        phase: "cleaning_backup".into(),
        copied_bytes: src_stats.physical_bytes,
        total_bytes: src_stats.physical_bytes,
        speed_bytes_per_sec: 0,
        eta_secs: 0,
        paused: false,
    });

    let mut removed = remove_tree_strip_readonly(source) && !source.exists();
    if !removed && allow_uac_source_cleanup && source.exists() {
        // Fallback: single on-demand UAC rmdir (only reached when C:\eSupport has admin-only ACLs)
        let escaped = source.to_string_lossy().replace('\'', "''");
        let ps = format!(
            "$p = '{}'; if (Test-Path -LiteralPath $p) {{ & cmd.exe /c \"rmdir /S /Q `\"$p`\"\" }}",
            escaped
        );
        if run_elevated_script_capture(&ps).is_ok() {
            removed = !source.exists();
        }
    }

    Ok((
        OemMovedFolderInfo {
            name: folder_name.to_string(),
            source_path: source.to_string_lossy().into_owned(),
            target_path: target_dir.to_string_lossy().into_owned(),
            bytes: src_stats.physical_bytes,
            files: src_stats.file_count,
        },
        removed,
    ))
}

/// Removes a validated directory tree while stripping READONLY flags and NEVER crossing reparse points.
fn remove_tree_strip_readonly(root: &Path) -> bool {
    let mut dirs_to_remove: Vec<PathBuf> = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    let mut all_ok = true;

    while let Some(dir) = stack.pop() {
        if let Some(attrs) = get_file_attributes(&dir) {
            if is_reparse_point(attrs) {
                all_ok = false;
                continue;
            }
        }
        dirs_to_remove.push(dir.clone());
        let dir_str = dir.to_string_lossy().into_owned();
        let mut denied = false;
        enumerate_dir_entries(
            &dir_str,
            |entry| {
                let p = PathBuf::from(&entry.full_path);
                if is_reparse_point(entry.attrs) {
                    all_ok = false;
                    return;
                }
                if is_directory(entry.attrs) {
                    stack.push(p);
                } else {
                    let wide = to_wide_nul(&entry.full_path);
                    if (entry.attrs & FILE_ATTRIBUTE_READONLY) != 0 {
                        unsafe {
                            SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_NORMAL);
                        }
                    }
                    if unsafe { DeleteFileW(wide.as_ptr()) } == 0 {
                        all_ok = false;
                    }
                }
            },
            || denied = true,
        );
        if denied {
            all_ok = false;
        }
    }

    dirs_to_remove.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    for d in dirs_to_remove {
        let wide = to_wide_nul(&d.to_string_lossy());
        unsafe {
            SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_NORMAL);
        }
        if unsafe { RemoveDirectoryW(wide.as_ptr()) } == 0 {
            all_ok = false;
        }
    }
    all_ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_oem_backup_source_allowlist() {
        assert_eq!(
            validate_oem_backup_source(Path::new(r"C:\eSupport"), "C").unwrap(),
            "eSupport"
        );
        assert_eq!(
            validate_oem_backup_source(Path::new(r"C:\Drivers"), "C").unwrap(),
            "Drivers"
        );
        assert_eq!(
            validate_oem_backup_source(Path::new(r"C:\SWSetup"), "C").unwrap(),
            "SWSetup"
        );
        assert_eq!(
            validate_oem_backup_source(Path::new(r"C:\Dell"), "C").unwrap(),
            "Dell"
        );

        // Must strictly block non-allowlisted or nested paths
        assert!(validate_oem_backup_source(Path::new(r"C:\Windows"), "C").is_err());
        assert!(validate_oem_backup_source(Path::new(r"C:\Users"), "C").is_err());
        assert!(validate_oem_backup_source(Path::new(r"C:\eSupport\nested"), "C").is_err());
        assert!(validate_oem_backup_source(Path::new(r"D:\eSupport"), "C").is_err());
    }

    #[test]
    fn test_move_oem_folder_core_copies_verifies_and_removes_source() {
        let base = tempfile::tempdir().unwrap();
        let src = base.path().join("eSupport");
        let dst_root = base.path().join("OEM_Drivers_Backup");
        fs::create_dir_all(src.join("eDriver").join("Audio")).unwrap();
        fs::write(src.join("AsInsWiz.exe"), vec![1u8; 4096]).unwrap();
        fs::write(
            src.join("eDriver").join("Audio").join("setup.inf"),
            b"[Version]\nSignature=\"$Windows NT$\"",
        )
        .unwrap();

        let pause = Arc::new(AtomicBool::new(false));
        let cancel = Arc::new(AtomicBool::new(false));
        let (info, removed) = move_oem_folder_core(
            &src,
            "eSupport",
            &dst_root,
            false,
            pause,
            cancel,
            &|_| {},
        )
        .expect("OEM backup move should succeed");

        assert!(removed, "source folder should be cleanly removed after verification");
        assert!(!src.exists(), "original C: source must be gone");
        assert_eq!(info.files, 2);
        let moved = PathBuf::from(&info.target_path);
        assert!(moved.join("AsInsWiz.exe").exists());
        assert!(moved.join("eDriver").join("Audio").join("setup.inf").exists());
    }
}
