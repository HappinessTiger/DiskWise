use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

use chrono::{DateTime, Utc};
use crossbeam_channel::bounded;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::cleaner::audit_log::resolve_audit_log_dir;
use crate::error::{AppResult, DiskWiseError};
use crate::preflight::path_guard::normalize_local_windows_path;
use crate::preflight::restart_manager::{find_locking_processes_for_dir, LockingProcessInfo};
use crate::rules::path_resolver::expand_env_vars;
use crate::scanner::attributes::{
    get_file_attributes, is_cloud_placeholder, is_directory, is_reparse_point,
};
use crate::scanner::disk_info::{list_drives, query_drive_info};
use crate::scanner::win32_walk::{enumerate_dir_entries, list_direct_children, measure_path_stats};
use crate::toolbox::dev_migrate::suggest_best_non_system_root;

/// AppData top-level folders that MUST NOT be moved via NTFS Junction because Windows core,
/// UWP packages, browser sandboxes, or GPU drivers break or fail updates behind junctions.
const JUNCTION_FORBIDDEN_APPDATA_NAMES: &[&str] = &[
    "microsoft",
    "packages",
    "temp",
    "google",
    "mozilla",
    "comms",
    "connecteddevicesplatform",
    "elevateddiagnostics",
    "nvidia",
    "nvidia corporation",
    "amd",
    "intel",
    "windows",
    "diskwise",
    "squirreltemp",
    "d3dscache",
    "crashdumps",
    "identities",
    "publishers",
    "peerdistrepub",
    "dbg",
    "fontconfig",
    "iconcache",
    "low",
    "programs",
    "wsl",
    "docker",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppDataFolderCandidate {
    pub name: String,
    pub scope: String, // "Local" | "Roaming"
    pub path: String,
    pub physical_bytes: u64,
    pub file_count: u64,
    pub is_already_junction: bool,
    pub junction_target: Option<String>,
    pub blocked_for_junction: bool,
    pub block_reason_zh: Option<String>,
    pub block_reason_en: Option<String>,
    pub locking_processes: Vec<LockingProcessInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InterruptedMigrationItem {
    /// "backup_orphaned" | "backup_leftover" | "partial_copy"
    pub kind: String,
    pub name: String,
    pub remnant_path: String,
    pub original_path: Option<String>,
    pub size_bytes: u64,
    pub summary_zh: String,
    pub summary_en: String,
    pub action_zh: String,
    pub action_en: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppDataScanOverview {
    pub suggested_target_root: Option<String>,
    pub candidates: Vec<AppDataFolderCandidate>,
    pub active_migrations: Vec<JunctionMigrationStatus>,
    pub interrupted_items: Vec<InterruptedMigrationItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JunctionMigrationRecord {
    pub id: String,
    pub name: String,
    pub scope: String,
    pub source_path: String,
    pub target_path: String,
    pub size_bytes: u64,
    pub migrated_at_utc: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JunctionMigrationStatus {
    pub record: JunctionMigrationRecord,
    pub source_is_junction: bool,
    pub target_exists: bool,
    pub current_target_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationProgressEvent {
    pub operation: String, // "migrate" | "restore"
    pub name: String,
    pub phase: String, // "preflight" | "copying" | "linking" | "verifying" | "cleaning_backup" | "restoring"
    pub copied_bytes: u64,
    pub total_bytes: u64,
    pub speed_bytes_per_sec: u64,
    pub eta_secs: u64,
    pub paused: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationPreflightResult {
    pub path: String,
    pub ok: bool,
    pub physical_bytes: u64,
    pub locking_processes: Vec<LockingProcessInfo>,
    pub error_message: Option<String>,
}

/// Scans `%LOCALAPPDATA%` and `%APPDATA%` first-level subdirectories in parallel, identifying
/// large candidates (>= `min_bytes`), existing NTFS junctions, and protected folders.
pub fn scan_appdata_candidates(min_bytes: u64) -> AppResult<AppDataScanOverview> {
    let mut raw_dirs: Vec<(String, String, String, u32)> = Vec::new();

    for (scope, env_tpl) in [("Local", "%LOCALAPPDATA%"), ("Roaming", "%APPDATA%")] {
        if let Some(root) = expand_env_vars(env_tpl) {
            let root_path = PathBuf::from(&root);
            if root_path.is_dir() {
                for (name, full_path, attrs, _) in list_direct_children(&root_path) {
                    if is_directory(attrs) && !is_diskwise_temp_dir_name(&name) {
                        raw_dirs.push((scope.to_string(), name, full_path, attrs));
                    }
                }
            }
        }
    }

    let next_idx = std::sync::atomic::AtomicUsize::new(0);
    let results_mutex = Mutex::new(Vec::<AppDataFolderCandidate>::new());
    let worker_count = std::thread::available_parallelism()
        .map(|n| n.get().clamp(4, 8))
        .unwrap_or(6)
        .min(raw_dirs.len().max(1));

    std::thread::scope(|s| {
        for _ in 0..worker_count {
            s.spawn(|| {
                let mut local = Vec::new();
                loop {
                    let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                    if idx >= raw_dirs.len() {
                        break;
                    }
                    let (scope, name, full_path, attrs) = &raw_dirs[idx];
                    let path = Path::new(full_path);

                    if is_reparse_point(*attrs) {
                        let target = junction::get_target(path)
                            .ok()
                            .map(|t| t.to_string_lossy().into_owned());
                        local.push(AppDataFolderCandidate {
                            name: name.clone(),
                            scope: scope.clone(),
                            path: full_path.clone(),
                            physical_bytes: 0,
                            file_count: 0,
                            is_already_junction: true,
                            junction_target: target,
                            blocked_for_junction: true,
                            block_reason_zh: Some("已是目录联接（已迁移或系统自带联接）".into()),
                            block_reason_en: Some("Already an NTFS junction / reparse point".into()),
                            locking_processes: Vec::new(),
                        });
                        continue;
                    }

                    let stats = measure_path_stats(path);
                    if stats.physical_bytes < min_bytes {
                        continue;
                    }

                    let lower = name.to_ascii_lowercase();
                    let blocked = JUNCTION_FORBIDDEN_APPDATA_NAMES.contains(&lower.as_str());
                    let (reason_zh, reason_en) = if lower == "wsl" || lower == "docker" {
                        (
                            Some("WSL2 / Docker 虚拟盘目录，禁止普通 Junction 搬家（请用 wsl --export/--import 或 Docker 设置迁移）".into()),
                            Some("WSL2 / Docker virtual disk directory — use wsl --export/--import or Docker Desktop settings instead".into()),
                        )
                    } else if blocked {
                        (
                            Some("系统组件、浏览器沙箱或驱动核心目录，禁止使用 Junction 搬家以防程序异常".into()),
                            Some("Protected system/browser/driver directory — blocked from junction relocation".into()),
                        )
                    } else if stats.cloud_placeholder_files > 0 {
                        (
                            Some("包含云盘占位文件，暂不支持通过 Junction 搬家".into()),
                            Some("Contains cloud-only placeholder files — cannot relocate via junction".into()),
                        )
                    } else {
                        (None, None)
                    };

                    let is_blocked_final = blocked || stats.cloud_placeholder_files > 0;
                    // Automatically run Windows Restart Manager lock detection in parallel
                    // for all movable candidates so the UI shows live locking apps upfront!
                    let locking_processes = if is_blocked_final {
                        Vec::new()
                    } else {
                        find_locking_processes_for_dir(path)
                    };

                    local.push(AppDataFolderCandidate {
                        name: name.clone(),
                        scope: scope.clone(),
                        path: full_path.clone(),
                        physical_bytes: stats.physical_bytes,
                        file_count: stats.file_count,
                        is_already_junction: false,
                        junction_target: None,
                        blocked_for_junction: is_blocked_final,
                        block_reason_zh: reason_zh,
                        block_reason_en: reason_en,
                        locking_processes,
                    });
                }

                if !local.is_empty() {
                    if let Ok(mut g) = results_mutex.lock() {
                        g.extend(local);
                    }
                }
            });
        }
    });

    let mut candidates = results_mutex.into_inner().unwrap_or_default();
    candidates.sort_by(|a, b| {
        a.is_already_junction
            .cmp(&b.is_already_junction)
            .then_with(|| b.physical_bytes.cmp(&a.physical_bytes))
    });

    let active_migrations = list_junction_migration_statuses(&candidates);
    let interrupted_items = detect_interrupted_migrations();
    let suggested = suggest_best_non_system_root("DiskWise\\AppDataMoved");

    Ok(AppDataScanOverview {
        suggested_target_root: suggested,
        candidates,
        active_migrations,
        interrupted_items,
    })
}

/// Runs a non-destructive preflight check on a candidate AppData folder before migration:
/// validates allowlist scope, checks Restart Manager for locking processes, and computes size.
pub fn preflight_junction_candidate(source_path: &str) -> AppResult<MigrationPreflightResult> {
    let source = Path::new(source_path);
    validate_appdata_junction_source(source)?;

    let stats = measure_path_stats(source);
    let lockers = find_locking_processes_for_dir(source);

    let ok = lockers.is_empty() && stats.cloud_placeholder_files == 0;
    let error_message = if !lockers.is_empty() {
        let names: Vec<String> = lockers.iter().map(|l| l.display_label()).collect();
        Some(format!("Locked by running process(es): {}", names.join(", ")))
    } else if stats.cloud_placeholder_files > 0 {
        Some("Contains cloud-only placeholder files".into())
    } else {
        None
    };

    Ok(MigrationPreflightResult {
        path: source_path.to_string(),
        ok,
        physical_bytes: stats.physical_bytes,
        locking_processes: lockers,
        error_message,
    })
}

/// Safely migrates an AppData directory to another drive and places an NTFS Junction at the
/// original path using a staged atomic rollback state machine:
/// 1. Strict AppData scope & redline guard
/// 2. Target drive free space pre-check (source size + safety headroom)
/// 3. Windows Restart Manager lock detection (refuses & reports exact locking apps — never force-kills)
/// 4. Resumable parallel buffered copy into `<target>.partial` with pause/resume/cancel & byte progress
/// 5. Atomic rename `<source>` -> `<source>.diskwise_bak_<ts>`
/// 6. Native Win32 `junction::create` (no `cmd /C mklink` popup, works without admin on NTFS)
/// 7. Automatic rollback if junction creation fails; cleanup backup only after junction verification
#[allow(clippy::too_many_arguments)]
pub fn migrate_appdata_folder_with_junction<F>(
    source_path: &str,
    scope: &str,
    target_root: &str,
    pause_flag: Arc<AtomicBool>,
    cancel_flag: Arc<AtomicBool>,
    on_progress: F,
) -> AppResult<JunctionMigrationRecord>
where
    F: Fn(MigrationProgressEvent) + Send + Sync + 'static,
{
    let source = Path::new(source_path);
    validate_appdata_junction_source(source)?;
    migrate_dir_with_junction_core(
        source,
        scope,
        Path::new(target_root),
        true,
        pause_flag,
        cancel_flag,
        on_progress,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn migrate_dir_with_junction_core<F>(
    source: &Path,
    scope: &str,
    target_root: &Path,
    require_different_drive: bool,
    pause_flag: Arc<AtomicBool>,
    cancel_flag: Arc<AtomicBool>,
    on_progress: F,
) -> AppResult<JunctionMigrationRecord>
where
    F: Fn(MigrationProgressEvent) + Send + Sync + 'static,
{
    if !source.is_dir() {
        return Err(DiskWiseError::InvalidPath(format!(
            "Source directory does not exist: {}",
            source.display()
        )));
    }
    if let Some(attrs) = get_file_attributes(source) {
        if is_reparse_point(attrs) {
            return Err(DiskWiseError::InvalidPath(
                "Source directory is already a junction/symlink".into(),
            ));
        }
    }

    let src_norm = normalize_local_windows_path(source)?;
    let dst_root_norm = normalize_local_windows_path(target_root)?;

    if require_different_drive && src_norm.as_bytes()[0] == dst_root_norm.as_bytes()[0] {
        return Err(DiskWiseError::InvalidPath(
            "Target root must be on a different drive than the source folder (e.g. D:\\...)".into(),
        ));
    }
    if dst_root_norm == src_norm || dst_root_norm.starts_with(&format!("{}\\", src_norm)) {
        return Err(DiskWiseError::InvalidPath(
            "Target directory cannot be inside the source directory".into(),
        ));
    }

    let folder_name = source
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| DiskWiseError::InvalidPath("Invalid source folder name".into()))?
        .to_string();

    on_progress(MigrationProgressEvent {
        operation: "migrate".into(),
        name: folder_name.clone(),
        phase: "preflight".into(),
        copied_bytes: 0,
        total_bytes: 0,
        speed_bytes_per_sec: 0,
        eta_secs: 0,
        paused: false,
    });

    // 1. Measure source and check cloud placeholders
    let stats = measure_path_stats(source);
    if stats.cloud_placeholder_files > 0 {
        return Err(DiskWiseError::Other(
            "Source directory contains cloud-only placeholder files and cannot be moved safely."
                .into(),
        ));
    }

    // 2. Restart Manager lock check (read-only, never kills user processes)
    let lockers = find_locking_processes_for_dir(source);
    if !lockers.is_empty() {
        let labels: Vec<String> = lockers.iter().map(|l| l.display_label()).collect();
        return Err(DiskWiseError::Other(format!(
            "Files inside '{}' are currently locked by: {}. Please close the app(s) first and retry.",
            folder_name,
            labels.join(", ")
        )));
    }

    // 3. Target drive free-space pre-check
    let target_drive_root = format!("{}:\\", (dst_root_norm.as_bytes()[0] as char).to_ascii_uppercase());
    let target_drive = query_drive_info(&target_drive_root)?;
    let safety_headroom: u64 = if stats.physical_bytes >= 50 * 1024 * 1024 {
        1024 * 1024 * 1024 // 1 GiB safety margin for real moves
    } else {
        10 * 1024 * 1024 // 10 MiB for small dirs / tests
    };
    let required_bytes = stats.physical_bytes.saturating_add(safety_headroom);
    if target_drive.free_bytes < required_bytes {
        return Err(DiskWiseError::Other(format!(
            "Insufficient free space on {}: need {:.2} GB (including headroom), available {:.2} GB.",
            target_drive_root,
            required_bytes as f64 / 1_073_741_824.0,
            target_drive.free_bytes as f64 / 1_073_741_824.0
        )));
    }

    let scope_target_root = if scope.is_empty() {
        target_root.to_path_buf()
    } else {
        target_root.join(scope)
    };
    fs::create_dir_all(&scope_target_root)?;

    let target_dir = scope_target_root.join(&folder_name);
    let partial_dir = scope_target_root.join(format!("{}.diskwise_partial", folder_name));

    if target_dir.exists() {
        return Err(DiskWiseError::InvalidPath(format!(
            "Destination already exists: {}. Remove or choose another folder first.",
            target_dir.display()
        )));
    }

    // 4. Parallel staged copy into `<target>.diskwise_partial` (supports resume if partial already exists!)
    fs::create_dir_all(&partial_dir)?;
    let copy_res = copy_directory_parallel(
        source,
        &partial_dir,
        stats.physical_bytes,
        "migrate",
        &folder_name,
        pause_flag,
        cancel_flag.clone(),
        &on_progress,
    );
    if let Err(e) = copy_res {
        if cancel_flag.load(Ordering::Relaxed) {
            on_progress(MigrationProgressEvent {
                operation: "migrate".into(),
                name: folder_name.clone(),
                phase: "cancelling".into(),
                copied_bytes: 0,
                total_bytes: stats.physical_bytes,
                speed_bytes_per_sec: 0,
                eta_secs: 0,
                paused: false,
            });
            let _ = fs::remove_dir_all(&partial_dir);
        }
        return Err(e);
    }

    on_progress(MigrationProgressEvent {
        operation: "migrate".into(),
        name: folder_name.clone(),
        phase: "linking".into(),
        copied_bytes: stats.physical_bytes,
        total_bytes: stats.physical_bytes,
        speed_bytes_per_sec: 0,
        eta_secs: 0,
        paused: false,
    });

    // Promote partial to final target path
    fs::rename(&partial_dir, &target_dir)?;

    // 5. Atomic same-volume rename of source to backup before placing junction
    let parent = source
        .parent()
        .ok_or_else(|| DiskWiseError::InvalidPath("Source has no parent directory".into()))?;
    let ts = Utc::now().timestamp();
    let backup_dir = parent.join(format!("{}.diskwise_bak_{}", folder_name, ts));

    if let Err(rename_err) = fs::rename(source, &backup_dir) {
        // Source couldn't be renamed (likely newly locked); clean up unused copy so disk stays clean
        let _ = fs::remove_dir_all(&target_dir);
        let fresh_lockers = find_locking_processes_for_dir(source);
        if !fresh_lockers.is_empty() {
            let labels: Vec<String> = fresh_lockers.iter().map(|l| l.display_label()).collect();
            return Err(DiskWiseError::Other(format!(
                "Failed to move source folder aside (locked by {}): {}",
                labels.join(", "),
                rename_err
            )));
        }
        return Err(DiskWiseError::Other(format!(
            "Failed to rename source folder for atomic switch: {}",
            rename_err
        )));
    }

    // 6. Create native Win32 NTFS Junction (zero cmd.exe popup, works without admin!)
    if let Err(junc_err) = junction::create(&target_dir, source) {
        // Automatic rollback: restore original folder immediately!
        let _ = junction::delete(source);
        let _ = fs::rename(&backup_dir, source);
        let _ = fs::remove_dir_all(&target_dir);
        return Err(DiskWiseError::Other(format!(
            "Failed to create NTFS junction (source automatically restored): {}",
            junc_err
        )));
    }

    // 7. Verify junction actually exists & resolves before deleting backup
    on_progress(MigrationProgressEvent {
        operation: "migrate".into(),
        name: folder_name.clone(),
        phase: "verifying".into(),
        copied_bytes: stats.physical_bytes,
        total_bytes: stats.physical_bytes,
        speed_bytes_per_sec: 0,
        eta_secs: 0,
        paused: false,
    });

    if !junction::exists(source).unwrap_or(false) {
        let _ = junction::delete(source);
        let _ = fs::rename(&backup_dir, source);
        return Err(DiskWiseError::Other(
            "Junction verification failed; original folder has been restored.".into(),
        ));
    }

    let record = JunctionMigrationRecord {
        id: Uuid::new_v4().to_string(),
        name: folder_name,
        scope: scope.to_string(),
        source_path: source.to_string_lossy().into_owned(),
        target_path: target_dir.to_string_lossy().into_owned(),
        size_bytes: stats.physical_bytes,
        migrated_at_utc: Utc::now(),
    };
    // Atomically write sidecar manifest on the destination drive BEFORE cleaning up backup,
    // so moving/reinstalling DiskWise or sudden power loss never loses track of relocated folders!
    let _ = write_sidecar_manifest_atomic(&record);
    if require_different_drive {
        append_migration_record(&record)?;
    }

    on_progress(MigrationProgressEvent {
        operation: "migrate".into(),
        name: record.name.clone(),
        phase: "cleaning_backup".into(),
        copied_bytes: stats.physical_bytes,
        total_bytes: stats.physical_bytes,
        speed_bytes_per_sec: 0,
        eta_secs: 0,
        paused: false,
    });

    // Backup removal failure is non-fatal (junction is already live); best-effort cleanup
    let _ = fs::remove_dir_all(&backup_dir);

    Ok(record)
}

/// Losslessly restores a previously junction-migrated folder back to its original C: drive path.
pub fn restore_junction_migration<F>(
    record_id: &str,
    pause_flag: Arc<AtomicBool>,
    cancel_flag: Arc<AtomicBool>,
    on_progress: F,
) -> AppResult<()>
where
    F: Fn(MigrationProgressEvent) + Send + Sync + 'static,
{
    let records = load_all_migration_records(&[]);
    let record = records
        .iter()
        .find(|r| r.id == record_id)
        .cloned()
        .ok_or_else(|| DiskWiseError::InvalidPath(format!("Migration record not found: {}", record_id)))?;

    restore_junction_record_core(&record, pause_flag, cancel_flag, on_progress)?;
    remove_sidecar_manifest(&record);
    let _ = remove_migration_record(&record.id);
    Ok(())
}

pub(crate) fn restore_junction_record_core<F>(
    record: &JunctionMigrationRecord,
    pause_flag: Arc<AtomicBool>,
    cancel_flag: Arc<AtomicBool>,
    on_progress: F,
) -> AppResult<()>
where
    F: Fn(MigrationProgressEvent) + Send + Sync + 'static,
{
    let source = Path::new(&record.source_path);
    let target = Path::new(&record.target_path);

    if !target.is_dir() {
        return Err(DiskWiseError::InvalidPath(format!(
            "Target directory no longer exists: {}",
            target.display()
        )));
    }

    // Refuse to overwrite if source currently contains a real non-junction folder!
    if source.exists() && !junction::exists(source).unwrap_or(false) {
        return Err(DiskWiseError::ProtectedPath(format!(
            "Original location '{}' is no longer a junction (contains real files). Restore aborted to prevent data loss.",
            source.display()
        )));
    }

    let lockers = find_locking_processes_for_dir(target);
    if !lockers.is_empty() {
        let labels: Vec<String> = lockers.iter().map(|l| l.display_label()).collect();
        return Err(DiskWiseError::Other(format!(
            "Cannot restore while files are in use by: {}. Please close the app first.",
            labels.join(", ")
        )));
    }

    let stats = measure_path_stats(target);
    let src_norm = normalize_local_windows_path(source)?;
    let src_drive_root = format!("{}:\\", (src_norm.as_bytes()[0] as char).to_ascii_uppercase());
    let src_drive = query_drive_info(&src_drive_root)?;
    let headroom: u64 = if stats.physical_bytes >= 50 * 1024 * 1024 {
        512 * 1024 * 1024
    } else {
        10 * 1024 * 1024
    };
    if src_drive.free_bytes < stats.physical_bytes.saturating_add(headroom) {
        return Err(DiskWiseError::Other(format!(
            "Insufficient free space on {} to restore '{}'.",
            src_drive_root, record.name
        )));
    }

    let parent = source
        .parent()
        .ok_or_else(|| DiskWiseError::InvalidPath("Invalid source parent".into()))?;
    fs::create_dir_all(parent)?;

    let partial_restore = parent.join(format!("{}.diskwise_restore_partial", record.name));
    if partial_restore.exists() {
        let _ = fs::remove_dir_all(&partial_restore);
    }
    fs::create_dir_all(&partial_restore)?;

    if let Err(e) = copy_directory_parallel(
        target,
        &partial_restore,
        stats.physical_bytes,
        "restore",
        &record.name,
        pause_flag,
        cancel_flag,
        &on_progress,
    ) {
        let _ = fs::remove_dir_all(&partial_restore);
        return Err(e);
    }

    on_progress(MigrationProgressEvent {
        operation: "restore".into(),
        name: record.name.clone(),
        phase: "restoring".into(),
        copied_bytes: stats.physical_bytes,
        total_bytes: stats.physical_bytes,
        speed_bytes_per_sec: 0,
        eta_secs: 0,
        paused: false,
    });

    // Remove junction & atomically put restored directory back into place
    if junction::exists(source).unwrap_or(false) {
        junction::delete(source).map_err(|e| {
            let _ = fs::remove_dir_all(&partial_restore);
            DiskWiseError::Other(format!("Failed to remove junction: {}", e))
        })?;
        // Remove the empty directory stub left by junction::delete
        let _ = fs::remove_dir(source);
    }

    if let Err(e) = fs::rename(&partial_restore, source) {
        // Recreate junction on failure so app keeps working!
        let _ = junction::create(target, source);
        let _ = fs::remove_dir_all(&partial_restore);
        return Err(DiskWiseError::Other(format!(
            "Failed to finalize restored folder (junction kept intact): {}",
            e
        )));
    }

    // Best-effort cleanup of the D: drive copy and sidecar manifest now that C: original is back intact
    let _ = fs::remove_dir_all(target);
    remove_sidecar_manifest(record);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn copy_directory_parallel_pub<F>(
    src: &Path,
    dst: &Path,
    total_bytes: u64,
    operation: &str,
    name: &str,
    pause_flag: Arc<AtomicBool>,
    cancel_flag: Arc<AtomicBool>,
    on_progress: &F,
) -> AppResult<()>
where
    F: Fn(MigrationProgressEvent) + Send + Sync,
{
    copy_directory_parallel(
        src,
        dst,
        total_bytes,
        operation,
        name,
        pause_flag,
        cancel_flag,
        on_progress,
    )
}

#[allow(clippy::too_many_arguments)]
fn copy_directory_parallel<F>(
    src: &Path,
    dst: &Path,
    total_bytes: u64,
    operation: &str,
    name: &str,
    pause_flag: Arc<AtomicBool>,
    cancel_flag: Arc<AtomicBool>,
    on_progress: &F,
) -> AppResult<()>
where
    F: Fn(MigrationProgressEvent) + Send + Sync,
{
    let worker_count = 4usize;
    let (tx, rx) = bounded::<(PathBuf, PathBuf, u64, i64)>(512);
    let copied_bytes = Arc::new(AtomicU64::new(0));
    let failed = Arc::new(AtomicBool::new(false));
    let first_error: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let start = Instant::now();

    std::thread::scope(|s| {
        // Progress reporter thread (120 ms cadence)
        let reporter_done = Arc::new(AtomicBool::new(false));
        let rd_clone = Arc::clone(&reporter_done);
        let cb_clone = Arc::clone(&copied_bytes);
        let pf_clone = Arc::clone(&pause_flag);
        let op_owned = operation.to_string();
        let name_owned = name.to_string();

        let reporter = s.spawn(move || {
            while !rd_clone.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(120));
                if rd_clone.load(Ordering::Relaxed) {
                    break;
                }
                let done = cb_clone.load(Ordering::Relaxed);
                let elapsed = start.elapsed().as_secs_f64().max(0.1);
                let speed = (done as f64 / elapsed) as u64;
                let rem = total_bytes.saturating_sub(done);
                let eta = rem.checked_div(speed).unwrap_or(0);
                on_progress(MigrationProgressEvent {
                    operation: op_owned.clone(),
                    name: name_owned.clone(),
                    phase: "copying".into(),
                    copied_bytes: done,
                    total_bytes,
                    speed_bytes_per_sec: speed,
                    eta_secs: eta,
                    paused: pf_clone.load(Ordering::Relaxed),
                });
            }
        });

        let mut workers = Vec::with_capacity(worker_count);
        for _ in 0..worker_count {
            let rx = rx.clone();
            let copied = Arc::clone(&copied_bytes);
            let pause = Arc::clone(&pause_flag);
            let cancel = Arc::clone(&cancel_flag);
            let fail = Arc::clone(&failed);
            let err_slot = Arc::clone(&first_error);

            workers.push(s.spawn(move || {
                let mut buf = vec![0u8; 1024 * 1024]; // 1 MiB chunk buffer
                while let Ok((src_file, dst_file, size, src_mtime)) = rx.recv() {
                    if fail.load(Ordering::Relaxed) || cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    while pause.load(Ordering::Relaxed) && !cancel.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(80));
                    }
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }

                    if let Some(p) = dst_file.parent() {
                        let _ = fs::create_dir_all(p);
                    }

                    // Incremental resume: skip files already copied with identical size & mtime
                    if let Ok(dst_meta) = fs::metadata(&dst_file) {
                        let dst_mtime = dst_meta
                            .modified()
                            .ok()
                            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                            .map(|d| d.as_secs() as i64)
                            .unwrap_or(-1);
                        if dst_meta.is_file() && dst_meta.len() == size && dst_mtime == src_mtime {
                            copied.fetch_add(size, Ordering::Relaxed);
                            continue;
                        }
                    }

                    if let Err(e) = copy_single_file_chunked(
                        &src_file,
                        &dst_file,
                        &mut buf,
                        &copied,
                        &pause,
                        &cancel,
                    ) {
                        if !cancel.load(Ordering::Relaxed) {
                            fail.store(true, Ordering::Relaxed);
                            if let Ok(mut g) = err_slot.lock() {
                                if g.is_none() {
                                    *g = Some(format!(
                                        "Failed to copy '{}': {}",
                                        src_file.display(),
                                        e
                                    ));
                                }
                            }
                        }
                        break;
                    }
                }
            }));
        }

        // CRITICAL: drop parent's rx handle immediately after workers clone it so if all workers
        // exit early on cancel/error, the channel disconnects instead of deadlocking `tx.send`!
        drop(rx);

        // Producer: walk source directory skipping reparse points and cloud placeholders
        let walk_res = enqueue_files_recursive(src, dst, &tx, &pause_flag, &cancel_flag, &failed);
        drop(tx);

        for w in workers {
            let _ = w.join();
        }
        reporter_done.store(true, Ordering::Relaxed);
        let _ = reporter.join();

        walk_res?;
        if cancel_flag.load(Ordering::Relaxed) {
            return Err(DiskWiseError::Other("Migration cancelled by user.".into()));
        }
        if let Ok(mut g) = first_error.lock() {
            if let Some(msg) = g.take() {
                return Err(DiskWiseError::Other(msg));
            }
        }
        Ok(())
    })
}

fn enqueue_files_recursive(
    src: &Path,
    dst: &Path,
    tx: &crossbeam_channel::Sender<(PathBuf, PathBuf, u64, i64)>,
    pause_flag: &AtomicBool,
    cancel_flag: &AtomicBool,
    failed: &AtomicBool,
) -> AppResult<()> {
    fs::create_dir_all(dst)?;
    let src_str = src.to_string_lossy().into_owned();
    let mut subdirs = Vec::new();
    let mut files = Vec::new();

    enumerate_dir_entries(
        &src_str,
        |entry| {
            if is_reparse_point(entry.attrs) || is_cloud_placeholder(entry.attrs) {
                return;
            }
            let dst_child = dst.join(&entry.name);
            if is_directory(entry.attrs) {
                subdirs.push((PathBuf::from(entry.full_path), dst_child));
            } else {
                files.push((
                    PathBuf::from(entry.full_path),
                    dst_child,
                    entry.logical_size,
                    entry.modified_unix_secs,
                ));
            }
        },
        || {},
    );

    for mut item in files {
        if failed.load(Ordering::Relaxed) || cancel_flag.load(Ordering::Relaxed) {
            return Ok(());
        }
        while pause_flag.load(Ordering::Relaxed) && !cancel_flag.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(80));
        }
        loop {
            if failed.load(Ordering::Relaxed) || cancel_flag.load(Ordering::Relaxed) {
                return Ok(());
            }
            match tx.send_timeout(item, Duration::from_millis(80)) {
                Ok(()) => break,
                Err(crossbeam_channel::SendTimeoutError::Timeout(returned)) => {
                    item = returned;
                }
                Err(crossbeam_channel::SendTimeoutError::Disconnected(_)) => {
                    return Ok(());
                }
            }
        }
    }

    for (s_sub, d_sub) in subdirs {
        if failed.load(Ordering::Relaxed) || cancel_flag.load(Ordering::Relaxed) {
            return Ok(());
        }
        enqueue_files_recursive(&s_sub, &d_sub, tx, pause_flag, cancel_flag, failed)?;
    }

    Ok(())
}

fn copy_single_file_chunked(
    src: &Path,
    dst: &Path,
    buf: &mut [u8],
    copied: &AtomicU64,
    pause: &AtomicBool,
    cancel: &AtomicBool,
) -> std::io::Result<()> {
    let src_mtime = fs::metadata(src).ok().and_then(|m| m.modified().ok());
    let mut reader = BufReader::with_capacity(buf.len(), File::open(src)?);
    let mut writer = BufWriter::with_capacity(buf.len(), File::create(dst)?);

    loop {
        while pause.load(Ordering::Relaxed) && !cancel.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(80));
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "cancelled",
            ));
        }
        let n = reader.read(buf)?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n])?;
        copied.fetch_add(n as u64, Ordering::Relaxed);
    }
    writer.flush()?;
    if let (Some(mtime), Ok(file)) = (src_mtime, writer.into_inner()) {
        let _ = file.set_modified(mtime);
    }
    Ok(())
}

