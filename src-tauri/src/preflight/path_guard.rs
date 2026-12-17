use std::path::Path;

use crate::error::{AppResult, DiskWiseError};
use crate::scanner::attributes::{get_file_attributes, is_reparse_point};

/// Subtrees where NEITHER the directory itself NOR any descendant path may ever be deleted.
const BLOCKED_SUBTREES: &[&str] = &[
    r"c:\windows\system32",
    r"c:\windows\syswow64",
    r"c:\windows\winsxs",
    r"c:\windows\boot",
    r"c:\windows\servicing",
    r"c:\windows\registration",
    r"c:\windows\assembly",
    r"c:\windows\inf",
    r"c:\program files\windowsapps",
    r"c:\system volume information",
    r"c:\$recycle.bin",
];

/// Exact directory roots that must never be deleted directly (even though specific known
/// cache subdirectories under them, like `C:\Windows\Temp` or `WXWork\upgrade`, may be safe).
const BLOCKED_EXACT_DIRS: &[&str] = &[
    r"c:\windows",
    r"c:\program files",
    r"c:\program files (x86)",
    r"c:\programdata",
    r"c:\users",
    r"c:\windows\softwaredistribution",
];

/// Protected root filenames on any drive that must never be touched by file deletion APIs.
const BLOCKED_SYSTEM_FILES: &[&str] = &[
    "pagefile.sys",
    "swapfile.sys",
    "hiberfil.sys",
    "bootmgr",
    "bootnxt",
    "ntldr",
    "bootsect.bak",
];

/// Normalizes a local Windows path into a clean lowercase canonical string without `..` traversal.
pub fn normalize_local_windows_path(path: &Path) -> AppResult<String> {
    let raw = path.to_string_lossy();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(DiskWiseError::InvalidPath("Empty path".into()));
    }

    // Strip extended prefix if present for uniform validation
    let stripped = trimmed.strip_prefix(r"\\?\").unwrap_or(trimmed);

    // Reject UNC network paths
    if stripped.starts_with(r"\\") || stripped.starts_with("//") {
        return Err(DiskWiseError::ProtectedPath(format!(
            "Network/UNC paths are not permitted: {}",
            trimmed
        )));
    }

    // Must begin with `<letter>:\` or `<letter>:/`
    let bytes = stripped.as_bytes();
    if bytes.len() < 3
        || !bytes[0].is_ascii_alphabetic()
        || bytes[1] != b':'
        || (bytes[2] != b'\\' && bytes[2] != b'/')
    {
        return Err(DiskWiseError::InvalidPath(format!(
            "Path must be an absolute local drive path: {}",
            trimmed
        )));
    }

    let replaced = stripped.replace('/', "\\");
    let mut parts: Vec<&str> = Vec::new();
    for seg in replaced[3..].split('\\') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err(DiskWiseError::ProtectedPath(format!(
                "Path traversal ('..') is strictly forbidden: {}",
                trimmed
            )));
        }
        parts.push(seg);
    }

    let drive = (bytes[0] as char).to_ascii_lowercase();
    if parts.is_empty() {
        Ok(format!("{}:\\", drive))
    } else {
        Ok(format!("{}:\\{}", drive, parts.join("\\").to_ascii_lowercase()))
    }
}

