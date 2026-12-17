use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::cleaner::audit_log::resolve_audit_log_dir;
use crate::error::AppResult;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiProviderConfig {
    #[serde(default)]
    pub preset_id: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub model: String,
}

impl Default for AiProviderConfig {
    fn default() -> Self {
        Self {
            preset_id: "deepseek".to_string(),
            base_url: "https://api.deepseek.com/v1".to_string(),
            api_key: String::new(),
            model: "deepseek-chat".to_string(),
        }
    }
}

impl AiProviderConfig {
    pub fn is_ready(&self) -> bool {
        let base = self.base_url.trim();
        let model = self.model.trim();
        if base.is_empty() || model.is_empty() {
            return false;
        }
        // Local Ollama / localhost endpoints don't require an API key
        let is_local = base.contains("localhost") || base.contains("127.0.0.1");
        is_local || !self.api_key.trim().is_empty()
    }
}

/// Stored inside DiskWise's local runtime data dir (next to portable logs when portable.flag exists,
/// otherwise `%LOCALAPPDATA%\DiskWise\logs`), never committed to Git or bundled in shareable ZIPs.
pub fn ai_config_path() -> PathBuf {
    let dir = resolve_audit_log_dir();
    let _ = fs::create_dir_all(&dir);
    dir.join("ai-config.json")
}

pub fn load_ai_config() -> AiProviderConfig {
    let path = ai_config_path();
    let Ok(raw) = fs::read_to_string(&path) else {
        return AiProviderConfig::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_ai_config(cfg: &AiProviderConfig) -> AppResult<AiProviderConfig> {
    let normalized = AiProviderConfig {
        preset_id: cfg.preset_id.trim().to_string(),
        base_url: cfg.base_url.trim().trim_end_matches('/').to_string(),
        api_key: cfg.api_key.trim().to_string(),
        model: cfg.model.trim().to_string(),
    };
    let path = ai_config_path();
    fs::write(path, serde_json::to_string_pretty(&normalized)?)?;
    Ok(normalized)
}