/// Validates that `source` is strictly a direct child of `%LOCALAPPDATA%` or `%APPDATA%`
/// and is not on the forbidden high-risk system/sandbox list.
pub fn validate_appdata_junction_source(source: &Path) -> AppResult<()> {
    let norm = normalize_local_windows_path(source)?;

    let mut allowed_parents = Vec::new();
    for var in ["%LOCALAPPDATA%", "%APPDATA%"] {
        if let Some(p) = expand_env_vars(var) {
            if let Ok(n) = normalize_local_windows_path(Path::new(&p)) {
                allowed_parents.push(n);
            }
        }
    }

    let parent_norm = source
        .parent()
        .and_then(|p| normalize_local_windows_path(p).ok())
        .unwrap_or_default();

    if !allowed_parents.contains(&parent_norm) {
        return Err(DiskWiseError::ProtectedPath(format!(
            "Junction mover only permits direct AppData\\Local or AppData\\Roaming app folders: {}",
            norm
        )));
    }

    let folder_name = source
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    if JUNCTION_FORBIDDEN_APPDATA_NAMES.contains(&folder_name.as_str()) {
        return Err(DiskWiseError::ProtectedPath(format!(
            "Folder '{}' is protected from junction relocation for system/sandbox stability",
            folder_name
        )));
    }

    Ok(())
}

