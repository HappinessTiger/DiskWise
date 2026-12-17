use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveInfo {
    pub letter: String,
    pub root_path: String,
    pub label: String,
    pub file_system: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub used_bytes: u64,
    pub is_system_drive: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanProgressEvent {
    pub scan_id: String,
    pub scanned_files: u64,
    pub scanned_dirs: u64,
    pub scanned_bytes: u64,
    pub cloud_placeholder_files: u64,
    pub cloud_placeholder_bytes: u64,
    pub current_path: String,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirSummary {
    pub path: String,
    pub name: String,
    pub physical_bytes: u64,
    pub file_count: u64,
    pub dir_count: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LargeFileCategory {
    Installer,
    DiskImage,
    Archive,
    Video,
    VirtualDisk,
    AiModel,
    Other,
}

impl LargeFileCategory {
    pub fn from_extension(ext: &str) -> Self {
        match ext.to_ascii_lowercase().as_str() {
            "exe" | "msi" | "msix" | "appx" | "msp" | "cab" => Self::Installer,
            "iso" | "img" | "wim" | "esd" | "dmg" => Self::DiskImage,
            "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "zst" | "bz2" => Self::Archive,
            "mp4" | "mkv" | "mov" | "avi" | "wmv" | "flv" | "webm" | "m4v" | "ts" => Self::Video,
            "vhdx" | "vhd" | "vmdk" | "vdi" | "qcow2" | "ova" => Self::VirtualDisk,
            "gguf" | "safetensors" | "onnx" | "pt" | "pth" | "ckpt" | "bin" | "model" => {
                Self::AiModel
            }
            _ => Self::Other,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LargeFileEntry {
    pub path: String,
    pub name: String,
    pub parent_dir: String,
    pub extension: String,
    pub category: LargeFileCategory,
    pub physical_bytes: u64,
    pub logical_bytes: u64,
    pub is_sparse_or_compressed: bool,
    pub modified_unix_secs: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanSummary {
    pub scan_id: String,
    pub target_root: String,
    pub drive: DriveInfo,
    pub scanned_physical_bytes: u64,
    pub scanned_files: u64,
    pub scanned_dirs: u64,
    pub cloud_placeholder_files: u64,
    pub cloud_placeholder_bytes: u64,
    pub skipped_reparse_points: u64,
    pub access_denied_dirs: u64,
    pub volume_used_bytes: u64,
    pub unscanned_gap_bytes: i64,
    pub duration_ms: u64,
    pub is_elevated: bool,
    pub top_directories: Vec<DirSummary>,
    pub large_files: Vec<LargeFileEntry>,
    pub large_file_min_bytes: u64,
}

#[derive(Debug, Clone, Default)]
pub struct PathStats {
    pub physical_bytes: u64,
    pub logical_bytes: u64,
    pub file_count: u64,
    pub dir_count: u64,
    pub cloud_placeholder_files: u64,
    pub cloud_placeholder_bytes: u64,
    pub skipped_reparse_points: u64,
    pub access_denied_dirs: u64,
    pub newest_modified_unix_secs: i64,
}
