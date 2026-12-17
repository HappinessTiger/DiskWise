use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use windows_sys::Win32::Storage::FileSystem::{
    DeleteFileW, RemoveDirectoryW, SetFileAttributesW, FILE_ATTRIBUTE_NORMAL,
    FILE_ATTRIBUTE_READONLY,
};

use crate::cleaner::audit_log::{
    save_audit_report, CleanupAuditReport, DeleteMode, RuleCleanupOutcome,
};
use crate::error::{AppResult, DiskWiseError};
use crate::preflight::hot_file::is_hot_file;
use crate::preflight::path_guard::{assert_safe_to_delete, normalize_local_windows_path};
use crate::preflight::process_check::{find_running_matches, snapshot_running_processes};
use crate::preflight::restart_manager::find_locking_processes_for_files;
use crate::rules::schema::{DiagnosticReport, EvaluatedRule, TargetMode};
use crate::scanner::attributes::{
    get_file_attributes, is_cloud_placeholder, is_directory, is_reparse_point, physical_file_size,
    to_wide_nul,
};
use crate::scanner::disk_info::query_drive_info;
use crate::scanner::win32_walk::enumerate_dir_entries;

const RECYCLE_BATCH_SIZE: usize = 150;
const PARALLEL_DELETE_MIN_FILES: usize = 32;
const MAX_DELETE_WORKERS: usize = 6;
const PROGRESS_EMIT_INTERVAL: Duration = Duration::from_millis(120);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupProgressEvent {
    pub phase: String, // "cleaning" | "finalizing"
    pub current_index: usize,
    pub total_rules: usize,
    pub current_rule_id: String,
    pub current_rule_name_zh: String,
    pub current_rule_name_en: String,
    pub processed_bytes: u64,
    pub total_bytes: u64,
    pub freed_bytes_so_far: u64,
    pub deleted_files_so_far: u64,
    pub total_files_expected: u64,
    pub percent: u8,
}

#[derive(Debug, Default)]
pub(crate) struct DeleteStats {
    pub deleted_files: u64,
    pub deleted_dirs: u64,
    pub freed_bytes: u64,
    pub skipped_hot_files: u64,
    pub skipped_locked_files: u64,
    pub skipped_reparse_points: u64,
    pub locked_file_samples: Vec<PathBuf>,
}

struct ProgressCtx<'a> {
    current_index: usize,
    total_rules: usize,
    current_rule_id: String,
    current_rule_name_zh: String,
    current_rule_name_en: String,
    processed_bytes: u64,
    total_bytes: u64,
    freed_bytes: u64,
    deleted_files: u64,
    total_files_expected: u64,
    last_emit: Instant,
    emit_fn: &'a dyn Fn(CleanupProgressEvent),
}

impl<'a> ProgressCtx<'a> {
    fn compute_percent(&self) -> u8 {
        let ratio = if self.total_bytes > 0 {
            self.processed_bytes as f64 / self.total_bytes as f64
        } else if self.total_files_expected > 0 {
            self.deleted_files as f64 / self.total_files_expected as f64
        } else if self.total_rules > 0 {
            self.current_index.saturating_sub(1) as f64 / self.total_rules as f64
        } else {
            0.0
        };
        // Cap at 96% during active deletion so the bar never falsely looks "stuck at 100%"
        ((ratio.clamp(0.0, 1.0) * 96.0).round() as u8).max(2)
    }

    fn emit_now(&mut self, phase: &str, force_percent: Option<u8>) {
        let percent = force_percent.unwrap_or_else(|| self.compute_percent());
        (self.emit_fn)(CleanupProgressEvent {
            phase: phase.to_string(),
            current_index: self.current_index,
            total_rules: self.total_rules,
            current_rule_id: self.current_rule_id.clone(),
            current_rule_name_zh: self.current_rule_name_zh.clone(),
            current_rule_name_en: self.current_rule_name_en.clone(),
            processed_bytes: self.processed_bytes,
            total_bytes: self.total_bytes,
            freed_bytes_so_far: self.freed_bytes,
            deleted_files_so_far: self.deleted_files,
            total_files_expected: self.total_files_expected,
            percent,
        });
        self.last_emit = Instant::now();
    }

