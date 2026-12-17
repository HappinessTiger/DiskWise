use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{AppResult, DiskWiseError};
use crate::scanner::attributes::{
    get_file_attributes, is_directory, is_reparse_point, is_sparse_or_compressed,
    physical_file_size,
};
use crate::scanner::win32_walk::{enumerate_dir_entries, list_direct_children};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosisContext {
    pub original_path: String,
    pub redacted_path: String,
    pub name: String,
    pub is_directory: bool,
    pub physical_bytes: u64,
    pub file_count: Option<u64>,
    pub sample_children: Vec<String>,
    pub sample_nested: Vec<String>,
    pub top_extensions: Vec<String>,
    pub prompt_text: String,
}

/// Replaces Windows user profile paths and usernames with `<USER>` so privacy-sensitive
/// usernames are never sent to external LLM APIs.
pub fn redact_windows_username(path: &str) -> String {
    let mut result = path.to_string();
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let p_clean = profile.trim_end_matches('\\');
        if let Some(drive) = p_clean.get(..2) {
            let replacement = format!("{}\\Users\\<USER>", drive);
            result = replace_ci(&result, p_clean, &replacement);
        }
    }
    if let Ok(username) = std::env::var("USERNAME") {
        let u = username.trim();
        if u.len() >= 2 {
            let token = format!("\\{}\\", u);
            result = replace_ci(&result, &token, "\\<USER>\\");
        }
    }
    result
}

fn replace_ci(haystack: &str, needle: &str, replacement: &str) -> String {
    if needle.is_empty() {
        return haystack.to_string();
    }
    let h_lower = haystack.to_ascii_lowercase();
    let n_lower = needle.to_ascii_lowercase();
    let mut out = String::with_capacity(haystack.len());
    let mut last = 0usize;
    let mut search_from = 0usize;

    while let Some(pos) = h_lower[search_from..].find(&n_lower) {
        let abs_pos = search_from + pos;
        // Verify char boundaries on original string (safe when ASCII-case lengths match)
        if haystack.is_char_boundary(abs_pos) && haystack.is_char_boundary(abs_pos + needle.len()) {
            out.push_str(&haystack[last..abs_pos]);
            out.push_str(replacement);
            last = abs_pos + needle.len();
            search_from = last;
        } else {
            break;
        }
    }
    out.push_str(&haystack[last..]);
    out
}

/// Fast (< 20 ms), strictly read-only, metadata-only context collector for AI Smart Diagnose.
/// NEVER reads the contents of any user files — only collects redacted path, size, and sample
/// child filenames/extensions.
pub fn collect_diagnosis_context(
    target_path: &str,
    known_bytes: Option<u64>,
    known_files: Option<u64>,
    locale: &str,
) -> AppResult<DiagnosisContext> {
    let p = Path::new(target_path);
    let attrs = get_file_attributes(p)
        .ok_or_else(|| DiskWiseError::InvalidPath(format!("Path not found: {}", target_path)))?;

    let is_dir = is_directory(attrs);
    let name = p
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(target_path)
        .to_string();
    let redacted_path = redact_windows_username(target_path);

    let mut sample_children = Vec::new();
    let mut sample_nested = Vec::new();
    let mut ext_counts: HashMap<String, usize> = HashMap::new();
    let mut phys_bytes = known_bytes.unwrap_or(0);

    if is_dir && !is_reparse_point(attrs) {
        let dir_str = p.to_string_lossy().into_owned();
        let mut child_dirs: Vec<(String, String)> = Vec::new();
        let mut child_files: Vec<(String, u64)> = Vec::new();

        enumerate_dir_entries(
            &dir_str,
            |entry| {
                if is_directory(entry.attrs) {
                    if child_dirs.len() < 40 {
                        child_dirs.push((entry.name, entry.full_path));
                    }
                } else {
                    let ext = Path::new(&entry.name)
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    if !ext.is_empty() {
                        *ext_counts.entry(ext).or_insert(0) += 1;
                    }
                    if child_files.len() < 40 {
                        child_files.push((entry.name, entry.logical_size));
                    }
                }
            },
            || {},
        );

        child_files.sort_by_key(|(_, sz)| std::cmp::Reverse(*sz));

        for (dname, _) in child_dirs.iter().take(12) {
            sample_children.push(format!("[DIR] {}", dname));
        }
        for (fname, sz) in child_files.iter().take(10) {
            sample_children.push(format!("[FILE] {} ({})", fname, fmt_bytes_human(*sz)));
        }

        // Shallow peek into first 3 subdirectories (just filenames, < 5ms) for strong software identification
        for (dname, dpath) in child_dirs.iter().take(3) {
            let sub_children = list_direct_children(Path::new(dpath));
            let names: Vec<String> = sub_children
                .into_iter()
                .take(6)
                .map(|(n, _, a, _)| {
                    if is_directory(a) {
                        format!("{}/", n)
                    } else {
                        n
                    }
                })
                .collect();
            if !names.is_empty() {
                sample_nested.push(format!("{}\\ -> {}", dname, names.join(", ")));
            }
        }
    } else if !is_dir {
        if phys_bytes == 0 {
            if let Ok(meta) = std::fs::symlink_metadata(p) {
                phys_bytes = physical_file_size(target_path, meta.len(), attrs);
            }
        }
        if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
            ext_counts.insert(ext.to_ascii_lowercase(), 1);
        }
        // Peek sibling filenames in the parent folder (metadata only) to identify what app owns this file
        if let Some(parent) = p.parent() {
            let siblings: Vec<String> = list_direct_children(parent)
                .into_iter()
                .filter(|(n, _, _, _)| !n.eq_ignore_ascii_case(&name))
                .take(8)
                .map(|(n, _, a, _)| if is_directory(a) { format!("{}/", n) } else { n })
                .collect();
            if !siblings.is_empty() {
                sample_children.push(format!("Sibling items: {}", siblings.join(", ")));
            }
        }
        if is_sparse_or_compressed(attrs) {
            sample_nested.push("NTFS sparse/compressed attribute set".to_string());
        }
    }

    let mut ext_vec: Vec<(String, usize)> = ext_counts.into_iter().collect();
    ext_vec.sort_by_key(|(_, c)| std::cmp::Reverse(*c));
    let top_extensions: Vec<String> = ext_vec
        .into_iter()
        .take(8)
        .map(|(e, c)| format!(".{} ({})", e, c))
        .collect();

    let prompt_text = build_user_prompt(
        &redacted_path,
        &name,
        is_dir,
        phys_bytes,
        known_files,
        &sample_children,
        &sample_nested,
        &top_extensions,
        locale,
    );

    Ok(DiagnosisContext {
        original_path: target_path.to_string(),
        redacted_path,
        name,
        is_directory: is_dir,
        physical_bytes: phys_bytes,
        file_count: known_files,
        sample_children,
        sample_nested,
        top_extensions,
        prompt_text,
    })
}

