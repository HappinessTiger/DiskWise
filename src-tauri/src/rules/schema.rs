use std::collections::HashMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleCategory {
    WindowsSystem,
    OfficeSocial,
    Browser,
    GamingGpu,
    Developer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafetyTier {
    /// 🟢 Tier 1: Safe one-click cleanup (checked by default if preflight passes)
    Safe,
    /// 🟡 Tier 2: Rebuildable cache (unchecked by default, explicit side effect)
    Rebuildable,
    /// 🟠 Tier 3: Guided cleanup / migration only (direct deletion forbidden)
    Guided,
    /// 🔴 Tier 4: System or personal data redline (read-only explanation)
    Protected,
}

impl SafetyTier {
    pub fn is_deletable(self) -> bool {
        matches!(self, Self::Safe | Self::Rebuildable)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetMode {
    DirectoryContents,
    DirectorySelf,
    File,
    GlobDirs,
    GlobFiles,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TargetSpec {
    pub path: String,
    pub mode: TargetMode,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PreflightConfig {
    #[serde(default)]
    pub processes: Vec<String>,
    #[serde(default)]
    pub hot_file_minutes: u32,
    #[serde(default)]
    pub require_admin: bool,
    #[serde(default)]
    pub check_reboot_pending: bool,
    #[serde(default)]
    pub check_gpu_driver_version: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleI18nText {
    pub name: String,
    pub summary: String,
    pub why_large: String,
    #[serde(default)]
    pub side_effect: Option<String>,
    #[serde(default)]
    pub guide_steps: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleDefinition {
    pub id: String,
    pub category: RuleCategory,
    pub tier: SafetyTier,
    pub i18n: HashMap<String, RuleI18nText>,
    pub targets: Vec<TargetSpec>,
    #[serde(default)]
    pub analyzer: Option<String>,
    #[serde(default)]
    pub preflight: PreflightConfig,
    #[serde(default = "default_min_display")]
    pub min_display_bytes: u64,
}

fn default_min_display() -> u64 {
    1024 * 1024
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RulePack {
    pub schema_version: u32,
    pub pack_id: String,
    pub rules: Vec<RuleDefinition>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingSeverity {
    Info,
    Warning,
    Block,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreflightFinding {
    pub severity: FindingSeverity,
    pub code: String,
    pub message_zh: String,
    pub message_en: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchedTarget {
    pub path: String,
    pub mode: TargetMode,
    pub physical_bytes: u64,
    pub logical_bytes: u64,
    pub file_count: u64,
    pub label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvaluatedRule {
    pub id: String,
    pub category: RuleCategory,
    pub tier: SafetyTier,
    pub i18n: HashMap<String, RuleI18nText>,
    pub targets: Vec<MatchedTarget>,
    pub total_physical_bytes: u64,
    pub total_logical_bytes: u64,
    pub total_files: u64,
    pub hot_file_minutes: u32,
    pub preflight_locked: bool,
    pub default_checked: bool,
    pub findings: Vec<PreflightFinding>,
    pub watch_processes: Vec<String>,
    pub running_processes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticReport {
    pub target_root: String,
    pub is_elevated: bool,
    pub rules: Vec<EvaluatedRule>,
    pub tier_totals: TierTotals,
    pub headline_zh: String,
    pub headline_en: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TierTotals {
    pub safe_bytes: u64,
    pub safe_count: usize,
    pub rebuildable_bytes: u64,
    pub rebuildable_count: usize,
    pub guided_bytes: u64,
    pub guided_count: usize,
    pub protected_bytes: u64,
    pub protected_count: usize,
}
