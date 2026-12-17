use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::os::windows::ffi::OsStringExt;
use std::path::Path;
use std::process::Command;

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
};

use crate::error::{AppResult, DiskWiseError};
use crate::preflight::version_check::{reg_open_read, reg_read_string};
use crate::scanner::attributes::{is_directory, is_reparse_point, to_wide_nul};
use crate::scanner::types::DirSummary;
use crate::scanner::win32_walk::{list_direct_children, measure_path_stats};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DirPurpose {
    InstalledApp,
    SoftwareContainer,
    PortableApp,
    GameLibrary,
    DevCode,
    DevToolchain,
    AiModels,
    ChatData,
    CloudDownload,
    MediaCreative,
    PersonalData,
    BackupVm,
    SystemCore,
    DiskWiseData,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledAppMatch {
    pub app_id: String,
    pub display_name: String,
    pub publisher: String,
    pub version: String,
    pub install_location: String,
    pub has_uninstaller: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirInsight {
    pub path: String,
    pub name: String,
    pub physical_bytes: u64,
    pub file_count: u64,
    pub dir_count: u64,
    pub purpose: DirPurpose,
    pub tag_zh: String,
    pub tag_en: String,
    pub description_zh: String,
    pub description_en: String,
    pub matched_app: Option<InstalledAppMatch>,
    pub contained_app_count: usize,
    pub sample_children: Vec<String>,
    pub can_drill_down: bool,
}

#[derive(Debug, Clone)]
pub struct RegistryInstalledApp {
    pub app_id: String,
    pub display_name: String,
    pub publisher: String,
    pub version: String,
    pub install_location: String,
    pub norm_install_dir: String,
    pub uninstall_string: Option<String>,
}

/// Reads all installed desktop applications from Windows Uninstall Registry hives
/// (`HKLM\...\Uninstall`, `HKLM\...\WOW6432Node\...\Uninstall`, `HKCU\...\Uninstall`).
pub fn load_installed_apps_registry() -> Vec<RegistryInstalledApp> {
    let hives: &[(HKEY, &str, &str)] = &[
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            "hklm64",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
            "hklm32",
        ),
        (
            HKEY_CURRENT_USER,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            "hkcu",
        ),
    ];

    let mut apps = Vec::new();
    let mut seen_names_dirs: HashSet<String> = HashSet::new();

    for &(root_hive, subkey_path, prefix) in hives {
        let Some(root_key) = reg_open_read(root_hive, subkey_path) else {
            continue;
        };

        let mut index = 0u32;
        loop {
            let mut name_buf = [0u16; 256];
            let mut name_len = name_buf.len() as u32;
            let status = unsafe {
                RegEnumKeyExW(
                    root_key,
                    index,
                    name_buf.as_mut_ptr(),
                    &mut name_len,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if status != 0 {
                break;
            }
            index += 1;

            let sub_name = OsString::from_wide(&name_buf[..name_len as usize])
                .to_string_lossy()
                .into_owned();
            let full_sub = format!("{}\\{}", subkey_path, sub_name);
            let Some(app_key) = reg_open_read(root_hive, &full_sub) else {
                continue;
            };

            let display_name = reg_read_string(app_key, "DisplayName").unwrap_or_default();
            let publisher = reg_read_string(app_key, "Publisher").unwrap_or_default();
            let version = reg_read_string(app_key, "DisplayVersion").unwrap_or_default();
            let install_loc = reg_read_string(app_key, "InstallLocation").unwrap_or_default();
            let display_icon = reg_read_string(app_key, "DisplayIcon").unwrap_or_default();
            let uninstall_str = reg_read_string(app_key, "UninstallString");
            unsafe { RegCloseKey(app_key) };

            let display_name = display_name.trim().to_string();
            if display_name.is_empty() {
                continue;
            }

            // Resolve installation folder from InstallLocation, falling back to DisplayIcon or UninstallString parent
            let resolved_dir = resolve_install_dir(
                &install_loc,
                &display_icon,
                uninstall_str.as_deref().unwrap_or(""),
            );
            let Some(dir) = resolved_dir else {
                continue;
            };

            let norm_dir = normalize_match_dir(&dir);
            if norm_dir.len() <= 3 || is_generic_container_dir(&norm_dir) {
                continue;
            }

            let dedup_key = format!("{}|{}", display_name.to_ascii_lowercase(), norm_dir);
            if !seen_names_dirs.insert(dedup_key) {
                continue;
            }

            apps.push(RegistryInstalledApp {
                app_id: format!("{}:{}", prefix, sub_name),
                display_name,
                publisher: publisher.trim().to_string(),
                version: version.trim().to_string(),
                install_location: dir,
                norm_install_dir: norm_dir,
                uninstall_string: uninstall_str.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
            });
        }

        unsafe { RegCloseKey(root_key) };
    }

    apps
}

/// Enriches a list of scanned directories (e.g. top-level directories on C:/D:/E:) with
/// human-readable purpose tags, installed software matches, game lists, and drill-down hints.
pub fn analyze_directories(dirs: &[DirSummary]) -> Vec<DirInsight> {
    let apps = load_installed_apps_registry();
    dirs.iter()
        .filter(|d| d.name != "(Root Files)" && d.physical_bytes > 0)
        .map(|d| interpret_single_dir(d, &apps))
        .collect()
}

/// Drills down into a specific directory (e.g., `D:\Program Files`, `D:\SteamLibrary\steamapps\common`,
/// `D:\Software`), measuring all direct subdirectories in parallel and classifying every one!
pub fn inspect_directory_children_insights(parent_dir: &str) -> AppResult<Vec<DirInsight>> {
    let parent = Path::new(parent_dir);
    if !parent.is_dir() {
        return Err(DiskWiseError::InvalidPath(format!(
            "Directory does not exist: {}",
            parent_dir
        )));
    }

    let raw_children = list_direct_children(parent);
    let subdirs: Vec<(String, String)> = raw_children
        .into_iter()
        .filter(|(_, _, attrs, _)| is_directory(*attrs) && !is_reparse_point(*attrs))
        .map(|(name, full_path, _, _)| (name, full_path))
        .collect();

    if subdirs.is_empty() {
        return Ok(Vec::new());
    }

    let apps = load_installed_apps_registry();
    let next_idx = std::sync::atomic::AtomicUsize::new(0);
    let results_mutex = std::sync::Mutex::new(Vec::<DirInsight>::new());
    let worker_count = std::thread::available_parallelism()
        .map(|n| n.get().clamp(4, 8))
        .unwrap_or(6)
        .min(subdirs.len().max(1));

    std::thread::scope(|s| {
        for _ in 0..worker_count {
            s.spawn(|| {
                let mut local = Vec::new();
                loop {
                    let i = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if i >= subdirs.len() {
                        break;
                    }
                    let (name, full_path) = &subdirs[i];
                    let stats = measure_path_stats(Path::new(full_path));
                    if stats.physical_bytes == 0 {
                        continue;
                    }
                    let summary = DirSummary {
                        path: full_path.clone(),
                        name: name.clone(),
                        physical_bytes: stats.physical_bytes,
                        file_count: stats.file_count,
                        dir_count: stats.dir_count,
                    };
                    local.push(interpret_single_dir(&summary, &apps));
                }
                if !local.is_empty() {
                    if let Ok(mut g) = results_mutex.lock() {
                        g.extend(local);
                    }
                }
            });
        }
    });

    let mut list = results_mutex.into_inner().unwrap_or_default();
    list.sort_by_key(|d| std::cmp::Reverse(d.physical_bytes));
    Ok(list)
}

/// Safely launches the official uninstaller for an installed application identified by its
/// verified Windows Registry `app_id` (NEVER executes arbitrary strings from the frontend!).
pub fn launch_registered_uninstaller(app_id: &str) -> AppResult<String> {
    let apps = load_installed_apps_registry();
    let app = apps
        .into_iter()
        .find(|a| a.app_id == app_id)
        .ok_or_else(|| DiskWiseError::InvalidPath("该软件未在系统卸载注册表中找到，请通过 Windows 设置卸载。".into()))?;

    let uninstall_cmd = app
        .uninstall_string
        .ok_or_else(|| DiskWiseError::Other("该软件未注册官方卸载命令行，请打开 Windows「安装的应用」手动卸载。".into()))?;

    // Launch via cmd /C start so GUI uninstallers and MsiExec both run cleanly without blocking DiskWise
    Command::new("cmd.exe")
        .args(["/C", "start", "", "/B"])
        .arg(&uninstall_cmd)
        .spawn()
        .or_else(|_| {
            // Fallback for quoted UninstallString with arguments (e.g. `"C:\Program Files\App\unins000.exe" /SILENT`)
            Command::new("cmd.exe")
                .raw_arg(format!("/C {}", uninstall_cmd))
                .spawn()
        })?;

    Ok(app.display_name)
}

use std::os::windows::process::CommandExt;

/// Builds a drive-aware intelligent headline for non-system drives (D:, E:, external drives)
/// summarizing installed software, games, and developer/data directories.
pub fn build_non_system_drive_headline(
    target_root: &str,
    total_scanned_bytes: u64,
    insights: &[DirInsight],
) -> (String, String) {
    let total_gb = total_scanned_bytes as f64 / 1_073_741_824.0;
    let mut app_bytes = 0u64;
    let mut app_count = 0usize;
    let mut game_bytes = 0u64;
    let mut dev_bytes = 0u64;

    for item in insights {
        match item.purpose {
            DirPurpose::InstalledApp | DirPurpose::PortableApp => {
                app_bytes += item.physical_bytes;
                app_count += 1;
            }
            DirPurpose::SoftwareContainer => {
                app_bytes += item.physical_bytes;
                app_count += item.contained_app_count.max(1);
            }
            DirPurpose::GameLibrary => {
                game_bytes += item.physical_bytes;
            }
            DirPurpose::DevCode | DirPurpose::DevToolchain | DirPurpose::AiModels => {
                dev_bytes += item.physical_bytes;
            }
            _ => {}
        }
    }

    let mut parts_zh = Vec::new();
    let mut parts_en = Vec::new();
    if app_bytes > 0 {
        parts_zh.push(format!(
            "软件目录约 {:.1} GB（关联 {} 个已装软件）",
            app_bytes as f64 / 1_073_741_824.0,
            app_count
        ));
        parts_en.push(format!(
            "{:.1} GB in software ({} installed apps)",
            app_bytes as f64 / 1_073_741_824.0,
            app_count
        ));
    }
    if game_bytes > 0 {
        parts_zh.push(format!("游戏库 {:.1} GB", game_bytes as f64 / 1_073_741_824.0));
        parts_en.push(format!("{:.1} GB in games", game_bytes as f64 / 1_073_741_824.0));
    }
    if dev_bytes > 0 {
        parts_zh.push(format!("开发/工具/AI {:.1} GB", dev_bytes as f64 / 1_073_741_824.0));
        parts_en.push(format!("{:.1} GB in dev/AI", dev_bytes as f64 / 1_073_741_824.0));
    }

    if parts_zh.is_empty() {
        return (
            format!(
                "{} 共扫描 {:.1} GB，可进入「目录透视」逐层查看每个文件夹的具体用途。",
                target_root, total_gb
            ),
            format!(
                "Scanned {:.1} GB on {}. Open Directory Insights to inspect what each folder is used for.",
                total_gb, target_root
            ),
        );
    }

    (
        format!(
            "{} 共扫描 {:.1} GB：{}。前往「目录透视」可下钻查看具体软件并卸载闲置程序。",
            target_root,
            total_gb,
            parts_zh.join("、")
        ),
        format!(
            "Scanned {:.1} GB on {}: {}. Open Directory Insights to drill down and uninstall unused apps.",
            total_gb,
            target_root,
            parts_en.join(", ")
        ),
    )
}

fn interpret_single_dir(dir: &DirSummary, apps: &[RegistryInstalledApp]) -> DirInsight {
    let norm = normalize_match_dir(&dir.path);
    let lower_name = dir.name.to_ascii_lowercase();
    let path_obj = Path::new(&dir.path);
    let can_drill = dir.dir_count > 0;

    // 0. Core OS, user profile roots, and OEM factory backups take priority over registry matching
    //    so a misconfigured app path can never hijack `C:\Users`, `C:\Windows`, or `C:\ProgramData`.
    if let Some(root_insight) = match_priority_os_or_oem_root(&lower_name, &norm, dir, can_drill) {
        return root_insight;
    }

    // 1. Exact match against Windows Uninstall Registry
    if let Some(app) = apps.iter().find(|a| a.norm_install_dir == norm) {
        let pub_ver = format_publisher_version(&app.publisher, &app.version);
        return DirInsight {
            path: dir.path.clone(),
            name: dir.name.clone(),
            physical_bytes: dir.physical_bytes,
            file_count: dir.file_count,
            dir_count: dir.dir_count,
            purpose: DirPurpose::InstalledApp,
            tag_zh: "已安装软件".into(),
            tag_en: "Installed App".into(),
            description_zh: format!(
                "「{}」的程序安装目录{}。如不再使用，可点击右侧按钮启动官方卸载程序。",
                app.display_name, pub_ver
            ),
            description_en: format!(
                "Installation directory for '{}' {}. Launch its official uninstaller if unused.",
                app.display_name, pub_ver
            ),
            matched_app: Some(InstalledAppMatch {
                app_id: app.app_id.clone(),
                display_name: app.display_name.clone(),
                publisher: app.publisher.clone(),
                version: app.version.clone(),
                install_location: app.install_location.clone(),
                has_uninstaller: app.uninstall_string.is_some(),
            }),
            contained_app_count: 1,
            sample_children: Vec::new(),
            can_drill_down: can_drill,
        };
    }

    // 2. Check Steam / Game libraries first (super common on D:/E: drives!)
    if let Some(steam_games) = detect_steam_library_games(path_obj) {
        let sample: Vec<String> = steam_games.iter().take(5).cloned().collect();
        let zh = if sample.is_empty() {
            "Steam 游戏库目录（可在 Steam 客户端中卸载不玩的游戏）。".to_string()
        } else {
            format!(
                "Steam 游戏库（共 {} 款游戏）：{} 等。可在 Steam 中管理卸载。",
                steam_games.len(),
                sample.join("、")
            )
        };
        let en = if sample.is_empty() {
            "Steam Game Library folder (uninstall titles inside Steam).".to_string()
        } else {
            format!(
                "Steam Library ({} games): {}.",
                steam_games.len(),
                sample.join(", ")
            )
        };
        return make_insight(
            dir,
            DirPurpose::GameLibrary,
            "游戏库",
            "Game Library",
            zh,
            en,
            0,
            sample,
            can_drill,
        );
    }

    // 3. Container directory hosting multiple installed programs (e.g., `D:\Program Files`, `D:\Software`, `D:\Apps`)
    let prefix = format!("{}\\", norm);
    let contained_apps: Vec<&RegistryInstalledApp> = apps
        .iter()
        .filter(|a| a.norm_install_dir.starts_with(&prefix))
        .collect();
    if !contained_apps.is_empty() {
        let mut names: Vec<String> = contained_apps
            .iter()
            .map(|a| a.display_name.clone())
            .collect();
        names.sort();
        names.dedup();
        let sample: Vec<String> = names.iter().take(5).cloned().collect();
        let zh = format!(
            "软件安装总目录，包含 {} 个已注册软件（如 {} 等）。点击「深入查看」可逐个查看大小并卸载闲置软件。",
            names.len(),
            sample.join("、")
        );
        let en = format!(
            "Software folder hosting {} installed app(s) (e.g., {}). Drill down to inspect and uninstall.",
            names.len(),
            sample.join(", ")
        );
        return make_insight(
            dir,
            DirPurpose::SoftwareContainer,
            "软件安装合集",
            "Installed Apps Folder",
            zh,
            en,
            names.len(),
            sample,
            can_drill,
        );
    }

    // 4. Known Windows Core & Well-Known Folder Fingerprints
    if let Some(known) = match_well_known_folder(&lower_name, &norm, dir, can_drill) {
        return known;
    }

    // 5. Shallow content inspection (direct children: .git, build manifests, .exe PE version info, game markers, AI models)
    let children = list_direct_children(path_obj);
    let mut child_names_lower: HashSet<String> = HashSet::new();
    let mut exe_files: Vec<(String, String)> = Vec::new();
    let mut has_uninstaller_exe = false;
    let mut child_dirs_sample: Vec<String> = Vec::new();
    let mut ai_model_count = 0usize;
    let mut media_count = 0usize;

    for (cname, cpath, attrs, _) in &children {
        let cl = cname.to_ascii_lowercase();
        child_names_lower.insert(cl.clone());
        if is_directory(*attrs) {
            if child_dirs_sample.len() < 5 {
                child_dirs_sample.push(cname.clone());
            }
        } else if cl.ends_with(".exe") {
            if cl.starts_with("unins") || cl.contains("uninstall") {
                has_uninstaller_exe = true;
            } else if exe_files.len() < 4 {
                exe_files.push((cname.clone(), cpath.clone()));
            }
        } else if cl.ends_with(".gguf")
            || cl.ends_with(".safetensors")
            || cl.ends_with(".onnx")
            || cl.ends_with(".ckpt")
        {
            ai_model_count += 1;
        } else if cl.ends_with(".mp4")
            || cl.ends_with(".mkv")
            || cl.ends_with(".mov")
            || cl.ends_with(".jpg")
            || cl.ends_with(".png")
        {
            media_count += 1;
        }
    }

    // Check Game directory heuristics
    if child_names_lower.contains(".egstore")
        || child_names_lower.contains("rail_apps")
        || child_names_lower.contains("steamapps")
        || child_names_lower.iter().any(|n| n.ends_with("_data") || n == "engine")
        || lower_name.contains("game")
        || lower_name.contains("steam")
        || lower_name.contains("wegame")
        || lower_name.contains("epic")
        || lower_name.contains("riot")
        || lower_name.contains("游戏")
    {
        return make_insight(
            dir,
            DirPurpose::GameLibrary,
            "游戏目录",
            "Game Folder",
            "检测到游戏平台或游戏本体目录，可深入查看具体游戏或通过游戏平台卸载。".into(),
            "Game platform or installed game directory — drill down or manage via your game launcher.".into(),
            0,
            child_dirs_sample,
            can_drill,
        );
    }

    // Check Developer code repository / workspace
    if child_names_lower.contains(".git")
        || child_names_lower.contains("pom.xml")
        || child_names_lower.contains("package.json")
        || child_names_lower.contains("cargo.toml")
        || child_names_lower.contains("pyproject.toml")
        || child_names_lower.contains("build.gradle")
        || child_names_lower.iter().any(|n| n.ends_with(".sln"))
    {
        return make_insight(
            dir,
            DirPurpose::DevCode,
            "开发代码项目",
            "Dev Project",
            "包含源代码与构建配置（如 .git / package.json / pom.xml / Cargo.toml），请勿误删，可清理内部构建产物（target / node_modules / dist）。".into(),
            "Source code repository (.git / build manifest). Keep source files; only clean build outputs if needed.".into(),
            0,
            child_dirs_sample,
            can_drill,
        );
    }

    // Check Portable / Unregistered Software via PE Version Info on `.exe`
    if !exe_files.is_empty() || has_uninstaller_exe {
        let mut pe_labels = Vec::new();
        for (ename, epath) in &exe_files {
            if let Some(desc) = read_pe_product_or_desc(Path::new(epath)) {
                pe_labels.push(format!("{} ({})", desc, ename));
            } else {
                pe_labels.push(ename.clone());
            }
        }
        let hint_zh = if has_uninstaller_exe {
            format!(
                "检测到绿色软件或未注册安装目录（含卸载程序与 {}），确认不用后可运行目录内卸载程序或清理。",
                pe_labels.join("、")
            )
        } else {
            format!(
                "绿色便携软件 / 程序目录（检测到可执行文件：{}）。",
                pe_labels.join("、")
            )
        };
        let hint_en = format!(
            "Portable or unregistered software folder (executables: {}).",
            pe_labels.join(", ")
        );
        return make_insight(
            dir,
            DirPurpose::PortableApp,
            "便携/程序目录",
            "Portable Software",
            hint_zh,
            hint_en,
            0,
            pe_labels,
            can_drill,
        );
    }

    // Check AI Models
    if ai_model_count > 0
        || lower_name.contains("ollama")
        || lower_name.contains("huggingface")
        || lower_name.contains("modelscope")
        || lower_name.contains("comfyui")
        || lower_name.contains("llm")
        || lower_name.contains("models")
    {
        return make_insight(
            dir,
            DirPurpose::AiModels,
            "AI 模型目录",
            "AI Models",
            "存放本地 AI 大模型权重或推理工具（如 Ollama / HuggingFace / ComfyUI），单个模型常占数 GB。".into(),
            "Local AI model weights or inference workspace.".into(),
            0,
            child_dirs_sample,
            can_drill,
        );
    }

    // Check Developer Workspace / Toolchain Container by name or nested `.git`
    let has_nested_git = children
        .iter()
        .take(12)
        .any(|(_, cp, attrs, _)| is_directory(*attrs) && Path::new(cp).join(".git").exists());
    if has_nested_git
        || lower_name.contains("code")
        || lower_name.contains("workspace")
        || lower_name.contains("project")
        || lower_name.contains("github")
        || lower_name.contains("repos")
    {
        return make_insight(
            dir,
            DirPurpose::DevCode,
            "代码工作区",
            "Code Workspace",
            format!(
                "开发代码与项目总目录（含 {} 等子目录），可深入查看占用最大的项目或其编译缓存。",
                if child_dirs_sample.is_empty() {
                    dir.name.clone()
                } else {
                    child_dirs_sample.join("、")
                }
            ),
            "Developer code workspace containing multiple repositories/projects.".into(),
            0,
            child_dirs_sample,
            can_drill,
        );
    }

    if media_count >= 3 {
        return make_insight(
            dir,
            DirPurpose::MediaCreative,
            "影音/图片目录",
            "Media Files",
            "包含多个视频或图片文件，可打开目录确认是否需要整理归档。".into(),
            "Contains video or image media files.".into(),
            0,
            child_dirs_sample,
            can_drill,
        );
    }

    let sample_note_zh = if child_dirs_sample.is_empty() {
        "暂未匹配到已知软件特征，可点击「打开目录」或「深入查看」人工确认用途。".to_string()
    } else {
        format!(
            "暂未匹配到系统注册软件，内部包含：{}。可点击「深入查看」逐层定位大户。",
            child_dirs_sample.join("、")
        )
    };
    let sample_note_en = if child_dirs_sample.is_empty() {
        "Unclassified folder — open or drill down to inspect its contents.".to_string()
    } else {
        format!(
            "Unclassified folder containing: {}. Drill down to inspect.",
            child_dirs_sample.join(", ")
        )
    };

    make_insight(
        dir,
        DirPurpose::Unknown,
        "普通 / 自定义目录",
        "Custom Folder",
        sample_note_zh,
        sample_note_en,
        0,
        child_dirs_sample,
        can_drill,
    )
}

fn match_priority_os_or_oem_root(
    lower_name: &str,
    norm: &str,
    dir: &DirSummary,
    can_drill: bool,
) -> Option<DirInsight> {
    if norm == r"c:\windows"
        || lower_name == "$recycle.bin"
        || lower_name == "system volume information"
        || norm == r"c:\recovery"
    {
        return Some(make_insight(
            dir,
            DirPurpose::SystemCore,
            "Windows 系统核心",
            "Windows System",
            "操作系统核心或恢复环境目录，请勿手动删除；如需清理系统残留请前往「智能清理」或「系统瘦身」。".into(),
            "Core Windows OS or recovery directory — never delete manually.".into(),
            0,
            Vec::new(),
            can_drill,
        ));
    }
    if norm.len() == 8 && norm.ends_with(r":\users") {
        return Some(make_insight(
            dir,
            DirPurpose::PersonalData,
            "用户与软件数据",
            "User Profiles",
            "存放所有用户桌面、文档、下载和 AppData 软件缓存，通常是 C 盘空间占用的最大头。点击「深入查看」可定位具体账户目录。".into(),
            "User profiles (Desktop, Documents, Downloads, and AppData caches). Drill down to inspect.".into(),
            0,
            Vec::new(),
            can_drill,
        ));
    }
    if norm.len() == 14 && norm.ends_with(r":\programdata") {
        return Some(make_insight(
            dir,
            DirPurpose::SystemCore,
            "系统共享软件数据",
            "Shared ProgramData",
            "Windows 与各桌面软件的全局共享配置、驱动安装包和缓存目录（隐藏系统目录）。请勿整目录删除，可在「智能清理」中按规则安全瘦身。".into(),
            "Shared Windows & application data directory — never delete wholesale; use Smart Cleanup.".into(),
            0,
            Vec::new(),
            can_drill,
        ));
    }
    if matches!(norm, r"c:\esupport" | r"c:\drivers" | r"c:\swsetup" | r"c:\dell") {
        return Some(make_insight(
            dir,
            DirPurpose::BackupVm,
            "品牌机出厂驱动备份",
            "OEM Driver Backup",
            "品牌机预装在 C 盘根目录的出厂驱动安装包（平时不运行）。可在「智能清理 → 三档引导」中一键安全迁移至 D 盘备份。".into(),
            "OEM factory driver installer backup — relocate safely to D: via Smart Cleanup.".into(),
            0,
            Vec::new(),
            can_drill,
        ));
    }
    None
}

fn match_well_known_folder(
    lower_name: &str,
    norm: &str,
    dir: &DirSummary,
    can_drill: bool,
) -> Option<DirInsight> {
    if norm == r"c:\windows" || lower_name == "$recycle.bin" || lower_name == "system volume information" {
        return Some(make_insight(
            dir,
            DirPurpose::SystemCore,
            "Windows 系统核心",
            "Windows System",
            "操作系统核心目录，请勿手动删除；如需清理系统残留请前往「智能清理」或「系统瘦身」。".into(),
            "Core Windows OS directory — never delete manually.".into(),
            0,
            Vec::new(),
            can_drill,
        ));
    }
    if lower_name == "users" {
        return Some(make_insight(
            dir,
            DirPurpose::PersonalData,
            "用户与软件数据",
            "User Profiles",
            "存放所有用户桌面、文档、下载和 AppData 软件缓存，通常是 C 盘空间占用的最大头。".into(),
            "User profiles (Desktop, Documents, Downloads, and AppData caches).".into(),
            0,
            Vec::new(),
            can_drill,
        ));
    }
    if lower_name == "diskwise" || lower_name == "yugongyipan" {
        return Some(make_insight(
            dir,
            DirPurpose::DiskWiseData,
            "DiskWise 迁移数据",
            "DiskWise Relocated",
            "由磁盘迁移工具从 C 盘安全搬出的软件数据/缓存目录，请勿手动删除（如需恢复请在「迁移与瘦身」中一键还原）。".into(),
            "Data safely relocated from C: drive — manage or restore inside Toolbox.".into(),
            0,
            Vec::new(),
            can_drill,
        ));
    }
    if norm.contains(r"\.adspower_global")
        || lower_name == ".adspower_global"
        || lower_name == "adspower_global"
        || lower_name == "bitbrowser"
        || lower_name == "hubstudio"
        || lower_name == "morelogin"
    {
        let (zh, en) = if lower_name == "cache" && norm.contains(r"\.adspower_global") {
            (
                "AdsPower 指纹浏览器的各环境（Profile）本地数据目录（含网页缓存、LocalStorage 与未同步登录态）。⚠️ 切勿直接整目录硬删，请优先在 AdsPower 设置中清理「已删除环境残留」。".to_string(),
                "AdsPower per-profile local browser data (includes cache, LocalStorage, and session state). Clean inside AdsPower Settings rather than hard-deleting.".to_string(),
            )
        } else {
            (
                "指纹浏览器（AdsPower / BitBrowser / HubStudio / MoreLogin）本地多开环境数据目录，常占 20~100 GB。切勿盲删内部 cache，请优先在客户端设置中清理废弃环境；若已彻底卸载不用才可整体删除。".to_string(),
                "Fingerprint browser (AdsPower / BitBrowser / HubStudio / MoreLogin) profile data. Clean unused profiles inside the app settings unless completely uninstalled.".to_string(),
            )
        };
        return Some(make_insight(
            dir,
            DirPurpose::ChatData,
            "指纹浏览器数据",
            "Fingerprint Browser",
            zh,
            en,
            0,
            Vec::new(),
            can_drill,
        ));
    }
    if lower_name.contains("wechat")
        || lower_name.contains("xwechat")
        || lower_name.contains("wxwork")
        || lower_name.contains("tencent files")
        || lower_name.contains("dingtalk")
    {
        return Some(make_insight(
            dir,
            DirPurpose::ChatData,
            "聊天记录与文件",
            "IM Chat Data",
            "微信 / 企业微信 / QQ / 钉钉聊天数据与接收文件目录，请在对应软件「存储空间管理」内按需清理。".into(),
            "IM chat history and received files — clean inside the client app settings.".into(),
            0,
            Vec::new(),
            can_drill,
        ));
    }
    if lower_name.contains("baidunetdisk")
        || lower_name.contains("quark")
        || lower_name.contains("aliyundrive")
        || lower_name.contains("xunlei")
        || lower_name.contains("thunder")
        || lower_name.contains("网盘")
        || lower_name == "downloads"
        || lower_name == "download"
    {
        return Some(make_insight(
            dir,
            DirPurpose::CloudDownload,
            "下载 / 网盘目录",
            "Downloads / Cloud",
            "浏览器或网盘客户端的下载目录，常沉淀大量已装完的旧安装包、压缩包和视频。".into(),
            "Browser or cloud drive download folder — often holds old installers and archives.".into(),
            0,
            Vec::new(),
            can_drill,
        ));
    }
    if lower_name.contains("devtools")
        || lower_name.contains("sdk")
        || lower_name.contains("jdk")
        || lower_name.contains("maven")
        || lower_name.contains("gradle")
        || lower_name.contains("conda")
        || lower_name.contains("python")
        || lower_name.contains("node")
        || lower_name.contains("rust")
        || lower_name.contains("jetbrains")
        || lower_name.contains("vsbuildtools")
    {
        return Some(make_insight(
            dir,
            DirPurpose::DevToolchain,
            "开发工具链 / 依赖",
            "Dev Toolchain",
            "编程语言工具链、SDK、IDE 或包依赖仓库（如 Rust / VS Build Tools / JDK / Maven / Gradle）。".into(),
            "Developer SDKs, compilers, IDEs, or dependency caches.".into(),
            0,
            Vec::new(),
            can_drill,
        ));
    }
    if lower_name.contains("backup")
        || lower_name.contains("vmware")
        || lower_name.contains("virtualbox")
        || lower_name.contains("hyper-v")
        || lower_name.contains("vhd")
        || lower_name.contains("iso")
        || lower_name.contains("备份")
    {
        return Some(make_insight(
            dir,
            DirPurpose::BackupVm,
            "备份 / 虚拟机镜像",
            "Backup / VM",
            "系统备份、虚拟机磁盘或 ISO 镜像目录，通常体积庞大，可确认是否保留过期备份。".into(),
            "Backups, virtual machine disks, or ISO images.".into(),
            0,
            Vec::new(),
            can_drill,
        ));
    }
    if lower_name.contains("jianying")
        || lower_name.contains("capcut")
        || lower_name.contains("adobe")
        || lower_name.contains("movies")
        || lower_name.contains("videos")
        || lower_name.contains("photos")
        || lower_name.contains("music")
        || lower_name.contains("视频")
        || lower_name.contains("照片")
    {
        return Some(make_insight(
            dir,
            DirPurpose::MediaCreative,
            "音视频与创作",
            "Media & Creative",
            "视频剪辑工程、影视或个人照片音乐目录。".into(),
            "Video editing projects, movies, music, or photo library.".into(),
            0,
            Vec::new(),
            can_drill,
        ));
    }
    if lower_name == "userdata" || lower_name == "desktop" || lower_name == "documents" {
        return Some(make_insight(
            dir,
            DirPurpose::PersonalData,
            "个人文档目录",
            "Personal Files",
            "个人桌面、文档或已从 C 盘迁出的个人文件夹，包含重要工作资料。".into(),
            "Personal documents or relocated user shell folders.".into(),
            0,
            Vec::new(),
            can_drill,
        ));
    }
    None
}

fn detect_steam_library_games(dir: &Path) -> Option<Vec<String>> {
    let steamapps = if dir
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.eq_ignore_ascii_case("steamapps"))
        .unwrap_or(false)
    {
        dir.to_path_buf()
    } else {
        dir.join("steamapps")
    };

    if !steamapps.is_dir() {
        return None;
    }

    let mut games = Vec::new();
    if let Ok(entries) = fs::read_dir(&steamapps) {
        for entry in entries.flatten() {
            let p = entry.path();
            let fname = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if fname.starts_with("appmanifest_") && fname.ends_with(".acf") {
                if let Ok(raw) = fs::read_to_string(&p) {
                    if let Some(name) = parse_steam_acf_name(&raw) {
                        games.push(name);
                    }
                }
            }
        }
    }
    games.sort();
    Some(games)
}

pub(crate) fn parse_steam_acf_name(acf_content: &str) -> Option<String> {
    for line in acf_content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("\"name\"") {
            let rest = trimmed.trim_start_matches("\"name\"").trim();
            let val = rest.trim_matches('"').trim();
            if !val.is_empty() {
                return Some(val.to_string());
            }
        }
    }
    None
}

/// Reads Win32 PE Version Resource (`ProductName` or `FileDescription`) from an `.exe` file
/// so portable or unregistered apps can still be identified in plain language!
fn read_pe_product_or_desc(exe_path: &Path) -> Option<String> {
    let wide = to_wide_nul(&exe_path.to_string_lossy());
    let mut handle = 0u32;
    let size = unsafe { GetFileVersionInfoSizeW(wide.as_ptr(), &mut handle) };
    if size == 0 || size > 4 * 1024 * 1024 {
        return None;
    }

    let mut buf = vec![0u8; size as usize];
    let ok = unsafe { GetFileVersionInfoW(wide.as_ptr(), 0, size, buf.as_mut_ptr() as *mut _) };
    if ok == 0 {
        return None;
    }

    // Query translation table to find language/codepage pairs
    let trans_key = to_wide_nul(r"\VarFileInfo\Translation");
    let mut trans_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
    let mut trans_len = 0u32;

    let mut lang_cp_pairs: Vec<(u16, u16)> = Vec::new();
    if unsafe {
        VerQueryValueW(
            buf.as_ptr() as *const _,
            trans_key.as_ptr(),
            &mut trans_ptr,
            &mut trans_len,
        )
    } != 0
        && !trans_ptr.is_null()
        && trans_len >= 4
    {
        let words = unsafe { std::slice::from_raw_parts(trans_ptr as *const u16, 2) };
        lang_cp_pairs.push((words[0], words[1]));
    }
    // Common fallbacks (US English Unicode, Chinese Simplified Unicode)
    lang_cp_pairs.push((0x0409, 0x04B0));
    lang_cp_pairs.push((0x0804, 0x04B0));

    for (lang, cp) in lang_cp_pairs {
        for field in ["ProductName", "FileDescription"] {
            let query = format!(r"\StringFileInfo\{:04x}{:04x}\{}", lang, cp, field);
            let wq = to_wide_nul(&query);
            let mut val_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
            let mut val_len = 0u32;
            if unsafe {
                VerQueryValueW(
                    buf.as_ptr() as *const _,
                    wq.as_ptr(),
                    &mut val_ptr,
                    &mut val_len,
                )
            } != 0
                && !val_ptr.is_null()
                && val_len > 1
            {
                let slice =
                    unsafe { std::slice::from_raw_parts(val_ptr as *const u16, val_len as usize) };
                let nul_pos = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
                let text = OsString::from_wide(&slice[..nul_pos])
                    .to_string_lossy()
                    .trim()
                    .to_string();
                if !text.is_empty() && text.len() <= 80 {
                    return Some(text);
                }
            }
        }
    }

    None
}

fn resolve_install_dir(install_loc: &str, display_icon: &str, uninstall_str: &str) -> Option<String> {
    let cleaned_loc = install_loc.trim().trim_matches('"').trim_end_matches('\\');
    if !cleaned_loc.is_empty() && Path::new(cleaned_loc).is_dir() {
        return Some(cleaned_loc.to_string());
    }

    // Try DisplayIcon (`"C:\Path\App.exe",0`)
    if let Some(exe) = extract_exe_path(display_icon) {
        if let Some(parent) = Path::new(&exe).parent() {
            if parent.is_dir() {
                return Some(parent.to_string_lossy().into_owned());
            }
        }
    }

    // Try UninstallString (`"C:\Path\unins000.exe"`) — skip `msiexec` in System32
    if let Some(exe) = extract_exe_path(uninstall_str) {
        let lower = exe.to_ascii_lowercase();
        if !lower.contains(r"\windows\system32") && !lower.contains("msiexec") {
            if let Some(parent) = Path::new(&exe).parent() {
                if parent.is_dir() {
                    return Some(parent.to_string_lossy().into_owned());
                }
            }
        }
    }

    None
}

fn extract_exe_path(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let candidate = if let Some(rest) = s.strip_prefix('"') {
        rest.split('"').next()?
    } else {
        // Prefer matching up to `.exe` so unquoted paths containing spaces (e.g. `C:\Users\ROG STRIX\...`)
        // are NEVER truncated at the username space!
        let lower = s.to_ascii_lowercase();
        if let Some(exe_pos) = lower.find(".exe") {
            &s[..exe_pos + 4]
        } else {
            s.split(',').next()?.trim()
        }
    };
    let clean = candidate.trim();
    if clean.len() >= 4 && clean.as_bytes()[1] == b':' {
        Some(clean.to_string())
    } else {
        None
    }
}

fn normalize_match_dir(path: &str) -> String {
    path.trim()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

fn is_generic_container_dir(norm: &str) -> bool {
    matches!(
        norm,
        r"c:\program files"
            | r"c:\program files (x86)"
            | r"c:\windows"
            | r"c:\windows\system32"
            | r"c:\programdata"
            | r"c:\users"
            | r"c:\recovery"
            | r"d:\program files"
            | r"d:\program files (x86)"
            | r"e:\program files"
    ) || norm.ends_with(r"\appdata")
        || norm.ends_with(r"\appdata\local")
        || norm.ends_with(r"\appdata\roaming")
        || norm.ends_with(r"\appdata\local\programs")
}

fn format_publisher_version(publisher: &str, version: &str) -> String {
    match (publisher.is_empty(), version.is_empty()) {
        (true, true) => String::new(),
        (false, true) => format!("（{}）", publisher),
        (true, false) => format!("（v{}）", version),
        (false, false) => format!("（{} · v{}）", publisher, version),
    }
}

#[allow(clippy::too_many_arguments)]
fn make_insight(
    dir: &DirSummary,
    purpose: DirPurpose,
    tag_zh: &str,
    tag_en: &str,
    description_zh: String,
    description_en: String,
    contained_app_count: usize,
    sample_children: Vec<String>,
    can_drill_down: bool,
) -> DirInsight {
    DirInsight {
        path: dir.path.clone(),
        name: dir.name.clone(),
        physical_bytes: dir.physical_bytes,
        file_count: dir.file_count,
        dir_count: dir.dir_count,
        purpose,
        tag_zh: tag_zh.to_string(),
        tag_en: tag_en.to_string(),
        description_zh,
        description_en,
        matched_app: None,
        contained_app_count,
        sample_children,
        can_drill_down,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_steam_acf_name() {
        let acf = r#"
"AppState"
{
	"appid"		"2358720"
	"name"		"Black Myth: Wukong"
	"StateFlags"		"4"
}
"#;
        assert_eq!(
            parse_steam_acf_name(acf).as_deref(),
            Some("Black Myth: Wukong")
        );
    }

    #[test]
    fn test_load_installed_apps_registry_non_empty() {
        let apps = load_installed_apps_registry();
        assert!(!apps.is_empty(), "Windows Uninstall registry should list installed apps");
    }

    #[test]
    fn test_extract_exe_path_preserves_spaces_in_username() {
        let raw = r"C:\Users\Jane Doe\AppData\Local\Programs\ExampleApp\ExampleApp.exe,0";
        assert_eq!(
            extract_exe_path(raw).as_deref(),
            Some(r"C:\Users\Jane Doe\AppData\Local\Programs\ExampleApp\ExampleApp.exe")
        );
    }

    #[test]
    fn test_users_root_never_misclassified_as_single_installed_app() {
        let fake_apps = vec![RegistryInstalledApp {
            app_id: "HKCU:BadApp".into(),
            display_name: "BadApp".into(),
            publisher: "Test".into(),
            version: "1.0".into(),
            install_location: r"C:\Users".into(),
            norm_install_dir: r"c:\users".into(),
            uninstall_string: Some(r"C:\Users\uninst.exe".into()),
        }];
        let users_dir = DirSummary {
            path: r"C:\Users".into(),
            name: "Users".into(),
            physical_bytes: 10_000_000_000,
            file_count: 1000,
            dir_count: 5,
        };
        let insight = interpret_single_dir(&users_dir, &fake_apps);
        assert_eq!(insight.purpose, DirPurpose::PersonalData);
        assert!(insight.matched_app.is_none());
    }
}