    fn record_progress(&mut self, processed_delta: u64, freed_delta: u64, deleted_files_delta: u64) {
        self.processed_bytes = self.processed_bytes.saturating_add(processed_delta);
        self.freed_bytes = self.freed_bytes.saturating_add(freed_delta);
        self.deleted_files = self.deleted_files.saturating_add(deleted_files_delta);
        if self.last_emit.elapsed() >= PROGRESS_EMIT_INTERVAL {
            self.emit_now("cleaning", None);
        }
    }
}

/// Executes a safe cleanup batch strictly scoped to evaluated Tier 1 (Safe) and Tier 2 (Rebuildable) rules.
///
/// Unbypassable defenses:
/// - Rejects any rule whose tier is Guided (🟠) or Protected (🔴)
/// - Re-checks running processes right before touching disk
/// - Runs `assert_safe_to_delete` before every target AND every recursive entry
/// - Strictly refuses to follow or delete across NTFS reparse points / junctions
/// - Enforces hot-file time-window skipping and gracefully isolates locked/in-use files
/// - Uses batched `trash::delete_all` in RecycleBin mode for fast multi-thousand-file cleanup
pub fn execute_cleanup<F>(
    report: &DiagnosticReport,
    selected_rule_ids: &[String],
    mode: DeleteMode,
    on_progress: F,
) -> AppResult<CleanupAuditReport>
where
    F: Fn(CleanupProgressEvent),
{
    let start = Instant::now();
    let before_free = query_drive_info(&report.target_root)
        .map(|d| d.free_bytes)
        .unwrap_or(0);

    let running_now = snapshot_running_processes();

    // Validate all requested rule IDs up front before deleting anything
    let mut rules_to_run: Vec<&EvaluatedRule> = Vec::new();
    for id in selected_rule_ids {
        let Some(rule) = report.rules.iter().find(|r| &r.id == id) else {
            return Err(DiskWiseError::RuleNotFound(id.clone()));
        };
        if !rule.tier.is_deletable() {
            return Err(DiskWiseError::TierNotDeletable(format!(
                "Rule '{}' has tier {:?} and cannot be deleted",
                rule.id, rule.tier
            )));
        }
        rules_to_run.push(rule);
    }

    let total_rules = rules_to_run.len();
    let total_expected_bytes: u64 = rules_to_run.iter().map(|r| r.total_physical_bytes).sum();
    let total_expected_files: u64 = rules_to_run.iter().map(|r| r.total_files).sum();

    let mut progress = ProgressCtx {
        current_index: 0,
        total_rules,
        current_rule_id: String::new(),
        current_rule_name_zh: String::new(),
        current_rule_name_en: String::new(),
        processed_bytes: 0,
        total_bytes: total_expected_bytes,
        freed_bytes: 0,
        deleted_files: 0,
        total_files_expected: total_expected_files,
        last_emit: Instant::now() - PROGRESS_EMIT_INTERVAL,
        emit_fn: &on_progress,
    };

    let mut items = Vec::with_capacity(total_rules);
    let mut cleaned_dir_roots: Vec<String> = Vec::new();
    let mut total_freed: u64 = 0;
    let mut total_files: u64 = 0;
    let mut total_hot: u64 = 0;
    let mut total_locked: u64 = 0;
    let mut total_reparse: u64 = 0;

    for (idx, rule) in rules_to_run.iter().enumerate() {
        let name_zh = rule
            .i18n
            .get("zh-CN")
            .map(|t| t.name.clone())
            .unwrap_or_else(|| rule.id.clone());
        let name_en = rule
            .i18n
            .get("en-US")
            .map(|t| t.name.clone())
            .unwrap_or_else(|| rule.id.clone());

        progress.current_index = idx + 1;
        progress.current_rule_id = rule.id.clone();
        progress.current_rule_name_zh = name_zh.clone();
        progress.current_rule_name_en = name_en.clone();
        progress.emit_now("cleaning", None);

        // Re-verify preflight lock & running processes immediately prior to deletion
        if rule.preflight_locked {
            progress.record_progress(rule.total_physical_bytes, 0, 0);
            items.push(RuleCleanupOutcome {
                rule_id: rule.id.clone(),
                rule_name_zh: name_zh,
                rule_name_en: name_en,
                deleted_files: 0,
                deleted_dirs: 0,
                freed_bytes: 0,
                skipped_hot_files: 0,
                skipped_locked_files: 0,
                skipped_reparse_points: 0,
                locking_processes: Vec::new(),
                blocked_reason: Some("Blocked by pre-flight safety check".into()),
            });
            continue;
        }

        let live_procs = find_running_matches(&running_now, &rule.watch_processes);
        if !live_procs.is_empty() {
            progress.record_progress(rule.total_physical_bytes, 0, 0);
            items.push(RuleCleanupOutcome {
                rule_id: rule.id.clone(),
                rule_name_zh: name_zh,
                rule_name_en: name_en,
                deleted_files: 0,
                deleted_dirs: 0,
                freed_bytes: 0,
                skipped_hot_files: 0,
                skipped_locked_files: 0,
                skipped_reparse_points: 0,
                locking_processes: Vec::new(),
                blocked_reason: Some(format!("Process running: {}", live_procs.join(", "))),
            });
            continue;
        }

        let mut rule_stats = DeleteStats::default();
        let unique_targets = deduplicate_overlapping_targets(&rule.targets, &mut cleaned_dir_roots);
        for target in unique_targets {
            let p = Path::new(&target.path);
            let _ = clean_target_path_with_progress(
                p,
                target.mode,
                rule.hot_file_minutes,
                mode,
                &mut rule_stats,
                Some(&mut progress),
            );
        }

        let locking_processes = if !rule_stats.locked_file_samples.is_empty() {
            let refs: Vec<&Path> = rule_stats
                .locked_file_samples
                .iter()
                .map(|p| p.as_path())
                .collect();
            let labels: BTreeSet<String> = find_locking_processes_for_files(&refs)
                .into_iter()
                .map(|p| p.display_label())
                .collect();
            labels.into_iter().collect()
        } else {
            Vec::new()
        };

        total_freed += rule_stats.freed_bytes;
        total_files += rule_stats.deleted_files;
        total_hot += rule_stats.skipped_hot_files;
        total_locked += rule_stats.skipped_locked_files;
        total_reparse += rule_stats.skipped_reparse_points;

        items.push(RuleCleanupOutcome {
            rule_id: rule.id.clone(),
            rule_name_zh: name_zh,
            rule_name_en: name_en,
            deleted_files: rule_stats.deleted_files,
            deleted_dirs: rule_stats.deleted_dirs,
            freed_bytes: rule_stats.freed_bytes,
            skipped_hot_files: rule_stats.skipped_hot_files,
            skipped_locked_files: rule_stats.skipped_locked_files,
            skipped_reparse_points: rule_stats.skipped_reparse_points,
            locking_processes,
            blocked_reason: None,
        });
    }

    progress.emit_now("finalizing", Some(98));

    let after_free = query_drive_info(&report.target_root)
        .map(|d| d.free_bytes)
        .unwrap_or(before_free);

    let audit = CleanupAuditReport {
        report_id: Uuid::new_v4().to_string(),
        timestamp_utc: Utc::now(),
        target_root: report.target_root.clone(),
        mode,
        before_free_bytes: before_free,
        after_free_bytes: after_free,
        volume_delta_bytes: (after_free as i64) - (before_free as i64),
        total_freed_bytes: total_freed,
        total_deleted_files: total_files,
        total_skipped_hot: total_hot,
        total_skipped_locked: total_locked,
        total_skipped_reparse: total_reparse,
        duration_ms: start.elapsed().as_millis() as u64,
        items,
    };

    let _ = save_audit_report(&audit);
    Ok(audit)
}

