use std::collections::HashSet;
use std::fs;
use std::path::Path;

use crate::error::AppResult;
use crate::rules::schema::{RuleDefinition, RulePack};

const BUILTIN_PACKS: &[(&str, &str)] = &[
    (
        "windows-system",
        include_str!("../../../rules/builtin/windows-system.json"),
    ),
    (
        "office-social",
        include_str!("../../../rules/builtin/office-social.json"),
    ),
    (
        "browsers",
        include_str!("../../../rules/builtin/browsers.json"),
    ),
    (
        "gaming-gpu",
        include_str!("../../../rules/builtin/gaming-gpu.json"),
    ),
    (
        "developer",
        include_str!("../../../rules/builtin/developer.json"),
    ),
];

/// Loads all built-in declarative rule packs and merges any optional community/custom JSON packs
/// placed inside a `rules/custom/` directory next to the executable.
pub fn load_all_rules() -> AppResult<Vec<RuleDefinition>> {
    let mut rules = Vec::new();
    let mut seen_ids = HashSet::new();

    for (name, raw) in BUILTIN_PACKS {
        let pack: RulePack = serde_json::from_str(raw).map_err(|e| {
            crate::error::DiskWiseError::Other(format!(
                "Failed to parse builtin rule pack '{}': {}",
                name, e
            ))
        })?;
        for rule in pack.rules {
            if seen_ids.insert(rule.id.clone()) {
                rules.push(rule);
            }
        }
    }

    // Optional external community rule packs next to portable executable (`./rules/custom/*.json`)
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let custom_dir = dir.join("rules").join("custom");
            load_custom_rules_from_dir(&custom_dir, &mut rules, &mut seen_ids);
        }
    }

    Ok(rules)
}

fn load_custom_rules_from_dir(
    dir: &Path,
    rules: &mut Vec<RuleDefinition>,
    seen_ids: &mut HashSet<String>,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(pack) = serde_json::from_str::<RulePack>(&raw) {
                for rule in pack.rules {
                    if seen_ids.insert(rule.id.clone()) {
                        rules.push(rule);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_all_builtin_rule_packs_parse_and_have_bilingual_copy() {
        let rules = load_all_rules().expect("all builtin rule packs should parse");
        assert!(
            rules.len() >= 25,
            "expected comprehensive builtin rule set, found {}",
            rules.len()
        );

        let mut ids = HashSet::new();
        for rule in &rules {
            assert!(ids.insert(rule.id.clone()), "duplicate rule id: {}", rule.id);
            assert!(
                rule.i18n.contains_key("zh-CN"),
                "missing zh-CN i18n for {}",
                rule.id
            );
            assert!(
                rule.i18n.contains_key("en-US"),
                "missing en-US i18n for {}",
                rule.id
            );
            assert!(
                !rule.targets.is_empty(),
                "rule {} has no targets",
                rule.id
            );
        }
    }
}
