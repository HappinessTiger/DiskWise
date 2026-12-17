use std::collections::HashSet;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;

use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};

/// Captures a lowercase set of currently running Windows process names (both with and without `.exe`).
pub fn snapshot_running_processes() -> HashSet<String> {
    let mut set = HashSet::new();
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return set;
    }

    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;

    if unsafe { Process32FirstW(snapshot, &mut entry) } != 0 {
        loop {
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = OsString::from_wide(&entry.szExeFile[..len])
                .to_string_lossy()
                .to_ascii_lowercase();
            if !name.is_empty() {
                if let Some(stem) = name.strip_suffix(".exe") {
                    set.insert(stem.to_string());
                }
                set.insert(name);
            }

            if unsafe { Process32NextW(snapshot, &mut entry) } == 0 {
                break;
            }
        }
    }

    unsafe { CloseHandle(snapshot) };
    set
}

/// Returns the subset of `watch_list` process names that are currently running.
pub fn find_running_matches(running: &HashSet<String>, watch_list: &[String]) -> Vec<String> {
    watch_list
        .iter()
        .filter(|name| {
            let lower = name.to_ascii_lowercase();
            let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
            running.contains(&lower) || running.contains(stem)
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_snapshot_contains_current_process() {
        let running = snapshot_running_processes();
        assert!(!running.is_empty(), "process snapshot should not be empty");
    }

    #[test]
    fn test_find_running_matches_case_insensitive() {
        let mut set = HashSet::new();
        set.insert("idea64".to_string());
        set.insert("idea64.exe".to_string());
        let matches = find_running_matches(
            &set,
            &["IDEA64".to_string(), "chrome".to_string()],
        );
        assert_eq!(matches, vec!["IDEA64".to_string()]);
    }
}
