use std::path::{Path, PathBuf};

use crate::scanner::attributes::{get_file_attributes, is_directory, is_reparse_point};
use crate::scanner::win32_walk::list_direct_children;

/// Expands Windows `%ENV_VAR%` placeholders inside a rule target path.
/// Also supports DiskWise's `%TARGETDRIVE%` token (resolves to the currently scanned drive, e.g. `D:`).
pub fn expand_env_vars(template: &str) -> Option<String> {
    expand_env_vars_for_drive(template, "C:\\")
}

pub fn expand_env_vars_for_drive(template: &str, target_root: &str) -> Option<String> {
    let target_drive = target_root
        .chars()
        .next()
        .filter(|c| c.is_ascii_alphabetic())
        .map(|c| format!("{}:", c.to_ascii_uppercase()))
        .unwrap_or_else(|| "C:".to_string());

    let mut out = String::with_capacity(template.len() + 32);
    let chars: Vec<char> = template.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        if chars[i] == '%' {
            if let Some(end_rel) = chars[i + 1..].iter().position(|&c| c == '%') {
                let var_name: String = chars[i + 1..i + 1 + end_rel].iter().collect();
                let resolved = if var_name.eq_ignore_ascii_case("TARGETDRIVE") {
                    target_drive.clone()
                } else {
                    resolve_windows_var(&var_name)?
                };
                out.push_str(&resolved);
                i += end_rel + 2;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }

    Some(out)
}

fn resolve_windows_var(name: &str) -> Option<String> {
    let upper = name.to_ascii_uppercase();
    if let Ok(val) = std::env::var(&upper).or_else(|_| std::env::var(name)) {
        if !val.trim().is_empty() {
            return Some(val.trim_end_matches('\\').to_string());
        }
    }

    match upper.as_str() {
        "SYSTEMDRIVE" => Some("C:".to_string()),
        "WINDIR" => Some(r"C:\Windows".to_string()),
        "PROGRAMDATA" => Some(r"C:\ProgramData".to_string()),
        "PROGRAMFILES" => Some(r"C:\Program Files".to_string()),
        "PROGRAMFILES(X86)" => Some(r"C:\Program Files (x86)".to_string()),
        _ => None,
    }
}

/// Expands wildcard path templates such as `%LOCALAPPDATA%\*-updater` or
/// `%LOCALAPPDATA%\Google\Chrome\User Data\*\Cache\Cache_Data` safely without crossing reparse points.
pub fn expand_glob_path(expanded_template: &str, expect_dir: bool) -> Vec<PathBuf> {
    let normalized = expanded_template.replace('/', "\\");
    if !normalized.contains('*') {
        let p = PathBuf::from(&normalized);
        if let Some(attrs) = get_file_attributes(&p) {
            if !is_reparse_point(attrs) && is_directory(attrs) == expect_dir {
                return vec![p];
            }
        }
        return Vec::new();
    }

    // Split drive prefix (`C:`) from segments
    let Some(colon_idx) = normalized.find(':') else {
        return Vec::new();
    };
    let root = format!("{}\\", &normalized[..=colon_idx]);
    let rest = normalized[colon_idx + 1..].trim_start_matches('\\');
    let segments: Vec<&str> = rest.split('\\').filter(|s| !s.is_empty()).collect();

    let mut current: Vec<PathBuf> = vec![PathBuf::from(root)];

    for (seg_idx, seg) in segments.iter().enumerate() {
        let is_last = seg_idx + 1 == segments.len();
        let mut next: Vec<PathBuf> = Vec::new();

        for base in &current {
            if !seg.contains('*') {
                let candidate = base.join(seg);
                if let Some(attrs) = get_file_attributes(&candidate) {
                    if is_reparse_point(attrs) {
                        continue;
                    }
                    if is_last {
                        if is_directory(attrs) == expect_dir {
                            next.push(candidate);
                        }
                    } else if is_directory(attrs) {
                        next.push(candidate);
                    }
                }
            } else {
                for (name, full_path, attrs, _) in list_direct_children(base) {
                    if is_reparse_point(attrs) {
                        continue;
                    }
                    if !wildcard_match_ci(seg, &name) {
                        continue;
                    }
                    if is_last {
                        if is_directory(attrs) == expect_dir {
                            next.push(PathBuf::from(full_path));
                        }
                    } else if is_directory(attrs) {
                        next.push(PathBuf::from(full_path));
                    }
                }
            }
        }

        current = next;
        if current.is_empty() {
            break;
        }
    }

    current
}

/// Case-insensitive `*` wildcard matching for Windows filename/folder segments.
pub fn wildcard_match_ci(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_ascii_lowercase().chars().collect();
    let t: Vec<char> = text.to_ascii_lowercase().chars().collect();

    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_idx: Option<usize> = None;
    let mut match_idx: usize = 0;

    while ti < t.len() {
        if pi < p.len() && (p[pi] == t[ti] || p[pi] == '?') {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_idx = Some(pi);
            match_idx = ti;
            pi += 1;
        } else if let Some(s) = star_idx {
            pi = s + 1;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }

    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }

    pi == p.len()
}

/// Checks whether a resolved path belongs to the target volume drive letter (e.g. `C:\`).
pub fn matches_target_drive(path: &Path, target_root: &str) -> bool {
    let target_letter = target_root
        .chars()
        .next()
        .map(|c| c.to_ascii_uppercase());
    let path_letter = path
        .to_string_lossy()
        .chars()
        .next()
        .map(|c| c.to_ascii_uppercase());
    target_letter == path_letter
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_wildcard_match_ci() {
        assert!(wildcard_match_ci("*-updater", "apifox-updater"));
        assert!(wildcard_match_ci("*-updater", "Antigravity-UPDATER"));
        assert!(!wildcard_match_ci("*-updater", "updater-old"));
        assert!(wildcard_match_ci("*", "Profile 1"));
    }

    #[test]
    fn test_expand_env_vars() {
        let res = expand_env_vars(r"%SYSTEMDRIVE%\Windows\Temp").unwrap();
        assert!(res.to_ascii_lowercase().ends_with(r":\windows\temp"));
    }
}
