use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
};

use crate::cleaner::audit_log::DeleteMode;
use crate::cleaner::executor::{clean_target_path, DeleteStats};
use crate::error::{AppResult, DiskWiseError};
use crate::preflight::path_guard::assert_safe_to_delete;
use crate::preflight::process_check::snapshot_running_processes;
use crate::preflight::version_check::{reg_open_read, reg_read_string};
use crate::rules::path_resolver::expand_env_vars;
use crate::rules::schema::TargetMode;
use crate::scanner::attributes::{is_directory, is_reparse_point, to_wide_nul};
use crate::scanner::disk_info::{list_drives, system_drive_letter};
use crate::scanner::win32_walk::{list_direct_children, measure_path_stats};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JetBrainsMigrationStage {
    NotConfigured,
    WaitingRestart,
    ReadyToCleanOld,
    MigratedClean,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JetBrainsIdeStatus {
    pub folder_name: String,
    pub product_name: String,
    pub config_dir: String,
    pub old_cache_dir: String,
    pub old_cache_bytes: u64,
    pub configured_system_path: Option<String>,
    pub configured_log_path: Option<String>,
    pub new_cache_bytes: u64,
    pub is_running: bool,
    pub old_cache_idle: bool,
    pub stage: JetBrainsMigrationStage,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevEnvTargetStatus {
    pub id: String,
    pub name: String,
    pub mechanism: String, // "env_var" | "npm_config" | "pnpm_config"
    pub env_var_name: Option<String>,
    pub current_configured: Option<String>,
    pub default_c_path: String,
    pub current_c_bytes: u64,
    pub suggested_target: String,
    pub is_migrated_off_c: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevMigrationOverview {
    pub suggested_base_dir: Option<String>,
    pub jetbrains_ides: Vec<JetBrainsIdeStatus>,
    pub env_targets: Vec<DevEnvTargetStatus>,
}

/// Picks the fixed non-system drive with the largest free space (explicitly excluding the system drive).
pub fn suggest_best_non_system_root(subdir: &str) -> Option<String> {
    let drives = list_drives();
    let best = drives
        .into_iter()
        .filter(|d| !d.is_system_drive)
        .max_by_key(|d| d.free_bytes)?;
    Some(format!("{}{}", best.root_path, subdir))
}

pub fn inspect_dev_migration_overview() -> AppResult<DevMigrationOverview> {
    let base = suggest_best_non_system_root("DiskWise");
    let jetbrains_ides = inspect_jetbrains_ides();
    let env_targets = inspect_dev_env_targets(base.as_deref());
    Ok(DevMigrationOverview {
        suggested_base_dir: base,
        jetbrains_ides,
        env_targets,
    })
}

/// Inspects installed JetBrains IDEs (`%APPDATA%\JetBrains\*`) and evaluates their two-stage
/// safe cache migration state.
pub fn inspect_jetbrains_ides() -> Vec<JetBrainsIdeStatus> {
    let mut results = Vec::new();
    let Some(roaming) = expand_env_vars(r"%APPDATA%\JetBrains") else {
        return results;
    };
    let Some(local) = expand_env_vars(r"%LOCALAPPDATA%\JetBrains") else {
        return results;
    };

    let roaming_path = PathBuf::from(&roaming);
    let local_path = PathBuf::from(&local);
    if !roaming_path.is_dir() {
        return results;
    }

    let sys_letter = system_drive_letter();
    let running = snapshot_running_processes();
    let now = Utc::now().timestamp();

    for (name, full_config_path, attrs, _) in list_direct_children(&roaming_path) {
        if is_reparse_point(attrs) || !is_directory(attrs) {
            continue;
        }
        let Some(product_name) = parse_jetbrains_product(&name) else {
            continue;
        };

        let props_path = Path::new(&full_config_path).join("idea.properties");
        let props = parse_properties_file(&props_path);
        let configured_sys = props.get("idea.system.path").cloned();
        let configured_log = props.get("idea.log.path").cloned();

        let old_cache = local_path.join(&name);
        let old_stats = if old_cache.exists() {
            measure_path_stats(&old_cache)
        } else {
            Default::default()
        };

        let configured_off_c = configured_sys
            .as_deref()
            .and_then(|p| p.chars().next())
            .map(|c| c.to_ascii_uppercase().to_string() != sys_letter)
            .unwrap_or(false);

        let new_cache_bytes = configured_sys
            .as_deref()
            .map(|p| {
                let win_p = p.replace('/', "\\");
                measure_path_stats(Path::new(&win_p)).physical_bytes
            })
            .unwrap_or(0);

        let is_running = is_jetbrains_product_running(&product_name, &running);
        let old_cache_idle = old_stats.newest_modified_unix_secs == 0
            || (now - old_stats.newest_modified_unix_secs) >= 300;

        let stage = if !configured_off_c {
            JetBrainsMigrationStage::NotConfigured
        } else if old_stats.physical_bytes < 5 * 1024 * 1024 {
            JetBrainsMigrationStage::MigratedClean
        } else if new_cache_bytes > 0 && !is_running && old_cache_idle {
            JetBrainsMigrationStage::ReadyToCleanOld
        } else {
            JetBrainsMigrationStage::WaitingRestart
        };

        results.push(JetBrainsIdeStatus {
            folder_name: name,
            product_name,
            config_dir: full_config_path,
            old_cache_dir: old_cache.to_string_lossy().into_owned(),
            old_cache_bytes: old_stats.physical_bytes,
            configured_system_path: configured_sys,
            configured_log_path: configured_log,
            new_cache_bytes,
            is_running,
            old_cache_idle,
            stage,
        });
    }

    results.sort_by_key(|r| std::cmp::Reverse(r.old_cache_bytes));
    results
}

/// Stage 1 of JetBrains safe migration: writes UTF-8 (no BOM) `idea.properties` redirecting
/// `idea.system.path` and `idea.log.path` to `target_base_dir` while leaving config, plugins,
/// and old C: cache untouched until verified after restart.
pub fn configure_jetbrains_migration(
    folder_name: &str,
    target_base_dir: &str,
) -> AppResult<JetBrainsIdeStatus> {
    if folder_name.contains(['\\', '/', '.']) && !folder_name.chars().any(|c| c.is_ascii_digit()) {
        return Err(DiskWiseError::InvalidPath(folder_name.into()));
    }
    let sys_letter = system_drive_letter();
    let target_letter = target_base_dir
        .trim()
        .chars()
        .next()
        .map(|c| c.to_ascii_uppercase().to_string())
        .ok_or_else(|| DiskWiseError::InvalidPath("Invalid target directory".into()))?;
    if target_letter == sys_letter {
        return Err(DiskWiseError::InvalidPath(
            "Target directory must be on a non-system drive (e.g. D:\\DiskWise\\JetBrains)".into(),
        ));
    }

    let roaming = expand_env_vars(r"%APPDATA%\JetBrains")
        .ok_or_else(|| DiskWiseError::InvalidPath("Cannot resolve %APPDATA%".into()))?;
    let config_dir = PathBuf::from(&roaming).join(folder_name);
    if !config_dir.is_dir() {
        return Err(DiskWiseError::InvalidPath(format!(
            "JetBrains config directory not found: {}",
            config_dir.display()
        )));
    }

    let new_ide_root = PathBuf::from(target_base_dir.trim()).join(folder_name);
    let new_sys = new_ide_root.join("system");
    let new_log = new_ide_root.join("log");
    fs::create_dir_all(&new_sys)?;
    fs::create_dir_all(&new_log)?;

    let props_path = config_dir.join("idea.properties");
    if props_path.exists() {
        let backup = config_dir.join("idea.properties.diskwise.bak");
        if !backup.exists() {
            let _ = fs::copy(&props_path, &backup);
        }
    }

    let existing = fs::read_to_string(&props_path).unwrap_or_default();
    let updated = update_idea_properties_content(
        &existing,
        &new_sys.to_string_lossy().replace('\\', "/"),
        &new_log.to_string_lossy().replace('\\', "/"),
    );

    // Strictly write UTF-8 WITHOUT BOM (critical for JetBrains JVM properties loader!)
    fs::write(&props_path, updated.as_bytes())?;

    inspect_jetbrains_ides()
        .into_iter()
        .find(|i| i.folder_name == folder_name)
        .ok_or_else(|| DiskWiseError::Other("Failed to reload JetBrains status".into()))
}

/// Stage 2 of JetBrains safe migration: deletes the old C: drive cache ONLY after verifying that
/// `idea.properties` points off C:, the new target directory is active/non-empty, the IDE is closed,
/// and the old cache is idle.
pub fn clean_jetbrains_old_cache(folder_name: &str) -> AppResult<u64> {
    let status = inspect_jetbrains_ides()
        .into_iter()
        .find(|i| i.folder_name == folder_name)
        .ok_or_else(|| DiskWiseError::InvalidPath(format!("IDE not found: {}", folder_name)))?;

    if status.stage != JetBrainsMigrationStage::ReadyToCleanOld {
        return Err(DiskWiseError::Other(
            "Stage 2 verification not met: ensure IDE was restarted using the new drive and is currently closed."
                .into(),
        ));
    }

    let old_path = PathBuf::from(&status.old_cache_dir);
    assert_safe_to_delete(&old_path)?;

    let mut stats = DeleteStats::default();
    clean_target_path(
        &old_path,
        TargetMode::DirectorySelf,
        5,
        DeleteMode::Permanent,
        &mut stats,
    )?;
    Ok(stats.freed_bytes)
}

pub fn update_idea_properties_content(
    existing: &str,
    new_system_path_slash: &str,
    new_log_path_slash: &str,
) -> String {
    let cleaned = existing.strip_prefix('\u{feff}').unwrap_or(existing);
    let mut lines: Vec<String> = Vec::new();
    let mut set_sys = false;
    let mut set_log = false;

    for line in cleaned.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("idea.system.path=") {
            lines.push(format!("idea.system.path={}", new_system_path_slash));
            set_sys = true;
        } else if trimmed.starts_with("idea.log.path=") {
            lines.push(format!("idea.log.path={}", new_log_path_slash));
            set_log = true;
        } else {
            lines.push(line.to_string());
        }
    }

    if !set_sys || !set_log {
        if !lines.is_empty() && !lines.last().map(|l| l.is_empty()).unwrap_or(true) {
            lines.push(String::new());
        }
        lines.push("# Managed by DiskWise safe cache relocation".to_string());
        if !set_sys {
            lines.push(format!("idea.system.path={}", new_system_path_slash));
        }
        if !set_log {
            lines.push(format!("idea.log.path={}", new_log_path_slash));
        }
    }

    format!("{}\n", lines.join("\n"))
}

fn parse_properties_file(path: &Path) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(raw) = fs::read_to_string(path) else {
        return map;
    };
    let cleaned = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    for line in cleaned.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('!') {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            map.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    map
}

fn parse_jetbrains_product(folder_name: &str) -> Option<String> {
    let idx = folder_name.find(|c: char| c.is_ascii_digit())?;
    if idx < 3 {
        return None;
    }
    let version = &folder_name[idx..];
    if version.len() >= 4
        && version.contains('.')
        && version.chars().all(|c| c.is_ascii_digit() || c == '.')
    {
        Some(folder_name[..idx].to_string())
    } else {
        None
    }
}

fn is_jetbrains_product_running(
    product: &str,
    running: &std::collections::HashSet<String>,
) -> bool {
    let lower = product.to_ascii_lowercase();
    let exe_stem = if lower.contains("intellij") {
        "idea64"
    } else if lower.contains("webstorm") {
        "webstorm64"
    } else if lower.contains("pycharm") {
        "pycharm64"
    } else if lower.contains("goland") {
        "goland64"
    } else if lower.contains("datagrip") {
        "datagrip64"
    } else if lower.contains("clion") {
        "clion64"
    } else if lower.contains("rider") {
        "rider64"
    } else if lower.contains("phpstorm") {
        "phpstorm64"
    } else {
        return false;
    };
    running.contains(exe_stem)
}

/// Inspects developer package manager & local AI model caches + current user environment vars.
pub fn inspect_dev_env_targets(suggested_base: Option<&str>) -> Vec<DevEnvTargetStatus> {
    let base = suggested_base.unwrap_or(r"D:\DiskWise");
    let sys_letter = system_drive_letter();

    let env_key = reg_open_read(HKEY_CURRENT_USER, "Environment");

    struct EnvDef {
        id: &'static str,
        name: &'static str,
        mech: &'static str,
        env_name: Option<&'static str>,
        default_tpl: &'static str,
        rel_sub: &'static str,
    }

    let defs: &[EnvDef] = &[
        EnvDef {
            id: "gradle",
            name: "Gradle",
            mech: "env_var",
            env_name: Some("GRADLE_USER_HOME"),
            default_tpl: r"%USERPROFILE%\.gradle",
            rel_sub: "DevCaches\\gradle",
        },
        EnvDef {
            id: "pip",
            name: "Python pip",
            mech: "env_var",
            env_name: Some("PIP_CACHE_DIR"),
            default_tpl: r"%LOCALAPPDATA%\pip\cache",
            rel_sub: "DevCaches\\pip-cache",
        },
        EnvDef {
            id: "uv",
            name: "Python uv",
            mech: "env_var",
            env_name: Some("UV_CACHE_DIR"),
            default_tpl: r"%LOCALAPPDATA%\uv\cache",
            rel_sub: "DevCaches\\uv-cache",
        },
        EnvDef {
            id: "ollama",
            name: "Ollama Models",
            mech: "env_var",
            env_name: Some("OLLAMA_MODELS"),
            default_tpl: r"%USERPROFILE%\.ollama\models",
            rel_sub: "AI\\ollama-models",
        },
        EnvDef {
            id: "huggingface",
            name: "HuggingFace Cache",
            mech: "env_var",
            env_name: Some("HF_HOME"),
            default_tpl: r"%USERPROFILE%\.cache\huggingface",
            rel_sub: "AI\\huggingface",
        },
        EnvDef {
            id: "modelscope",
            name: "ModelScope Cache",
            mech: "env_var",
            env_name: Some("MODELSCOPE_CACHE"),
            default_tpl: r"%USERPROFILE%\.cache\modelscope",
            rel_sub: "AI\\modelscope",
        },
        EnvDef {
            id: "cargo",
            name: "Rust Cargo",
            mech: "env_var",
            env_name: Some("CARGO_HOME"),
            default_tpl: r"%USERPROFILE%\.cargo",
            rel_sub: "DevCaches\\cargo",
        },
        EnvDef {
            id: "npm",
            name: "npm Cache",
            mech: "npm_config",
            env_name: None,
            default_tpl: r"%LOCALAPPDATA%\npm-cache",
            rel_sub: "DevCaches\\npm-cache",
        },
        EnvDef {
            id: "pnpm",
            name: "pnpm Store",
            mech: "pnpm_config",
            env_name: None,
            default_tpl: r"%LOCALAPPDATA%\pnpm\store",
            rel_sub: "DevCaches\\pnpm-store",
        },
    ];

    let mut list = Vec::new();
    for def in defs {
        let (id, name, mech, env_name, default_tpl, rel_sub) = (
            def.id,
            def.name,
            def.mech,
            def.env_name,
            def.default_tpl,
            def.rel_sub,
        );
        let default_c = expand_env_vars(default_tpl).unwrap_or_else(|| default_tpl.to_string());
        let c_bytes = if Path::new(&default_c).exists() {
            measure_path_stats(Path::new(&default_c)).physical_bytes
        } else {
            0
        };

        let configured = match mech {
            "env_var" => env_name.and_then(|en| env_key.and_then(|k| reg_read_string(k, en))),
            "npm_config" => run_quick_cli_get("npm.cmd", &["config", "get", "cache"]),
            "pnpm_config" => run_quick_cli_get("pnpm.cmd", &["config", "get", "store-dir"]),
            _ => None,
        };

        let is_off_c = configured
            .as_deref()
            .and_then(|p| p.chars().next())
            .map(|c| c.to_ascii_uppercase().to_string() != sys_letter)
            .unwrap_or(false);

        list.push(DevEnvTargetStatus {
            id: id.to_string(),
            name: name.to_string(),
            mechanism: mech.to_string(),
            env_var_name: env_name.map(|s| s.to_string()),
            current_configured: configured,
            default_c_path: default_c,
            current_c_bytes: c_bytes,
            suggested_target: format!("{}\\{}", base, rel_sub),
            is_migrated_off_c: is_off_c,
        });
    }

    if let Some(k) = env_key {
        unsafe { RegCloseKey(k) };
    }

    list
}

/// Applies a developer cache relocation rule by writing `HKCU\Environment` (with `WM_SETTINGCHANGE`
/// broadcast) or invoking `npm` / `pnpm` global configuration.
pub fn apply_dev_env_migration(tool_id: &str, new_target_path: &str) -> AppResult<DevEnvTargetStatus> {
    let target = new_target_path.trim();
    if target.len() < 4 || target.as_bytes()[1] != b':' {
        return Err(DiskWiseError::InvalidPath(format!(
            "Invalid destination path: {}",
            target
        )));
    }
    let sys_letter = system_drive_letter();
    if target
        .chars()
        .next()
        .map(|c| c.to_ascii_uppercase().to_string() == sys_letter)
        .unwrap_or(false)
    {
        return Err(DiskWiseError::InvalidPath(
            "Destination path should be on a non-system drive (e.g. D:\\...)".into(),
        ));
    }

    fs::create_dir_all(target)?;

    match tool_id {
        "gradle" => set_user_env_var("GRADLE_USER_HOME", target)?,
        "pip" => set_user_env_var("PIP_CACHE_DIR", target)?,
        "uv" => set_user_env_var("UV_CACHE_DIR", target)?,
        "ollama" => set_user_env_var("OLLAMA_MODELS", target)?,
        "huggingface" => set_user_env_var("HF_HOME", target)?,
        "modelscope" => set_user_env_var("MODELSCOPE_CACHE", target)?,
        "cargo" => set_user_env_var("CARGO_HOME", target)?,
        "npm" => {
            let out = Command::new("cmd")
                .args(["/C", "npm", "config", "set", "cache", target])
                .output()?;
            if !out.status.success() {
                return Err(DiskWiseError::Other(
                    String::from_utf8_lossy(&out.stderr).into_owned(),
                ));
            }
        }
        "pnpm" => {
            let out = Command::new("cmd")
                .args([
                    "/C",
                    "pnpm",
                    "config",
                    "set",
                    "store-dir",
                    target,
                    "--location=global",
                ])
                .output()?;
            if !out.status.success() {
                return Err(DiskWiseError::Other(
                    String::from_utf8_lossy(&out.stderr).into_owned(),
                ));
            }
        }
        _ => return Err(DiskWiseError::InvalidPath(format!("Unknown tool: {}", tool_id))),
    }

    inspect_dev_env_targets(None)
        .into_iter()
        .find(|t| t.id == tool_id)
        .ok_or_else(|| DiskWiseError::Other("Failed to refresh tool status".into()))
}

fn set_user_env_var(name: &str, value: &str) -> AppResult<()> {
    let subkey = to_wide_nul("Environment");
    let mut key: HKEY = std::ptr::null_mut();
    let status =
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_SET_VALUE, &mut key) };
    if status != 0 {
        return Err(DiskWiseError::Win32(format!(
            "Failed to open HKCU\\Environment (code {})",
            status
        )));
    }

    let wide_name = to_wide_nul(name);
    let wide_val = to_wide_nul(value);
    let byte_len = (wide_val.len() * 2) as u32;
    let write_res = unsafe {
        RegSetValueExW(
            key,
            wide_name.as_ptr(),
            0,
            REG_SZ,
            wide_val.as_ptr() as *const u8,
            byte_len,
        )
    };
    unsafe { RegCloseKey(key) };

    if write_res != 0 {
        return Err(DiskWiseError::Win32(format!(
            "Failed to set env var {} (code {})",
            name, write_res
        )));
    }

    // Broadcast WM_SETTINGCHANGE so new shells and Explorer pick up the variable immediately
    let env_wide = to_wide_nul("Environment");
    let mut _result: usize = 0;
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            env_wide.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            2000,
            &mut _result,
        );
    }

    Ok(())
}

fn run_quick_cli_get(cmd: &str, args: &[&str]) -> Option<String> {
    let out = Command::new("cmd")
        .arg("/C")
        .arg(cmd)
        .args(args)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let val = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if val.is_empty() || val.eq_ignore_ascii_case("undefined") || val.eq_ignore_ascii_case("null") {
        None
    } else {
        Some(val)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_update_idea_properties_utf8_no_bom_preserves_custom_lines() {
        let initial = "\u{feff}# User custom\nidea.max.intellisense.filesize=5000\nidea.system.path=C:/old\n";
        let updated = update_idea_properties_content(
            initial,
            "D:/DiskWise/JetBrains/IntelliJIdea2026.1/system",
            "D:/DiskWise/JetBrains/IntelliJIdea2026.1/log",
        );
        assert!(!updated.starts_with('\u{feff}'), "must NOT write UTF-8 BOM");
        assert!(updated.contains("idea.max.intellisense.filesize=5000"));
        assert!(updated.contains("idea.system.path=D:/DiskWise/JetBrains/IntelliJIdea2026.1/system"));
        assert!(updated.contains("idea.log.path=D:/DiskWise/JetBrains/IntelliJIdea2026.1/log"));
        assert!(!updated.contains("C:/old"));
    }
}
