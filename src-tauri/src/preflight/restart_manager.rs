use std::collections::HashMap;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::Path;

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::ERROR_MORE_DATA;
use windows_sys::Win32::System::RestartManager::{
    RmEndSession, RmGetList, RmRegisterResources, RmStartSession, CCH_RM_SESSION_KEY,
    RM_PROCESS_INFO,
};

use crate::scanner::attributes::{is_directory, is_reparse_point, to_wide_nul};
use crate::scanner::win32_walk::enumerate_dir_entries;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LockingProcessInfo {
    pub pid: u32,
    pub app_name: String,
    pub service_name: String,
}

impl LockingProcessInfo {
    pub fn display_label(&self) -> String {
        if !self.app_name.is_empty() {
            format!("{} (PID {})", self.app_name, self.pid)
        } else if !self.service_name.is_empty() {
            format!("{} (PID {})", self.service_name, self.pid)
        } else {
            format!("PID {}", self.pid)
        }
    }
}

struct RmSessionGuard(u32);
impl Drop for RmSessionGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = RmEndSession(self.0);
        }
    }
}

/// Queries the Windows Restart Manager API to discover which running processes hold open handles
/// to any of the given file paths. Strictly read-only — never kills processes automatically.
pub fn find_locking_processes_for_files(paths: &[&Path]) -> Vec<LockingProcessInfo> {
    if paths.is_empty() {
        return Vec::new();
    }

    let mut session_handle: u32 = 0;
    let mut session_key = [0u16; (CCH_RM_SESSION_KEY as usize) + 1];

    let start_res = unsafe { RmStartSession(&mut session_handle, 0, session_key.as_mut_ptr()) };
    if start_res != 0 {
        return Vec::new();
    }
    let _guard = RmSessionGuard(session_handle);

    let wide_storage: Vec<Vec<u16>> = paths
        .iter()
        .take(64)
        .map(|p| to_wide_nul(&p.to_string_lossy()))
        .collect();
    let ptrs: Vec<*const u16> = wide_storage.iter().map(|w| w.as_ptr()).collect();

    let reg_res = unsafe {
        RmRegisterResources(
            session_handle,
            ptrs.len() as u32,
            ptrs.as_ptr(),
            0,
            std::ptr::null(),
            0,
            std::ptr::null(),
        )
    };
    if reg_res != 0 {
        return Vec::new();
    }

    let mut needed: u32 = 0;
    let mut count: u32 = 0;
    let mut reboot_reasons: u32 = 0;

    let first_res = unsafe {
        RmGetList(
            session_handle,
            &mut needed,
            &mut count,
            std::ptr::null_mut(),
            &mut reboot_reasons,
        )
    };
    if (first_res != 0 && first_res != ERROR_MORE_DATA) || needed == 0 {
        return Vec::new();
    }

    let mut infos: Vec<RM_PROCESS_INFO> = vec![unsafe { std::mem::zeroed() }; needed as usize];
    count = needed;
    let second_res = unsafe {
        RmGetList(
            session_handle,
            &mut needed,
            &mut count,
            infos.as_mut_ptr(),
            &mut reboot_reasons,
        )
    };
    if second_res != 0 && second_res != ERROR_MORE_DATA {
        return Vec::new();
    }

    let mut by_pid: HashMap<u32, LockingProcessInfo> = HashMap::new();
    let self_pid = std::process::id();

    for info in infos.iter().take(count as usize) {
        let pid = info.Process.dwProcessId;
        if pid == 0 || pid == self_pid {
            continue;
        }
        let app_name = wide_buf_to_string(&info.strAppName);
        let service_name = wide_buf_to_string(&info.strServiceShortName);
        by_pid.entry(pid).or_insert(LockingProcessInfo {
            pid,
            app_name,
            service_name,
        });
    }

    let mut list: Vec<LockingProcessInfo> = by_pid.into_values().collect();
    list.sort_by_key(|p| p.pid);
    list
}

/// Inspects a directory (bounded depth, never crossing reparse points) for common lock files,
/// databases, and executables/DLLs to identify running applications actively using the folder.
pub fn find_locking_processes_for_dir(dir: &Path) -> Vec<LockingProcessInfo> {
    if dir.is_file() {
        return find_locking_processes_for_files(&[dir]);
    }
    if !dir.is_dir() {
        return Vec::new();
    }

    let mut candidate_paths: Vec<std::path::PathBuf> = Vec::new();
    let mut stack: Vec<(String, usize)> = vec![(dir.to_string_lossy().into_owned(), 0)];

    while let Some((current, depth)) = stack.pop() {
        if candidate_paths.len() >= 48 {
            break;
        }
        enumerate_dir_entries(
            &current,
            |entry| {
                if candidate_paths.len() >= 48 || is_reparse_point(entry.attrs) {
                    return;
                }
                if is_directory(entry.attrs) {
                    if depth < 4 {
                        stack.push((entry.full_path, depth + 1));
                    }
                } else if is_likely_locked_probe_file(&entry.name) {
                    candidate_paths.push(std::path::PathBuf::from(entry.full_path));
                }
            },
            || {},
        );
    }

    let refs: Vec<&Path> = candidate_paths.iter().map(|p| p.as_path()).collect();
    find_locking_processes_for_files(&refs)
}

fn is_likely_locked_probe_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "lock" | ".lock" | "lockfile" | "singletonlock" | "parent.lock" | "db.lck"
    ) || lower.ends_with(".db")
        || lower.ends_with(".sqlite")
        || lower.ends_with(".sqlite3")
        || lower.ends_with(".db-wal")
        || lower.ends_with(".ldb")
        || lower.ends_with(".log")
        || lower.ends_with(".dll")
        || lower.ends_with(".exe")
}

fn wide_buf_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    OsString::from_wide(&buf[..len])
        .to_string_lossy()
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn test_restart_manager_handles_unlocked_temp_file_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("unlocked.txt");
        fs::write(&file, b"hello").unwrap();

        let lockers = find_locking_processes_for_files(&[file.as_path()]);
        assert!(lockers.is_empty());
    }
}