#[allow(clippy::too_many_arguments)]
fn build_user_prompt(
    redacted_path: &str,
    name: &str,
    is_dir: bool,
    phys_bytes: u64,
    file_count: Option<u64>,
    sample_children: &[String],
    sample_nested: &[String],
    top_extensions: &[String],
    locale: &str,
) -> String {
    let is_en = locale == "en-US";
    let kind = if is_dir {
        if is_en { "Directory" } else { "目录" }
    } else if is_en {
        "File"
    } else {
        "文件"
    };
    let files_str = file_count
        .map(|c| c.to_string())
        .unwrap_or_else(|| "N/A".to_string());

    if is_en {
        format!(
            "Please diagnose this Windows disk item and advise whether it is safe to delete or relocate:\n\
             - Type: {kind}\n\
             - Name: {name}\n\
             - Path (username redacted): {redacted_path}\n\
             - Physical Size: {size}\n\
             - File Count: {files_str}\n\
             - Sample Items: {children}\n\
             - Sample Nested Structure: {nested}\n\
             - Top Extensions: {exts}\n",
            size = fmt_bytes_human(phys_bytes),
            children = if sample_children.is_empty() { "None".to_string() } else { sample_children.join("; ") },
            nested = if sample_nested.is_empty() { "None".to_string() } else { sample_nested.join(" | ") },
            exts = if top_extensions.is_empty() { "None".to_string() } else { top_extensions.join(", ") },
        )
    } else {
        format!(
            "请帮我诊断这个 Windows 磁盘上的对象是什么软件产生的、能不能删、删了有什么坑、最安全的处理步骤是什么：\n\
             - 类型：{kind}\n\
             - 名称：{name}\n\
             - 脱敏路径：{redacted_path}\n\
             - 实际占用体积：{size}\n\
             - 文件数：{files_str}\n\
             - 内部子项采样：{children}\n\
             - 二级目录结构采样：{nested}\n\
             - 常见文件后缀：{exts}\n",
            size = fmt_bytes_human(phys_bytes),
            children = if sample_children.is_empty() { "无".to_string() } else { sample_children.join("；") },
            nested = if sample_nested.is_empty() { "无".to_string() } else { sample_nested.join(" | ") },
            exts = if top_extensions.is_empty() { "无".to_string() } else { top_extensions.join("、") },
        )
    }
}

fn fmt_bytes_human(bytes: u64) -> String {
    const GIB: f64 = 1_073_741_824.0;
    const MIB: f64 = 1_048_576.0;
    const KIB: f64 = 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.2} GB", b / GIB)
    } else if b >= MIB {
        format!("{:.1} MB", b / MIB)
    } else if b >= KIB {
        format!("{:.1} KB", b / KIB)
    } else {
        format!("{} B", bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_redact_windows_username() {
        if let Ok(profile) = std::env::var("USERPROFILE") {
            let sample = format!("{}\\AppData\\Local\\Google\\Chrome", profile);
            let redacted = redact_windows_username(&sample);
            assert!(
                redacted.contains("\\Users\\<USER>\\"),
                "username should be redacted, got: {}",
                redacted
            );
        }
    }
}
