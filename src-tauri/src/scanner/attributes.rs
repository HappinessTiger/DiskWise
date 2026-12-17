use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows_sys::Win32::Storage::FileSystem::{
    GetCompressedFileSizeW, GetFileAttributesW, FILE_ATTRIBUTE_COMPRESSED,
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
    FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SPARSE_FILE,
    INVALID_FILE_ATTRIBUTES, INVALID_FILE_SIZE,
};

/// Difference between Windows FILETIME epoch (1601-01-01) and Unix epoch (1970-01-01) in seconds.
const WINDOWS_TO_UNIX_EPOCH_SECS: i64 = 11_644_473_600;

#[inline]
pub fn is_directory(attrs: u32) -> bool {
    (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0
}

#[inline]
pub fn is_reparse_point(attrs: u32) -> bool {
    (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0
}

/// Detects OneDrive / iCloud Files On-Demand cloud-only placeholders.
/// Opening these files would trigger automatic hydration/download, so DiskWise
/// NEVER opens them and reports 0 local physical bytes.
#[inline]
pub fn is_cloud_placeholder(attrs: u32) -> bool {
    (attrs
        & (FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
            | FILE_ATTRIBUTE_RECALL_ON_OPEN
            | FILE_ATTRIBUTE_OFFLINE))
        != 0
}

#[inline]
pub fn is_sparse_or_compressed(attrs: u32) -> bool {
    (attrs & (FILE_ATTRIBUTE_SPARSE_FILE | FILE_ATTRIBUTE_COMPRESSED)) != 0
}

/// Converts a Path/str to a null-terminated UTF-16 vector, automatically adding the `\\?\`
/// extended-length prefix when needed to bypass the legacy 260-character MAX_PATH limit.
pub fn to_wide_nul(path: &str) -> Vec<u16> {
    let extended = to_extended_path(path);
    OsStr::new(&extended)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

pub fn to_extended_path(path: &str) -> String {
    if path.starts_with(r"\\?\") || path.starts_with(r"\\.\") {
        return path.to_string();
    }
    if path.len() >= 240 {
        if let Some(rest) = path.strip_prefix(r"\\") {
            format!(r"\\?\UNC\{}", rest)
        } else {
            format!(r"\\?\{}", path)
        }
    } else {
        path.to_string()
    }
}

/// Computes the physical on-disk bytes for a file without triggering cloud hydration.
/// - Cloud placeholders -> 0 B local physical footprint
/// - Sparse / NTFS-compressed files (or large virtual disks) -> Win32 `GetCompressedFileSizeW`
/// - Regular files -> logical size from `WIN32_FIND_DATAW` (zero extra syscalls)
pub fn physical_file_size(full_path: &str, logical_size: u64, attrs: u32) -> u64 {
    if is_cloud_placeholder(attrs) {
        return 0;
    }

    if is_sparse_or_compressed(attrs) {
        let wide = to_wide_nul(full_path);
        let mut high: u32 = 0;
        let low = unsafe { GetCompressedFileSizeW(wide.as_ptr(), &mut high) };
        if low != INVALID_FILE_SIZE || unsafe { windows_sys::Win32::Foundation::GetLastError() } == 0
        {
            return ((high as u64) << 32) | (low as u64);
        }
    }

    logical_size
}

/// Queries Win32 attributes for an existing path without following reparse points.
pub fn get_file_attributes(path: &Path) -> Option<u32> {
    let s = path.to_string_lossy();
    let wide = to_wide_nul(&s);
    let attrs = unsafe { GetFileAttributesW(wide.as_ptr()) };
    if attrs == INVALID_FILE_ATTRIBUTES {
        None
    } else {
        Some(attrs)
    }
}

/// Converts a Win32 FILETIME pair (dwLowDateTime, dwHighDateTime) to Unix epoch seconds.
#[inline]
pub fn filetime_to_unix_secs(low: u32, high: u32) -> i64 {
    let ticks_100ns = ((high as u64) << 32) | (low as u64);
    let secs_since_1601 = (ticks_100ns / 10_000_000) as i64;
    secs_since_1601 - WINDOWS_TO_UNIX_EPOCH_SECS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_attribute_helpers() {
        assert!(is_reparse_point(FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY));
        assert!(!is_reparse_point(FILE_ATTRIBUTE_DIRECTORY));

        assert!(is_cloud_placeholder(FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS));
        assert!(is_cloud_placeholder(FILE_ATTRIBUTE_RECALL_ON_OPEN));
        assert!(is_cloud_placeholder(FILE_ATTRIBUTE_OFFLINE));
        assert!(!is_cloud_placeholder(FILE_ATTRIBUTE_SPARSE_FILE));

        assert!(is_sparse_or_compressed(FILE_ATTRIBUTE_SPARSE_FILE));
        assert!(is_sparse_or_compressed(FILE_ATTRIBUTE_COMPRESSED));
    }

    #[test]
    fn test_cloud_placeholder_returns_zero_physical_bytes() {
        let size = physical_file_size(
            r"C:\NonExistent\CloudOnly.mp4",
            5_000_000_000,
            FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
        );
        assert_eq!(size, 0);
    }

    #[test]
    fn test_extended_path_for_long_paths() {
        let short = r"C:\Temp\foo.txt";
        assert_eq!(to_extended_path(short), short);

        let long = format!(r"C:\{}", "a".repeat(260));
        assert!(to_extended_path(&long).starts_with(r"\\?\C:\"));
    }
}
