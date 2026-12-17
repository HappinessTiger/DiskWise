use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use chrono::Utc;

use crate::error::AppResult;
use crate::preflight::process_check::{find_running_matches, snapshot_running_processes};
use crate::preflight::reference_check::{
    diagnose_windows_upgrade_state, parse_vscode_referenced_extensions, WindowsUpgradeDiagnosis,
};
use crate::preflight::version_check::{
    compare_dotted_versions, extract_version_token, query_installed_gpu_drivers, GpuDriverInfo,
};
use crate::rules::loader::load_all_rules;
use crate::rules::path_resolver::{
    expand_env_vars, expand_env_vars_for_drive, expand_glob_path, matches_target_drive,
};
use crate::rules::schema::{
    DiagnosticReport, EvaluatedRule, FindingSeverity, MatchedTarget, PreflightFinding,
    RuleDefinition, SafetyTier, TargetMode, TierTotals,
};
use crate::scanner::attributes::{get_file_attributes, is_directory, is_reparse_point};
use crate::scanner::disk_info::is_elevated;
use crate::scanner::win32_walk::{list_direct_children, measure_path_stats};

/// Evaluates every rule in the declarative knowledge base against the local filesystem
/// (scoped to `target_root`'s drive letter) in parallel and runs all real-time Pre-flight Checks.
pub fn evaluate_all_rules(target_root: &str) -> AppResult<DiagnosticReport> {
    let rules = load_all_rules()?;
    let elevated = is_elevated();
    let running_procs = snapshot_running_processes();
    let wu_diag = diagnose_windows_upgrade_state();
    let gpu_drivers = query_installed_gpu_drivers();

    let next_idx = std::sync::atomic::AtomicUsize::new(0);
    let results_mutex = std::sync::Mutex::new(Vec::<EvaluatedRule>::new());
    let worker_count = std::thread::available_parallelism()
        .map(|n| n.get().clamp(4, 8))
        .unwrap_or(6)
        .min(rules.len().max(1));

    std::thread::scope(|s| {
        for _ in 0..worker_count {
            s.spawn(|| {
                let mut local = Vec::new();
                loop {
                    let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if idx >= rules.len() {
                        break;
                    }
                    if let Some(ev) = evaluate_single_rule(
                        &rules[idx],
                        target_root,
                        elevated,
                        &running_procs,
                        &wu_diag,
                        &gpu_drivers,
                    ) {
                        local.push(ev);
                    }
                }
                if !local.is_empty() {
                    if let Ok(mut guard) = results_mutex.lock() {
                        guard.extend(local);
                    }
                }
            });
        }
    });

    let evaluated = results_mutex.into_inner().unwrap_or_default();
    Ok(finalize_diagnostic_report(target_root, elevated, evaluated))
}

/// Instant (< 5 ms) pre-flight refresh: re-checks live running processes, elevation status, and
/// pending reboot registry flags on an already-evaluated report WITHOUT re-walking hundreds of
/// thousands of files on disk.
pub fn refresh_preflight_fast(existing: &DiagnosticReport) -> DiagnosticReport {
    let elevated = is_elevated();
    let running_procs = snapshot_running_processes();
    let wu_diag = diagnose_windows_upgrade_state();
    let rules_defs = load_all_rules().unwrap_or_default();
    let def_map: HashMap<String, RuleDefinition> = rules_defs
        .into_iter()
        .map(|r| (r.id.clone(), r))
        .collect();

    let mut updated_rules = existing.rules.clone();
    for rule in &mut updated_rules {
        // Strip transient pre-flight findings and re-evaluate cleanly
        rule.findings.retain(|f| {
            !matches!(
                f.code.as_str(),
                "process_running" | "require_admin" | "reboot_pending"
            )
        });

        let mut locked = rule
            .findings
            .iter()
            .any(|f| f.severity == FindingSeverity::Block);

        let matched_procs = find_running_matches(&running_procs, &rule.watch_processes);
        rule.running_processes = matched_procs.clone();

        if !matched_procs.is_empty() && rule.tier.is_deletable() {
            locked = true;
            let proc_list = matched_procs.join(", ");
            rule.findings.push(PreflightFinding {
                severity: FindingSeverity::Block,
                code: "process_running".into(),
                message_zh: format!(
                    "检测到关联进程正在运行（{}），已暂锁。请先关闭该软件（留意右下角托盘）后再点「刷新体检状态」。",
                    proc_list
                ),
                message_en: format!(
                    "Associated process running ({}). Close the app (check system tray) then click Re-run Pre-flight.",
                    proc_list
                ),
            });
        }

        if let Some(def) = def_map.get(&rule.id) {
            if def.preflight.check_reboot_pending
                && (wu_diag.reboot_pending || wu_diag.setup_in_progress)
            {
                locked = true;
                rule.findings.push(PreflightFinding {
                    severity: FindingSeverity::Block,
                    code: "reboot_pending".into(),
                    message_zh: "检测到系统存在待重启的 Windows 更新（RebootRequired），已锁定以防破坏更新。".into(),
                    message_en: "Windows Update reboot is pending (RebootRequired). Locked to avoid breaking the update.".into(),
                });
            }
            if def.preflight.require_admin && !elevated && rule.tier.is_deletable() {
                locked = true;
                rule.findings.push(PreflightFinding {
                    severity: FindingSeverity::Block,
                    code: "require_admin".into(),
                    message_zh: "该系统级目录需要管理员权限才能彻底清理（可点右侧「以管理员重启」一键解锁）。".into(),
                    message_en: "Administrator privileges are required to clean this system directory (click 'Restart as Admin' to unlock).".into(),
                });
            }
        }

        rule.preflight_locked = locked;
        rule.default_checked = rule.tier == SafetyTier::Safe && !locked && rule.total_physical_bytes > 0;
    }

    finalize_diagnostic_report(&existing.target_root, elevated, updated_rules)
}

