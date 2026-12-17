use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::error::{AppResult, DiskWiseError};
use crate::scanner::disk_info::{query_drive_info, system_drive_letter};
use crate::toolbox::system_tools::{run_elevated_script_capture, SystemActionResult};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Ignore standard GPT/MBR alignment padding gaps smaller than 16 MiB.
const MIN_UNALLOCATED_GAP_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartitionSegment {
    pub partition_number: Option<u32>,
    pub drive_letter: Option<String>,
    pub label: String,
    /// "system" | "data" | "efi" | "reserved" | "recovery" | "oem" | "unallocated" | "other"
    pub kind: String,
    pub offset_bytes: u64,
    pub size_bytes: u64,
    pub free_bytes: Option<u64>,
    pub is_system_partition: bool,
    pub is_blocking_system_expand: bool,
    pub is_adjacent_unallocated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhysicalDiskLayout {
    pub disk_number: u32,
    pub friendly_name: String,
    pub partition_style: String,
    pub bus_type: String,
    pub size_bytes: u64,
    pub contains_system_drive: bool,
    pub segments: Vec<PartitionSegment>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BitLockerInfo {
    /// "off" | "on" | "suspended" | "unknown"
    pub status: String,
    pub detail_zh: String,
    pub detail_en: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskPartitionOverview {
    pub system_drive_letter: String,
    pub system_disk_number: Option<u32>,
    pub disks: Vec<PhysicalDiskLayout>,
    /// "can_extend_now" | "blocked_by_data_partition" | "blocked_by_recovery" | "separate_physical_disk" | "no_extra_space"
    pub scenario: String,
    pub can_extend_natively: bool,
    pub native_extendable_bytes: u64,
    pub blocking_partition_label: Option<String>,
    pub bitlocker: BitLockerInfo,
    pub verdict_title_zh: String,
    pub verdict_title_en: String,
    pub verdict_detail_zh: String,
    pub verdict_detail_en: String,
    pub safe_steps_zh: Vec<String>,
    pub safe_steps_en: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawStorageSnapshot {
    #[serde(default)]
    disks: Vec<RawDisk>,
    #[serde(default)]
    partitions: Vec<RawPartition>,
    #[serde(default)]
    volumes: Vec<RawVolume>,
    bitlocker_code: Option<i32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawDisk {
    number: u32,
    #[serde(default)]
    friendly_name: String,
    #[serde(default)]
    partition_style: String,
    #[serde(default)]
    bus_type: String,
    #[serde(default)]
    size: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPartition {
    disk_number: u32,
    partition_number: u32,
    drive_letter: Option<String>,
    #[serde(default)]
    r#type: String,
    #[serde(default)]
    offset: u64,
    #[serde(default)]
    size: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawVolume {
    drive_letter: Option<String>,
    #[serde(default)]
    label: String,
    #[serde(default)]
    size_remaining: u64,
}

/// Queries physical disk partition layouts and BitLocker status strictly read-only without
/// requiring administrator privileges, then classifies C: drive expansion feasibility.
pub fn inspect_disk_partition_layout() -> AppResult<DiskPartitionOverview> {
    let sys_letter = system_drive_letter();

    let ps_script = format!(
        "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8\r\n\
         $ErrorActionPreference = 'SilentlyContinue'\r\n\
         $disks = @(Get-Disk | Where-Object {{ $_.Size -gt 0 }} | Sort-Object Number | ForEach-Object {{\r\n\
             [PSCustomObject]@{{ number = [uint32]$_.Number; friendlyName = [string]$_.FriendlyName; partitionStyle = [string]$_.PartitionStyle; busType = [string]$_.BusType; size = [uint64]$_.Size }}\r\n\
         }})\r\n\
         $parts = @(Get-Partition | Sort-Object DiskNumber, Offset | ForEach-Object {{\r\n\
             $dl = if ($_.DriveLetter -and [int]$_.DriveLetter -ne 0) {{ [string]$_.DriveLetter }} else {{ $null }}\r\n\
             [PSCustomObject]@{{ diskNumber = [uint32]$_.DiskNumber; partitionNumber = [uint32]$_.PartitionNumber; driveLetter = $dl; type = [string]$_.Type; offset = [uint64]$_.Offset; size = [uint64]$_.Size }}\r\n\
         }})\r\n\
         $vols = @(Get-Volume | Where-Object {{ $_.DriveLetter }} | ForEach-Object {{\r\n\
             [PSCustomObject]@{{ driveLetter = [string]$_.DriveLetter; label = [string]$_.FileSystemLabel; sizeRemaining = [uint64]$_.SizeRemaining }}\r\n\
         }})\r\n\
         $blCode = $null\r\n\
         try {{\r\n\
             $shell = New-Object -ComObject Shell.Application\r\n\
             $val = $shell.NameSpace('{sys}:\\').Self.ExtendedProperty('System.Volume.BitLockerProtection')\r\n\
             if ($null -ne $val) {{ $blCode = [int]$val }}\r\n\
         }} catch {{}}\r\n\
         [PSCustomObject]@{{ disks = $disks; partitions = $parts; volumes = $vols; bitlockerCode = $blCode }} | ConvertTo-Json -Depth 4 -Compress\r\n",
        sys = sys_letter
    );

    let output = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            &ps_script,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| DiskWiseError::Other(format!("读取磁盘分区信息失败：{}", e)))?;

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if stdout.is_empty() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(DiskWiseError::Other(format!(
            "无法读取 Windows 存储分区信息：{}",
            stderr.trim()
        )));
    }

    let snapshot: RawStorageSnapshot = serde_json::from_str(&stdout).map_err(|e| {
        DiskWiseError::Other(format!(
            "解析物理磁盘分区 JSON 失败：{}（原始片段：{}）",
            e,
            stdout.chars().take(180).collect::<String>()
        ))
    })?;

    Ok(build_partition_overview(&snapshot, &sys_letter))
}

/// Safely extends the Windows system partition (`C:`) into immediately adjacent unallocated space
/// using Microsoft's official `Get-PartitionSupportedSize` + `Resize-Partition` via on-demand UAC.
///
/// Safety guarantees:
/// - Re-verifies immediately before UAC that adjacent unallocated space (>= 16 MiB) exists right next to C:
/// - NEVER shrinks, moves, or deletes any other partition (zero raw-sector risk)
/// - Online NTFS resize — zero data loss and no reboot required
pub fn extend_system_partition_native() -> AppResult<SystemActionResult> {
    let overview = inspect_disk_partition_layout()?;
    if !overview.can_extend_natively || overview.native_extendable_bytes < MIN_UNALLOCATED_GAP_BYTES
    {
        return Err(DiskWiseError::Other(
            "当前 C 盘右侧没有紧邻的未分配空间，Windows 原生扩展卷不可用。请参考下方安全指引处理。"
                .into(),
        ));
    }

    let sys_letter = overview.system_drive_letter;
    let sys_root = format!("{}:\\", sys_letter);
    let before = query_drive_info(&sys_root).map(|d| d.free_bytes).unwrap_or(0);

    let script = format!(
        "$ErrorActionPreference = 'Stop'\r\n\
         $drive = '{drive}'\r\n\
         $part = Get-Partition -DriveLetter $drive\r\n\
         $supported = Get-PartitionSupportedSize -DriveLetter $drive\r\n\
         if ($supported.SizeMax -le $part.Size) {{\r\n\
             throw '未检测到紧邻系统盘右侧的可扩展未分配空间。'\r\n\
         }}\r\n\
         Resize-Partition -DriveLetter $drive -Size $supported.SizeMax\r\n\
         $after = Get-Partition -DriveLetter $drive\r\n\
         $gained = [Math]::Max(0, $after.Size - $part.Size)\r\n\
         Write-Output ('已通过 Windows 官方接口无损扩容 {drive}: 盘：{{0:N2}} GB -> {{1:N2}} GB（+{{2:N2}} GB），无需重启立即生效！' -f ($part.Size / 1GB), ($after.Size / 1GB), ($gained / 1GB))\r\n",
        drive = sys_letter
    );

    let (code, output) = run_elevated_script_capture(&script)?;
    let after = query_drive_info(&sys_root).map(|d| d.free_bytes).unwrap_or(before);

    Ok(SystemActionResult {
        action: format!("extend_partition_{}", sys_letter),
        success: code == 0,
        exit_code: code,
        output,
        before_free_bytes: before,
        after_free_bytes: after,
    })
}

/// Launches built-in Windows Disk Management (`diskmgmt.msc`).
pub fn open_windows_disk_management() -> AppResult<()> {
    Command::new("cmd.exe")
        .args(["/C", "start", "", "diskmgmt.msc"])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| DiskWiseError::Other(format!("无法打开 Windows 磁盘管理：{}", e)))?;
    Ok(())
}

pub(crate) fn map_bitlocker_code(code: Option<i32>) -> BitLockerInfo {
    match code {
        Some(1) | Some(3) | Some(6) => BitLockerInfo {
            status: "on".into(),
            detail_zh: "检测到系统盘已开启 BitLocker 设备加密！若使用任何第三方分区工具调整分区，务必先备份恢复密钥并暂时关闭/暂停 BitLocker。".into(),
            detail_en: "BitLocker encryption is ENABLED on the system drive. Always back up your recovery key and disable/suspend BitLocker before using any third-party partition tool.".into(),
        },
        Some(5) | Some(8) => BitLockerInfo {
            status: "suspended".into(),
            detail_zh: "检测到 BitLocker 处于已暂停或等待激活状态，如需调整分区请先确认已关闭加密。".into(),
            detail_en: "BitLocker is suspended or waiting for activation. Confirm encryption is off before resizing partitions with third-party tools.".into(),
        },
        Some(0) | Some(2) | Some(4) => BitLockerInfo {
            status: "off".into(),
            detail_zh: "未开启 BitLocker 加密（分区操作无加密锁屏风险）".into(),
            detail_en: "BitLocker encryption is OFF (no encryption recovery-key conflict)".into(),
        },
        _ => BitLockerInfo {
            status: "unknown".into(),
            detail_zh: "未能自动确认 BitLocker 状态，调整分区前建议在控制面板中核查设备加密是否关闭。".into(),
            detail_en: "Could not verify BitLocker status automatically; check Windows Settings → Device encryption before using third-party partition tools.".into(),
        },
    }
}

fn classify_partition_kind(
    raw_type: &str,
    drive_letter: Option<&str>,
    sys_letter: &str,
) -> String {
    if let Some(dl) = drive_letter {
        if dl.eq_ignore_ascii_case(sys_letter) {
            return "system".into();
        }
        return "data".into();
    }
    let lower = raw_type.to_ascii_lowercase();
    if lower.contains("recovery") {
        "recovery".into()
    } else if lower.contains("system") || lower.contains("efi") {
        "efi".into()
    } else if lower.contains("reserved") {
        "reserved".into()
    } else if lower.contains("oem") || lower.contains("basic") {
        "oem".into()
    } else {
        "other".into()
    }
}

fn friendly_segment_label(
    kind: &str,
    drive_letter: Option<&str>,
    vol_label: Option<&str>,
    raw_type: &str,
) -> String {
    if let Some(dl) = drive_letter {
        let letter_upper = dl.to_ascii_uppercase();
        if let Some(lbl) = vol_label.filter(|s| !s.trim().is_empty()) {
            return format!("{}: ({})", letter_upper, lbl.trim());
        }
        return format!("{}:", letter_upper);
    }
    match kind {
        "efi" => "EFI 系统分区".into(),
        "reserved" => "MSR 保留".into(),
        "recovery" => "恢复分区".into(),
        "oem" => "OEM/保留分区".into(),
        "unallocated" => "未分配空间".into(),
        _ => {
            if raw_type.trim().is_empty() {
                "隐藏分区".into()
            } else {
                raw_type.trim().to_string()
            }
        }
    }
}

fn build_partition_overview(
    snapshot: &RawStorageSnapshot,
    sys_letter: &str,
) -> DiskPartitionOverview {
    let vol_map: HashMap<String, (&str, u64)> = snapshot
        .volumes
        .iter()
        .filter_map(|v| {
            let dl = v.drive_letter.as_deref()?.trim();
            if dl.is_empty() {
                return None;
            }
            Some((dl.to_ascii_uppercase(), (v.label.as_str(), v.size_remaining)))
        })
        .collect();

    let mut disks = Vec::with_capacity(snapshot.disks.len());
    let mut system_disk_number: Option<u32> = None;

    for raw_disk in &snapshot.disks {
        let mut disk_parts: Vec<&RawPartition> = snapshot
            .partitions
            .iter()
            .filter(|p| p.disk_number == raw_disk.number)
            .collect();
        disk_parts.sort_by_key(|p| p.offset);

        let mut segments = Vec::new();
        let mut cursor: u64 = 0;
        let mut contains_sys = false;

        for p in disk_parts {
            if p.offset > cursor {
                let gap = p.offset - cursor;
                if gap >= MIN_UNALLOCATED_GAP_BYTES {
                    segments.push(PartitionSegment {
                        partition_number: None,
                        drive_letter: None,
                        label: "未分配空间".into(),
                        kind: "unallocated".into(),
                        offset_bytes: cursor,
                        size_bytes: gap,
                        free_bytes: Some(gap),
                        is_system_partition: false,
                        is_blocking_system_expand: false,
                        is_adjacent_unallocated: false,
                    });
                }
            }

            let dl_clean = p
                .drive_letter
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.to_ascii_uppercase());
            let kind = classify_partition_kind(&p.r#type, dl_clean.as_deref(), sys_letter);
            let is_sys = kind == "system";
            if is_sys {
                contains_sys = true;
                system_disk_number = Some(raw_disk.number);
            }
            let vol_info = dl_clean.as_ref().and_then(|dl| vol_map.get(dl).copied());
            let label = friendly_segment_label(
                &kind,
                dl_clean.as_deref(),
                vol_info.map(|(l, _)| l),
                &p.r#type,
            );

            segments.push(PartitionSegment {
                partition_number: Some(p.partition_number),
                drive_letter: dl_clean,
                label,
                kind,
                offset_bytes: p.offset,
                size_bytes: p.size,
                free_bytes: vol_info.map(|(_, f)| f),
                is_system_partition: is_sys,
                is_blocking_system_expand: false,
                is_adjacent_unallocated: false,
            });

            cursor = p.offset.saturating_add(p.size);
        }

        // Check trailing unallocated space at end of physical disk
        if raw_disk.size > cursor {
            let tail_gap = raw_disk.size - cursor;
            if tail_gap >= MIN_UNALLOCATED_GAP_BYTES {
                segments.push(PartitionSegment {
                    partition_number: None,
                    drive_letter: None,
                    label: "未分配空间".into(),
                    kind: "unallocated".into(),
                    offset_bytes: cursor,
                    size_bytes: tail_gap,
                    free_bytes: Some(tail_gap),
                    is_system_partition: false,
                    is_blocking_system_expand: false,
                    is_adjacent_unallocated: false,
                });
            }
        }

        disks.push(PhysicalDiskLayout {
            disk_number: raw_disk.number,
            friendly_name: raw_disk.friendly_name.clone(),
            partition_style: raw_disk.partition_style.clone(),
            bus_type: raw_disk.bus_type.clone(),
            size_bytes: raw_disk.size,
            contains_system_drive: contains_sys,
            segments,
        });
    }

    let bitlocker = map_bitlocker_code(snapshot.bitlocker_code);

    // Diagnose system partition's right-hand neighbor across all physical disks
    let mut scenario = "no_extra_space".to_string();
    let mut can_extend_natively = false;
    let mut native_extendable_bytes = 0u64;
    let mut blocking_label: Option<String> = None;

    let other_disk_data_drives: Vec<String> = disks
        .iter()
        .filter(|d| !d.contains_system_drive)
        .flat_map(|d| d.segments.iter())
        .filter(|s| s.kind == "data")
        .filter_map(|s| s.drive_letter.as_ref().map(|dl| format!("{}:", dl)))
        .collect();

    if let Some(sys_disk) = disks.iter_mut().find(|d| d.contains_system_drive) {
        if let Some(sys_idx) = sys_disk.segments.iter().position(|s| s.is_system_partition) {
            let has_more_after_next = sys_disk
                .segments
                .get(sys_idx + 2..)
                .map(|tail| {
                    tail.iter()
                        .any(|s| s.kind == "data" || s.kind == "unallocated")
                })
                .unwrap_or(false);

            if let Some(next_seg) = sys_disk.segments.get_mut(sys_idx + 1) {
                if next_seg.kind == "unallocated" && next_seg.size_bytes >= MIN_UNALLOCATED_GAP_BYTES
                {
                    next_seg.is_adjacent_unallocated = true;
                    scenario = "can_extend_now".into();
                    can_extend_natively = true;
                    native_extendable_bytes = next_seg.size_bytes;
                } else if next_seg.kind == "data" {
                    next_seg.is_blocking_system_expand = true;
                    scenario = "blocked_by_data_partition".into();
                    blocking_label = Some(format!(
                        "{}（总计 {:.1} GB{}）",
                        next_seg.label,
                        next_seg.size_bytes as f64 / 1_073_741_824.0,
                        next_seg
                            .free_bytes
                            .map(|f| format!("，可用 {:.1} GB", f as f64 / 1_073_741_824.0))
                            .unwrap_or_default()
                    ));
                } else if matches!(
                    next_seg.kind.as_str(),
                    "recovery" | "oem" | "reserved" | "efi" | "other"
                ) {
                    if has_more_after_next {
                        next_seg.is_blocking_system_expand = true;
                        scenario = "blocked_by_recovery".into();
                        blocking_label = Some(format!(
                            "{}（{:.2} GB）",
                            next_seg.label,
                            next_seg.size_bytes as f64 / 1_073_741_824.0
                        ));
                    } else if !other_disk_data_drives.is_empty() {
                        scenario = "separate_physical_disk".into();
                    }
                }
            } else if !other_disk_data_drives.is_empty() {
                scenario = "separate_physical_disk".into();
            }
        }
    }

    let (title_zh, title_en, detail_zh, detail_en, steps_zh, steps_en) = build_verdict_copy(
        &scenario,
        sys_letter,
        native_extendable_bytes,
        blocking_label.as_deref(),
        &other_disk_data_drives,
        &bitlocker.status,
    );

    DiskPartitionOverview {
        system_drive_letter: sys_letter.to_string(),
        system_disk_number,
        disks,
        scenario,
        can_extend_natively,
        native_extendable_bytes,
        blocking_partition_label: blocking_label,
        bitlocker,
        verdict_title_zh: title_zh,
        verdict_title_en: title_en,
        verdict_detail_zh: detail_zh,
        verdict_detail_en: detail_en,
        safe_steps_zh: steps_zh,
        safe_steps_en: steps_en,
    }
}

type VerdictTuple = (String, String, String, String, Vec<String>, Vec<String>);

fn build_verdict_copy(
    scenario: &str,
    sys_letter: &str,
    extendable_bytes: u64,
    blocking_label: Option<&str>,
    other_disk_drives: &[String],
    bitlocker_status: &str,
) -> VerdictTuple {
    let bl_warn_zh = if bitlocker_status == "on" || bitlocker_status == "suspended" {
        "【重要预警】当前检测到 BitLocker 加密处于开启/待激活状态，使用任何第三方分区工具前务必先在系统设置中关闭设备加密并备份恢复密钥！"
    } else {
        "已自动核验 BitLocker 未开启，无加密恢复密钥冲突风险。"
    };
    let bl_warn_en = if bitlocker_status == "on" || bitlocker_status == "suspended" {
        "[WARNING] BitLocker is enabled/suspended. Back up your recovery key and turn off Device Encryption before using any third-party partition tool."
    } else {
        "BitLocker is OFF — no encryption lock conflict detected."
    };

    match scenario {
        "can_extend_now" => {
            let gb = extendable_bytes as f64 / 1_073_741_824.0;
            (
                format!("可立即无损扩容！{}: 盘右侧检测到 {:.1} GB 紧邻未分配空间", sys_letter, gb),
                format!("Ready for Instant Native Expansion! {:.1} GB adjacent unallocated space found next to {}:", gb, sys_letter),
                format!(
                    "这部分未分配空间紧贴在 {}: 盘右侧，完全满足 Windows 官方在线无损扩展卷要求。点击下方按钮将按需提权调用微软官方 Resize-Partition 接口，无需重启、零数据风险！",
                    sys_letter
                ),
                format!(
                    "Unallocated space sits immediately right of {}:. DiskWise can safely invoke Microsoft's official online Resize-Partition API with zero data risk and no reboot.",
                    sys_letter
                ),
                vec![
                    "点击下方「一键官方无损扩容」并在 UAC 提示中确认授权".into(),
                    "等待 1~3 秒即可直接看到系统盘总容量增加，无需重启电脑".into(),
                ],
                vec![
                    "Click 'Extend System Drive Safely' below and approve the UAC prompt".into(),
                    "Your system partition expands online in seconds with no reboot required".into(),
                ],
            )
        }
        "blocked_by_data_partition" => {
            let blocker = blocking_label.unwrap_or("相邻数据盘");
            (
                format!("同盘紧邻 {}，Windows 原生扩展卷无法跨盘合并", blocker),
                format!("Adjacent Data Partition ({}) Blocks Native Windows Expand", blocker),
                format!(
                    "你的系统盘（{}:）与 {} 在同一块物理硬盘上且紧挨在一起。Windows 自带的「磁盘管理」只能从相邻盘的右侧末尾切出空间，导致未分配空间落在数据盘后面、{}: 盘的「扩展卷」按钮变灰。为保护你数据盘上的全部文件，DiskWise 绝不冒险做底层扇区强行平移或自动删盘。",
                    sys_letter, blocker, sys_letter
                ),
                format!(
                    "{}: and {} are adjacent on the same physical disk. Windows Disk Management can only shrink from the right tail, leaving unallocated space behind the data drive so 'Extend Volume' stays greyed out. To keep your data 100% safe, DiskWise refuses risky raw-sector shifting or deleting your data partition.",
                    sys_letter, blocker
                ),
                vec![
                    "安全路线一（免动分区 · 最省心）：直接使用 DiskWise 左侧的「AppData 大户搬家」「个人文件夹无损迁移」「虚拟内存迁往 D 盘」，零风险把 C 盘大户挪过去，效果等同于给 C 盘扩容".into(),
                    format!("安全路线二（真正调整分区大小）：使用成熟专业的离线分区工具（如 DiskGenius 免费版 / 傲梅分区助手）执行「调整分区大小 → 将相邻盘左侧起始位置向右收缩 → 扩展 {}: 盘」（操作时保持通电、重要文件提前备份）", sys_letter),
                    bl_warn_zh.into(),
                ],
                vec![
                    "Safest Option 1 (Zero partition risk): Use DiskWise's AppData Junction Mover, Personal Folder Relocation, and Pagefile Relocation tabs to offload C: bloat safely".into(),
                    "Option 2 (True partition resize): Use a dedicated partition manager (e.g. DiskGenius / AOMEI Partition Assistant) that safely shifts the start sector of the neighbor partition in WinPE, keeping AC power plugged in and critical files backed up".into(),
                    bl_warn_en.into(),
                ],
            )
        }
        "blocked_by_recovery" => {
            let blocker = blocking_label.unwrap_or("Windows 恢复分区");
            (
                format!("检测到「拦路虎」：{} 夹在系统盘与后续空间之间", blocker),
                format!("Blocked by {} Between System Drive and Following Space", blocker),
                format!(
                    "在 {}: 盘右侧紧挨着一个 {}，这是 Windows 原生磁盘管理里「扩展卷」变灰的最常见原因——哪怕右侧后面有未分配空间，系统自带工具也无法跨越恢复分区直接合并。",
                    sys_letter, blocker
                ),
                format!(
                    "{} sits immediately right of {}:. Native Windows Disk Management cannot expand across an intervening Recovery/OEM partition even if free space exists further right.",
                    blocker, sys_letter
                ),
                vec![
                    "切勿随意删除不知用途的系统恢复分区，否则可能导致系统重置/WinRE 故障恢复失效".into(),
                    "安全路线一：直接用 DiskWise 的无损迁移工具（AppData 搬家 / 个人文件夹 / 虚拟内存迁往 D 盘）释放 C 盘空间，完全不用碰分区表".into(),
                    "安全路线二：若确需合并后方空间，请使用专业分区工具（如 DiskGenius）先将恢复分区无损平移到磁盘末尾，再合并未分配空间到 C 盘".into(),
                    bl_warn_zh.into(),
                ],
                vec![
                    "Do not blindly delete Windows Recovery partitions, as WinRE recovery tools depend on them".into(),
                    "Option 1: Use DiskWise's lossless migration tools to free C: space without touching partition tables".into(),
                    "Option 2: Use a dedicated partition tool (e.g. DiskGenius) to shift the recovery partition to the end of the disk first".into(),
                    bl_warn_en.into(),
                ],
            )
        }
        "separate_physical_disk" => {
            let others = other_disk_drives.join("、");
            (
                format!("物理硬盘分离：{}: 盘与 {} 不在同一块硬盘上", sys_letter, others),
                format!("Separate Physical Disks: {}: and {} Are Different Drives", sys_letter, others),
                format!(
                    "你的系统盘（{}:）和数据盘（{}）分别位于两块独立的物理硬盘上。在物理硬件层面，任何分区工具都无法把另一块硬盘的空间直接划给 {}: 盘（帮你省下折腾分区工具的时间！）。",
                    sys_letter, others, sys_letter
                ),
                format!(
                    "{}: and {} reside on completely separate physical disks. No partition tool can merge space across two distinct physical drives into {}:. Save time and relocate data instead!",
                    sys_letter, others, sys_letter
                ),
                vec![
                    "直接使用 DiskWise 工具箱里的「AppData 大户搬家」「开发者原生迁移」「个人文件夹无损迁出」「虚拟内存迁往 D 盘」，把持续膨胀的数据无缝转移到另一块大硬盘上".into(),
                    "后续安装新软件、游戏或保存微信/剪映文件时，将默认路径改到数据盘即可根治 C 盘爆满".into(),
                ],
                vec![
                    "Use DiskWise's AppData Junction Mover, Developer Migration, Personal Folder Relocation, and Pagefile Mover to seamlessly offload data to your secondary disk".into(),
                    "Point new apps, games, and chat/video tools to your secondary drive going forward".into(),
                ],
            )
        }
        _ => (
            format!("当前物理硬盘空间已基本全部分配给 {}: 盘", sys_letter),
            format!("Physical Disk Space Is Already Allocated to {}:", sys_letter),
            format!(
                "{}: 盘所在物理硬盘右侧没有剩余未分配空间或可腾挪的数据分区。",
                sys_letter
            ),
            format!(
                "There is no remaining unallocated space or trailing data partition on {}:'s physical disk.",
                sys_letter
            ),
            vec![
                "可使用「智能清理」释放系统与应用缓存，或前往「大文件雷达」「目录透视」找出长期不用的大型安装包/游戏".into(),
                "若长期容量紧张，建议加装第二块 NVMe/SATA 固态硬盘或升级更大容量系统盘".into(),
            ],
            vec![
                "Use Smart Cleanup, Large File Radar, and Directory Insights to reclaim space".into(),
                "Consider adding a secondary SSD or upgrading to a larger system drive if space remains tight".into(),
            ],
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_disk(num: u32, size_gb: u64) -> RawDisk {
        RawDisk {
            number: num,
            friendly_name: format!("Test NVMe {}", num),
            partition_style: "GPT".into(),
            bus_type: "NVMe".into(),
            size: size_gb * 1024 * 1024 * 1024,
        }
    }

    #[test]
    fn test_scenario_can_extend_now_with_adjacent_unallocated_gap() {
        let gib = 1024 * 1024 * 1024u64;
        let snap = RawStorageSnapshot {
            disks: vec![sample_disk(0, 500)],
            partitions: vec![
                RawPartition {
                    disk_number: 0,
                    partition_number: 1,
                    drive_letter: None,
                    r#type: "System".into(),
                    offset: 0,
                    size: gib / 4,
                },
                RawPartition {
                    disk_number: 0,
                    partition_number: 2,
                    drive_letter: Some("C".into()),
                    r#type: "Basic".into(),
                    offset: gib / 4,
                    size: 200 * gib,
                },
                // 100 GiB unallocated gap right after C: (offset 200.25 -> 300.25)
                RawPartition {
                    disk_number: 0,
                    partition_number: 3,
                    drive_letter: Some("D".into()),
                    r#type: "Basic".into(),
                    offset: 300 * gib + gib / 4,
                    size: 199 * gib,
                },
            ],
            volumes: vec![
                RawVolume {
                    drive_letter: Some("C".into()),
                    label: "OS".into(),
                    size_remaining: 20 * gib,
                },
                RawVolume {
                    drive_letter: Some("D".into()),
                    label: "Data".into(),
                    size_remaining: 150 * gib,
                },
            ],
            bitlocker_code: Some(0),
        };

        let overview = build_partition_overview(&snap, "C");
        assert_eq!(overview.scenario, "can_extend_now");
        assert!(overview.can_extend_natively);
        assert_eq!(overview.native_extendable_bytes, 100 * gib);
        assert_eq!(overview.bitlocker.status, "off");
        assert!(overview.disks[0].segments.iter().any(|s| s.is_adjacent_unallocated));
    }

    #[test]
    fn test_scenario_blocked_by_data_partition_same_disk() {
        let gib = 1024 * 1024 * 1024u64;
        let snap = RawStorageSnapshot {
            disks: vec![sample_disk(0, 1000)],
            partitions: vec![
                RawPartition {
                    disk_number: 0,
                    partition_number: 1,
                    drive_letter: Some("C".into()),
                    r#type: "Basic".into(),
                    offset: 0,
                    size: 300 * gib,
                },
                RawPartition {
                    disk_number: 0,
                    partition_number: 2,
                    drive_letter: Some("D".into()),
                    r#type: "Basic".into(),
                    offset: 300 * gib,
                    size: 700 * gib,
                },
            ],
            volumes: vec![RawVolume {
                drive_letter: Some("D".into()),
                label: "Work".into(),
                size_remaining: 500 * gib,
            }],
            bitlocker_code: Some(1),
        };

        let overview = build_partition_overview(&snap, "C");
        assert_eq!(overview.scenario, "blocked_by_data_partition");
        assert!(!overview.can_extend_natively);
        assert_eq!(overview.bitlocker.status, "on");
        assert!(overview.disks[0].segments[1].is_blocking_system_expand);
    }

    #[test]
    fn test_scenario_blocked_by_recovery_partition() {
        let gib = 1024 * 1024 * 1024u64;
        let snap = RawStorageSnapshot {
            disks: vec![sample_disk(0, 500)],
            partitions: vec![
                RawPartition {
                    disk_number: 0,
                    partition_number: 1,
                    drive_letter: Some("C".into()),
                    r#type: "Basic".into(),
                    offset: 0,
                    size: 200 * gib,
                },
                RawPartition {
                    disk_number: 0,
                    partition_number: 2,
                    drive_letter: None,
                    r#type: "Recovery".into(),
                    offset: 200 * gib,
                    size: gib,
                },
                RawPartition {
                    disk_number: 0,
                    partition_number: 3,
                    drive_letter: Some("D".into()),
                    r#type: "Basic".into(),
                    offset: 201 * gib,
                    size: 299 * gib,
                },
            ],
            volumes: vec![],
            bitlocker_code: Some(2),
        };

        let overview = build_partition_overview(&snap, "C");
        assert_eq!(overview.scenario, "blocked_by_recovery");
        assert!(!overview.can_extend_natively);
        assert!(overview.disks[0].segments[1].is_blocking_system_expand);
    }

    #[test]
    fn test_scenario_separate_physical_disk() {
        let gib = 1024 * 1024 * 1024u64;
        let snap = RawStorageSnapshot {
            disks: vec![sample_disk(0, 256), sample_disk(1, 2000)],
            partitions: vec![
                RawPartition {
                    disk_number: 0,
                    partition_number: 1,
                    drive_letter: Some("C".into()),
                    r#type: "Basic".into(),
                    offset: 0,
                    size: 256 * gib,
                },
                RawPartition {
                    disk_number: 1,
                    partition_number: 1,
                    drive_letter: Some("D".into()),
                    r#type: "Basic".into(),
                    offset: 0,
                    size: 2000 * gib,
                },
            ],
            volumes: vec![],
            bitlocker_code: Some(0),
        };

        let overview = build_partition_overview(&snap, "C");
        assert_eq!(overview.scenario, "separate_physical_disk");
        assert!(!overview.can_extend_natively);
        assert_eq!(overview.disks.len(), 2);
    }
}