/// Safe lower-level path cleaner used by production helpers and unit tests.
pub(crate) fn clean_target_path(
    target: &Path,
    target_mode: TargetMode,
    hot_window_minutes: u32,
    delete_mode: DeleteMode,
    stats: &mut DeleteStats,
) -> AppResult<()> {
    clean_target_path_with_progress(
        target,
        target_mode,
        hot_window_minutes,
        delete_mode,
        stats,
        None,
    )
}

fn clean_target_path_with_progress(
    target: &Path,
    target_mode: TargetMode,
    hot_window_minutes: u32,
    delete_mode: DeleteMode,
    stats: &mut DeleteStats,
    mut progress: Option<&mut ProgressCtx<'_>>,
) -> AppResult<()> {
    // Hard path guard on the root target itself
    assert_safe_to_delete(target)?;

    let Some(attrs) = get_file_attributes(target) else {
        return Ok(());
    };
    if is_reparse_point(attrs) {
        stats.skipped_reparse_points += 1;
        return Ok(());
    }

    if !is_directory(attrs) || target_mode == TargetMode::File {
        return delete_single_file_safe(
            target,
            attrs,
            hot_window_minutes,
            delete_mode,
            stats,
            progress,
        );
    }

    let remove_root_itself = matches!(target_mode, TargetMode::DirectorySelf);
    if delete_mode == DeleteMode::Permanent {
        clean_directory_permanent_parallel(
            target,
            remove_root_itself,
            hot_window_minutes,
            stats,
            &mut progress,
        )?;
    } else {
        clean_directory_recursive(
            target,
            remove_root_itself,
            hot_window_minutes,
            delete_mode,
            stats,
            &mut progress,
        )?;
    }

    Ok(())
}

