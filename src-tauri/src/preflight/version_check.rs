use std::cmp::Ordering;
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};

use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE,
    KEY_READ, REG_SZ,
};

#[derive(Debug, Clone)]
pub struct GpuDriverInfo {
    pub description: String,
    pub raw_version: String,
    /// Human-readable marketing version (e.g. NVIDIA `32.0.15.6636` -> `566.36`).
    pub marketing_version: String,
}

/// Reads installed Display Adapter driver versions from the Windows Registry without WMI overhead.
pub fn query_installed_gpu_drivers() -> Vec<GpuDriverInfo> {
    let mut results = Vec::new();
    let class_path = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    let Some(root_key) = reg_open_read(HKEY_LOCAL_MACHINE, class_path) else {
        return results;
    };

    let mut index: u32 = 0;
    loop {
        let mut name_buf = [0u16; 128];
        let mut name_len = name_buf.len() as u32;
        let status = unsafe {
            RegEnumKeyExW(
                root_key,
                index,
                name_buf.as_mut_ptr(),
                &mut name_len,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if status != 0 {
            break;
        }
        index += 1;

        let sub_name = OsString::from_wide(&name_buf[..name_len as usize])
            .to_string_lossy()
            .into_owned();
        if sub_name.len() != 4 || !sub_name.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }

        let full_sub = format!("{}\\{}", class_path, sub_name);
        if let Some(sub_key) = reg_open_read(HKEY_LOCAL_MACHINE, &full_sub) {
            let desc = reg_read_string(sub_key, "DriverDesc").unwrap_or_default();
            let raw_ver = reg_read_string(sub_key, "DriverVersion").unwrap_or_default();
            unsafe { RegCloseKey(sub_key) };

            if !desc.is_empty() && !raw_ver.is_empty() {
                let marketing = if desc.to_ascii_lowercase().contains("nvidia") {
                    convert_nvidia_win_version(&raw_ver).unwrap_or_else(|| raw_ver.clone())
                } else {
                    raw_ver.clone()
                };
                results.push(GpuDriverInfo {
                    description: desc,
                    raw_version: raw_ver,
                    marketing_version: marketing,
                });
            }
        }
    }

    unsafe { RegCloseKey(root_key) };
    results
}

/// Converts Windows NVIDIA `DriverVersion` like `32.0.15.6636` into NVIDIA marketing version `566.36`.
pub fn convert_nvidia_win_version(raw: &str) -> Option<String> {
    let parts: Vec<&str> = raw.split('.').collect();
    if parts.len() != 4 {
        return None;
    }
    let third = parts[2];
    let fourth = parts[3];
    if third.is_empty() || fourth.len() < 4 {
        return None;
    }
    let last_of_third = third.chars().last()?;
    let major = format!("{}{}", last_of_third, &fourth[..2]);
    let minor = &fourth[2..4];
    Some(format!("{}.{}", major, minor))
}

/// Extracts a dotted version token like `566.36` or `572.16` from a filename or folder name.
pub fn extract_version_token(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            let mut dot_count = 0;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                if bytes[i] == b'.' {
                    dot_count += 1;
                }
                i += 1;
            }
            let token = text[start..i].trim_matches('.');
            if dot_count >= 1 {
                let segs: Vec<&str> = token.split('.').collect();
                if segs.len() >= 2
                    && segs[0].len() == 3
                    && segs[1].len() == 2
                    && segs.iter().all(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
                {
                    return Some(format!("{}.{}", segs[0], segs[1]));
                }
            }
        } else {
            i += 1;
        }
    }
    None
}

pub fn compare_dotted_versions(a: &str, b: &str) -> Ordering {
    let pa: Vec<u32> = a.split('.').filter_map(|s| s.parse().ok()).collect();
    let pb: Vec<u32> = b.split('.').filter_map(|s| s.parse().ok()).collect();
    let max_len = pa.len().max(pb.len());
    for i in 0..max_len {
        let va = *pa.get(i).unwrap_or(&0);
        let vb = *pb.get(i).unwrap_or(&0);
        match va.cmp(&vb) {
            Ordering::Equal => continue,
            ord => return ord,
        }
    }
    Ordering::Equal
}

pub(crate) fn reg_open_read(root: HKEY, subkey: &str) -> Option<HKEY> {
    let wide: Vec<u16> = std::ffi::OsStr::new(subkey)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut key: HKEY = std::ptr::null_mut();
    let status = unsafe { RegOpenKeyExW(root, wide.as_ptr(), 0, KEY_READ, &mut key) };
    if status == 0 {
        Some(key)
    } else {
        None
    }
}

pub(crate) fn reg_read_string(key: HKEY, value_name: &str) -> Option<String> {
    let wide_name: Vec<u16> = std::ffi::OsStr::new(value_name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut reg_type: u32 = 0;
    let mut byte_len: u32 = 0;
    let status = unsafe {
        RegQueryValueExW(
            key,
            wide_name.as_ptr(),
            std::ptr::null_mut(),
            &mut reg_type,
            std::ptr::null_mut(),
            &mut byte_len,
        )
    };
    if status != 0 || reg_type != REG_SZ || byte_len == 0 {
        return None;
    }

    let mut buf = vec![0u16; (byte_len as usize / 2) + 1];
    let status2 = unsafe {
        RegQueryValueExW(
            key,
            wide_name.as_ptr(),
            std::ptr::null_mut(),
            &mut reg_type,
            buf.as_mut_ptr() as *mut u8,
            &mut byte_len,
        )
    };
    if status2 != 0 {
        return None;
    }

    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(OsString::from_wide(&buf[..len]).to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_nvidia_version_conversion() {
        assert_eq!(
            convert_nvidia_win_version("32.0.15.6636").as_deref(),
            Some("566.36")
        );
        assert_eq!(
            convert_nvidia_win_version("31.0.15.5186").as_deref(),
            Some("551.86")
        );
    }

    #[test]
    fn test_version_extraction_and_comparison() {
        assert_eq!(
            extract_version_token("566.36-desktop-win10-win11-64bit.exe").as_deref(),
            Some("566.36")
        );
        assert_eq!(
            compare_dotted_versions("572.16", "566.36"),
            Ordering::Greater
        );
        assert_eq!(
            compare_dotted_versions("566.36", "566.36"),
            Ordering::Equal
        );
        assert_eq!(
            compare_dotted_versions("560.94", "566.36"),
            Ordering::Less
        );
    }
}