fn migrations_history_path() -> PathBuf {
    let dir = resolve_audit_log_dir();
    let _ = fs::create_dir_all(&dir);
    dir.join("junction-migrations.json")
}

pub fn load_migration_records() -> Vec<JunctionMigrationRecord> {
    let path = migrations_history_path();
    let Ok(raw) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

fn save_migration_records(records: &[JunctionMigrationRecord]) -> AppResult<()> {
    let path = migrations_history_path();
    fs::write(path, serde_json::to_string_pretty(records)?)?;
    Ok(())
}

fn append_migration_record(record: &JunctionMigrationRecord) -> AppResult<()> {
    let mut records = load_migration_records();
    records.retain(|r| !r.source_path.eq_ignore_ascii_case(&record.source_path));
    records.insert(0, record.clone());
    save_migration_records(&records)
}

fn remove_migration_record(id: &str) -> AppResult<()> {
    let mut records = load_migration_records();
    records.retain(|r| r.id != id);
    save_migration_records(&records)
}

const SIDECAR_MANIFEST_PREFIX: &str = ".diskwise-move-";
const SIDECAR_MANIFEST_SUFFIX: &str = ".json";

fn is_diskwise_temp_dir_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains(".diskwise_bak_")
        || lower.ends_with(".diskwise_partial")
        || lower.ends_with(".diskwise_restore_partial")
}