/// Normalizes paths and removes duplicate or descendant targets already subsumed by an ancestor
/// directory target earlier in the same cleanup batch (inspired by single-pass cleanup planning).
pub(crate) fn deduplicate_overlapping_targets<'a>(
    targets: &'a [crate::rules::schema::MatchedTarget],
    cleaned_dir_roots: &mut Vec<String>,
) -> Vec<&'a crate::rules::schema::MatchedTarget> {
    // Sort shorter (shallower) paths first so ancestors always subsume descendants within a rule
    let mut indexed: Vec<(usize, String, &'a crate::rules::schema::MatchedTarget)> = targets
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let norm = normalize_local_windows_path(Path::new(&t.path))
                .unwrap_or_else(|_| t.path.to_ascii_lowercase());
            (i, norm, t)
        })
        .collect();
    indexed.sort_by_key(|(_, norm, _)| norm.matches('\\').count());

    let mut kept: Vec<(usize, &'a crate::rules::schema::MatchedTarget)> = Vec::new();
    let mut seen_exact: BTreeSet<String> = BTreeSet::new();

    for (orig_idx, norm, target) in indexed {
        if !seen_exact.insert(norm.clone()) {
            continue;
        }
        let subsumed = cleaned_dir_roots.iter().any(|ancestor| {
            norm == *ancestor || norm.starts_with(&format!("{}\\", ancestor))
        });
        if subsumed {
            continue;
        }
        if matches!(
            target.mode,
            TargetMode::DirectoryContents | TargetMode::DirectorySelf | TargetMode::GlobDirs
        ) {
            cleaned_dir_roots.push(norm);
        }
        kept.push((orig_idx, target));
    }

    kept.sort_by_key(|(orig_idx, _)| *orig_idx);
    kept.into_iter().map(|(_, t)| t).collect()
}

