use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use windows_sys::core::GUID;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Pictures, FOLDERID_Videos,
    SHChangeNotify, SHGetKnownFolderPath, SHSetKnownFolderPath, SHCNE_UPDATEDIR, SHCNF_PATHW,
};

use crate::cleaner::audit_log::resolve_audit_log_dir;
use crate::error::{AppResult, DiskWiseError};
use crate::preflight::path_guard::normalize_local_windows_path;
use crate::preflight::restart_manager::find_locking_processes_for_dir;
use crate::rules::path_resolver::expand_env_vars;
use crate::scanner::attributes::to_wide_nul;
use crate::scanner::disk_info::{query_drive_info, system_drive_letter};
use crate::scanner::win32_walk::measure_path_stats;
use crate::toolbox::dev_migrate::suggest_best_non_system_root;
use crate::toolbox::junction_mover::{
    copy_directory_parallel_pub, MigrationProgressEvent,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonalFolderStatus {
    pub id: String,
    pub label_zh: String,
    pub label_en: String,
    pub current_path: String,
    pub default_c_path: String,
    pub suggested_target_path: Option<String>,
    pub on_system_drive: bool,
    pub onedrive_managed: bool,
    pub physical_bytes: u64,
    pub file_count: u64,
    pub can_restore_to_default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShellFolderMoveRecord {
    pub folder_id: String,
    pub previous_path: String,
    pub new_path: String,
    pub moved_at_utc: DateTime<Utc>,
}

struct KnownFolderSpec {
    id: &'static str,
    label_zh: &'static str,
    label_en: &'static str,
    guid: GUID,
    default_subdir: &'static str,
}

const KNOWN_FOLDERS: &[KnownFolderSpec] = &[
    KnownFolderSpec {
        id: "desktop",
        label_zh: "桌面 (Desktop)",
        label_en: "Desktop",
        guid: FOLDERID_Desktop,
        default_subdir: "Desktop",
    },
    KnownFolderSpec {
        id: "downloads",
        label_zh: "下载 (Downloads)",
        label_en: "Downloads",
        guid: FOLDERID_Downloads,
        default_subdir: "Downloads",
    },
    KnownFolderSpec {
        id: "documents",
        label_zh: "文档 (Documents)",
        label_en: "Documents",
        guid: FOLDERID_Documents,
        default_subdir: "Documents",
    },
    KnownFolderSpec {
        id: "pictures",
        label_zh: "图片 (Pictures)",
        label_en: "Pictures",
        guid: FOLDERID_Pictures,
        default_subdir: "Pictures",
    },
    KnownFolderSpec {
        id: "videos",
        label_zh: "视频 (Videos)",
        label_en: "Videos",
        guid: FOLDERID_Videos,
        default_subdir: "Videos",
    },
];

fn find_spec(folder_id: &str) -> AppResult<&'static KnownFolderSpec> {
    KNOWN_FOLDERS
        .iter()
        .find(|f| f.id == folder_id)
        .ok_or_else(|| DiskWiseError::InvalidPath(format!("Unknown personal folder: {}", folder_id)))
}

fn query_known_folder_path(guid: &GUID) -> Option<String> {
    let mut raw_ptr: *mut u16 = std::ptr::null_mut();
    let hr = unsafe { SHGetKnownFolderPath(guid, 0, std::ptr::null_mut(), &mut raw_ptr) };
    if hr != 0 || raw_ptr.is_null() {
        return None;
    }
    let mut len = 0usize;
    unsafe {
        while *raw_ptr.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(raw_ptr, len);
        let path = String::from_utf16_lossy(slice);
        CoTaskMemFree(raw_ptr as *const _);
        Some(path)
    }
}

/// Inspects Desktop, Downloads, Documents, Pictures, and Videos via official Win32
/// `SHGetKnownFolderPath`, detecting OneDrive-managed folders and auto-suggesting safe
/// non-root D: subfolders (e.g. `D:\UserData\Desktop`).
pub fn inspect_personal_folders_detailed() -> Vec<PersonalFolderStatus> {
    let sys_letter = system_drive_letter();
    let user_profile = expand_env_vars("%USERPROFILE%").unwrap_or_else(|| r"C:\Users\User".into());
    let suggested_base = suggest_best_non_system_root("UserData");

    KNOWN_FOLDERS
        .iter()
        .map(|spec| {
            let default_c = format!("{}\\{}", user_profile, spec.default_subdir);
            let current = query_known_folder_path(&spec.guid).unwrap_or_else(|| default_c.clone());
            let on_sys = current
                .chars()
                .next()
                .map(|c| c.to_ascii_uppercase().to_string() == sys_letter)
                .unwrap_or(true);
            let lower = current.to_ascii_lowercase();
            let onedrive_managed = lower.contains("\\onedrive");

            let p = PathBuf::from(&current);
            let stats = if p.is_dir() {
                measure_path_stats(&p)
            } else {
                Default::default()
            };

            let suggested_target_path = suggested_base
                .as_ref()
                .map(|b| format!("{}\\{}", b, spec.default_subdir));

            let can_restore = !on_sys
                && !onedrive_managed
                && !current.eq_ignore_ascii_case(&default_c);

            PersonalFolderStatus {
                id: spec.id.to_string(),
                label_zh: spec.label_zh.to_string(),
                label_en: spec.label_en.to_string(),
                current_path: current,
                default_c_path: default_c,
                suggested_target_path,
                on_system_drive: on_sys,
                onedrive_managed,
                physical_bytes: stats.physical_bytes,
                file_count: stats.file_count,
                can_restore_to_default: can_restore,
            }
        })
        .collect()
}

/// Validates a destination path for moving a Windows Known Folder (Desktop/Downloads/etc.),
/// strictly blocking drive roots (like `D:\` which would dump the whole drive onto the Desktop!)
/// and blocking OneDrive / nested paths.
pub fn validate_shell_folder_destination(source: &Path, dest: &Path) -> AppResult<String> {
    let src_norm = normalize_local_windows_path(source)?;
    let dst_norm = normalize_local_windows_path(dest)?;

    // CRITICAL FOOLPROOF GUARD: never allow a drive root (`d:\`) as Desktop/Documents!
    if dst_norm.len() <= 3 {
        return Err(DiskWiseError::ProtectedPath(
            "禁止将桌面或个人文件夹直接移到盘符根目录（如 D:\\），否则整个 D 盘文件会铺满桌面！请使用独立子目录（如 D:\\UserData\\Desktop）。"
                .into(),
        ));
    }
    if dst_norm == src_norm {
        return Err(DiskWiseError::InvalidPath(
            "目标路径与当前路径相同，无需迁移。".into(),
        ));
    }
    if dst_norm.starts_with(&format!("{}\\", src_norm))
        || src_norm.starts_with(&format!("{}\\", dst_norm))
    {
        return Err(DiskWiseError::ProtectedPath(
            "目标目录不能与原目录存在包含关系。".into(),
        ));
    }

    // Also block OS core roots
    for blocked in [r"c:\windows", r"c:\program files", r"c:\program files (x86)"] {
        if dst_norm == blocked || dst_norm.starts_with(&format!("{}\\", blocked)) {
            return Err(DiskWiseError::ProtectedPath(
                "不能将个人文件夹移动到系统核心目录。".into(),
            ));
        }
    }

    Ok(dst_norm)
}

/// Moves a Windows personal shell folder (Desktop/Downloads/Documents/Pictures/Videos) natively
/// using Microsoft's official `SHSetKnownFolderPath` API:
/// 1. Blocks OneDrive-managed folders (prevents sync corruption)
/// 2. Blocks drive root targets like `D:\` (prevents dumping D: onto Desktop)
/// 3. Pre-checks destination free space (+512 MB safety headroom)
/// 4. Pre-checks Restart Manager for open Word/PDF/app locks (never kills apps)
/// 5. Copies files safely into destination with live progress, preserving mtime
/// 6. Atomically switches the Windows Known Folder via `SHSetKnownFolderPath` + `SHChangeNotify`
/// 7. Verifies the new registration BEFORE cleaning up old files in the previous folder
pub fn move_personal_folder_native<F>(
    folder_id: &str,
    target_path_str: &str,
    pause_flag: Arc<AtomicBool>,
    cancel_flag: Arc<AtomicBool>,
    on_progress: F,
) -> AppResult<PersonalFolderStatus>
where
    F: Fn(MigrationProgressEvent) + Send + Sync + 'static,
{
    let spec = find_spec(folder_id)?;
    let current_path_str = query_known_folder_path(&spec.guid)
        .ok_or_else(|| DiskWiseError::Win32("Failed to resolve current Windows Known Folder".into()))?;

    if current_path_str.to_ascii_lowercase().contains("\\onedrive") {
        return Err(DiskWiseError::ProtectedPath(
            "该文件夹当前受 OneDrive 同步托管，请先在 OneDrive「设置 → 同步并备份 → 管理备份」中关闭同步后再迁移，以免引发云端同步冲突。"
                .into(),
        ));
    }

    let source = PathBuf::from(&current_path_str);
    let dest = PathBuf::from(target_path_str.trim());
    let dst_norm = validate_shell_folder_destination(&source, &dest)?;

    // Ensure destination does not already contain unrelated user files
    if dest.exists() {
        if !dest.is_dir() {
            return Err(DiskWiseError::InvalidPath(
                "目标路径已存在且不是文件夹。".into(),
            ));
        }
        let has_entries = fs::read_dir(&dest)
            .map(|mut it| it.next().is_some())
            .unwrap_or(false);
        if has_entries {
            return Err(DiskWiseError::InvalidPath(format!(
                "目标文件夹 {} 非空。为防止文件混杂覆盖，请指定一个空的新目录（如 D:\\UserData\\{}）。",
                dest.display(),
                spec.default_subdir
            )));
        }
    }

    // 1. Check locking processes via Restart Manager
    let lockers = find_locking_processes_for_dir(&source);
    if !lockers.is_empty() {
        let names: Vec<String> = lockers.iter().map(|l| l.display_label()).collect();
        return Err(DiskWiseError::Other(format!(
            "检测到 {} 中有文件正被以下程序打开：{}。请先保存并关闭文档后再迁移。",
            spec.label_zh,
            names.join("、")
        )));
    }

    // 2. Measure source & check free space on destination drive
    let stats = measure_path_stats(&source);
    if stats.cloud_placeholder_files > 0 {
        return Err(DiskWiseError::Other(
            "检测到该目录内含云端占位文件（OneDrive/iCloud），暂不支持自动迁移。".into(),
        ));
    }

    let dst_drive_root = format!("{}:\\", (dst_norm.as_bytes()[0] as char).to_ascii_uppercase());
    let dst_drive = query_drive_info(&dst_drive_root)?;
    let headroom = 512 * 1024 * 1024u64;
    if dst_drive.free_bytes < stats.physical_bytes.saturating_add(headroom) {
        return Err(DiskWiseError::Other(format!(
            "目标盘 {} 可用空间不足：需 {:.2} GB，当前仅剩 {:.2} GB。",
            dst_drive_root,
            (stats.physical_bytes + headroom) as f64 / 1_073_741_824.0,
            dst_drive.free_bytes as f64 / 1_073_741_824.0
        )));
    }

    // 3. Create destination folder and copy all files safely with progress
    fs::create_dir_all(&dest)?;
    if stats.file_count > 0 || stats.dir_count > 0 {
        if let Err(e) = copy_directory_parallel_pub(
            &source,
            &dest,
            stats.physical_bytes,
            "migrate",
            spec.label_zh,
            pause_flag,
            cancel_flag.clone(),
            &on_progress,
        ) {
            // Roll back partial destination cleanly on failure/cancel — source stays 100% untouched!
            let _ = fs::remove_dir_all(&dest);
            return Err(e);
        }
    }

    on_progress(MigrationProgressEvent {
        operation: "migrate".into(),
        name: spec.label_zh.to_string(),
        phase: "linking".into(),
        copied_bytes: stats.physical_bytes,
        total_bytes: stats.physical_bytes,
        speed_bytes_per_sec: 0,
        eta_secs: 0,
        paused: false,
    });

    // 4. Officially update Windows Known Folder via Win32 SHSetKnownFolderPath
    let wide_dest = to_wide_nul(&dest.to_string_lossy());
    let hr = unsafe { SHSetKnownFolderPath(&spec.guid, 0, std::ptr::null_mut(), wide_dest.as_ptr()) };
    if hr != 0 {
        let _ = fs::remove_dir_all(&dest);
        return Err(DiskWiseError::Win32(format!(
            "Windows SHSetKnownFolderPath 返回错误 0x{:08X}，原文件夹未受任何影响。",
            hr as u32
        )));
    }

    // Verify Windows actually switched to the new path before touching any old files!
    let verified = query_known_folder_path(&spec.guid).unwrap_or_default();
    if !verified.eq_ignore_ascii_case(&dest.to_string_lossy()) {
        return Err(DiskWiseError::Win32(
            "无法确认 Windows 壳层路径已生效，已保留原目录文件确保零数据丢失。".into(),
        ));
    }

    // Notify Explorer / Desktop shell immediately so icons refresh without relogin
    let wide_old = to_wide_nul(&source.to_string_lossy());
    unsafe {
        SHChangeNotify(
            SHCNE_UPDATEDIR as i32,
            SHCNF_PATHW,
            wide_old.as_ptr() as *const _,
            std::ptr::null(),
        );
        SHChangeNotify(
            SHCNE_UPDATEDIR as i32,
            SHCNF_PATHW,
            wide_dest.as_ptr() as *const _,
            std::ptr::null(),
        );
    }

    // 5. Best-effort cleanup of the old folder's contents now that Windows & new copy are verified
    on_progress(MigrationProgressEvent {
        operation: "migrate".into(),
        name: spec.label_zh.to_string(),
        phase: "cleaning_backup".into(),
        copied_bytes: stats.physical_bytes,
        total_bytes: stats.physical_bytes,
        speed_bytes_per_sec: 0,
        eta_secs: 0,
        paused: false,
    });
    clean_old_shell_folder_contents(&source);

    // Record history for transparency
    save_shell_move_record(&ShellFolderMoveRecord {
        folder_id: spec.id.to_string(),
        previous_path: current_path_str,
        new_path: dest.to_string_lossy().into_owned(),
        moved_at_utc: Utc::now(),
    });

    inspect_personal_folders_detailed()
        .into_iter()
        .find(|f| f.id == folder_id)
        .ok_or_else(|| DiskWiseError::Other("Failed to refresh personal folder status".into()))
}

/// Restores a relocated Windows Known Folder back to its default `%USERPROFILE%\<Folder>` location.
pub fn restore_personal_folder_default<F>(
    folder_id: &str,
    pause_flag: Arc<AtomicBool>,
    cancel_flag: Arc<AtomicBool>,
    on_progress: F,
) -> AppResult<PersonalFolderStatus>
where
    F: Fn(MigrationProgressEvent) + Send + Sync + 'static,
{
    let spec = find_spec(folder_id)?;
    let user_profile = expand_env_vars("%USERPROFILE%")
        .ok_or_else(|| DiskWiseError::InvalidPath("Cannot resolve %USERPROFILE%".into()))?;
    let default_target = format!("{}\\{}", user_profile, spec.default_subdir);
    move_personal_folder_native(folder_id, &default_target, pause_flag, cancel_flag, on_progress)
}

/// Removes contents inside the PREVIOUS shell folder recursively while strictly skipping
/// NTFS reparse points / junctions and preserving the empty stub directory itself.
fn clean_old_shell_folder_contents(old_dir: &Path) {
    clean_dir_children_no_junctions(old_dir, false);
}

fn clean_dir_children_no_junctions(dir: &Path, remove_self: bool) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut kept_any = false;
    for entry in entries.flatten() {
        let p = entry.path();
        if let Some(attrs) = crate::scanner::attributes::get_file_attributes(&p) {
            if crate::scanner::attributes::is_reparse_point(attrs) {
                kept_any = true;
                continue;
            }
            if crate::scanner::attributes::is_directory(attrs) {
                clean_dir_children_no_junctions(&p, true);
                if p.exists() {
                    kept_any = true;
                }
            } else if fs::remove_file(&p).is_err() {
                kept_any = true;
            }
        }
    }
    if remove_self && !kept_any {
        let _ = fs::remove_dir(dir);
    }
}

fn save_shell_move_record(rec: &ShellFolderMoveRecord) {
    let path = resolve_audit_log_dir().join("shell-folder-moves.json");
    let mut records: Vec<ShellFolderMoveRecord> = fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    records.insert(0, rec.clone());
    let _ = fs::create_dir_all(resolve_audit_log_dir());
    if let Ok(json) = serde_json::to_string_pretty(&records) {
        let _ = fs::write(path, json);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_shell_folder_blocks_drive_root_and_nesting() {
        let src = Path::new(r"C:\Users\Alice\Desktop");
        assert!(
            validate_shell_folder_destination(src, Path::new(r"D:\")).is_err(),
            "CRITICAL: must block moving Desktop to drive root D:\\"
        );
        assert!(
            validate_shell_folder_destination(src, Path::new(r"C:\Users\Alice\Desktop\Sub")).is_err()
        );
        assert!(
            validate_shell_folder_destination(src, Path::new(r"C:\Windows\Desktop")).is_err()
        );
        assert!(
            validate_shell_folder_destination(src, Path::new(r"D:\UserData\Desktop")).is_ok()
        );
    }
}