fn sidecar_manifest_path(record: &JunctionMigrationRecord) -> Option<PathBuf> {
    let target = Path::new(&record.target_path);
    let parent = target.parent()?;
    Some(parent.join(format!(
        "{}{}{}",
        SIDECAR_MANIFEST_PREFIX, record.id, SIDECAR_MANIFEST_SUFFIX
    )))
}

/// Atomically writes a sidecar migration manifest onto the destination drive (`write + sync_all + rename`)
/// so even a fresh portable copy of DiskWise or post-crash restart discovers every moved folder.
fn write_sidecar_manifest_atomic(record: &JunctionMigrationRecord) -> AppResult<PathBuf> {
    let dest = sidecar_manifest_path(record)
        .ok_or_else(|| DiskWiseError::InvalidPath("Target path has no parent directory".into()))?;
    let parent = dest
        .parent()
        .ok_or_else(|| DiskWiseError::InvalidPath("Manifest has no parent directory".into()))?;
    fs::create_dir_all(parent)?;

    let tmp = parent.join(format!(
        ".diskwise-manifest-tmp-{}-{}.tmp",
        std::process::id(),
        record.id
    ));
    let bytes = serde_json::to_vec_pretty(record)?;
    {
        let mut f = File::create(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, &dest)?;
    Ok(dest)
}

fn remove_sidecar_manifest(record: &JunctionMigrationRecord) {
    if let Some(path) = sidecar_manifest_path(record) {
        let _ = fs::remove_file(path);
    }
}

fn read_sidecar_manifests_in_dir(dir: &Path, out: &mut Vec<JunctionMigrationRecord>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let fname = entry.file_name().to_string_lossy().into_owned();
        if !fname.starts_with(SIDECAR_MANIFEST_PREFIX) || !fname.ends_with(SIDECAR_MANIFEST_SUFFIX)
        {
            continue;
        }
        if let Ok(raw) = fs::read_to_string(entry.path()) {
            if let Ok(rec) = serde_json::from_str::<JunctionMigrationRecord>(&raw) {
                out.push(rec);
            }
        }
    }
}