/// Multi-threaded permanent directory cleaner preserving every DiskWise safety invariant:
/// 1. Collects validated file jobs while skipping reparse points, cloud placeholders, hot files,
///    and checking `assert_safe_to_delete` on every single directory and file.
/// 2. Deletes files across a bounded parallel worker pool (up to 6 threads) while emitting
///    smooth throttled progress from the caller thread.
/// 3. Removes empty directories deepest-first via Win32 `RemoveDirectoryW` (never removes dirs
///    that still hold locked, hot, or skipped items).
fn clean_directory_permanent_parallel(
    root: &Path,
    remove_root_if_empty: bool,
    hot_window_minutes: u32,
    stats: &mut DeleteStats,
    progress: &mut Option<&mut ProgressCtx<'_>>,
) -> AppResult<()> {
    assert_safe_to_delete(root)?;

    let mut files_to_delete: Vec<(PathBuf, u32, u64)> = Vec::new();
    let mut dirs_to_prune: Vec<PathBuf> = Vec::new();

    // Iterative DFS traversal to collect validated file jobs without crossing reparse points
    let mut dir_stack: Vec<(PathBuf, bool)> = vec![(root.to_path_buf(), remove_root_if_empty)];
    while let Some((dir, can_remove_self)) = dir_stack.pop() {
        if assert_safe_to_delete(&dir).is_err() {
            continue;
        }
        if can_remove_self {
            dirs_to_prune.push(dir.clone());
        }

        let dir_str = dir.to_string_lossy().into_owned();
        let mut access_denied = false;
        let mut children = Vec::new();
        enumerate_dir_entries(
            &dir_str,
            |entry| children.push(entry),
            || access_denied = true,
        );
        if access_denied {
            stats.skipped_locked_files += 1;
            continue;
        }

        for entry in children {
            let child_path = PathBuf::from(&entry.full_path);
            if is_reparse_point(entry.attrs) {
                stats.skipped_reparse_points += 1;
                continue;
            }
            if assert_safe_to_delete(&child_path).is_err() {
                continue;
            }

            if is_directory(entry.attrs) {
                dir_stack.push((child_path, true));
            } else {
                if is_cloud_placeholder(entry.attrs) {
                    continue;
                }
                let phys = physical_file_size(&entry.full_path, entry.logical_size, entry.attrs);
                if is_hot_file(entry.modified_unix_secs, hot_window_minutes) {
                    stats.skipped_hot_files += 1;
                    if let Some(p) = progress.as_deref_mut() {
                        p.record_progress(phys, 0, 0);
                    }
                    continue;
                }
                files_to_delete.push((child_path, entry.attrs, phys));
            }
        }
    }

    if files_to_delete.len() < PARALLEL_DELETE_MIN_FILES {
        // Small target fast-path: avoid thread spawn overhead
        for (path, attrs, phys) in &files_to_delete {
            if perform_file_delete(path, *attrs, DeleteMode::Permanent) {
                stats.deleted_files += 1;
                stats.freed_bytes += *phys;
                if let Some(p) = progress.as_deref_mut() {
                    p.record_progress(*phys, *phys, 1);
                }
            } else {
                stats.skipped_locked_files += 1;
                if stats.locked_file_samples.len() < 12 {
                    stats.locked_file_samples.push(path.clone());
                }
                if let Some(p) = progress.as_deref_mut() {
                    p.record_progress(*phys, 0, 0);
                }
            }
        }
    } else {
        // Bounded parallel worker pool with caller-thread throttled progress reporting
        let next_idx = AtomicUsize::new(0);
        let del_files = AtomicU64::new(0);
        let del_bytes = AtomicU64::new(0);
        let proc_bytes = AtomicU64::new(0);
        let skip_locked = AtomicU64::new(0);
        let remaining_workers = AtomicUsize::new(0);
        let locked_samples: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

        let worker_count = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(2, MAX_DELETE_WORKERS)
            .min(files_to_delete.len());
        remaining_workers.store(worker_count, Ordering::SeqCst);

        let all_done = AtomicBool::new(false);
        let jobs = &files_to_delete;

        std::thread::scope(|s| {
            for _ in 0..worker_count {
                let next_idx = &next_idx;
                let del_files = &del_files;
                let del_bytes = &del_bytes;
                let proc_bytes = &proc_bytes;
                let skip_locked = &skip_locked;
                let remaining_workers = &remaining_workers;
                let locked_samples = &locked_samples;
                let all_done = &all_done;

                s.spawn(move || {
                    loop {
                        let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                        if idx >= jobs.len() {
                            break;
                        }
                        let (path, attrs, phys) = &jobs[idx];
                        if perform_file_delete(path, *attrs, DeleteMode::Permanent) {
                            del_files.fetch_add(1, Ordering::Relaxed);
                            del_bytes.fetch_add(*phys, Ordering::Relaxed);
                        } else {
                            skip_locked.fetch_add(1, Ordering::Relaxed);
                            if let Ok(mut g) = locked_samples.lock() {
                                if g.len() < 12 {
                                    g.push(path.clone());
                                }
                            }
                        }
                        proc_bytes.fetch_add(*phys, Ordering::Relaxed);
                    }
                    if remaining_workers.fetch_sub(1, Ordering::SeqCst) == 1 {
                        all_done.store(true, Ordering::SeqCst);
                    }
                });
            }

            // Caller thread emits smooth progress updates without requiring `on_progress: Sync`
            let mut last_proc = 0u64;
            let mut last_freed = 0u64;
            let mut last_files = 0u64;
            while !all_done.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(60));
                if let Some(p) = progress.as_deref_mut() {
                    let cur_proc = proc_bytes.load(Ordering::Relaxed);
                    let cur_freed = del_bytes.load(Ordering::Relaxed);
                    let cur_files = del_files.load(Ordering::Relaxed);
                    let d_proc = cur_proc.saturating_sub(last_proc);
                    let d_freed = cur_freed.saturating_sub(last_freed);
                    let d_files = cur_files.saturating_sub(last_files);
                    if d_proc > 0 || d_files > 0 {
                        last_proc = cur_proc;
                        last_freed = cur_freed;
                        last_files = cur_files;
                        p.record_progress(d_proc, d_freed, d_files);
                    }
                }
            }
            // Flush any final progress delta
            if let Some(p) = progress.as_deref_mut() {
                let cur_proc = proc_bytes.load(Ordering::Relaxed);
                let cur_freed = del_bytes.load(Ordering::Relaxed);
                let cur_files = del_files.load(Ordering::Relaxed);
                let d_proc = cur_proc.saturating_sub(last_proc);
                let d_freed = cur_freed.saturating_sub(last_freed);
                let d_files = cur_files.saturating_sub(last_files);
                if d_proc > 0 || d_files > 0 {
                    p.record_progress(d_proc, d_freed, d_files);
                }
            }
        });

        stats.deleted_files += del_files.load(Ordering::Relaxed);
        stats.freed_bytes += del_bytes.load(Ordering::Relaxed);
        stats.skipped_locked_files += skip_locked.load(Ordering::Relaxed);
        if let Ok(samples) = locked_samples.into_inner() {
            for sample in samples {
                if stats.locked_file_samples.len() < 12 {
                    stats.locked_file_samples.push(sample);
                }
            }
        }
    }

    // Remove emptied subdirectories deepest-first (RemoveDirectoryW refuses non-empty dirs!)
    dirs_to_prune.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    for dir in dirs_to_prune {
        if remove_empty_dir_win32(&dir) {
            stats.deleted_dirs += 1;
        }
    }

    Ok(())
}