/// Surgical post-cleanup refresh (< 100 ms): ONLY re-measures the rules that were just cleaned,
/// keeping untouched heavy rules (such as WinSxS, DriverStore, or $WINDOWS.~BT) cached so the
/// cleanup result modal pops up immediately instead of stalling for 10+ seconds at 100%.
pub fn refresh_cleaned_rules(
    existing: &DiagnosticReport,
    cleaned_rule_ids: &[String],
) -> DiagnosticReport {
    let cleaned_set: HashSet<&str> = cleaned_rule_ids.iter().map(|s| s.as_str()).collect();
    let elevated = is_elevated();
    let running_procs = snapshot_running_processes();
    let wu_diag = diagnose_windows_upgrade_state();
    let gpu_drivers = query_installed_gpu_drivers();
    let def_map: HashMap<String, RuleDefinition> = load_all_rules()
        .unwrap_or_default()
        .into_iter()
        .map(|r| (r.id.clone(), r))
        .collect();

    let mut next_rules = Vec::with_capacity(existing.rules.len());
    for rule in &existing.rules {
        if cleaned_set.contains(rule.id.as_str()) {
            if let Some(def) = def_map.get(&rule.id) {
                if let Some(fresh) = evaluate_single_rule(
                    def,
                    &existing.target_root,
                    elevated,
                    &running_procs,
                    &wu_diag,
                    &gpu_drivers,
                ) {
                    next_rules.push(fresh);
                }
            }
        } else {
            next_rules.push(rule.clone());
        }
    }

    let partial = finalize_diagnostic_report(&existing.target_root, elevated, next_rules);
    refresh_preflight_fast(&partial)
}

fn finalize_diagnostic_report(
    target_root: &str,
    elevated: bool,
    mut evaluated: Vec<EvaluatedRule>,
) -> DiagnosticReport {
    // Sort: Tier order (Safe -> Rebuildable -> Guided -> Protected), then largest first within each tier
    evaluated.sort_by(|a, b| {
        tier_rank(a.tier)
            .cmp(&tier_rank(b.tier))
            .then_with(|| b.total_physical_bytes.cmp(&a.total_physical_bytes))
    });

    let mut totals = TierTotals::default();
    for item in evaluated.iter() {
        match item.tier {
            SafetyTier::Safe => {
                totals.safe_bytes += item.total_physical_bytes;
                totals.safe_count += 1;
            }
            SafetyTier::Rebuildable => {
                totals.rebuildable_bytes += item.total_physical_bytes;
                totals.rebuildable_count += 1;
            }
            SafetyTier::Guided => {
                totals.guided_bytes += item.total_physical_bytes;
                totals.guided_count += 1;
            }
            SafetyTier::Protected => {
                totals.protected_bytes += item.total_physical_bytes;
                totals.protected_count += 1;
            }
        }
    }

    let (headline_zh, headline_en) = build_headline_summary(&evaluated, &totals);

    DiagnosticReport {
        target_root: target_root.to_string(),
        is_elevated: elevated,
        rules: evaluated,
        tier_totals: totals,
        headline_zh,
        headline_en,
    }
}