/// Unbypassable lowest-level guard invoked before EVERY file or directory deletion.
/// Guarantees DiskWise can never wipe a drive root, OS core directory, user personal folder,
/// chat data root, browser profile root, or follow an NTFS junction/symlink.
pub fn assert_safe_to_delete(path: &Path) -> AppResult<()> {
    let norm = normalize_local_windows_path(path)?;

    // 1. Block any drive root (e.g., `c:\`, `d:\`)
    if norm.len() <= 3 {
        return Err(DiskWiseError::ProtectedPath(format!(
            "Cannot delete drive root: {}",
            norm
        )));
    }

    // 2. Block exact OS / top-level container directories
    if BLOCKED_EXACT_DIRS.iter().any(|&b| norm == b) {
        return Err(DiskWiseError::ProtectedPath(format!(
            "Protected system container directory: {}",
            norm
        )));
    }

    // 3. Block critical OS subtrees completely
    for &sub in BLOCKED_SUBTREES {
        if norm == sub || norm.starts_with(&format!("{}\\", sub)) {
            return Err(DiskWiseError::ProtectedPath(format!(
                "Protected OS subtree: {}",
                norm
            )));
        }
    }

    // 4. Block root-level critical Windows paging/boot files
    if let Some(file_name) = Path::new(&norm).file_name().and_then(|n| n.to_str()) {
        let is_drive_root_child = norm.matches('\\').count() == 1;
        if is_drive_root_child && BLOCKED_SYSTEM_FILES.contains(&file_name) {
            return Err(DiskWiseError::ProtectedPath(format!(
                "Protected Windows kernel file: {}",
                norm
            )));
        }
    }

    // 5. Block current user's profile root and personal shell folders
    if let Ok(profile_raw) = std::env::var("USERPROFILE") {
        if let Ok(profile) = normalize_local_windows_path(Path::new(&profile_raw)) {
            // Exact protected user container roots
            let exact_user_roots = [
                profile.clone(),
                format!("{}\\appdata", profile),
                format!("{}\\appdata\\local", profile),
                format!("{}\\appdata\\roaming", profile),
                format!("{}\\appdata\\locallow", profile),
                format!("{}\\documents", profile),
                format!("{}\\documents\\wxwork", profile),
                format!("{}\\appdata\\local\\google\\chrome\\user data", profile),
                format!("{}\\appdata\\local\\google\\chrome\\user data\\default", profile),
                format!("{}\\appdata\\local\\microsoft\\edge\\user data", profile),
                format!("{}\\appdata\\local\\microsoft\\edge\\user data\\default", profile),
            ];
            if exact_user_roots.contains(&norm) {
                return Err(DiskWiseError::ProtectedPath(format!(
                    "Protected user profile or app root directory: {}",
                    norm
                )));
            }

            // Entire personal folders that must NEVER be deleted by DiskWise
            let blocked_user_subtrees = [
                format!("{}\\desktop", profile),
                format!("{}\\pictures", profile),
                format!("{}\\videos", profile),
                format!("{}\\music", profile),
                format!("{}\\favorites", profile),
                format!("{}\\contacts", profile),
                format!("{}\\documents\\wechat files", profile),
                format!("{}\\documents\\xwechat_files", profile),
                format!("{}\\documents\\tencent files", profile),
            ];
            for sub in &blocked_user_subtrees {
                if norm == *sub || norm.starts_with(&format!("{}\\", sub)) {
                    return Err(DiskWiseError::ProtectedPath(format!(
                        "Protected personal data subtree: {}",
                        norm
                    )));
                }
            }
        }
    }

    // 6. Block any browser `User Data\Default` root even for non-current user paths
    if norm.ends_with(r"\chrome\user data\default")
        || norm.ends_with(r"\edge\user data\default")
        || norm.ends_with(r"\chrome\user data")
        || norm.ends_with(r"\edge\user data")
    {
        return Err(DiskWiseError::ProtectedPath(format!(
            "Protected browser profile root: {}",
            norm
        )));
    }

    // 7. Never follow or delete across NTFS reparse points / junctions / symlinks
    if let Some(attrs) = get_file_attributes(path) {
        if is_reparse_point(attrs) {
            return Err(DiskWiseError::ProtectedPath(format!(
                "Refusing to touch NTFS reparse point / symlink / junction: {}",
                path.display()
            )));
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_blocks_system_redlines() {
        let forbidden = [
            r"C:\",
            r"D:\",
            r"C:\Windows",
            r"C:\Windows\System32",
            r"C:\Windows\System32\drivers\etc\hosts",
            r"C:\Windows\WinSxS",
            r"C:\Windows\WinSxS\amd64_something",
            r"C:\Windows\System32\DriverStore\FileRepository",
            r"C:\Program Files",
            r"C:\Program Files\WindowsApps\Foo",
            r"C:\Users",
            r"C:\pagefile.sys",
            r"C:\hiberfil.sys",
            r"C:\Windows\Temp\..\..\System32",
            r"\\server\share\file.txt",
            r"relative\path\temp",
        ];

        for p in forbidden {
            assert!(
                assert_safe_to_delete(Path::new(p)).is_err(),
                "Expected path to be BLOCKED: {}",
                p
            );
        }
    }

    #[test]
    fn test_blocks_user_personal_and_browser_roots() {
        let profile = std::env::var("USERPROFILE").unwrap_or_else(|_| r"C:\Users\TestUser".into());
        let forbidden = [
            profile.clone(),
            format!(r"{}\Desktop", profile),
            format!(r"{}\Desktop\important.docx", profile),
            format!(r"{}\Documents", profile),
            format!(r"{}\Documents\WeChat Files\wxid_123", profile),
            format!(r"{}\Documents\Tencent Files\123456", profile),
            format!(r"{}\Documents\WXWork", profile),
            format!(r"{}\Pictures\vacation.jpg", profile),
            format!(r"{}\AppData\Local\Google\Chrome\User Data\Default", profile),
            format!(r"{}\AppData\Local\Microsoft\Edge\User Data\Default", profile),
        ];

        for p in forbidden {
            assert!(
                assert_safe_to_delete(Path::new(&p)).is_err(),
                "Expected user path to be BLOCKED: {}",
                p
            );
        }
    }

    #[test]
    fn test_allows_legitimate_cache_paths() {
        let profile = std::env::var("USERPROFILE").unwrap_or_else(|_| r"C:\Users\TestUser".into());
        let allowed = [
            r"C:\Windows\Temp\foo.tmp".to_string(),
            format!(r"{}\AppData\Local\Temp\rocksdb.dll", profile),
            format!(r"{}\AppData\Local\Google\Chrome\User Data\Default\Cache\Cache_Data\f_0001", profile),
            format!(r"{}\Documents\WXWork\upgrade\pkg.exe", profile),
            format!(r"{}\Documents\WXWork\Global\Log\app.log", profile),
            format!(r"{}\AppData\Local\JetBrains\IntelliJIdea2025.3", profile),
        ];

        for p in allowed {
            assert!(
                assert_safe_to_delete(Path::new(&p)).is_ok(),
                "Expected cache path to be ALLOWED: {}",
                p
            );
        }
    }
}