fn clean_directory_recursive(
    dir: &Path,
    remove_self_if_empty: bool,
    hot_window_minutes: u32,
    delete_mode: DeleteMode,
    stats: &mut DeleteStats,
    progress: &mut Option<&mut ProgressCtx<'_>>,
) -> AppResult<bool> {
    assert_safe_to_delete(dir)?;

    let dir_str = dir.to_string_lossy().into_owned();
    let mut had_remaining = false;

    let mut children = Vec::new();
    let mut access_denied = false;
    enumerate_dir_entries(
        &dir_str,
        |entry| {
            children.push(entry);
        },
        || {
            access_denied = true;
        },
    );

    if access_denied {
        stats.skipped_locked_files += 1;
        return Ok(false);
    }

    // Batch queue for RecycleBin mode to avoid invoking slow COM IFileOperation per file
    let mut recycle_batch: Vec<(PathBuf, u64)> = Vec::new();

    for entry in children {
        let child_path = Path::new(&entry.full_path);

        if is_reparse_point(entry.attrs) {
            stats.skipped_reparse_points += 1;
            had_remaining = true;
            continue;
        }

        // Unbypassable defense-in-depth guard per entry
        if assert_safe_to_delete(child_path).is_err() {
            had_remaining = true;
            continue;
        }

        if is_directory(entry.attrs) {
            let emptied = clean_directory_recursive(
                child_path,
                true,
                hot_window_minutes,
                delete_mode,
                stats,
                progress,
            )?;
            if !emptied {
                had_remaining = true;
            }
        } else {
            if is_cloud_placeholder(entry.attrs) {
                had_remaining = true;
                continue;
            }
            let phys = physical_file_size(&entry.full_path, entry.logical_size, entry.attrs);
            if is_hot_file(entry.modified_unix_secs, hot_window_minutes) {
                stats.skipped_hot_files += 1;
                if let Some(p) = progress.as_deref_mut() {
                    p.record_progress(phys, 0, 0);
                }
                had_remaining = true;
                continue;
            }

            if delete_mode == DeleteMode::RecycleBin {
                recycle_batch.push((child_path.to_path_buf(), phys));
                if recycle_batch.len() >= RECYCLE_BATCH_SIZE
                    && !flush_recycle_batch(&mut recycle_batch, stats, progress)
                {
                    had_remaining = true;
                }
            } else if perform_file_delete(child_path, entry.attrs, delete_mode) {
                stats.deleted_files += 1;
                stats.freed_bytes += phys;
                if let Some(p) = progress.as_deref_mut() {
                    p.record_progress(phys, phys, 1);
                }
            } else {
                stats.skipped_locked_files += 1;
                if stats.locked_file_samples.len() < 12 {
                    stats.locked_file_samples.push(child_path.to_path_buf());
                }
                if let Some(p) = progress.as_deref_mut() {
                    p.record_progress(phys, 0, 0);
                }
                had_remaining = true;
            }
        }
    }

    if !recycle_batch.is_empty() && !flush_recycle_batch(&mut recycle_batch, stats, progress) {
        had_remaining = true;
    }

    if remove_self_if_empty && !had_remaining {
        if remove_empty_dir_win32(dir) {
            stats.deleted_dirs += 1;
            return Ok(true);
        }
        return Ok(false);
    }

    Ok(!had_remaining)
}