fn evaluate_single_rule(
    rule: &RuleDefinition,
    target_root: &str,
    elevated: bool,
    running_procs: &HashSet<String>,
    wu_diag: &WindowsUpgradeDiagnosis,
    gpu_drivers: &[GpuDriverInfo],
) -> Option<EvaluatedRule> {
    let mut findings: Vec<PreflightFinding> = Vec::new();
    let mut locked = false;

    let targets = match rule.analyzer.as_deref() {
        Some("windows_upgrade_remnants") => {
            analyze_windows_upgrade(rule, target_root, wu_diag, &mut findings, &mut locked)
        }
        Some("nvidia_driver_packages") => {
            analyze_nvidia_packages(rule, target_root, gpu_drivers, &mut findings, &mut locked)
        }
        Some("vscode_orphan_extensions") => {
            analyze_vscode_orphans(rule, target_root, &mut findings)
        }
        Some("jetbrains_old_versions") => {
            analyze_jetbrains_old_versions(rule, target_root, &mut findings)
        }
        Some("electron_updaters") => analyze_electron_updaters(rule, target_root, &mut findings),
        Some("hibernation_file") => analyze_hibernation_file(rule, target_root, &mut findings),
        Some("browser_ai_models") => analyze_browser_ai_models(rule, target_root, &mut findings),
        Some("wsl_docker_vhdx") => analyze_wsl_docker_vhdx(rule, target_root, &mut findings),
        Some("windows_apps_top") => analyze_windows_apps_top(rule, target_root, &mut findings),
        _ => resolve_standard_targets(rule, target_root),
    };

    let total_physical: u64 = targets.iter().map(|t| t.physical_bytes).sum();
    let total_logical: u64 = targets.iter().map(|t| t.logical_bytes).sum();
    let total_files: u64 = targets.iter().map(|t| t.file_count).sum();

    if targets.is_empty() || total_physical < rule.min_display_bytes {
        return None;
    }

    // Standard Pre-flight 1: Running process check
    let matched_procs = find_running_matches(running_procs, &rule.preflight.processes);
    if !matched_procs.is_empty() && rule.tier.is_deletable() {
        locked = true;
        let proc_list = matched_procs.join(", ");
        findings.push(PreflightFinding {
            severity: FindingSeverity::Block,
            code: "process_running".into(),
            message_zh: format!("检测到关联进程正在运行（{}），已自动锁定。请先关闭软件后刷新体检。", proc_list),
            message_en: format!(
                "Associated process running ({}). Locked automatically — close the app and re-check.",
                proc_list
            ),
        });
    }

    // Standard Pre-flight 2: Pending reboot check
    if rule.preflight.check_reboot_pending && (wu_diag.reboot_pending || wu_diag.setup_in_progress) {
        locked = true;
        findings.push(PreflightFinding {
            severity: FindingSeverity::Block,
            code: "reboot_pending".into(),
            message_zh: "检测到系统存在待重启的 Windows 更新（RebootRequired），已锁定以防破坏更新。".into(),
            message_en: "Windows Update reboot is pending (RebootRequired). Locked to avoid breaking the update.".into(),
        });
    }

    // Standard Pre-flight 3: Admin elevation check
    if rule.preflight.require_admin && !elevated && rule.tier.is_deletable() {
        locked = true;
        findings.push(PreflightFinding {
            severity: FindingSeverity::Block,
            code: "require_admin".into(),
            message_zh: "该系统级目录需要管理员权限才能彻底清理（可点右侧「以管理员重启」一键解锁）。".into(),
            message_en: "Administrator privileges are required to clean this system directory (click 'Restart as Admin' to unlock).".into(),
        });
    }

    // Standard Pre-flight 4: Hot-file window notice
    if rule.preflight.hot_file_minutes > 0 && rule.tier.is_deletable() {
        let mins = rule.preflight.hot_file_minutes;
        let zh_win = if mins >= 60 {
            format!("{} 小时", mins / 60)
        } else {
            format!("{} 分钟", mins)
        };
        let en_win = if mins >= 60 {
            format!("{}h", mins / 60)
        } else {
            format!("{} min", mins)
        };
        findings.push(PreflightFinding {
            severity: FindingSeverity::Info,
            code: "hot_file_guard".into(),
            message_zh: format!("热文件保护已启用：自动跳过最近 {} 内修改的文件。", zh_win),
            message_en: format!("Hot-file protection active: files modified within {} are skipped.", en_win),
        });
    }

    let default_checked =
        rule.tier == SafetyTier::Safe && !locked && total_physical >= rule.min_display_bytes;

    Some(EvaluatedRule {
        id: rule.id.clone(),
        category: rule.category,
        tier: rule.tier,
        i18n: rule.i18n.clone(),
        targets,
        total_physical_bytes: total_physical,
        total_logical_bytes: total_logical,
        total_files,
        hot_file_minutes: rule.preflight.hot_file_minutes,
        preflight_locked: locked,
        default_checked,
        findings,
        watch_processes: rule.preflight.processes.clone(),
        running_processes: matched_procs,
    })
}

fn resolve_standard_targets(rule: &RuleDefinition, target_root: &str) -> Vec<MatchedTarget> {
    let mut matched = Vec::new();
    let mut dedup = HashSet::new();

    for spec in &rule.targets {
        let Some(expanded) = expand_env_vars_for_drive(&spec.path, target_root) else {
            continue;
        };

        let paths: Vec<(PathBuf, TargetMode)> = match spec.mode {
            TargetMode::GlobDirs => expand_glob_path(&expanded, true)
                .into_iter()
                .map(|p| (p, TargetMode::DirectoryContents))
                .collect(),
            TargetMode::GlobFiles => expand_glob_path(&expanded, false)
                .into_iter()
                .map(|p| (p, TargetMode::File))
                .collect(),
            mode => vec![(PathBuf::from(&expanded), mode)],
        };

        for (p, effective_mode) in paths {
            if !matches_target_drive(&p, target_root) {
                continue;
            }
            let key = p.to_string_lossy().to_ascii_lowercase();
            if !dedup.insert(key) {
                continue;
            }
            let Some(attrs) = get_file_attributes(&p) else {
                continue;
            };
            if is_reparse_point(attrs) {
                continue;
            }

            let stats = measure_path_stats(&p);
            if stats.physical_bytes > 0 {
                matched.push(MatchedTarget {
                    path: p.to_string_lossy().into_owned(),
                    mode: effective_mode,
                    physical_bytes: stats.physical_bytes,
                    logical_bytes: stats.logical_bytes,
                    file_count: stats.file_count,
                    label: None,
                });
            }
        }
    }

    matched
}