fn discover_sidecar_manifests_across_drives(
    candidates: &[AppDataFolderCandidate],
) -> Vec<JunctionMigrationRecord> {
    let mut found = Vec::new();
    let mut dirs_to_check: Vec<PathBuf> = Vec::new();

    for drive in list_drives() {
        if drive.is_system_drive {
            continue;
        }
        let base = PathBuf::from(&drive.root_path)
            .join("DiskWise")
            .join("AppDataMoved");
        dirs_to_check.push(base.clone());
        dirs_to_check.push(base.join("Local"));
        dirs_to_check.push(base.join("Roaming"));
    }

    // Also inspect parent folders of any live junction targets (handles custom target roots!)
    for cand in candidates {
        if let Some(ref jt) = cand.junction_target {
            if let Some(parent) = Path::new(jt).parent() {
                dirs_to_check.push(parent.to_path_buf());
            }
        }
    }

    let mut seen = std::collections::HashSet::new();
    for dir in dirs_to_check {
        let key = dir.to_string_lossy().to_ascii_lowercase();
        if !seen.insert(key) || !dir.is_dir() {
            continue;
        }
        read_sidecar_manifests_in_dir(&dir, &mut found);
    }
    found
}

/// Merges local history records with target-drive sidecar manifests (deduplicating by source path,
/// keeping the most recent record) so moving DiskWise.exe never orphans active migrations.
pub fn load_all_migration_records(
    candidates: &[AppDataFolderCandidate],
) -> Vec<JunctionMigrationRecord> {
    let mut by_source: HashMap<String, JunctionMigrationRecord> = HashMap::new();

    for rec in load_migration_records()
        .into_iter()
        .chain(discover_sidecar_manifests_across_drives(candidates))
    {
        let key = normalize_local_windows_path(Path::new(&rec.source_path))
            .unwrap_or_else(|_| rec.source_path.to_ascii_lowercase());
        by_source
            .entry(key)
            .and_modify(|existing| {
                if rec.migrated_at_utc > existing.migrated_at_utc {
                    *existing = rec.clone();
                }
            })
            .or_insert(rec);
    }

    let mut merged: Vec<JunctionMigrationRecord> = by_source.into_values().collect();
    merged.sort_by_key(|a| std::cmp::Reverse(a.migrated_at_utc));
    merged
}

