use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tauri::{AppHandle, Emitter, State};
use uuid::Uuid;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::ai::client::{
    run_ai_diagnosis_request, test_ai_provider_connection, AiDiagnosisResult,
};
use crate::ai::config::{
    load_ai_config, save_ai_config as persist_ai_config, AiProviderConfig,
};
use crate::ai::context::{collect_diagnosis_context, DiagnosisContext};
use crate::cleaner::audit_log::{
    audit_log_dir_string, list_audit_reports, read_audit_report, AuditLogMeta, CleanupAuditReport,
    DeleteMode,
};
use crate::cleaner::executor::{execute_cleanup, CleanupProgressEvent};
use crate::error::{AppResult, DiskWiseError};
use crate::preflight::restart_manager::{find_locking_processes_for_dir, LockingProcessInfo};
use crate::rules::evaluator::{evaluate_all_rules, refresh_cleaned_rules, refresh_preflight_fast};
use crate::rules::schema::DiagnosticReport;
use crate::scanner::dir_intel::{
    analyze_directories, build_non_system_drive_headline, inspect_directory_children_insights,
    launch_registered_uninstaller, DirInsight,
};
use crate::scanner::disk_info::{is_elevated, list_drives};
use crate::scanner::types::{DriveInfo, ScanProgressEvent, ScanSummary};
use crate::scanner::win32_walk::{scan_volume, DEFAULT_LARGE_FILE_MIN_BYTES};
use crate::toolbox::dev_migrate::{
    apply_dev_env_migration as do_apply_dev_env, clean_jetbrains_old_cache as do_clean_jb_old,
    configure_jetbrains_migration as do_configure_jb, inspect_dev_migration_overview,
    DevEnvTargetStatus, DevMigrationOverview, JetBrainsIdeStatus,
};
use crate::toolbox::junction_mover::{
    migrate_appdata_folder_with_junction, preflight_junction_candidate,
    recover_interrupted_migration, restore_junction_migration, scan_appdata_candidates,
    AppDataScanOverview, JunctionMigrationRecord, MigrationPreflightResult,
    MigrationProgressEvent,
};
use crate::toolbox::oem_backup_mover::{
    migrate_oem_driver_backups as do_migrate_oem_backups, suggested_oem_backup_target_root,
    OemBackupMoveResult,
};
use crate::toolbox::partition_advisor::{
    extend_system_partition_native as do_extend_sys_partition, inspect_disk_partition_layout,
    open_windows_disk_management, DiskPartitionOverview,
};
use crate::toolbox::shell_folders::{
    inspect_personal_folders_detailed, move_personal_folder_native,
    restore_personal_folder_default, PersonalFolderStatus,
};
use crate::toolbox::system_tools::{
    inspect_system_toolbox, launch_dism_component_cleanup, launch_failed_upgrade_deep_cleanup,
    query_vss_shadow_storage, relocate_pagefile_to_drive, reset_pagefile_to_auto as do_reset_pagefile,
    reset_windows_update_cache, set_hibernation_mode as do_set_hibernation, HibernateMode,
    SystemActionResult, SystemToolboxStatus,
};