fn analyze_windows_upgrade(
    rule: &RuleDefinition,
    target_root: &str,
    wu_diag: &WindowsUpgradeDiagnosis,
    findings: &mut Vec<PreflightFinding>,
    locked: &mut bool,
) -> Vec<MatchedTarget> {
    let targets = resolve_standard_targets(rule, target_root);
    if targets.is_empty() {
        return targets;
    }

    let has_bt_or_ws = targets.iter().any(|t| {
        let up = t.path.to_ascii_uppercase();
        up.ends_with("$WINDOWS.~BT") || up.ends_with("$WINDOWS.~WS")
    });
    let has_panther_err = targets.iter().any(|t| {
        let p = Path::new(&t.path)
            .join("Sources")
            .join("Panther")
            .join("setuperr.log");
        p.exists()
    });

    if wu_diag.reboot_pending || wu_diag.setup_in_progress {
        *locked = true;
        findings.push(PreflightFinding {
            severity: FindingSeverity::Block,
            code: "upgrade_pending_reboot".into(),
            message_zh: "诊断结果：系统正在等待重启完成升级，切勿此时清理升级目录。".into(),
            message_en: "Diagnosis: Windows is waiting for a reboot to finish upgrading. Do not remove now.".into(),
        });
    } else if has_bt_or_ws && (has_panther_err || wu_diag.last_event_summary.as_deref() == Some("failed_install")) {
        findings.push(PreflightFinding {
            severity: FindingSeverity::Warning,
            code: "upgrade_failed_remnant".into(),
            message_zh: "诊断结果：检测到历史失败升级残留（Panther/setuperr.log），系统自带 cleanmgr 往往无法识别此类孤儿目录！建议直接点下方「深度清理失败残骸 (按需 UAC)」安全释放。".into(),
            message_en: "Diagnosis: Orphaned failed upgrade remnant detected (Panther/setuperr.log). Built-in cleanmgr often misses this folder — use 'Deep Clean Failed Remnants (UAC)' below.".into(),
        });
    } else if has_bt_or_ws {
        findings.push(PreflightFinding {
            severity: FindingSeverity::Info,
            code: "upgrade_historical".into(),
            message_zh: "诊断结果：当前无待重启升级任务，属于历史升级暂存目录。若系统 cleanmgr 未列出它，可点下方「深度清理失败残骸」彻底释放。".into(),
            message_en: "Diagnosis: No pending reboot detected. If cleanmgr doesn't list it, use 'Deep Clean Failed Remnants' below.".into(),
        });
    } else {
        findings.push(PreflightFinding {
            severity: FindingSeverity::Info,
            code: "upgrade_historical".into(),
            message_zh: "诊断结果：当前无待重启升级任务，推荐使用官方 cleanmgr 或 Windows 存储设置清理 Windows.old。".into(),
            message_en: "Diagnosis: No pending reboot detected. Clean Windows.old via official cleanmgr or Windows Storage Settings.".into(),
        });
    }

    targets
}

fn analyze_nvidia_packages(
    rule: &RuleDefinition,
    target_root: &str,
    gpu_drivers: &[GpuDriverInfo],
    findings: &mut Vec<PreflightFinding>,
    locked: &mut bool,
) -> Vec<MatchedTarget> {
    let targets = resolve_standard_targets(rule, target_root);
    if targets.is_empty() {
        return targets;
    }

    let installed_nvidia = gpu_drivers
        .iter()
        .find(|d| d.description.to_ascii_lowercase().contains("nvidia"));

    if let Some(drv) = installed_nvidia {
        let mut newer_pkg_found: Option<String> = None;

        for t in &targets {
            for (name, _, _, _) in list_direct_children(Path::new(&t.path)) {
                if let Some(pkg_ver) = extract_version_token(&name) {
                    if compare_dotted_versions(&pkg_ver, &drv.marketing_version) == Ordering::Greater
                    {
                        newer_pkg_found = Some(pkg_ver);
                        break;
                    }
                }
            }
        }

        if let Some(newer) = newer_pkg_found {
            *locked = true;
            findings.push(PreflightFinding {
                severity: FindingSeverity::Block,
                code: "nvidia_newer_pending".into(),
                message_zh: format!(
                    "检测到尚未安装的较新驱动包 ({}) 高于当前已装版本 ({})，已自动锁定以防误删待装驱动。",
                    newer, drv.marketing_version
                ),
                message_en: format!(
                    "Detected a newer uninstalled driver package ({}) than installed ({}). Locked automatically.",
                    newer, drv.marketing_version
                ),
            });
        } else {
            findings.push(PreflightFinding {
                severity: FindingSeverity::Info,
                code: "nvidia_version_verified".into(),
                message_zh: format!(
                    "版本核验通过：本机已装 {}（驱动版本 {}），缓存包均为旧版或已装版本。",
                    drv.description, drv.marketing_version
                ),
                message_en: format!(
                    "Version verified: {} (driver {}) is already installed; cached installers are superseded.",
                    drv.description, drv.marketing_version
                ),
            });
        }
    }

    targets
}