pub fn list_junction_migration_statuses(
    candidates: &[AppDataFolderCandidate],
) -> Vec<JunctionMigrationStatus> {
    load_all_migration_records(candidates)
        .into_iter()
        .map(|record| {
            let src = Path::new(&record.source_path);
            let dst = Path::new(&record.target_path);
            let source_is_junction = junction::exists(src).unwrap_or(false);
            let target_exists = dst.is_dir();
            let current_target_bytes = if target_exists {
                measure_path_stats(dst).physical_bytes
            } else {
                0
            };
            JunctionMigrationStatus {
                record,
                source_is_junction,
                target_exists,
                current_target_bytes,
            }
        })
        .collect()
}

/// Scans AppData roots and standard migration target roots for interrupted migration remnants
/// left by sudden power loss or forced termination (`*.diskwise_bak_*`, `*.diskwise_partial`,
/// `*.diskwise_restore_partial`).
pub fn detect_interrupted_migrations() -> Vec<InterruptedMigrationItem> {
    let mut roots = Vec::new();
    for env_tpl in ["%LOCALAPPDATA%", "%APPDATA%"] {
        if let Some(root) = expand_env_vars(env_tpl) {
            roots.push(PathBuf::from(root));
        }
    }
    let mut target_roots = Vec::new();
    for drive in list_drives() {
        if drive.is_system_drive {
            continue;
        }
        let base = PathBuf::from(&drive.root_path)
            .join("DiskWise")
            .join("AppDataMoved");
        target_roots.push(base.join("Local"));
        target_roots.push(base.join("Roaming"));
        target_roots.push(base);
    }
    detect_interrupted_in_dirs(&roots, &target_roots)
}

