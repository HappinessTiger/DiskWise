use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use uuid::Uuid;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_MULTI_SZ,
    REG_SZ,
};

use crate::error::{AppResult, DiskWiseError};
use crate::preflight::process_check::snapshot_running_processes;
use crate::preflight::reference_check::diagnose_windows_upgrade_state;
use crate::preflight::version_check::{reg_open_read, reg_read_string};
use crate::rules::path_resolver::expand_env_vars;
use crate::scanner::attributes::to_wide_nul;
use crate::scanner::disk_info::{is_elevated, list_drives, query_drive_info, system_drive_letter};
use crate::scanner::win32_walk::measure_path_stats;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonalFolderInfo {
    pub id: String,
    pub label_zh: String,
    pub label_en: String,
    pub current_path: String,
    pub on_system_drive: bool,
    pub physical_bytes: u64,
    pub file_count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageFileEntry {
    pub drive: String,
    pub path: String,
    pub initial_mb: u32,
    pub max_mb: u32,
    pub system_managed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageFileStatus {
    pub system_drive_bytes: u64,
    pub automatic_managed: bool,
    pub entries: Vec<PageFileEntry>,
    pub candidate_drives: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemToolboxStatus {
    pub is_elevated: bool,
    pub system_drive: String,
    pub hiberfil_exists: bool,
    pub hiberfil_bytes: u64,
    pub pagefile: PageFileStatus,
    pub windows_update_cache_bytes: u64,
    pub upgrade_remnants_bytes: u64,
    pub failed_bt_ws_paths: Vec<String>,
    pub reboot_pending: bool,
    pub personal_folders: Vec<PersonalFolderInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemActionResult {
    pub action: String,
    pub success: bool,
    pub exit_code: i32,
    pub output: String,
    pub before_free_bytes: u64,
    pub after_free_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HibernateMode {
    Off,
    Reduced,
    Full,
}

/// Inspects live Windows system slimming targets and User Shell Folders (Desktop/Downloads/etc.)
/// without requiring administrator privileges.
pub fn inspect_system_toolbox() -> AppResult<SystemToolboxStatus> {
    let sys_letter = system_drive_letter();
    let sys_root = format!("{}:\\", sys_letter);

    let hiberfil_path = PathBuf::from(format!("{}hiberfil.sys", sys_root));
    let hiber_stats = measure_path_stats(&hiberfil_path);

    let windir = std::env::var("WINDIR").unwrap_or_else(|_| format!("{}Windows", sys_root));
    let wu_cache = Path::new(&windir).join("SoftwareDistribution").join("Download");
    let wu_stats = measure_path_stats(&wu_cache);

    let mut remnants_bytes = 0u64;
    let mut failed_bt_ws_paths = Vec::new();
    for folder in ["$WINDOWS.~BT", "$WINDOWS.~WS", "Windows.old"] {
        let p = PathBuf::from(format!("{}{}", sys_root, folder));
        if p.exists() {
            remnants_bytes += measure_path_stats(&p).physical_bytes;
            if folder != "Windows.old" {
                failed_bt_ws_paths.push(p.to_string_lossy().into_owned());
            }
        }
    }

    let wu_diag = diagnose_windows_upgrade_state();
    let personal_folders = inspect_personal_folders(&sys_letter);
    let pagefile = inspect_pagefile_status(&sys_letter);

    Ok(SystemToolboxStatus {
        is_elevated: is_elevated(),
        system_drive: sys_root,
        hiberfil_exists: hiber_stats.physical_bytes > 0,
        hiberfil_bytes: hiber_stats.physical_bytes,
        pagefile,
        windows_update_cache_bytes: wu_stats.physical_bytes,
        upgrade_remnants_bytes: remnants_bytes,
        failed_bt_ws_paths,
        reboot_pending: wu_diag.reboot_pending || wu_diag.setup_in_progress,
        personal_folders,
    })
}

const MEMORY_MGMT_REG_KEY: &str =
    r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";
const MIN_PAGEFILE_TARGET_FREE_BYTES: u64 = 16 * 1024 * 1024 * 1024; // 16 GiB safety floor

fn reg_read_multi_sz(key: HKEY, value_name: &str) -> Option<Vec<String>> {
    let wname = to_wide_nul(value_name);
    let mut reg_type: u32 = 0;
    let mut byte_len: u32 = 0;
    let rc = unsafe {
        RegQueryValueExW(
            key,
            wname.as_ptr(),
            std::ptr::null_mut(),
            &mut reg_type,
            std::ptr::null_mut(),
            &mut byte_len,
        )
    };
    if rc != 0 || byte_len == 0 || (reg_type != REG_MULTI_SZ && reg_type != REG_SZ) {
        return None;
    }

    let u16_len = (byte_len as usize).div_ceil(2);
    let mut buf = vec![0u16; u16_len];
    let rc2 = unsafe {
        RegQueryValueExW(
            key,
            wname.as_ptr(),
            std::ptr::null_mut(),
            &mut reg_type,
            buf.as_mut_ptr() as *mut u8,
            &mut byte_len,
        )
    };
    if rc2 != 0 {
        return None;
    }

    let lines: Vec<String> = buf
        .split(|&c| c == 0)
        .filter(|slice| !slice.is_empty())
        .map(|slice| String::from_utf16_lossy(slice).trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    Some(lines)
}

pub(crate) fn parse_paging_files_lines(lines: &[String]) -> (bool, Vec<PageFileEntry>) {
    if lines.is_empty() {
        return (true, Vec::new());
    }

    let mut automatic = false;
    let mut entries = Vec::new();
    for raw in lines {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.to_ascii_lowercase().starts_with(r"?:\pagefile.sys") {
            automatic = true;
            continue;
        }
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if let Some(path_part) = parts.first() {
            let initial_mb = parts
                .get(1)
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0);
            let max_mb = parts
                .get(2)
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0);
            let drive = path_part
                .get(..2)
                .map(|s| s.to_ascii_uppercase())
                .unwrap_or_default();
            entries.push(PageFileEntry {
                drive,
                path: (*path_part).to_string(),
                initial_mb,
                max_mb,
                system_managed: initial_mb == 0 && max_mb == 0,
            });
        }
    }

    (automatic, entries)
}

fn inspect_pagefile_status(sys_letter: &str) -> PageFileStatus {
    let sys_pf = PathBuf::from(format!("{}:\\pagefile.sys", sys_letter));
    let system_drive_bytes = measure_path_stats(&sys_pf).physical_bytes;

    let lines = reg_open_read(HKEY_LOCAL_MACHINE, MEMORY_MGMT_REG_KEY)
        .map(|k| {
            let vals = reg_read_multi_sz(k, "PagingFiles").unwrap_or_default();
            unsafe { RegCloseKey(k) };
            vals
        })
        .unwrap_or_default();

    let (automatic_managed, entries) = parse_paging_files_lines(&lines);

    let mut fixed_candidates: Vec<(String, u64)> = list_drives()
        .into_iter()
        .filter(|d| !d.is_system_drive && d.free_bytes >= MIN_PAGEFILE_TARGET_FREE_BYTES)
        .map(|d| (format!("{}:", d.letter.to_ascii_uppercase()), d.free_bytes))
        .collect();
    fixed_candidates.sort_by_key(|(_, free)| std::cmp::Reverse(*free));
    let candidate_drives = fixed_candidates.into_iter().map(|(d, _)| d).collect();

    PageFileStatus {
        system_drive_bytes,
        automatic_managed,
        entries,
        candidate_drives,
    }
}

pub(crate) fn validate_pagefile_target_letter(
    raw_drive: &str,
    sys_letter: &str,
) -> AppResult<char> {
    let clean = raw_drive.trim().trim_end_matches(['\\', '/', ':']);
    let mut chars = clean.chars();
    let Some(c) = chars.next() else {
        return Err(DiskWiseError::InvalidPath(
            "目标盘符不能为空，请选择非系统盘（如 D:）。".into(),
        ));
    };
    if chars.next().is_some() || !c.is_ascii_alphabetic() {
        return Err(DiskWiseError::InvalidPath(format!(
            "无效的目标盘符：{}",
            raw_drive
        )));
    }
    let upper = c.to_ascii_uppercase();
    if upper.to_string().eq_ignore_ascii_case(sys_letter) {
        return Err(DiskWiseError::InvalidPath(
            "目标盘不能是系统盘本身，请选择 D: 等非系统本地硬盘。".into(),
        ));
    }
    Ok(upper)
}

/// Safely relocates Windows virtual memory (`pagefile.sys`) to a fixed non-system drive
/// with system-managed dynamic sizing (`0 0`), via official WMI + standard `REG_MULTI_SZ`.
/// Takes effect after the next Windows reboot (which also frees `C:\pagefile.sys`).
pub fn relocate_pagefile_to_drive(target_drive: &str) -> AppResult<SystemActionResult> {
    let sys_letter = system_drive_letter();
    let target_letter = validate_pagefile_target_letter(target_drive, &sys_letter)?;

    // Verify target is an actual local fixed drive with >= 16 GiB free space
    let fixed_drives = list_drives();
    let Some(drive_info) = fixed_drives
        .iter()
        .find(|d| d.letter.eq_ignore_ascii_case(&target_letter.to_string()) && !d.is_system_drive)
    else {
        return Err(DiskWiseError::InvalidPath(format!(
            "盘符 {}: 不是可用的非系统本地固定磁盘（禁止将虚拟内存放到可移动 U 盘）。",
            target_letter
        )));
    };
    if drive_info.free_bytes < MIN_PAGEFILE_TARGET_FREE_BYTES {
        return Err(DiskWiseError::Other(format!(
            "目标盘 {}: 可用空间不足 16 GB（当前 {:.1} GB），为防内存不足已取消迁移。",
            target_letter,
            drive_info.free_bytes as f64 / 1_073_741_824.0
        )));
    }

    let sys_root = format!("{}:\\", sys_letter);
    let before = query_drive_info(&sys_root).map(|d| d.free_bytes).unwrap_or(0);

    let script = format!(
        "$ErrorActionPreference = 'Stop'\r\n\
         $cs = Get-CimInstance -ClassName Win32_ComputerSystem\r\n\
         if ($cs.AutomaticManagedPagefile) {{\r\n\
             Set-CimInstance -InputObject $cs -Property @{{ AutomaticManagedPagefile = $false }}\r\n\
         }}\r\n\
         $regPath = 'HKLM:\\SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Memory Management'\r\n\
         Set-ItemProperty -Path $regPath -Name 'PagingFiles' -Type MultiString -Value @('{drive}:\\pagefile.sys 0 0')\r\n\
         Write-Output '已将虚拟内存配置为 {drive}:\\pagefile.sys（系统自动管理大小），并移除 {sys}:\\ 分页配置。'\r\n\
         Write-Output '请重启电脑后生效，重启后 {sys}:\\pagefile.sys 占用的空间将自动释放。'\r\n",
        drive = target_letter,
        sys = sys_letter,
    );

    let (code, output) = run_elevated_script_capture(&script)?;
    let after = query_drive_info(&sys_root).map(|d| d.free_bytes).unwrap_or(before);

    Ok(SystemActionResult {
        action: format!("relocate_pagefile_{}", target_letter),
        success: code == 0,
        exit_code: code,
        output,
        before_free_bytes: before,
        after_free_bytes: after,
    })
}

/// Restores Windows default automatic pagefile management (`?\pagefile.sys`, takes effect after reboot).
pub fn reset_pagefile_to_auto() -> AppResult<SystemActionResult> {
    let sys_root = format!("{}:\\", system_drive_letter());
    let before = query_drive_info(&sys_root).map(|d| d.free_bytes).unwrap_or(0);

    let script = r#"
$ErrorActionPreference = 'Stop'
$cs = Get-CimInstance -ClassName Win32_ComputerSystem
Set-CimInstance -InputObject $cs -Property @{ AutomaticManagedPagefile = $true }
$regPath = 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management'
Set-ItemProperty -Path $regPath -Name 'PagingFiles' -Type MultiString -Value @('?:\pagefile.sys')
Write-Output '已恢复 Windows 系统自动托管虚拟内存，重启电脑后生效。'
"#;

    let (code, output) = run_elevated_script_capture(script)?;
    let after = query_drive_info(&sys_root).map(|d| d.free_bytes).unwrap_or(before);

    Ok(SystemActionResult {
        action: "reset_pagefile_auto".into(),
        success: code == 0,
        exit_code: code,
        output,
        before_free_bytes: before,
        after_free_bytes: after,
    })
}

fn inspect_personal_folders(sys_letter: &str) -> Vec<PersonalFolderInfo> {
    let defs = [
        ("desktop", "桌面", "Desktop", "Desktop", r"%USERPROFILE%\Desktop"),
        (
            "downloads",
            "下载",
            "Downloads",
            "{374DE290-123F-4565-9164-39C4925E467B}",
            r"%USERPROFILE%\Downloads",
        ),
        ("documents", "文档", "Documents", "Personal", r"%USERPROFILE%\Documents"),
        ("pictures", "图片", "Pictures", "My Pictures", r"%USERPROFILE%\Pictures"),
        ("videos", "视频", "Videos", "My Video", r"%USERPROFILE%\Videos"),
    ];

    let shell_key = reg_open_read(
        HKEY_CURRENT_USER,
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders",
    );

    let mut list = Vec::new();
    for (id, zh, en, reg_val, fallback) in defs {
        let raw_path = shell_key
            .and_then(|k| reg_read_string(k, reg_val))
            .unwrap_or_else(|| fallback.to_string());
        let resolved = expand_env_vars(&raw_path).unwrap_or(raw_path);
        let p = PathBuf::from(&resolved);

        let on_sys = resolved
            .chars()
            .next()
            .map(|c| c.to_ascii_uppercase().to_string() == sys_letter)
            .unwrap_or(true);

        let stats = if p.exists() {
            measure_path_stats(&p)
        } else {
            Default::default()
        };

        list.push(PersonalFolderInfo {
            id: id.to_string(),
            label_zh: zh.to_string(),
            label_en: en.to_string(),
            current_path: resolved,
            on_system_drive: on_sys,
            physical_bytes: stats.physical_bytes,
            file_count: stats.file_count,
        });
    }

    if let Some(k) = shell_key {
        unsafe { RegCloseKey(k) };
    }

    list
}

/// Switches Windows hibernation mode (`powercfg /h off | /type reduced | on`) via on-demand UAC.
pub fn set_hibernation_mode(mode: HibernateMode) -> AppResult<SystemActionResult> {
    let sys_root = format!("{}:\\", system_drive_letter());
    let before = query_drive_info(&sys_root).map(|d| d.free_bytes).unwrap_or(0);

    let ps_cmd = match mode {
        HibernateMode::Off => "powercfg /h off",
        HibernateMode::Reduced => "powercfg /h on; powercfg /h /type reduced",
        HibernateMode::Full => "powercfg /h on; powercfg /h /type full",
    };

    let (code, output) = run_elevated_script_capture(ps_cmd)?;
    let after = query_drive_info(&sys_root).map(|d| d.free_bytes).unwrap_or(before);

    Ok(SystemActionResult {
        action: format!("hibernate_{:?}", mode).to_lowercase(),
        success: code == 0,
        exit_code: code,
        output,
        before_free_bytes: before,
        after_free_bytes: after,
    })
}

/// Queries Volume Shadow Copy (System Restore / VSS) storage via on-demand UAC.
pub fn query_vss_shadow_storage() -> AppResult<SystemActionResult> {
    let sys_root = format!("{}:\\", system_drive_letter());
    let free = query_drive_info(&sys_root).map(|d| d.free_bytes).unwrap_or(0);

    let (code, output) = run_elevated_script_capture("vssadmin list shadowstorage")?;
    Ok(SystemActionResult {
        action: "vss_query".into(),
        success: code == 0,
        exit_code: code,
        output,
        before_free_bytes: free,
        after_free_bytes: free,
    })
}

/// Safely resets `C:\Windows\SoftwareDistribution\Download` via on-demand UAC:
/// stops `wuauserv`/`bits`, empties Download cache, and guarantees restarting both services in `finally`.
pub fn reset_windows_update_cache() -> AppResult<SystemActionResult> {
    let wu_diag = diagnose_windows_upgrade_state();
    if wu_diag.reboot_pending || wu_diag.setup_in_progress {
        return Err(DiskWiseError::Other(
            "Windows Update reboot is pending (RebootRequired). Please restart Windows first."
                .into(),
        ));
    }

    let sys_root = format!("{}:\\", system_drive_letter());
    let before = query_drive_info(&sys_root).map(|d| d.free_bytes).unwrap_or(0);

    let script = r#"
$ErrorActionPreference = 'Continue'
$downloadDir = Join-Path $env:WINDIR 'SoftwareDistribution\Download'
try {
    Write-Output 'Stopping Windows Update services (wuauserv, bits)...'
    Stop-Service -Name wuauserv -Force -ErrorAction SilentlyContinue
    Stop-Service -Name bits -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 600
    if (Test-Path $downloadDir) {
        Get-ChildItem -LiteralPath $downloadDir -Force -ErrorAction SilentlyContinue | ForEach-Object {
            Remove-Item -LiteralPath $_.FullName -Recurse -Force -ErrorAction SilentlyContinue
        }
        Write-Output "Cleaned: $downloadDir"
    }
} finally {
    Write-Output 'Restarting Windows Update services...'
    Start-Service -Name bits -ErrorAction SilentlyContinue
    Start-Service -Name wuauserv -ErrorAction SilentlyContinue
}
"#;

    let (code, output) = run_elevated_script_capture(script)?;
    let after = query_drive_info(&sys_root).map(|d| d.free_bytes).unwrap_or(before);

    Ok(SystemActionResult {
        action: "reset_windows_update".into(),
        success: code == 0,
        exit_code: code,
        output,
        before_free_bytes: before,
        after_free_bytes: after,
    })
}

/// Launches official `Dism /Online /Cleanup-Image /StartComponentCleanup` in a visible elevated
/// PowerShell console so the user can transparently watch Microsoft's official progress bar.
pub fn launch_dism_component_cleanup() -> AppResult<()> {
    let cmd_str = "Write-Host '=== DiskWise: Windows WinSxS Component Cleanup (DISM) ===' -ForegroundColor Cyan; \
                   Dism.exe /Online /Cleanup-Image /StartComponentCleanup; \
                   Write-Host ''; Write-Host 'Completed. You may close this window.' -ForegroundColor Green";
    let status = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-Command",
            &format!(
                "Start-Process powershell.exe -Verb RunAs -ArgumentList '-NoProfile','-NoExit','-Command',\"{}\"",
                cmd_str.replace('"', "`\"")
            ),
        ])
        .status()?;

    if !status.success() {
        return Err(DiskWiseError::Other(
            "UAC elevation was cancelled or failed to launch DISM.".into(),
        ));
    }
    Ok(())
}

/// Safely removes orphaned/failed `$WINDOWS.~BT` and `$WINDOWS.~WS` upgrade staging folders
/// that Windows `cleanmgr` frequently misses.
///
/// Strict pre-flight safety gates before prompting UAC:
/// 1. No pending Windows reboot (`RebootRequired` / `RebootPending` / `SystemSetupInProgress`)
/// 2. No active Windows Setup processes (`SetupHost`, `setupprep`, `MoUsoCoreWorker`)
/// 3. Never touches `Windows.old` (reserved for official rollback / `cleanmgr`)
/// 4. Target directory must not have been modified within the last 24 hours
/// 5. Executes in a visible elevated terminal using `takeown` + `icacls` + `cmd /c rmdir /S /Q`
///    (which safely unlinks NTFS junctions inside `NewOS` without ever traversing outside!)
pub fn launch_failed_upgrade_deep_cleanup() -> AppResult<Vec<String>> {
    let wu_diag = diagnose_windows_upgrade_state();
    if wu_diag.reboot_pending || wu_diag.setup_in_progress {
        return Err(DiskWiseError::Other(
            "检测到待重启的系统升级（RebootRequired），为保护系统已禁止清理 $WINDOWS.~BT。请先重启完成升级。"
                .into(),
        ));
    }

    let running = snapshot_running_processes();
    for p in ["setuphost", "setupprep", "mousocoreworker"] {
        if running.contains(p) {
            return Err(DiskWiseError::Other(format!(
                "检测到 Windows 安装进程 ({}) 正在运行，请等待其结束后再试。",
                p
            )));
        }
    }

    let sys_root = format!("{}:\\", system_drive_letter());
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let mut targets = Vec::new();
    for name in ["$WINDOWS.~BT", "$WINDOWS.~WS"] {
        let p = PathBuf::from(format!("{}{}", sys_root, name));
        if !p.is_dir() {
            continue;
        }
        // Protect directories actively written within the last 24 hours
        if let Ok(meta) = fs::metadata(&p) {
            if let Ok(mtime) = meta.modified() {
                let m_secs = mtime
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                if now_secs.saturating_sub(m_secs) < 86_400 {
                    return Err(DiskWiseError::Other(format!(
                        "目录 {} 在最近 24 小时内被修改过，可能仍有后台升级任务在进行，为安全起见已跳过。",
                        p.display()
                    )));
                }
            }
        }
        targets.push(p.to_string_lossy().into_owned());
    }

    if targets.is_empty() {
        return Err(DiskWiseError::InvalidPath(
            "未检测到可深度清理的 $WINDOWS.~BT 或 $WINDOWS.~WS 失败升级残留目录。".into(),
        ));
    }

    let id = Uuid::new_v4().to_string();
    let ps1_path = std::env::temp_dir().join(format!("diskwise_clean_upgrade_{}.ps1", id));
    let target_array_lit: Vec<String> = targets
        .iter()
        .map(|t| format!("'{}'", t.replace('\'', "''")))
        .collect();

    let script = format!(
        "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8\r\n\
         $ErrorActionPreference = 'Continue'\r\n\
         $targets = @({targets})\r\n\
         $sysLetter = '{sys_letter}'\r\n\
         $beforeFree = (Get-PSDrive -Name $sysLetter).Free\r\n\
         Write-Host '============================================================' -ForegroundColor Cyan\r\n\
         Write-Host '  DiskWise — 失败 Windows 升级残骸深度安全清理 ($WINDOWS.~BT)' -ForegroundColor Cyan\r\n\
         Write-Host '============================================================' -ForegroundColor Cyan\r\n\
         Write-Host ('清理前 ' + $sysLetter + ': 可用空间: {{0:N2}} GB' -f ($beforeFree / 1GB)) -ForegroundColor Yellow\r\n\
         Write-Host ''\r\n\
         foreach ($dir in $targets) {{\r\n\
             if (-not (Test-Path -LiteralPath $dir)) {{ continue }}\r\n\
             $sw = [System.Diagnostics.Stopwatch]::StartNew()\r\n\
             Write-Host \"[1/3] 正在接管管理员所有权: $dir (文件较多，通常需 30~90 秒，请耐心等待)...\" -ForegroundColor White\r\n\
             & takeown.exe /F $dir /A /R /D Y *> $null\r\n\
             Write-Host ('      所有权接管完成 ({{0:N1}}s)' -f $sw.Elapsed.TotalSeconds) -ForegroundColor DarkGray\r\n\
             Write-Host \"[2/3] 正在授予 Administrators 完全控制权限...\" -ForegroundColor White\r\n\
             & icacls.exe $dir /grant '*S-1-5-32-544:(OI)(CI)F' /T /C /Q *> $null\r\n\
             Write-Host ('      权限配置完成 ({{0:N1}}s)' -f $sw.Elapsed.TotalSeconds) -ForegroundColor DarkGray\r\n\
             Write-Host \"[3/3] 正在安全移除目录（不穿越任何内部符号链接）...\" -ForegroundColor White\r\n\
             & cmd.exe /c \"rmdir /S /Q `\"$dir`\"\"\r\n\
             if (Test-Path -LiteralPath $dir) {{\r\n\
                 Write-Host '      部分文件可能仍受系统保护，尝试二次清理剩余文件...' -ForegroundColor Yellow\r\n\
                 & takeown.exe /F $dir /A /R /D Y *> $null\r\n\
                 & icacls.exe $dir /grant '*S-1-5-32-544:(OI)(CI)F' /T /C /Q *> $null\r\n\
                 & cmd.exe /c \"rmdir /S /Q `\"$dir`\"\"\r\n\
             }}\r\n\
             Write-Host ('      处理完成，总耗时 {{0:N1}}s' -f $sw.Elapsed.TotalSeconds) -ForegroundColor Green\r\n\
         }}\r\n\
         $afterFree = (Get-PSDrive -Name $sysLetter).Free\r\n\
         $freed = [Math]::Max(0, $afterFree - $beforeFree)\r\n\
         Write-Host ''\r\n\
         Write-Host '============================================================' -ForegroundColor Green\r\n\
         Write-Host ('清理前可用: {{0:N2}} GB  ->  清理后可用: {{1:N2}} GB' -f ($beforeFree / 1GB), ($afterFree / 1GB)) -ForegroundColor Green\r\n\
         Write-Host ('本次共释放空间: +{{0:N2}} GB' -f ($freed / 1GB)) -ForegroundColor Cyan\r\n\
         Write-Host '============================================================' -ForegroundColor Green\r\n\
         Write-Host '清理已完成！回到 DiskWise 重新扫描即可看到最新剩余空间。' -ForegroundColor White\r\n\
         Remove-Item -LiteralPath $MyInvocation.MyCommand.Path -Force -ErrorAction SilentlyContinue\r\n",
        targets = target_array_lit.join(", "),
        sys_letter = system_drive_letter(),
    );

    // Write UTF-8 WITH BOM for Windows PowerShell 5.1 so Chinese characters render cleanly in console!
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(script.as_bytes());
    fs::write(&ps1_path, &bytes)?;

    let status = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-Command",
            &format!(
                "Start-Process powershell.exe -Verb RunAs -ArgumentList '-NoProfile','-ExecutionPolicy','Bypass','-NoExit','-File','{}'",
                ps1_path.to_string_lossy().replace('\'', "''")
            ),
        ])
        .status()?;

    if !status.success() {
        let _ = fs::remove_file(&ps1_path);
        return Err(DiskWiseError::Other(
            "已取消 UAC 管理员授权或启动深度清理失败。".into(),
        ));
    }

    Ok(targets)
}