#[derive(Default)]
pub struct AppState {
    pub scan_running: AtomicBool,
    pub cancel_flag: Mutex<Option<Arc<AtomicBool>>>,
    pub last_scan: Mutex<Option<ScanSummary>>,
    pub last_diagnostics: Mutex<Option<DiagnosticReport>>,
    pub migration_running: AtomicBool,
    pub migration_pause: Mutex<Option<Arc<AtomicBool>>>,
    pub migration_cancel: Mutex<Option<Arc<AtomicBool>>>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FullScanBundle {
    pub scan: ScanSummary,
    pub diagnostics: DiagnosticReport,
    pub dir_insights: Vec<DirInsight>,
    pub personal_folder_alerts: Vec<PersonalFolderStatus>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupResultBundle {
    pub audit: CleanupAuditReport,
    pub diagnostics: Option<DiagnosticReport>,
    pub drives: Vec<DriveInfo>,
}

#[tauri::command]
pub fn get_drives() -> AppResult<Vec<DriveInfo>> {
    Ok(list_drives())
}

#[tauri::command]
pub fn get_runtime_info() -> AppResult<serde_json::Value> {
    Ok(serde_json::json!({
        "isElevated": is_elevated(),
        "auditLogDir": audit_log_dir_string(),
        "version": env!("CARGO_PKG_VERSION"),
    }))
}

#[tauri::command]
pub async fn start_scan(
    app: AppHandle,
    state: State<'_, AppState>,
    target_root: String,
    large_file_min_bytes: Option<u64>,
) -> AppResult<FullScanBundle> {
    if state
        .scan_running
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err(DiskWiseError::ScanAlreadyRunning);
    }

    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut guard) = state.cancel_flag.lock() {
        *guard = Some(Arc::clone(&cancel));
    }

    let scan_id = Uuid::new_v4().to_string();
    let min_bytes = large_file_min_bytes.unwrap_or(DEFAULT_LARGE_FILE_MIN_BYTES);
    let root_clone = target_root.clone();
    let app_clone = app.clone();

    let join_res = tauri::async_runtime::spawn_blocking(move || -> AppResult<FullScanBundle> {
        let scan = scan_volume(scan_id, &root_clone, cancel, min_bytes, move |evt: ScanProgressEvent| {
            let _ = app_clone.emit("scan-progress", &evt);
        })?;

        let mut diagnostics = evaluate_all_rules(&scan.target_root)?;
        let dir_insights = analyze_directories(&scan.top_directories);

        // Make non-system drive headlines smartly summarize installed apps, games, and workspaces
        if !scan.drive.is_system_drive {
            let (zh, en) = build_non_system_drive_headline(
                &scan.target_root,
                scan.scanned_physical_bytes,
                &dir_insights,
            );
            diagnostics.headline_zh = zh;
            diagnostics.headline_en = en;
        }

        // For C: drive scans, highlight personal shell folders (Desktop/Downloads/Documents/etc.) >= 1 GB still on C:
        let personal_folder_alerts = if scan.drive.is_system_drive {
            inspect_personal_folders_detailed()
                .into_iter()
                .filter(|f| f.on_system_drive && f.physical_bytes >= 1024 * 1024 * 1024)
                .collect()
        } else {
            Vec::new()
        };

        Ok(FullScanBundle {
            scan,
            diagnostics,
            dir_insights,
            personal_folder_alerts,
        })
    })
    .await;

    state.scan_running.store(false, Ordering::SeqCst);
    if let Ok(mut guard) = state.cancel_flag.lock() {
        *guard = None;
    }

    let bundle = join_res
        .map_err(|e| DiskWiseError::Other(format!("Scan worker panicked: {}", e)))??;

    if let Ok(mut g) = state.last_scan.lock() {
        *g = Some(bundle.scan.clone());
    }
    if let Ok(mut g) = state.last_diagnostics.lock() {
        *g = Some(bundle.diagnostics.clone());
    }

    Ok(bundle)
}

#[tauri::command]
pub fn cancel_scan(state: State<'_, AppState>) -> AppResult<()> {
    if let Ok(guard) = state.cancel_flag.lock() {
        if let Some(flag) = guard.as_ref() {
            flag.store(true, Ordering::SeqCst);
        }
    }
    Ok(())
}