/// Sends a batch of validated files to Windows Recycle Bin in a single COM call.
/// Falls back to per-file deletion if any file in the chunk is locked, so one locked file
/// never blocks the rest of the chunk. Returns `true` if every file in the chunk succeeded.
fn flush_recycle_batch(
    batch: &mut Vec<(PathBuf, u64)>,
    stats: &mut DeleteStats,
    progress: &mut Option<&mut ProgressCtx<'_>>,
) -> bool {
    if batch.is_empty() {
        return true;
    }
    let items = std::mem::take(batch);
    let paths: Vec<&Path> = items.iter().map(|(p, _)| p.as_path()).collect();

    if trash::delete_all(&paths).is_ok() {
        let count = items.len() as u64;
        let bytes: u64 = items.iter().map(|(_, b)| *b).sum();
        stats.deleted_files += count;
        stats.freed_bytes += bytes;
        if let Some(p) = progress.as_deref_mut() {
            p.record_progress(bytes, bytes, count);
        }
        return true;
    }

    // Fallback: isolate the locked file(s) individually
    let mut all_ok = true;
    for (path, phys) in items {
        if trash::delete(&path).is_ok() {
            stats.deleted_files += 1;
            stats.freed_bytes += phys;
            if let Some(p) = progress.as_deref_mut() {
                p.record_progress(phys, phys, 1);
            }
        } else {
            all_ok = false;
            stats.skipped_locked_files += 1;
            if stats.locked_file_samples.len() < 12 {
                stats.locked_file_samples.push(path);
            }
            if let Some(p) = progress.as_deref_mut() {
                p.record_progress(phys, 0, 0);
            }
        }
    }
    all_ok
}

fn delete_single_file_safe(
    path: &Path,
    attrs: u32,
    hot_window_minutes: u32,
    delete_mode: DeleteMode,
    stats: &mut DeleteStats,
    mut progress: Option<&mut ProgressCtx<'_>>,
) -> AppResult<()> {
    assert_safe_to_delete(path)?;

    if is_cloud_placeholder(attrs) {
        return Ok(());
    }

    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(_) => {
            stats.skipped_locked_files += 1;
            return Ok(());
        }
    };

    let mtime_secs = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    let path_str = path.to_string_lossy().into_owned();
    let phys = physical_file_size(&path_str, meta.len(), attrs);

    if is_hot_file(mtime_secs, hot_window_minutes) {
        stats.skipped_hot_files += 1;
        if let Some(p) = progress.as_deref_mut() {
            p.record_progress(phys, 0, 0);
        }
        return Ok(());
    }

    if perform_file_delete(path, attrs, delete_mode) {
        stats.deleted_files += 1;
        stats.freed_bytes += phys;
        if let Some(p) = progress {
            p.record_progress(phys, phys, 1);
        }
    } else {
        stats.skipped_locked_files += 1;
        if stats.locked_file_samples.len() < 12 {
            stats.locked_file_samples.push(path.to_path_buf());
        }
        if let Some(p) = progress {
            p.record_progress(phys, 0, 0);
        }
    }

    Ok(())
}

fn perform_file_delete(path: &Path, attrs: u32, delete_mode: DeleteMode) -> bool {
    match delete_mode {
        DeleteMode::RecycleBin => trash::delete(path).is_ok(),
        DeleteMode::Permanent => {
            let wide = to_wide_nul(&path.to_string_lossy());
            if (attrs & FILE_ATTRIBUTE_READONLY) != 0 {
                unsafe {
                    SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_NORMAL);
                }
            }
            unsafe { DeleteFileW(wide.as_ptr()) != 0 }
        }
    }
}