fn analyze_vscode_orphans(
    rule: &RuleDefinition,
    target_root: &str,
    findings: &mut Vec<PreflightFinding>,
) -> Vec<MatchedTarget> {
    let mut matched = Vec::new();
    let Some(spec) = rule.targets.first() else {
        return matched;
    };
    let Some(expanded) = expand_env_vars(&spec.path) else {
        return matched;
    };
    let ext_root = PathBuf::from(&expanded);
    if !matches_target_drive(&ext_root, target_root) || !ext_root.is_dir() {
        return matched;
    }

    // Fail-safe: only identify orphans if we can cleanly read & parse extensions.json
    let ext_json = ext_root.join("extensions.json");
    let Some(referenced) = parse_vscode_referenced_extensions(&ext_json) else {
        return matched;
    };

    for (name, full_path, attrs, _) in list_direct_children(&ext_root) {
        if is_reparse_point(attrs) || !is_directory(attrs) {
            continue;
        }
        if !name.starts_with('.') {
            continue;
        }
        if referenced.contains(&name.to_ascii_lowercase()) {
            continue;
        }
        let stats = measure_path_stats(Path::new(&full_path));
        if stats.physical_bytes > 0 {
            matched.push(MatchedTarget {
                path: full_path,
                mode: TargetMode::DirectorySelf,
                physical_bytes: stats.physical_bytes,
                logical_bytes: stats.logical_bytes,
                file_count: stats.file_count,
                label: Some(name),
            });
        }
    }

    if !matched.is_empty() {
        findings.push(PreflightFinding {
            severity: FindingSeverity::Info,
            code: "vscode_ref_verified".into(),
            message_zh: format!(
                "已核对 extensions.json（{} 个活跃扩展），仅选中 {} 个未被引用的废弃点号目录。",
                referenced.len(),
                matched.len()
            ),
            message_en: format!(
                "Verified against extensions.json ({} active); selected {} unreferenced dot-prefixed folders.",
                referenced.len(),
                matched.len()
            ),
        });
    }

    matched
}

fn analyze_jetbrains_old_versions(
    rule: &RuleDefinition,
    target_root: &str,
    findings: &mut Vec<PreflightFinding>,
) -> Vec<MatchedTarget> {
    let mut matched = Vec::new();
    let Some(spec) = rule.targets.first() else {
        return matched;
    };
    let Some(expanded) = expand_env_vars(&spec.path) else {
        return matched;
    };
    let jb_root = PathBuf::from(&expanded);
    if !matches_target_drive(&jb_root, target_root) || !jb_root.is_dir() {
        return matched;
    }

    // Group `<ProductName><YYYY.N>` folders by product family
    let mut by_product: HashMap<String, Vec<(String, String, String)>> = HashMap::new();
    for (name, full_path, attrs, _) in list_direct_children(&jb_root) {
        if is_reparse_point(attrs) || !is_directory(attrs) {
            continue;
        }
        if let Some((product, version)) = split_jetbrains_folder(&name) {
            by_product
                .entry(product)
                .or_default()
                .push((version, name, full_path));
        }
    }

    let mut kept_latest_labels = Vec::new();
    for (product, mut versions) in by_product {
        if versions.len() <= 1 {
            continue;
        }
        versions.sort_by(|a, b| compare_dotted_versions(&b.0, &a.0));
        // Always keep index 0 (newest version) untouched!
        kept_latest_labels.push(format!("{}{}", product, versions[0].0));

        for (_ver, name, full_path) in versions.into_iter().skip(1) {
            let stats = measure_path_stats(Path::new(&full_path));
            if stats.physical_bytes > 0 {
                matched.push(MatchedTarget {
                    path: full_path,
                    mode: TargetMode::DirectorySelf,
                    physical_bytes: stats.physical_bytes,
                    logical_bytes: stats.logical_bytes,
                    file_count: stats.file_count,
                    label: Some(name),
                });
            }
        }
    }

    if !matched.is_empty() {
        findings.push(PreflightFinding {
            severity: FindingSeverity::Info,
            code: "jetbrains_versions_verified".into(),
            message_zh: format!(
                "已自动保留最新版本（{}），仅列出已淘汰的 {} 个历史版本缓存目录。",
                kept_latest_labels.join("、"),
                matched.len()
            ),
            message_en: format!(
                "Latest versions preserved ({}); flagged {} obsolete version caches.",
                kept_latest_labels.join(", "),
                matched.len()
            ),
        });
    }

    matched
}

fn split_jetbrains_folder(name: &str) -> Option<(String, String)> {
    let idx = name.find(|c: char| c.is_ascii_digit())?;
    if idx < 3 {
        return None;
    }
    let product = &name[..idx];
    let version = &name[idx..];
    if version.len() >= 4
        && version.contains('.')
        && version.chars().all(|c| c.is_ascii_digit() || c == '.')
    {
        Some((product.to_string(), version.to_string()))
    } else {
        None
    }
}