/// Re-runs live Pre-flight checks (processes, elevation, pending reboot) in < 5 ms
/// using the cached diagnostic snapshot when available, avoiding re-counting hundreds of
/// thousands of files just to check whether a browser or IDE was closed.
#[tauri::command]
pub async fn refresh_diagnostics(
    state: State<'_, AppState>,
    target_root: Option<String>,
) -> AppResult<DiagnosticReport> {
    let cached = state.last_diagnostics.lock().ok().and_then(|g| g.clone());
    if let Some(existing) = cached {
        let same_root = target_root
            .as_deref()
            .map(|r| r.eq_ignore_ascii_case(&existing.target_root))
            .unwrap_or(true);
        if same_root {
            let report = tauri::async_runtime::spawn_blocking(move || refresh_preflight_fast(&existing))
                .await
                .map_err(|e| DiskWiseError::Other(format!("Preflight worker panicked: {}", e)))?;
            if let Ok(mut g) = state.last_diagnostics.lock() {
                *g = Some(report.clone());
            }
            return Ok(report);
        }
    }

    let root = match target_root {
        Some(r) => r,
        None => state
            .last_scan
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|s| s.target_root.clone()))
            .unwrap_or_else(|| "C:\\".to_string()),
    };

    let report = tauri::async_runtime::spawn_blocking(move || evaluate_all_rules(&root))
        .await
        .map_err(|e| DiskWiseError::Other(format!("Diagnostics worker panicked: {}", e)))??;

    if let Ok(mut g) = state.last_diagnostics.lock() {
        *g = Some(report.clone());
    }
    Ok(report)
}

#[tauri::command]
pub async fn run_cleanup(
    app: AppHandle,
    state: State<'_, AppState>,
    rule_ids: Vec<String>,
    mode: DeleteMode,
) -> AppResult<CleanupResultBundle> {
    let diag = state
        .last_diagnostics
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .ok_or(DiskWiseError::NoScanResult)?;

    let diag_for_refresh = diag.clone();
    let cleaned_ids = rule_ids.clone();
    let app_clone = app.clone();
    let audit = tauri::async_runtime::spawn_blocking(move || {
        execute_cleanup(&diag, &rule_ids, mode, move |evt: CleanupProgressEvent| {
            let _ = app_clone.emit("cleanup-progress", &evt);
        })
    })
    .await
    .map_err(|e| DiskWiseError::Other(format!("Cleanup worker panicked: {}", e)))??;

    // Surgical refresh ONLY on the cleaned rules (< 100 ms) so the completion modal appears instantly!
    let refreshed = tauri::async_runtime::spawn_blocking(move || {
        refresh_cleaned_rules(&diag_for_refresh, &cleaned_ids)
    })
    .await
    .ok();

    if let Some(ref fresh) = refreshed {
        if let Ok(mut g) = state.last_diagnostics.lock() {
            *g = Some(fresh.clone());
        }
    }

    Ok(CleanupResultBundle {
        audit,
        diagnostics: refreshed,
        drives: list_drives(),
    })
}

#[tauri::command]
pub fn get_audit_logs() -> AppResult<Vec<AuditLogMeta>> {
    list_audit_reports()
}

#[tauri::command]
pub fn get_audit_log_detail(report_id: String) -> AppResult<CleanupAuditReport> {
    read_audit_report(&report_id)
}

/// Opens an external `https://` URL directly in the user's default browser via Win32 ShellExecuteW.
#[tauri::command]
pub fn open_external_url(url: String) -> AppResult<()> {
    let trimmed = url.trim();
    if !trimmed.starts_with("https://")
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(DiskWiseError::InvalidPath(
            "Only valid https:// URLs can be opened.".into(),
        ));
    }
    let verb = crate::scanner::attributes::to_wide_nul("open");
    let target = crate::scanner::attributes::to_wide_nul(trimmed);
    let rc = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    if rc <= 32 {
        return Err(DiskWiseError::Other(format!(
            "Failed to open browser URL (code {})",
            rc
        )));
    }
    Ok(())
}

/// Opens a file or directory in Windows Explorer. If `path` is a file, highlights it with `/select,`.
#[tauri::command]
pub fn open_in_explorer(path: String) -> AppResult<()> {
    let p = Path::new(&path);
    if !p.exists() {
        return Err(DiskWiseError::InvalidPath(format!(
            "Path does not exist: {}",
            path
        )));
    }
    if p.is_file() {
        Command::new("explorer.exe")
            .arg(format!("/select,{}", path))
            .spawn()?;
    } else {
        Command::new("explorer.exe").arg(&path).spawn()?;
    }
    Ok(())
}

