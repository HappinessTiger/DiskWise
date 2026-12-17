use serde::Serialize;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DiskWiseError {
    #[error("Invalid path: {0}")]
    InvalidPath(String),

    #[error("Protected path blocked by safety guard: {0}")]
    ProtectedPath(String),

    #[error("Rule tier does not allow direct deletion: {0}")]
    TierNotDeletable(String),

    #[error("Rule not found: {0}")]
    RuleNotFound(String),

    #[error("Scan already running")]
    ScanAlreadyRunning,

    #[error("Scan cancelled")]
    ScanCancelled,

    #[error("No scan result available yet")]
    NoScanResult,

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Serialization error: {0}")]
    Serde(#[from] serde_json::Error),

    #[error("Win32 error: {0}")]
    Win32(String),

    #[error("{0}")]
    Other(String),
}

impl Serialize for DiskWiseError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

pub type AppResult<T> = Result<T, DiskWiseError>;