fn remove_empty_dir_win32(dir: &Path) -> bool {
    let wide = to_wide_nul(&dir.to_string_lossy());
    unsafe { RemoveDirectoryW(wide.as_ptr()) != 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::process::Command;

    #[test]
    fn test_clean_target_skips_junction_and_preserves_outside_data() {
        let base = tempfile::tempdir().unwrap();
        let cache_dir = base.path().join("fake_cache");
        let outside_dir = base.path().join("precious_user_data");
        fs::create_dir_all(&cache_dir).unwrap();
        fs::create_dir_all(&outside_dir).unwrap();

        let deletable_file = cache_dir.join("old.tmp");
        let precious_file = outside_dir.join("keep_me.txt");
        fs::write(&deletable_file, vec![9u8; 2048]).unwrap();
        fs::write(&precious_file, b"DO NOT DELETE").unwrap();

        let junction = cache_dir.join("tricky_junction");
        let status = Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &junction.to_string_lossy(),
                &outside_dir.to_string_lossy(),
            ])
            .status()
            .unwrap();
        assert!(status.success());

        let mut stats = DeleteStats::default();
        clean_target_path(
            &cache_dir,
            TargetMode::DirectoryContents,
            0,
            DeleteMode::Permanent,
            &mut stats,
        )
        .unwrap();

        assert_eq!(stats.deleted_files, 1);
        assert_eq!(stats.freed_bytes, 2048);
        assert_eq!(stats.skipped_reparse_points, 1);
        assert!(!deletable_file.exists(), "normal cache file should be deleted");
        assert!(
            precious_file.exists(),
            "CRITICAL: file behind junction MUST remain completely untouched!"
        );

        let _ = fs::remove_dir(&junction);
    }

    #[test]
    fn test_clean_target_skips_hot_files_within_window() {
        let base = tempfile::tempdir().unwrap();
        let cache_dir = base.path().join("hot_cache");
        fs::create_dir_all(&cache_dir).unwrap();

        let hot_file = cache_dir.join("just_written.tmp");
        fs::write(&hot_file, b"active write").unwrap();

        let mut stats = DeleteStats::default();
        clean_target_path(
            &cache_dir,
            TargetMode::DirectoryContents,
            15, // 15-minute hot file protection
            DeleteMode::Permanent,
            &mut stats,
        )
        .unwrap();

        assert_eq!(stats.deleted_files, 0);
        assert_eq!(stats.skipped_hot_files, 1);
        assert!(hot_file.exists(), "hot file modified seconds ago must be preserved");
    }

    #[test]
    fn test_clean_target_refuses_protected_system_path() {
        let mut stats = DeleteStats::default();
        let res = clean_target_path(
            Path::new(r"C:\Windows\System32"),
            TargetMode::DirectoryContents,
            0,
            DeleteMode::Permanent,
            &mut stats,
        );
        assert!(res.is_err());
    }

    #[test]
    fn test_deduplicate_overlapping_targets_subsumes_descendants() {
        use crate::rules::schema::MatchedTarget;
        let targets = vec![
            MatchedTarget {
                path: r"C:\Temp\Cache\Sub".into(),
                mode: TargetMode::DirectoryContents,
                physical_bytes: 100,
                logical_bytes: 100,
                file_count: 1,
                label: None,
            },
            MatchedTarget {
                path: r"C:\Temp\Cache".into(),
                mode: TargetMode::DirectoryContents,
                physical_bytes: 500,
                logical_bytes: 500,
                file_count: 5,
                label: None,
            },
            MatchedTarget {
                path: r"C:\Temp\Other\a.log".into(),
                mode: TargetMode::File,
                physical_bytes: 50,
                logical_bytes: 50,
                file_count: 1,
                label: None,
            },
        ];
        let mut cleaned_roots = Vec::new();
        let unique = deduplicate_overlapping_targets(&targets, &mut cleaned_roots);
        assert_eq!(unique.len(), 2);
        assert_eq!(unique[0].path, r"C:\Temp\Cache");
        assert_eq!(unique[1].path, r"C:\Temp\Other\a.log");
    }

    #[test]
    fn test_parallel_permanent_cleanup_handles_many_files_and_prunes_empty_dirs() {
        let base = tempfile::tempdir().unwrap();
        let root = base.path().join("big_cache");
        let sub_a = root.join("sub_a");
        let sub_b = root.join("sub_b").join("nested");
        fs::create_dir_all(&sub_a).unwrap();
        fs::create_dir_all(&sub_b).unwrap();

        for i in 0..80 {
            let dir = if i % 2 == 0 { &sub_a } else { &sub_b };
            fs::write(dir.join(format!("item_{:03}.tmp", i)), vec![5u8; 1024]).unwrap();
        }

        let mut stats = DeleteStats::default();
        clean_target_path(
            &root,
            TargetMode::DirectoryContents,
            0,
            DeleteMode::Permanent,
            &mut stats,
        )
        .unwrap();

        assert_eq!(stats.deleted_files, 80);
        assert_eq!(stats.freed_bytes, 80 * 1024);
        assert!(root.exists(), "DirectoryContents must keep root itself");
        assert!(!sub_a.exists(), "emptied subdir sub_a should be pruned");
        assert!(!sub_b.exists(), "emptied subdir sub_b/nested should be pruned");
    }
}