/// Opens the built-in Windows Disk Cleanup utility (`cleanmgr.exe`) directly in elevated mode
/// (via on-demand UAC) so users skip the slow non-admin pre-scan and go straight to system files.
#[tauri::command]
pub async fn launch_cleanmgr(drive_letter: Option<String>) -> AppResult<()> {
    let letter = drive_letter
        .unwrap_or_else(|| "C".to_string())
        .chars()
        .next()
        .unwrap_or('C')
        .to_ascii_uppercase();

    tauri::async_runtime::spawn_blocking(move || -> AppResult<()> {
        if is_elevated() {
            Command::new("cleanmgr.exe")
                .args(["/d", &letter.to_string()])
                .spawn()?;
            return Ok(());
        }
        let status = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-WindowStyle",
                "Hidden",
                "-Command",
                &format!(
                    "Start-Process cleanmgr.exe -Verb RunAs -ArgumentList '/d','{}'",
                    letter
                ),
            ])
            .status()?;
        if !status.success() {
            return Err(DiskWiseError::Other(
                "已取消 UAC 授权或无法启动系统磁盘清理。".into(),
            ));
        }
        Ok(())
    })
    .await
    .map_err(|e| DiskWiseError::Other(format!("cleanmgr worker panicked: {}", e)))?
}

/// Opens the modern Windows 10/11 Settings → Storage page instantaneously.
#[tauri::command]
pub fn open_windows_storage_settings() -> AppResult<()> {
    Command::new("cmd.exe")
        .args(["/C", "start", "", "ms-settings:storagesense"])
        .spawn()?;
    Ok(())
}

/// Opens Windows 10/11 Settings → Apps → Installed Apps instantaneously.
#[tauri::command]
pub fn open_windows_apps_settings() -> AppResult<()> {
    Command::new("cmd.exe")
        .args(["/C", "start", "", "ms-settings:appsfeatures"])
        .spawn()?;
    Ok(())
}

/// Relaunches DiskWise itself with Administrator privileges via UAC and closes the current
/// standard-user instance only if elevation succeeds.
#[tauri::command]
pub async fn relaunch_as_admin(app: AppHandle) -> AppResult<()> {
    if is_elevated() {
        return Ok(());
    }
    let exe = std::env::current_exe()?;
    let exe_str = exe.to_string_lossy().replace('\'', "''");

    let ok = tauri::async_runtime::spawn_blocking(move || -> AppResult<bool> {
        let status = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-WindowStyle",
                "Hidden",
                "-Command",
                &format!("Start-Process -FilePath '{}' -Verb RunAs", exe_str),
            ])
            .status()?;
        Ok(status.success())
    })
    .await
    .map_err(|e| DiskWiseError::Other(format!("Relaunch worker panicked: {}", e)))??;

    if !ok {
        return Err(DiskWiseError::Other("已取消管理员提权重启。".into()));
    }

    app.exit(0);
    Ok(())
}

#[tauri::command]
pub async fn launch_failed_upgrade_cleanup() -> AppResult<Vec<String>> {
    tauri::async_runtime::spawn_blocking(launch_failed_upgrade_deep_cleanup)
        .await
        .map_err(|e| DiskWiseError::Other(format!("Upgrade cleanup worker panicked: {}", e)))?
}

// ---------- Restart Manager & Phase 2 Toolbox Commands ----------

#[tauri::command]
pub async fn check_locking_processes(path: String) -> AppResult<Vec<LockingProcessInfo>> {
    tauri::async_runtime::spawn_blocking(move || find_locking_processes_for_dir(Path::new(&path)))
        .await
        .map_err(|e| DiskWiseError::Other(format!("Restart Manager worker panicked: {}", e)))
}