pub(crate) fn detect_interrupted_in_dirs(
    appdata_roots: &[PathBuf],
    target_roots: &[PathBuf],
) -> Vec<InterruptedMigrationItem> {
    let mut items = Vec::new();

    for root in appdata_roots {
        if !root.is_dir() {
            continue;
        }
        for (name, full_path, attrs, _) in list_direct_children(root) {
            if !is_directory(attrs) || is_reparse_point(attrs) {
                continue;
            }
            let lower = name.to_ascii_lowercase();
            if let Some(idx) = lower.find(".diskwise_bak_") {
                let orig_name = name[..idx].to_string();
                let orig_path = root.join(&orig_name);
                let size_bytes = measure_path_stats(Path::new(&full_path)).physical_bytes;
                let orig_is_junction = junction::exists(&orig_path).unwrap_or(false);
                if orig_is_junction {
                    items.push(InterruptedMigrationItem {
                        kind: "backup_leftover".into(),
                        name: orig_name.clone(),
                        remnant_path: full_path,
                        original_path: Some(orig_path.to_string_lossy().into_owned()),
                        size_bytes,
                        summary_zh: format!(
                            "「{}」的目录联接已生效，但上次搬家清理旧备份时被中断，导致原备份仍占用 C 盘空间。",
                            orig_name
                        ),
                        summary_en: format!(
                            "Junction for '{}' is already live, but cleanup of the temporary backup was interrupted.",
                            orig_name
                        ),
                        action_zh: "安全清理冗余备份".into(),
                        action_en: "Clean Leftover Backup".into(),
                    });
                } else if !orig_path.exists() {
                    items.push(InterruptedMigrationItem {
                        kind: "backup_orphaned".into(),
                        name: orig_name.clone(),
                        remnant_path: full_path,
                        original_path: Some(orig_path.to_string_lossy().into_owned()),
                        size_bytes,
                        summary_zh: format!(
                            "检测到「{}」搬家切换时异常中断，原目录暂存在安全备份中，可一键无损原位恢复！",
                            orig_name
                        ),
                        summary_en: format!(
                            "Migration for '{}' was interrupted mid-switch; original data is intact in backup and ready to restore.",
                            orig_name
                        ),
                        action_zh: "一键无损恢复原目录".into(),
                        action_en: "Restore Original Folder".into(),
                    });
                }
            } else if lower.ends_with(".diskwise_restore_partial") {
                let orig_name = name[..name.len() - ".diskwise_restore_partial".len()].to_string();
                let size_bytes = measure_path_stats(Path::new(&full_path)).physical_bytes;
                items.push(InterruptedMigrationItem {
                    kind: "partial_copy".into(),
                    name: orig_name.clone(),
                    remnant_path: full_path,
                    original_path: None,
                    size_bytes,
                    summary_zh: format!("检测到「{}」上次还原时未完成的临时复制目录，可安全清理。", orig_name),
                    summary_en: format!("Incomplete restore staging folder left for '{}'; safe to remove.", orig_name),
                    action_zh: "清理未完成临时目录".into(),
                    action_en: "Clean Partial Folder".into(),
                });
            }
        }
    }

    for root in target_roots {
        if !root.is_dir() {
            continue;
        }
        for (name, full_path, attrs, _) in list_direct_children(root) {
            if !is_directory(attrs) || is_reparse_point(attrs) {
                continue;
            }
            if name.to_ascii_lowercase().ends_with(".diskwise_partial") {
                let orig_name = name[..name.len() - ".diskwise_partial".len()].to_string();
                let size_bytes = measure_path_stats(Path::new(&full_path)).physical_bytes;
                items.push(InterruptedMigrationItem {
                    kind: "partial_copy".into(),
                    name: orig_name.clone(),
                    remnant_path: full_path,
                    original_path: None,
                    size_bytes,
                    summary_zh: format!("检测到目标盘上「{}」未完成的搬家临时目录，可安全清理释放空间。", orig_name),
                    summary_en: format!("Incomplete migration staging folder for '{}' on target drive; safe to remove.", orig_name),
                    action_zh: "清理未完成临时目录".into(),
                    action_en: "Clean Partial Folder".into(),
                });
            }
        }
    }

    items
}