/// Runs a short administrative PowerShell snippet on demand (triggering a single UAC prompt if not
/// already elevated), waits for completion, and returns `(exit_code, captured_utf8_output)`.
pub(crate) fn run_elevated_script_capture(body: &str) -> AppResult<(i32, String)> {
    let id = Uuid::new_v4().to_string();
    let temp = std::env::temp_dir();
    let ps1_path = temp.join(format!("diskwise_uac_{}.ps1", id));
    let out_path = temp.join(format!("diskwise_uac_{}.out.txt", id));
    let code_path = temp.join(format!("diskwise_uac_{}.code.txt", id));

    let wrapped = format!(
        "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8\r\n\
         $outFile = '{}'\r\n\
         $codeFile = '{}'\r\n\
         $lines = & {{\r\n{}\r\n}} 2>&1 | ForEach-Object {{ $_.ToString() }}\r\n\
         $exitCode = if ($LASTEXITCODE -ne $null) {{ [int]$LASTEXITCODE }} else {{ 0 }}\r\n\
         [System.IO.File]::WriteAllLines($outFile, [string[]]$lines, [System.Text.UTF8Encoding]::new($false))\r\n\
         [System.IO.File]::WriteAllText($codeFile, $exitCode.ToString())\r\n",
        out_path.to_string_lossy().replace('\'', "''"),
        code_path.to_string_lossy().replace('\'', "''"),
        body
    );

    // Write UTF-8 with BOM so PowerShell 5.1 parses Chinese output literals cleanly
    let mut ps_bytes = vec![0xEF, 0xBB, 0xBF];
    ps_bytes.extend_from_slice(wrapped.as_bytes());
    fs::write(&ps1_path, &ps_bytes)?;

    let launch_status = if is_elevated() {
        Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-WindowStyle",
                "Hidden",
                "-File",
                &ps1_path.to_string_lossy(),
            ])
            .status()
    } else {
        let launcher = format!(
            "$p = Start-Process -FilePath 'powershell.exe' -Verb RunAs -PassThru -Wait -WindowStyle Hidden -ArgumentList @('-NoProfile','-ExecutionPolicy','Bypass','-File','{}'); exit $p.ExitCode",
            ps1_path.to_string_lossy().replace('\'', "''")
        );
        Command::new("powershell.exe")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &launcher])
            .status()
    };

    let output = fs::read_to_string(&out_path).unwrap_or_default();
    let code_str = fs::read_to_string(&code_path).unwrap_or_default();

    let _ = fs::remove_file(&ps1_path);
    let _ = fs::remove_file(&out_path);
    let _ = fs::remove_file(&code_path);

    let status = launch_status.map_err(|e| {
        DiskWiseError::Other(format!("Failed to invoke UAC helper: {}", e))
    })?;
    if !status.success() && code_str.is_empty() {
        return Err(DiskWiseError::Other(
            "UAC elevation was cancelled by user or failed.".into(),
        ));
    }

    let exit_code = code_str.trim().parse::<i32>().unwrap_or(0);
    Ok((exit_code, output.trim().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_paging_files_auto_and_custom() {
        let (auto, entries) = parse_paging_files_lines(&[r"?:\pagefile.sys".to_string()]);
        assert!(auto);
        assert!(entries.is_empty());

        let (auto2, entries2) = parse_paging_files_lines(&[
            r"D:\pagefile.sys 0 0".to_string(),
            r"E:\pagefile.sys 4096 8192".to_string(),
        ]);
        assert!(!auto2);
        assert_eq!(entries2.len(), 2);
        assert_eq!(entries2[0].drive, "D:");
        assert!(entries2[0].system_managed);
        assert_eq!(entries2[1].drive, "E:");
        assert_eq!(entries2[1].initial_mb, 4096);
        assert_eq!(entries2[1].max_mb, 8192);
        assert!(!entries2[1].system_managed);
    }

    #[test]
    fn test_validate_pagefile_target_letter_blocks_system_and_bad_input() {
        assert!(validate_pagefile_target_letter("C:", "C").is_err());
        assert!(validate_pagefile_target_letter("c\\", "C").is_err());
        assert!(validate_pagefile_target_letter("", "C").is_err());
        assert!(validate_pagefile_target_letter("DE:", "C").is_err());
        assert_eq!(validate_pagefile_target_letter("d:\\", "C").unwrap(), 'D');
    }
}