#[tauri::command]
pub async fn get_system_toolbox_status() -> AppResult<SystemToolboxStatus> {
    tauri::async_runtime::spawn_blocking(inspect_system_toolbox)
        .await
        .map_err(|e| DiskWiseError::Other(format!("System toolbox worker panicked: {}", e)))?
}

#[tauri::command]
pub async fn set_hibernation_mode(mode: HibernateMode) -> AppResult<SystemActionResult> {
    tauri::async_runtime::spawn_blocking(move || do_set_hibernation(mode))
        .await
        .map_err(|e| DiskWiseError::Other(format!("Hibernate worker panicked: {}", e)))?
}

#[tauri::command]
pub async fn relocate_pagefile(target_drive: String) -> AppResult<SystemActionResult> {
    tauri::async_runtime::spawn_blocking(move || relocate_pagefile_to_drive(&target_drive))
        .await
        .map_err(|e| DiskWiseError::Other(format!("Pagefile worker panicked: {}", e)))?
}

#[tauri::command]
pub async fn reset_pagefile_auto() -> AppResult<SystemActionResult> {
    tauri::async_runtime::spawn_blocking(do_reset_pagefile)
        .await
        .map_err(|e| DiskWiseError::Other(format!("Pagefile reset worker panicked: {}", e)))?
}

// ---------- C: Drive Partition Expansion Advisor & Safe Native Expander ----------

#[tauri::command]
pub async fn get_disk_partition_layout() -> AppResult<DiskPartitionOverview> {
    tauri::async_runtime::spawn_blocking(inspect_disk_partition_layout)
        .await
        .map_err(|e| DiskWiseError::Other(format!("Partition layout worker panicked: {}", e)))?
}

#[tauri::command]
pub async fn extend_system_partition_native() -> AppResult<SystemActionResult> {
    tauri::async_runtime::spawn_blocking(do_extend_sys_partition)
        .await
        .map_err(|e| DiskWiseError::Other(format!("Partition extend worker panicked: {}", e)))?
}

#[tauri::command]
pub fn open_disk_management() -> AppResult<()> {
    open_windows_disk_management()
}

// ---------- Safe One-Click OEM Factory Driver Backup Relocation ----------

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OemBackupMoveBundle {
    pub result: OemBackupMoveResult,
    pub diagnostics: Option<DiagnosticReport>,
    pub drives: Vec<DriveInfo>,
}

#[tauri::command]
pub fn get_suggested_oem_backup_root() -> String {
    suggested_oem_backup_target_root()
}

#[tauri::command]
pub async fn migrate_oem_driver_backups(
    app: AppHandle,
    state: State<'_, AppState>,
    source_paths: Vec<String>,
    target_root: String,
) -> AppResult<OemBackupMoveBundle> {
    if state
        .migration_running
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err(DiskWiseError::Other(
            "已有迁移任务正在运行，请等待完成后再试。".into(),
        ));
    }

    let pause = Arc::new(AtomicBool::new(false));
    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut g) = state.migration_pause.lock() {
        *g = Some(Arc::clone(&pause));
    }
    if let Ok(mut g) = state.migration_cancel.lock() {
        *g = Some(Arc::clone(&cancel));
    }

    let app_clone = app.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        do_migrate_oem_backups(
            &source_paths,
            &target_root,
            pause,
            cancel,
            move |evt: MigrationProgressEvent| {
                let _ = app_clone.emit("migration-progress", &evt);
            },
        )
    })
    .await;

    state.migration_running.store(false, Ordering::SeqCst);
    if let Ok(mut g) = state.migration_pause.lock() {
        *g = None;
    }
    if let Ok(mut g) = state.migration_cancel.lock() {
        *g = None;
    }

    let move_result =
        res.map_err(|e| DiskWiseError::Other(format!("OEM move worker panicked: {}", e)))??;

    // Surgically refresh just the `oem.driver_backups_guided` rule & live drive space
    let existing_diag = state
        .last_diagnostics
        .lock()
        .ok()
        .and_then(|g| g.clone());
    let updated_diag = existing_diag.map(|prev| {
        let fresh = refresh_cleaned_rules(&prev, &["oem.driver_backups_guided".to_string()]);
        if let Ok(mut g) = state.last_diagnostics.lock() {
            *g = Some(fresh.clone());
        }
        fresh
    });
    let drives = list_drives();

    Ok(OemBackupMoveBundle {
        result: move_result,
        diagnostics: updated_diag,
        drives,
    })
}