fn analyze_electron_updaters(
    rule: &RuleDefinition,
    target_root: &str,
    findings: &mut Vec<PreflightFinding>,
) -> Vec<MatchedTarget> {
    let mut matched = Vec::new();
    let Some(spec) = rule.targets.first() else {
        return matched;
    };
    let Some(expanded) = expand_env_vars(&spec.path) else {
        return matched;
    };

    let now = Utc::now().timestamp();
    let mut preserved_pending_count = 0usize;

    for dir in expand_glob_path(&expanded, true) {
        if !matches_target_drive(&dir, target_root) {
            continue;
        }
        // Check if there is a fresh `pending` folder modified within last 24h
        let pending_dir = dir.join("pending");
        let stats = measure_path_stats(&dir);
        if stats.physical_bytes == 0 {
            continue;
        }

        let mut pending_fresh = false;
        if pending_dir.is_dir() {
            let p_stats = measure_path_stats(&pending_dir);
            if p_stats.file_count > 0 && (now - p_stats.newest_modified_unix_secs) < 86_400 {
                pending_fresh = true;
                preserved_pending_count += 1;
            }
        }

        // If fresh pending exists, skip targeting this updater folder completely in this pass for extra safety
        if pending_fresh {
            continue;
        }

        let label = dir
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_string());
        matched.push(MatchedTarget {
            path: dir.to_string_lossy().into_owned(),
            mode: TargetMode::DirectoryContents,
            physical_bytes: stats.physical_bytes,
            logical_bytes: stats.logical_bytes,
            file_count: stats.file_count,
            label,
        });
    }

    if preserved_pending_count > 0 {
        findings.push(PreflightFinding {
            severity: FindingSeverity::Info,
            code: "electron_pending_preserved".into(),
            message_zh: format!(
                "已自动保护 {} 个 24 小时内新下载的 pending 待装更新目录。",
                preserved_pending_count
            ),
            message_en: format!(
                "Preserved {} updater folder(s) containing pending updates downloaded within 24h.",
                preserved_pending_count
            ),
        });
    }

    matched
}

fn analyze_hibernation_file(
    rule: &RuleDefinition,
    target_root: &str,
    findings: &mut Vec<PreflightFinding>,
) -> Vec<MatchedTarget> {
    let targets = resolve_standard_targets(rule, target_root);
    if let Some(t) = targets.first() {
        let gb = (t.physical_bytes as f64) / (1024.0 * 1024.0 * 1024.0);
        findings.push(PreflightFinding {
            severity: FindingSeverity::Info,
            code: "hiberfil_size".into(),
            message_zh: format!(
                "当前 hiberfil.sys 实际占用 {:.1} GB；台式机或不使用休眠的用户执行 powercfg /h off 可立即腾出全部空间。",
                gb
            ),
            message_en: format!(
                "hiberfil.sys currently uses {:.1} GB. Running `powercfg /h off` as Administrator immediately reclaims it.",
                gb
            ),
        });
    }
    targets
}

fn analyze_browser_ai_models(
    rule: &RuleDefinition,
    target_root: &str,
    findings: &mut Vec<PreflightFinding>,
) -> Vec<MatchedTarget> {
    let targets = resolve_standard_targets(rule, target_root);
    if !targets.is_empty() {
        findings.push(PreflightFinding {
            severity: FindingSeverity::Warning,
            code: "browser_local_ai_weights".into(),
            message_zh: "检测到浏览器静默下载的端侧大模型权重（weights.bin），通常单个文件达 2~4 GB。".into(),
            message_en: "Detected locally cached on-device AI model weights (typically 2–4 GB).".into(),
        });
    }
    targets
}

fn analyze_wsl_docker_vhdx(
    rule: &RuleDefinition,
    target_root: &str,
    findings: &mut Vec<PreflightFinding>,
) -> Vec<MatchedTarget> {
    let targets = resolve_standard_targets(rule, target_root);
    if !targets.is_empty() {
        let phys_gb = targets.iter().map(|t| t.physical_bytes).sum::<u64>() as f64 / 1_073_741_824.0;
        let log_gb = targets.iter().map(|t| t.logical_bytes).sum::<u64>() as f64 / 1_073_741_824.0;
        findings.push(PreflightFinding {
            severity: FindingSeverity::Info,
            code: "vhdx_sparse_info".into(),
            message_zh: format!(
                "物理实际占用 {:.1} GB（虚拟磁盘逻辑大小 {:.1} GB），已通过 GetCompressedFileSizeW 精准校准。",
                phys_gb, log_gb
            ),
            message_en: format!(
                "Actual physical allocation: {:.1} GB (logical virtual size: {:.1} GB), verified via GetCompressedFileSizeW.",
                phys_gb, log_gb
            ),
        });
    }
    targets
}

