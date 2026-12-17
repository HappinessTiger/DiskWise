use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use crate::error::{AppResult, DiskWiseError};
use crate::scanner::attributes::to_wide_nul;
use crate::scanner::types::DriveInfo;

const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOVABLE: u32 = 2;

/// Checks whether the current process is running with Administrator elevation.
pub fn is_elevated() -> bool {
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut ret_len: u32 = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut _ as *mut _,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        );
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

pub fn system_drive_letter() -> String {
    std::env::var("SystemDrive")
        .unwrap_or_else(|_| "C:".to_string())
        .trim_end_matches(['\\', ':'])
        .to_ascii_uppercase()
}

/// Returns capacity and metadata for a specific drive root (e.g., `C:\`).
pub fn query_drive_info(root_path: &str) -> AppResult<DriveInfo> {
    let normalized = normalize_drive_root(root_path);
    let wide = to_wide_nul(&normalized);

    let mut free_avail: u64 = 0;
    let mut total_bytes: u64 = 0;
    let mut total_free: u64 = 0;

    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free_avail,
            &mut total_bytes,
            &mut total_free,
        )
    };
    if ok == 0 {
        return Err(DiskWiseError::Win32(format!(
            "GetDiskFreeSpaceExW failed for {}",
            normalized
        )));
    }

    let mut vol_name = [0u16; 261];
    let mut fs_name = [0u16; 261];
    let mut serial: u32 = 0;
    let mut max_comp: u32 = 0;
    let mut flags: u32 = 0;

    let vol_ok = unsafe {
        GetVolumeInformationW(
            wide.as_ptr(),
            vol_name.as_mut_ptr(),
            vol_name.len() as u32,
            &mut serial,
            &mut max_comp,
            &mut flags,
            fs_name.as_mut_ptr(),
            fs_name.len() as u32,
        )
    };

    let (label, file_system) = if vol_ok != 0 {
        (wide_z_to_string(&vol_name), wide_z_to_string(&fs_name))
    } else {
        (String::new(), "Unknown".to_string())
    };

    let letter = normalized.chars().next().unwrap_or('C').to_ascii_uppercase().to_string();
    let sys_letter = system_drive_letter();

    Ok(DriveInfo {
        is_system_drive: letter == sys_letter,
        letter,
        root_path: normalized,
        label,
        file_system,
        total_bytes,
        free_bytes: total_free,
        used_bytes: total_bytes.saturating_sub(total_free),
    })
}

/// Lists all available fixed and removable drives on Windows, sorted with the system drive first.
pub fn list_drives() -> Vec<DriveInfo> {
    let mask = unsafe { GetLogicalDrives() };
    let mut drives = Vec::new();
    for i in 0..26u32 {
        if (mask & (1 << i)) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root = format!("{}:\\", letter);
        let wide = to_wide_nul(&root);
        let dtype = unsafe { GetDriveTypeW(wide.as_ptr()) };
        if dtype != DRIVE_FIXED && dtype != DRIVE_REMOVABLE {
            continue;
        }
        if let Ok(info) = query_drive_info(&root) {
            if info.total_bytes > 0 {
                drives.push(info);
            }
        }
    }

    drives.sort_by(|a, b| {
        b.is_system_drive
            .cmp(&a.is_system_drive)
            .then_with(|| a.letter.cmp(&b.letter))
    });
    drives
}

pub fn normalize_drive_root(input: &str) -> String {
    let trimmed = input.trim();
    if let Some(first) = trimmed.chars().next() {
        if first.is_ascii_alphabetic() {
            return format!("{}:\\", first.to_ascii_uppercase());
        }
    }
    "C:\\".to_string()
}

fn wide_z_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    OsString::from_wide(&buf[..len])
        .to_string_lossy()
        .into_owned()
}