#[tauri::command]
pub async fn query_vss_storage() -> AppResult<SystemActionResult> {
    tauri::async_runtime::spawn_blocking(query_vss_shadow_storage)
        .await
        .map_err(|e| DiskWiseError::Other(format!("VSS worker panicked: {}", e)))?
}

#[tauri::command]
pub async fn reset_wu_cache() -> AppResult<SystemActionResult> {
    tauri::async_runtime::spawn_blocking(reset_windows_update_cache)
        .await
        .map_err(|e| DiskWiseError::Other(format!("WU reset worker panicked: {}", e)))?
}

#[tauri::command]
pub fn launch_dism_cleanup() -> AppResult<()> {
    launch_dism_component_cleanup()
}

#[tauri::command]
pub async fn get_dev_migration_overview() -> AppResult<DevMigrationOverview> {
    tauri::async_runtime::spawn_blocking(inspect_dev_migration_overview)
        .await
        .map_err(|e| DiskWiseError::Other(format!("Dev migration worker panicked: {}", e)))?
}

#[tauri::command]
pub async fn configure_jetbrains_migration(
    folder_name: String,
    target_base_dir: String,
) -> AppResult<JetBrainsIdeStatus> {
    tauri::async_runtime::spawn_blocking(move || do_configure_jb(&folder_name, &target_base_dir))
        .await
        .map_err(|e| DiskWiseError::Other(format!("JetBrains config worker panicked: {}", e)))?
}

#[tauri::command]
pub async fn clean_jetbrains_old_cache(folder_name: String) -> AppResult<u64> {
    tauri::async_runtime::spawn_blocking(move || do_clean_jb_old(&folder_name))
        .await
        .map_err(|e| DiskWiseError::Other(format!("JetBrains cleanup worker panicked: {}", e)))?
}

#[tauri::command]
pub async fn apply_dev_env_migration(
    tool_id: String,
    new_target_path: String,
) -> AppResult<DevEnvTargetStatus> {
    tauri::async_runtime::spawn_blocking(move || do_apply_dev_env(&tool_id, &new_target_path))
        .await
        .map_err(|e| DiskWiseError::Other(format!("Env migration worker panicked: {}", e)))?
}

#[tauri::command]
pub async fn scan_appdata_junction_candidates(
    min_bytes: Option<u64>,
) -> AppResult<AppDataScanOverview> {
    let threshold = min_bytes.unwrap_or(100 * 1024 * 1024); // default 100 MB
    tauri::async_runtime::spawn_blocking(move || scan_appdata_candidates(threshold))
        .await
        .map_err(|e| DiskWiseError::Other(format!("AppData scanner panicked: {}", e)))?
}

#[tauri::command]
pub async fn preflight_appdata_junction(source_path: String) -> AppResult<MigrationPreflightResult> {
    tauri::async_runtime::spawn_blocking(move || preflight_junction_candidate(&source_path))
        .await
        .map_err(|e| DiskWiseError::Other(format!("Preflight worker panicked: {}", e)))?
}