fn analyze_windows_apps_top(
    rule: &RuleDefinition,
    target_root: &str,
    findings: &mut Vec<PreflightFinding>,
) -> Vec<MatchedTarget> {
    let Some(spec) = rule.targets.first() else {
        return Vec::new();
    };
    let Some(expanded) = expand_env_vars(&spec.path) else {
        return Vec::new();
    };
    let root = PathBuf::from(&expanded);
    if !matches_target_drive(&root, target_root) {
        return Vec::new();
    }
    let Some(attrs) = get_file_attributes(&root) else {
        return Vec::new();
    };
    if is_reparse_point(attrs) || !is_directory(attrs) {
        return Vec::new();
    }

    let children = list_direct_children(&root);
    if children.is_empty() {
        // Likely standard user without read access to WindowsApps
        return Vec::new();
    }

    // Measure direct subdirectories in parallel once to obtain both total size and Top 5 apps
    let next_idx = std::sync::atomic::AtomicUsize::new(0);
    let results = std::sync::Mutex::new(Vec::<(String, u64, u64, u64)>::new());
    let workers = std::thread::available_parallelism()
        .map(|n| n.get().clamp(4, 8))
        .unwrap_or(4)
        .min(children.len().max(1));

    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                let mut local = Vec::new();
                loop {
                    let i = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if i >= children.len() {
                        break;
                    }
                    let (name, full_path, c_attrs, _) = &children[i];
                    if is_reparse_point(*c_attrs) {
                        continue;
                    }
                    let stats = measure_path_stats(Path::new(full_path));
                    if stats.physical_bytes > 0 {
                        local.push((
                            name.clone(),
                            stats.physical_bytes,
                            stats.logical_bytes,
                            stats.file_count,
                        ));
                    }
                }
                if !local.is_empty() {
                    if let Ok(mut g) = results.lock() {
                        g.extend(local);
                    }
                }
            });
        }
    });

    let measured = results.into_inner().unwrap_or_default();
    let mut total_phys = 0u64;
    let mut total_log = 0u64;
    let mut total_files = 0u64;
    let mut by_app: HashMap<String, u64> = HashMap::new();

    for (raw_name, phys, log, files) in measured {
        total_phys += phys;
        total_log += log;
        total_files += files;
        let display = clean_appx_display_name(&raw_name);
        *by_app.entry(display).or_insert(0) += phys;
    }

    if total_phys == 0 {
        return Vec::new();
    }

    let mut ranked: Vec<(String, u64)> = by_app.into_iter().collect();
    ranked.sort_by_key(|(_, bytes)| std::cmp::Reverse(*bytes));

    let top5: Vec<String> = ranked
        .iter()
        .take(5)
        .map(|(name, bytes)| format!("{} ({})", name, format_bytes_short(*bytes)))
        .collect();

    if !top5.is_empty() {
        findings.push(PreflightFinding {
            severity: FindingSeverity::Info,
            code: "windowsapps_top_breakdown".into(),
            message_zh: format!(
                "占用 Top {} 应用明细（共 {} 个包）：{}",
                top5.len(),
                ranked.len(),
                top5.join("、")
            ),
            message_en: format!(
                "Top {} largest packages (of {} total): {}",
                top5.len(),
                ranked.len(),
                top5.join(", ")
            ),
        });
    }

    vec![MatchedTarget {
        path: expanded,
        mode: TargetMode::DirectorySelf,
        physical_bytes: total_phys,
        logical_bytes: total_log,
        file_count: total_files,
        label: None,
    }]
}

pub(crate) fn clean_appx_display_name(raw_folder: &str) -> String {
    let base = raw_folder.split('_').next().unwrap_or(raw_folder);
    // Strip opaque hex OEM publisher prefixes like `B9ECED6F.ArmouryCrate` -> `ArmouryCrate`
    if let Some((prefix, rest)) = base.split_once('.') {
        if prefix.len() >= 6
            && prefix.len() <= 12
            && prefix.chars().all(|c| c.is_ascii_hexdigit())
            && !rest.is_empty()
        {
            return rest.to_string();
        }
    }
    base.to_string()
}

fn format_bytes_short(bytes: u64) -> String {
    const GIB: f64 = 1_073_741_824.0;
    const MIB: f64 = 1_048_576.0;
    if bytes as f64 >= GIB {
        format!("{:.2} GB", bytes as f64 / GIB)
    } else {
        format!("{:.0} MB", bytes as f64 / MIB)
    }
}

fn tier_rank(tier: SafetyTier) -> u8 {
    match tier {
        SafetyTier::Safe => 0,
        SafetyTier::Rebuildable => 1,
        SafetyTier::Guided => 2,
        SafetyTier::Protected => 3,
    }
}

