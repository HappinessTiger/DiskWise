pub mod ai;
pub mod cleaner;
pub mod commands;
pub mod error;
pub mod preflight;
pub mod rules;
pub mod scanner;
pub mod toolbox;

use commands::AppState;
use tauri::Manager;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegQueryValueExW, HKEY_CURRENT_USER, REG_DWORD,
};

const DEFAULT_WINDOW_WIDTH: f64 = 1200.0;
const DEFAULT_WINDOW_HEIGHT: f64 = 780.0;

/// Reads Windows Settings → Accessibility → Text Size (`TextScaleFactor`, 100..225).
fn windows_text_scale_factor() -> f64 {
    let Some(key) =
        preflight::version_check::reg_open_read(HKEY_CURRENT_USER, r"Software\Microsoft\Accessibility")
    else {
        return 1.0;
    };
    let wname = scanner::attributes::to_wide_nul("TextScaleFactor");
    let mut reg_type: u32 = 0;
    let mut val: u32 = 100;
    let mut byte_len: u32 = std::mem::size_of::<u32>() as u32;
    let rc = unsafe {
        RegQueryValueExW(
            key,
            wname.as_ptr(),
            std::ptr::null_mut(),
            &mut reg_type,
            (&mut val as *mut u32).cast::<u8>(),
            &mut byte_len,
        )
    };
    unsafe { RegCloseKey(key) };
    if rc == 0 && reg_type == REG_DWORD {
        (val as f64 / 100.0).clamp(1.0, 2.25)
    } else {
        1.0
    }
}

/// Scales the main window proportionally when the user enabled Windows Accessibility Text Scaling
/// (> 100%), clamped inside the active monitor's work area so layouts never clip or crowd.
fn adapt_main_window_for_text_scale(window: &tauri::WebviewWindow) {
    let factor = windows_text_scale_factor();
    if factor <= 1.01 {
        return;
    }
    let work_max = window
        .current_monitor()
        .ok()
        .flatten()
        .map(|m| {
            let scale = m.scale_factor().max(1.0);
            let wa = m.work_area().size;
            (
                (wa.width as f64 / scale - 32.0).max(960.0),
                (wa.height as f64 / scale - 32.0).max(640.0),
            )
        });

    let target_w = (DEFAULT_WINDOW_WIDTH * factor)
        .min(work_max.map_or(f64::INFINITY, |(w, _)| w));
    let target_h = (DEFAULT_WINDOW_HEIGHT * factor)
        .min(work_max.map_or(f64::INFINITY, |(_, h)| h));

    if window
        .set_size(tauri::LogicalSize::new(target_w, target_h))
        .is_ok()
    {
        let _ = window.center();
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(AppState::default())
        .setup(|app| {
            if let Some(window) = app.get_webview_window("main") {
                adapt_main_window_for_text_scale(&window);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_drives,
            commands::get_runtime_info,
            commands::start_scan,
            commands::cancel_scan,
            commands::refresh_diagnostics,
            commands::run_cleanup,
            commands::get_audit_logs,
            commands::get_audit_log_detail,
            commands::open_in_explorer,
            commands::open_external_url,
            commands::launch_cleanmgr,
            commands::open_windows_storage_settings,
            commands::open_windows_apps_settings,
            commands::relaunch_as_admin,
            commands::launch_failed_upgrade_cleanup,
            commands::check_locking_processes,
            commands::get_system_toolbox_status,
            commands::set_hibernation_mode,
            commands::relocate_pagefile,
            commands::reset_pagefile_auto,
            commands::get_disk_partition_layout,
            commands::extend_system_partition_native,
            commands::open_disk_management,
            commands::get_suggested_oem_backup_root,
            commands::migrate_oem_driver_backups,
            commands::query_vss_storage,
            commands::reset_wu_cache,
            commands::launch_dism_cleanup,
            commands::get_dev_migration_overview,
            commands::configure_jetbrains_migration,
            commands::clean_jetbrains_old_cache,
            commands::apply_dev_env_migration,
            commands::scan_appdata_junction_candidates,
            commands::preflight_appdata_junction,
            commands::start_appdata_junction_migration,
            commands::restore_appdata_junction,
            commands::recover_interrupted_junction,
            commands::set_migration_paused,
            commands::cancel_migration,
            commands::inspect_directory_insights,
            commands::launch_app_uninstaller,
            commands::get_personal_folders_status,
            commands::move_personal_folder,
            commands::restore_personal_folder,
            commands::get_ai_config,
            commands::save_ai_config,
            commands::test_ai_config,
            commands::prepare_ai_diagnosis_context,
            commands::run_ai_diagnosis,
        ])
        .run(tauri::generate_context!())
        .expect("error while running DiskWise application");
}