#[tauri::command]
pub async fn start_appdata_junction_migration(
    app: AppHandle,
    state: State<'_, AppState>,
    source_path: String,
    scope: String,
    target_root: String,
) -> AppResult<JunctionMigrationRecord> {
    if state
        .migration_running
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err(DiskWiseError::Other(
            "Another migration task is already running.".into(),
        ));
    }

    let pause = Arc::new(AtomicBool::new(false));
    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut g) = state.migration_pause.lock() {
        *g = Some(Arc::clone(&pause));
    }
    if let Ok(mut g) = state.migration_cancel.lock() {
        *g = Some(Arc::clone(&cancel));
    }

    let app_clone = app.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        migrate_appdata_folder_with_junction(
            &source_path,
            &scope,
            &target_root,
            pause,
            cancel,
            move |evt: MigrationProgressEvent| {
                let _ = app_clone.emit("migration-progress", &evt);
            },
        )
    })
    .await;

    state.migration_running.store(false, Ordering::SeqCst);
    if let Ok(mut g) = state.migration_pause.lock() {
        *g = None;
    }
    if let Ok(mut g) = state.migration_cancel.lock() {
        *g = None;
    }

    res.map_err(|e| DiskWiseError::Other(format!("Migration worker panicked: {}", e)))?
}

#[tauri::command]
pub async fn restore_appdata_junction(
    app: AppHandle,
    state: State<'_, AppState>,
    record_id: String,
) -> AppResult<()> {
    if state
        .migration_running
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err(DiskWiseError::Other(
            "Another migration task is already running.".into(),
        ));
    }

    let pause = Arc::new(AtomicBool::new(false));
    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut g) = state.migration_pause.lock() {
        *g = Some(Arc::clone(&pause));
    }
    if let Ok(mut g) = state.migration_cancel.lock() {
        *g = Some(Arc::clone(&cancel));
    }

    let app_clone = app.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        restore_junction_migration(
            &record_id,
            pause,
            cancel,
            move |evt: MigrationProgressEvent| {
                let _ = app_clone.emit("migration-progress", &evt);
            },
        )
    })
    .await;

    state.migration_running.store(false, Ordering::SeqCst);
    if let Ok(mut g) = state.migration_pause.lock() {
        *g = None;
    }
    if let Ok(mut g) = state.migration_cancel.lock() {
        *g = None;
    }

    res.map_err(|e| DiskWiseError::Other(format!("Restore worker panicked: {}", e)))?
}

#[tauri::command]
pub async fn recover_interrupted_junction(
    remnant_path: String,
    original_path: Option<String>,
    kind: String,
) -> AppResult<String> {
    tauri::async_runtime::spawn_blocking(move || {
        recover_interrupted_migration(&remnant_path, original_path.as_deref(), &kind)
    })
    .await
    .map_err(|e| DiskWiseError::Other(format!("Recovery worker panicked: {}", e)))?
}

#[tauri::command]
pub fn set_migration_paused(state: State<'_, AppState>, paused: bool) -> AppResult<()> {
    if let Ok(g) = state.migration_pause.lock() {
        if let Some(flag) = g.as_ref() {
            flag.store(paused, Ordering::SeqCst);
        }
    }
    Ok(())
}

#[tauri::command]
pub fn cancel_migration(state: State<'_, AppState>) -> AppResult<()> {
    if let Ok(g) = state.migration_cancel.lock() {
        if let Some(flag) = g.as_ref() {
            flag.store(true, Ordering::SeqCst);
        }
    }
    Ok(())
}

// ---------- Directory Purpose Insights & Installed App Uninstaller ----------

#[tauri::command]
pub async fn inspect_directory_insights(parent_dir: String) -> AppResult<Vec<DirInsight>> {
    tauri::async_runtime::spawn_blocking(move || inspect_directory_children_insights(&parent_dir))
        .await
        .map_err(|e| DiskWiseError::Other(format!("Dir insight worker panicked: {}", e)))?
}

#[tauri::command]
pub fn launch_app_uninstaller(app_id: String) -> AppResult<String> {
    launch_registered_uninstaller(&app_id)
}

// ---------- Foolproof Native Personal Shell Folder Relocation ----------