fn build_headline_summary(rules: &[EvaluatedRule], totals: &TierTotals) -> (String, String) {
    let cleanable = totals.safe_bytes + totals.rebuildable_bytes;
    let top_guided = rules
        .iter()
        .filter(|r| r.tier == SafetyTier::Guided)
        .max_by_key(|r| r.total_physical_bytes);

    let clean_gb = cleanable as f64 / 1_073_741_824.0;
    let safe_gb = totals.safe_bytes as f64 / 1_073_741_824.0;

    let zh = match top_guided {
        Some(g) if g.total_physical_bytes >= 2 * 1_073_741_824 => {
            let g_name = g
                .i18n
                .get("zh-CN")
                .map(|x| x.name.as_str())
                .unwrap_or(&g.id);
            let g_gb = g.total_physical_bytes as f64 / 1_073_741_824.0;
            format!(
                "共发现 {:.1} GB 可直接清理缓存（其中 {:.1} GB 放心直清）；另定位到「{}」占 {:.1} GB，建议按指引瘦身或迁往其他盘。",
                clean_gb, safe_gb, g_name, g_gb
            )
        }
        _ if cleanable > 0 => format!(
            "共发现 {:.1} GB 可安全清理的缓存与残留（其中 {:.1} GB 为绿灯放心直清项）。",
            clean_gb, safe_gb
        ),
        _ => "当前盘符非常整洁，未发现明显的大体积缓存垃圾。".to_string(),
    };

    let en = match top_guided {
        Some(g) if g.total_physical_bytes >= 2 * 1_073_741_824 => {
            let g_name = g
                .i18n
                .get("en-US")
                .map(|x| x.name.as_str())
                .unwrap_or(&g.id);
            let g_gb = g.total_physical_bytes as f64 / 1_073_741_824.0;
            format!(
                "Found {:.1} GB of cleanable caches ({:.1} GB safe one-click). Also spotted '{}' taking {:.1} GB — recommended to compact or relocate.",
                clean_gb, safe_gb, g_name, g_gb
            )
        }
        _ if cleanable > 0 => format!(
            "Found {:.1} GB of cleanable caches and leftovers ({:.1} GB safe one-click).",
            clean_gb, safe_gb
        ),
        _ => "This drive looks clean — no major cache bloat detected.".to_string(),
    };

    (zh, en)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_split_jetbrains_folder() {
        assert_eq!(
            split_jetbrains_folder("IntelliJIdea2025.3"),
            Some(("IntelliJIdea".into(), "2025.3".into()))
        );
        assert_eq!(
            split_jetbrains_folder("WebStorm2026.1"),
            Some(("WebStorm".into(), "2026.1".into()))
        );
        assert_eq!(split_jetbrains_folder("Toolbox"), None);
        assert_eq!(split_jetbrains_folder("consentOptions"), None);
    }

    #[test]
    fn test_clean_appx_display_name() {
        assert_eq!(
            clean_appx_display_name("OpenAI.Codex_26.1209.5187.0_x64__2p2nqsd0c76g0"),
            "OpenAI.Codex"
        );
        assert_eq!(
            clean_appx_display_name("B9ECED6F.ArmouryCrate_6.7.6.0_x64__qmba6cd70vzyy"),
            "ArmouryCrate"
        );
        assert_eq!(
            clean_appx_display_name("Claude_19.9903.1.0_x64__pzs8sxrjxfjjc"),
            "Claude"
        );
    }

    #[test]
    #[ignore = "Live read-only C:\\ scan and diagnostic benchmark"]
    fn live_c_drive_readonly_smoke() {
        use std::sync::{atomic::AtomicBool, Arc};
        use crate::scanner::win32_walk::{scan_volume, DEFAULT_LARGE_FILE_MIN_BYTES};

        let cancel = Arc::new(AtomicBool::new(false));
        let summary = scan_volume(
            "smoke".into(),
            "C:\\",
            cancel,
            DEFAULT_LARGE_FILE_MIN_BYTES,
            |_| {},
        )
        .expect("live C: scan should succeed");

        println!(
            "=== Live C:\\ Scan: {} files, {} dirs, {:.2} GB scanned / {:.2} GB used (gap {:.2} GB), skipped {} reparse, {} cloud, {} denied, took {} ms ===",
            summary.scanned_files,
            summary.scanned_dirs,
            summary.scanned_physical_bytes as f64 / 1_073_741_824.0,
            summary.volume_used_bytes as f64 / 1_073_741_824.0,
            summary.unscanned_gap_bytes as f64 / 1_073_741_824.0,
            summary.skipped_reparse_points,
            summary.cloud_placeholder_files,
            summary.access_denied_dirs,
            summary.duration_ms
        );
        println!("Large files >=100MB found: {}", summary.large_files.len());

        let diag = evaluate_all_rules("C:\\").expect("rule evaluation should succeed");
        println!("Headline: {}", diag.headline_zh);
        println!(
            "Tiers: safe={} ({:.2} GB), rebuildable={} ({:.2} GB), guided={} ({:.2} GB), protected={} ({:.2} GB)",
            diag.tier_totals.safe_count,
            diag.tier_totals.safe_bytes as f64 / 1_073_741_824.0,
            diag.tier_totals.rebuildable_count,
            diag.tier_totals.rebuildable_bytes as f64 / 1_073_741_824.0,
            diag.tier_totals.guided_count,
            diag.tier_totals.guided_bytes as f64 / 1_073_741_824.0,
            diag.tier_totals.protected_count,
            diag.tier_totals.protected_bytes as f64 / 1_073_741_824.0,
        );
        for r in &diag.rules {
            println!(
                "  [{:?}] {} => {:.1} MB (locked={}, findings={})",
                r.tier,
                r.id,
                r.total_physical_bytes as f64 / 1_048_576.0,
                r.preflight_locked,
                r.findings.len()
            );
        }
        assert!(summary.scanned_files > 1000);
        assert!(!diag.rules.is_empty());
    }
}
