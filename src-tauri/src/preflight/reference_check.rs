use std::collections::HashSet;
use std::fs;
use std::path::Path;

use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegQueryValueExW, HKEY_LOCAL_MACHINE, REG_DWORD,
};

use crate::preflight::version_check::reg_open_read;

#[derive(Debug, Clone)]
pub struct WindowsUpgradeDiagnosis {
    pub reboot_pending: bool,
    pub setup_in_progress: bool,
    pub last_event_summary: Option<String>,
}

/// Checks Windows Update & Servicing registry keys + `ReportingEvents.log` to determine whether
/// `$WINDOWS.~BT` / `SoftwareDistribution` is actively waiting for a reboot vs historical failure.
pub fn diagnose_windows_upgrade_state() -> WindowsUpgradeDiagnosis {
    let wu_reboot = reg_open_read(
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired",
    );
    let cbs_reboot = reg_open_read(
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending",
    );

    let reboot_pending = wu_reboot.is_some() || cbs_reboot.is_some();
    if let Some(k) = wu_reboot {
        unsafe { RegCloseKey(k) };
    }
    if let Some(k) = cbs_reboot {
        unsafe { RegCloseKey(k) };
    }

    let setup_in_progress = read_dword(
        HKEY_LOCAL_MACHINE,
        r"SYSTEM\Setup",
        "SystemSetupInProgress",
    )
    .unwrap_or(0)
        != 0;

    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
    let log_path = Path::new(&windir)
        .join("SoftwareDistribution")
        .join("ReportingEvents.log");
    let last_event_summary = parse_reporting_events_tail(&log_path);

    WindowsUpgradeDiagnosis {
        reboot_pending,
        setup_in_progress,
        last_event_summary,
    }
}

fn read_dword(
    root: windows_sys::Win32::System::Registry::HKEY,
    subkey: &str,
    value_name: &str,
) -> Option<u32> {
    let key = reg_open_read(root, subkey)?;
    let wide_name: Vec<u16> = std::ffi::OsStr::new(value_name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut reg_type: u32 = 0;
    let mut val: u32 = 0;
    let mut len: u32 = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegQueryValueExW(
            key,
            wide_name.as_ptr(),
            std::ptr::null_mut(),
            &mut reg_type,
            &mut val as *mut u32 as *mut u8,
            &mut len,
        )
    };
    unsafe { RegCloseKey(key) };
    if status == 0 && reg_type == REG_DWORD {
        Some(val)
    } else {
        None
    }
}

use std::os::windows::ffi::OsStrExt;

/// Reads recent lines from `ReportingEvents.log` to spot failed feature upgrades / rollbacks.
pub fn parse_reporting_events_tail(log_path: &Path) -> Option<String> {
    let content = fs::read_to_string(log_path).ok()?;
    for line in content.lines().rev().take(60) {
        let lower = line.to_ascii_lowercase();
        if lower.contains("failure") && lower.contains("install") {
            return Some("failed_install".to_string());
        }
        if lower.contains("reboot") && lower.contains("pending") {
            return Some("reboot_pending".to_string());
        }
    }
    None
}

/// Parses VS Code's `extensions.json` and returns a lowercase set of actively referenced folder names.
pub fn parse_vscode_referenced_extensions(extensions_json_path: &Path) -> Option<HashSet<String>> {
    let raw = fs::read_to_string(extensions_json_path).ok()?;
    let parsed: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let arr = parsed.as_array()?;

    let mut referenced = HashSet::new();
    for item in arr {
        if let Some(rel) = item.get("relativeLocation").and_then(|v| v.as_str()) {
            referenced.insert(rel.to_ascii_lowercase());
        }
        if let Some(loc_path) = item
            .get("location")
            .and_then(|l| l.get("path"))
            .and_then(|v| v.as_str())
        {
            if let Some(name) = Path::new(loc_path).file_name().and_then(|n| n.to_str()) {
                referenced.insert(name.to_ascii_lowercase());
            }
        }
    }
    Some(referenced)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_vscode_extensions_json() {
        let dir = tempfile::tempdir().unwrap();
        let json_path = dir.path().join("extensions.json");
        fs::write(
            &json_path,
            r#"[
              {
                "identifier": { "id": "vue.volar" },
                "relativeLocation": "vue.volar-2.2.0",
                "location": { "path": "/c:/Users/dev/.vscode/extensions/vue.volar-2.2.0" }
              },
              {
                "identifier": { "id": "rust-lang.rust-analyzer" },
                "relativeLocation": ".active-dot-ext"
              }
            ]"#,
        )
        .unwrap();

        let refs = parse_vscode_referenced_extensions(&json_path).unwrap();
        assert!(refs.contains("vue.volar-2.2.0"));
        assert!(refs.contains(".active-dot-ext"));
        assert!(!refs.contains(".orphan-old-ext"));
    }
}
