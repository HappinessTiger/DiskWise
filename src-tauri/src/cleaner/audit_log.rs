use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::AppResult;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeleteMode {
    Permanent,
    RecycleBin,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleCleanupOutcome {
    pub rule_id: String,
    pub rule_name_zh: String,
    pub rule_name_en: String,
    pub deleted_files: u64,
    pub deleted_dirs: u64,
    pub freed_bytes: u64,
    pub skipped_hot_files: u64,
    pub skipped_locked_files: u64,
    pub skipped_reparse_points: u64,
    #[serde(default)]
    pub locking_processes: Vec<String>,
    pub blocked_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupAuditReport {
    pub report_id: String,
    pub timestamp_utc: DateTime<Utc>,
    pub target_root: String,
    pub mode: DeleteMode,
    pub before_free_bytes: u64,
    pub after_free_bytes: u64,
    pub volume_delta_bytes: i64,
    pub total_freed_bytes: u64,
    pub total_deleted_files: u64,
    pub total_skipped_hot: u64,
    pub total_skipped_locked: u64,
    pub total_skipped_reparse: u64,
    pub duration_ms: u64,
    pub items: Vec<RuleCleanupOutcome>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditLogMeta {
    pub report_id: String,
    pub timestamp_utc: DateTime<Utc>,
    pub target_root: String,
    pub mode: DeleteMode,
    pub total_freed_bytes: u64,
    pub total_deleted_files: u64,
    pub rule_count: usize,
    pub file_path: String,
}

/// Resolves the directory where DiskWise stores JSON audit reports.
/// In portable mode (when `portable.flag` sits beside the executable), logs stay alongside the app
/// so it leaves zero traces on C: drive. Otherwise uses `%LOCALAPPDATA%\DiskWise\logs`.
pub fn resolve_audit_log_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir.join("portable.flag").exists() {
                return dir.join("diskwise-logs");
            }
        }
    }

    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        return PathBuf::from(local).join("DiskWise").join("logs");
    }

    std::env::temp_dir().join("DiskWise").join("logs")
}

pub fn save_audit_report(report: &CleanupAuditReport) -> AppResult<PathBuf> {
    let dir = resolve_audit_log_dir();
    fs::create_dir_all(&dir)?;
    let filename = format!(
        "cleanup-{}-{}.json",
        report.timestamp_utc.format("%Y%m%d-%H%M%S"),
        &report.report_id[..8.min(report.report_id.len())]
    );
    let path = dir.join(filename);
    let json = serde_json::to_string_pretty(report)?;
    fs::write(&path, json)?;
    Ok(path)
}

pub fn list_audit_reports() -> AppResult<Vec<AuditLogMeta>> {
    let dir = resolve_audit_log_dir();
    if !dir.exists() {
        return Ok(Vec::new());
    }

    let mut metas = Vec::new();
    for entry in fs::read_dir(&dir)?.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(report) = serde_json::from_str::<CleanupAuditReport>(&raw) {
                metas.push(AuditLogMeta {
                    report_id: report.report_id,
                    timestamp_utc: report.timestamp_utc,
                    target_root: report.target_root,
                    mode: report.mode,
                    total_freed_bytes: report.total_freed_bytes,
                    total_deleted_files: report.total_deleted_files,
                    rule_count: report.items.len(),
                    file_path: path.to_string_lossy().into_owned(),
                });
            }
        }
    }

    metas.sort_by_key(|a| std::cmp::Reverse(a.timestamp_utc));
    Ok(metas)
}

pub fn read_audit_report(report_id: &str) -> AppResult<CleanupAuditReport> {
    let dir = resolve_audit_log_dir();
    for entry in fs::read_dir(&dir)?.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(report) = serde_json::from_str::<CleanupAuditReport>(&raw) {
                if report.report_id == report_id {
                    return Ok(report);
                }
            }
        }
    }
    Err(crate::error::DiskWiseError::InvalidPath(format!(
        "Audit log not found: {}",
        report_id
    )))
}

pub fn audit_log_dir_string() -> String {
    let dir = resolve_audit_log_dir();
    let _ = fs::create_dir_all(&dir);
    dir.to_string_lossy().into_owned()
}

#[allow(dead_code)]
pub fn save_audit_report_to_dir(dir: &Path, report: &CleanupAuditReport) -> AppResult<PathBuf> {
    fs::create_dir_all(dir)?;
    let path = dir.join(format!("cleanup-{}.json", report.report_id));
    fs::write(&path, serde_json::to_string_pretty(report)?)?;
    Ok(path)
}