/// Safely recovers or cleans an interrupted migration remnant strictly restricted to
/// DiskWise's own temporary staging/backup folder suffixes.
pub fn recover_interrupted_migration(
    remnant_path: &str,
    original_path: Option<&str>,
    kind: &str,
) -> AppResult<String> {
    let remnant = Path::new(remnant_path);
    if !remnant.is_dir() {
        return Err(DiskWiseError::InvalidPath(format!(
            "Remnant directory does not exist: {}",
            remnant_path
        )));
    }
    if let Some(attrs) = get_file_attributes(remnant) {
        if is_reparse_point(attrs) {
            return Err(DiskWiseError::ProtectedPath(
                "Refusing to recover/delete a reparse point.".into(),
            ));
        }
    }
    let fname = remnant
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    if !is_diskwise_temp_dir_name(fname) {
        return Err(DiskWiseError::ProtectedPath(format!(
            "Path is not a DiskWise migration backup/partial directory: {}",
            remnant_path
        )));
    }

    match kind {
        "backup_orphaned" => {
            let orig_str = original_path
                .ok_or_else(|| DiskWiseError::InvalidPath("Missing original_path for restore".into()))?;
            let orig = Path::new(orig_str);
            if orig.exists() || junction::exists(orig).unwrap_or(false) {
                return Err(DiskWiseError::Other(format!(
                    "原目录 {} 已存在，为防覆盖已取消自动恢复。",
                    orig.display()
                )));
            }
            fs::rename(remnant, orig)?;
            Ok(format!("已无损恢复原目录：{}", orig.display()))
        }
        "backup_leftover" => {
            let orig_str = original_path
                .ok_or_else(|| DiskWiseError::InvalidPath("Missing original_path verification".into()))?;
            let orig = Path::new(orig_str);
            if !junction::exists(orig).unwrap_or(false) {
                return Err(DiskWiseError::Other(
                    "检测到原路径已不是有效联接，为保护数据已拒绝删除备份！".into(),
                ));
            }
            fs::remove_dir_all(remnant)?;
            Ok(format!("已安全清理冗余旧备份：{}", remnant.display()))
        }
        "partial_copy" => {
            fs::remove_dir_all(remnant)?;
            Ok(format!("已安全清理未完成临时目录：{}", remnant.display()))
        }
        _ => Err(DiskWiseError::InvalidPath(format!(
            "Unknown interrupted migration kind: {}",
            kind
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_appdata_blocks_program_files_and_forbidden_folders() {
        assert!(validate_appdata_junction_source(Path::new(r"C:\Program Files\Foo")).is_err());
        assert!(validate_appdata_junction_source(Path::new(r"C:\ProgramData\Foo")).is_err());

        if let Some(local) = expand_env_vars("%LOCALAPPDATA%") {
            assert!(validate_appdata_junction_source(&PathBuf::from(&local).join("Microsoft")).is_err());
            assert!(validate_appdata_junction_source(&PathBuf::from(&local).join("Packages")).is_err());
            assert!(validate_appdata_junction_source(&PathBuf::from(&local).join("Google")).is_err());
            assert!(validate_appdata_junction_source(&PathBuf::from(&local).join("Temp")).is_err());
            assert!(validate_appdata_junction_source(&PathBuf::from(&local).join("SomeNormalApp")).is_ok());
        }
    }

    #[test]
    fn test_end_to_end_junction_migrate_and_lossless_restore() {
        let base = tempfile::tempdir().unwrap();
        let src_parent = base.path().join("FakeAppData");
        let app_src = src_parent.join("MyBigApp");
        let dst_root = base.path().join("FakeDDrive");

        fs::create_dir_all(app_src.join("nested")).unwrap();
        fs::write(app_src.join("data.bin"), vec![42u8; 8192]).unwrap();
        fs::write(app_src.join("nested").join("config.json"), b"{\"ok\":true}").unwrap();

        let pause = Arc::new(AtomicBool::new(false));
        let cancel = Arc::new(AtomicBool::new(false));

        // 1. Migrate & create native Win32 junction (same-drive allowed in unit test via core fn)
        let record = migrate_dir_with_junction_core(
            &app_src,
            "Local",
            &dst_root,
            false,
            Arc::clone(&pause),
            Arc::clone(&cancel),
            |_| {},
        )
        .expect("junction migration should succeed without admin");

        assert!(junction::exists(&app_src).unwrap(), "source must now be an NTFS junction");
        assert!(Path::new(&record.target_path).join("data.bin").exists());
        // Reading transparently through the junction must return exact original data!
        let via_junction = fs::read_to_string(app_src.join("nested").join("config.json")).unwrap();
        assert_eq!(via_junction, "{\"ok\":true}");

        // 2. Restore back to original path losslessly
        restore_junction_record_core(&record, pause, cancel, |_| {})
            .expect("lossless restore should succeed");

        assert!(
            !junction::exists(&app_src).unwrap_or(false),
            "source should be a normal directory again"
        );
        assert!(app_src.join("data.bin").exists());
        assert_eq!(fs::read(app_src.join("data.bin")).unwrap().len(), 8192);
        assert!(
            !Path::new(&record.target_path).exists(),
            "target copy should be cleaned up after restore"
        );
        assert!(
            !sidecar_manifest_path(&record).unwrap().exists(),
            "sidecar manifest should be removed after restore"
        );
    }

    #[test]
    fn test_sidecar_manifest_atomic_roundtrip_and_crash_recovery() {
        let base = tempfile::tempdir().unwrap();
        let appdata = base.path().join("FakeAppData");
        let target_root = base.path().join("FakeTarget");
        fs::create_dir_all(&appdata).unwrap();
        fs::create_dir_all(&target_root).unwrap();

        // 1. Atomic sidecar manifest write & discovery
        let moved_target = target_root.join("MovedApp");
        fs::create_dir_all(&moved_target).unwrap();
        let rec = JunctionMigrationRecord {
            id: "test-manifest-001".into(),
            name: "MovedApp".into(),
            scope: "Local".into(),
            source_path: appdata.join("MovedApp").to_string_lossy().into_owned(),
            target_path: moved_target.to_string_lossy().into_owned(),
            size_bytes: 1234,
            migrated_at_utc: Utc::now(),
        };
        let manifest_file = write_sidecar_manifest_atomic(&rec).unwrap();
        assert!(manifest_file.is_file());
        let mut discovered = Vec::new();
        read_sidecar_manifests_in_dir(&target_root, &mut discovered);
        assert_eq!(discovered.len(), 1);
        assert_eq!(discovered[0].id, "test-manifest-001");

        // 2. Orphaned backup recovery (power loss before junction creation)
        let orphan_bak = appdata.join("CrashApp.diskwise_bak_1700000000");
        fs::create_dir_all(&orphan_bak).unwrap();
        fs::write(orphan_bak.join("important.db"), b"precious").unwrap();

        // 3. Partial copy remnant on target drive
        let partial_dir = target_root.join("HalfCopied.diskwise_partial");
        fs::create_dir_all(&partial_dir).unwrap();
        fs::write(partial_dir.join("chunk.bin"), vec![1u8; 512]).unwrap();

        let detected = detect_interrupted_in_dirs(
            std::slice::from_ref(&appdata),
            std::slice::from_ref(&target_root),
        );
        assert_eq!(detected.len(), 2);

        let orphan = detected.iter().find(|i| i.kind == "backup_orphaned").unwrap();
        recover_interrupted_migration(
            &orphan.remnant_path,
            orphan.original_path.as_deref(),
            &orphan.kind,
        )
        .unwrap();
        assert!(appdata.join("CrashApp").join("important.db").exists());
        assert!(!orphan_bak.exists());

        let partial = detected.iter().find(|i| i.kind == "partial_copy").unwrap();
        recover_interrupted_migration(&partial.remnant_path, None, &partial.kind).unwrap();
        assert!(!partial_dir.exists());
    }

    #[test]
    fn test_cancel_during_large_queue_copy_does_not_deadlock() {
        let base = tempfile::tempdir().unwrap();
        let src = base.path().join("many_files_src");
        let dst = base.path().join("many_files_dst");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();

        // Create 650 files (> 512 bounded channel capacity) to reproduce the full-channel cancel case
        for i in 0..650 {
            fs::write(src.join(format!("f_{:04}.dat", i)), vec![7u8; 4096]).unwrap();
        }

        let pause = Arc::new(AtomicBool::new(false));
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_trigger = Arc::clone(&cancel);

        // Trigger cancel shortly after copy starts
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(15));
            cancel_trigger.store(true, Ordering::SeqCst);
        });

        let start = Instant::now();
        let res = copy_directory_parallel(
            &src,
            &dst,
            650 * 4096,
            "migrate",
            "many_files_src",
            pause,
            cancel,
            &|_| {},
        );
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "cancel must return promptly without deadlocking"
        );
        // Either cancelled cleanly or finished fast on NVMe, never hung
        if let Err(e) = res {
            assert!(e.to_string().to_lowercase().contains("cancel"));
        }
    }
}