#[tauri::command]
pub async fn get_personal_folders_status() -> AppResult<Vec<PersonalFolderStatus>> {
    tauri::async_runtime::spawn_blocking(inspect_personal_folders_detailed)
        .await
        .map_err(|e| DiskWiseError::Other(format!("Personal folders worker panicked: {}", e)))
}

#[tauri::command]
pub async fn move_personal_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    folder_id: String,
    target_path: String,
) -> AppResult<PersonalFolderStatus> {
    if state
        .migration_running
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err(DiskWiseError::Other(
            "已有迁移任务正在运行，请等待完成后再试。".into(),
        ));
    }

    let pause = Arc::new(AtomicBool::new(false));
    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut g) = state.migration_pause.lock() {
        *g = Some(Arc::clone(&pause));
    }
    if let Ok(mut g) = state.migration_cancel.lock() {
        *g = Some(Arc::clone(&cancel));
    }

    let app_clone = app.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        move_personal_folder_native(
            &folder_id,
            &target_path,
            pause,
            cancel,
            move |evt: MigrationProgressEvent| {
                let _ = app_clone.emit("migration-progress", &evt);
            },
        )
    })
    .await;

    state.migration_running.store(false, Ordering::SeqCst);
    if let Ok(mut g) = state.migration_pause.lock() {
        *g = None;
    }
    if let Ok(mut g) = state.migration_cancel.lock() {
        *g = None;
    }

    res.map_err(|e| DiskWiseError::Other(format!("Personal folder worker panicked: {}", e)))?
}

#[tauri::command]
pub async fn restore_personal_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    folder_id: String,
) -> AppResult<PersonalFolderStatus> {
    if state
        .migration_running
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err(DiskWiseError::Other(
            "已有迁移任务正在运行，请等待完成后再试。".into(),
        ));
    }

    let pause = Arc::new(AtomicBool::new(false));
    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut g) = state.migration_pause.lock() {
        *g = Some(Arc::clone(&pause));
    }
    if let Ok(mut g) = state.migration_cancel.lock() {
        *g = Some(Arc::clone(&cancel));
    }

    let app_clone = app.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        restore_personal_folder_default(
            &folder_id,
            pause,
            cancel,
            move |evt: MigrationProgressEvent| {
                let _ = app_clone.emit("migration-progress", &evt);
            },
        )
    })
    .await;

    state.migration_running.store(false, Ordering::SeqCst);
    if let Ok(mut g) = state.migration_pause.lock() {
        *g = None;
    }
    if let Ok(mut g) = state.migration_cancel.lock() {
        *g = None;
    }

    res.map_err(|e| DiskWiseError::Other(format!("Restore personal folder panicked: {}", e)))?
}

// ---------- AI Smart Diagnose (BYOK, Privacy-Redacted, Read-Only Advisory) ----------

#[tauri::command]
pub fn get_ai_config() -> AiProviderConfig {
    load_ai_config()
}

#[tauri::command]
pub fn save_ai_config(config: AiProviderConfig) -> AppResult<AiProviderConfig> {
    persist_ai_config(&config)
}

#[tauri::command]
pub async fn test_ai_config(config: AiProviderConfig) -> AppResult<String> {
    test_ai_provider_connection(&config).await
}

#[tauri::command]
pub async fn prepare_ai_diagnosis_context(
    target_path: String,
    known_bytes: Option<u64>,
    known_files: Option<u64>,
    locale: String,
) -> AppResult<DiagnosisContext> {
    tauri::async_runtime::spawn_blocking(move || {
        collect_diagnosis_context(&target_path, known_bytes, known_files, &locale)
    })
    .await
    .map_err(|e| DiskWiseError::Other(format!("AI context worker panicked: {}", e)))?
}

#[tauri::command]
pub async fn run_ai_diagnosis(
    context: DiagnosisContext,
    locale: String,
) -> AppResult<AiDiagnosisResult> {
    let cfg = load_ai_config();
    run_ai_diagnosis_request(&cfg, &context, &locale).await
}
