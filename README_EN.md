<div align="center">

# DiskWise (明盘)

**Understandable · Safe · Portable**

An open-source, trap-proof Windows disk analyzer, 4-tier safe cleaner, AI-assisted folder diagnoser, and lossless cache migration toolbox.

[![License: MIT](https://img.shields.io/badge/License-MIT-emerald.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/Platform-Windows%2010%20%2F%2011%20x64-blue.svg)](#quick-start)
[![Stack](https://img.shields.io/badge/Built%20with-Tauri%202%20%2B%20Rust%20%2B%20Vue%203-indigo.svg)](#development--build)
[![Portable](https://img.shields.io/badge/Portable-~4.5%20MB%20Single%20EXE-violet.svg)](#quick-start)

[简体中文](./README.md) · [Changelog](./CHANGELOG.md) · [Security Policy](./SECURITY.md) · [Contributing](./CONTRIBUTING.md) · [Design Blueprint](./docs/DESIGN.md)

</div>

---

## Why DiskWise?

Most Windows cleaners either hide behind opaque "1-click boost" buttons that wipe chat histories, browser sessions, or restore points, or install background tray daemons. **DiskWise** is a ~4.5 MB single-file portable app with **zero background persistence**, **hardcoded safety redlines**, **plain-language explanations**, and **permanent-cure migration tools**.

## Screenshots

<p align="center">
  <img src="docs/screenshots/dashboard.jpg" width="49%" alt="Overview & Space Reconciliation" />
  <img src="docs/screenshots/ai-diagnose.jpg" width="49%" alt="AI Smart Diagnose" />
</p>
<p align="center">
  <img src="docs/screenshots/insights.jpg" width="49%" alt="Directory Purpose & Software Insights" />
  <img src="docs/screenshots/toolbox-appdata.jpg" width="49%" alt="Safe AppData Junction Mover & Restart Manager" />
</p>

---

## Key Features

### 1. Trap-Proof High-Speed Win32 Scan Engine
- Multi-threaded native `FindFirstFileExW` (`FindExInfoBasic` + `FIND_FIRST_EX_LARGE_FETCH`) work-stealing scanner.
- **Never crosses NTFS reparse points / junctions** (`FILE_ATTRIBUTE_REPARSE_POINT`) — zero double-counting loops and zero cross-drive deletion traps.
- **Zero-hydration cloud placeholders**: counts OneDrive / iCloud online-only files as `0 B` without triggering downloads.
- **Exact physical sizes**: calibrates sparse & compressed files (`.vhdx`, etc.) via `GetCompressedFileSizeW`.
- **Transparent space reconciliation**: compares real volume used space against scanned physical totals to explain protected OS gaps (`System Volume Information`, `WinSxS` hardlinks).

### 2. 4 Safety Tiers + 5 Live Pre-flight Checks + Parallel Cleanup
Ships with **55 bilingual declarative rules** (Windows OS, Office & Social, Browsers, GPU & Gaming, Developer Tools) plus custom rule extension via `rules/custom/*.json`:
- 🟢 **Tier 1 (Safe Direct)**: Pure caches, WER archives, Defender scan history, INetCache, NVIDIA bloat logs, superseded installers (checked by default).
- 🟡 **Tier 2 (Rebuildable)**: IDE indexes, GPU shader caches, Explorer `thumbcache_*.db`, browser on-device AI weights (unchecked by default with explicit side-effect notes).
- 🟠 **Tier 3 (Guided / Migrate)**: Chat data, video drafts, fingerprint browser profiles, WSL VHDX, hibernation file, and OEM factory driver backups (with **1-click safe relocation to D:**).
- 🔴 **Tier 4 (System Redline)**: `System32`, `WinSxS`, `DriverStore`, `pagefile.sys`, personal folders — hardcoded unbypassable deletion blacklist.
- **5 Pre-flight Checks**: Running processes + **Windows Restart Manager exact locking process detection (read-only, never force-kills)** + GPU driver version matching + config reference checks (VS Code `extensions.json`, Windows `RebootRequired`) + hot-file time windows.
- **Parallel cleanup worker pool** with ancestor/descendant path deduplication and before/after JSON audit logs.

### 3. AI Smart Diagnose (BYOK · Privacy-Redacted · Zero-Key Ready)
Click **AI Smart Diagnose** on any unfamiliar folder in *Directory Insights* or oversized file in *Large File Radar*:
- **Metadata-only & redacted**: masks your Windows username as `<USER>` and inspects only path, size, file count, sample names, and extensions — **file contents are NEVER read or uploaded**.
- **Bring Your Own Key (BYOK)**: 1-click presets for **DeepSeek, Qwen (DashScope), Zhipu GLM, SiliconFlow, OpenAI, Local Ollama (free, no key)**, or any OpenAI-compatible API, with live connection testing. Credentials stay strictly local in `ai-config.json`.
- **Zero-key fallback**: copy the redacted diagnostic prompt in one click to paste into any web AI chat for free.
- **Read-only advisory**: AI output never auto-deletes files or overrides safety redlines.

### 4. Directory Purpose Insights & Large File Radar
- Cross-matches Windows Uninstall registry hives, Steam `.acf` manifests, portable PE version metadata, and dev/media fingerprints across **any drive** (`C:`, `D:`, `E:`, etc.), with recursive drill-down and verified official uninstaller launching.
- **Large File Radar** highlights oversized installers, ISOs, videos, `.vhdx` disks, and local AI models with threshold/category filters.

### 5. Permanent-Cure Migration & System Slimming Toolbox
- **On-Demand UAC System Slimming**: Hibernation toggle/reduce (`hiberfil.sys`), **Virtual Memory (`pagefile.sys`) inspector & safe relocation to another fixed drive**, safe Windows Update cache reset, visible official DISM WinSxS cleanup, safe failed `$WINDOWS.~BT` deep cleanup, and VSS query.
- **Developer Native Migration**: JetBrains two-stage safe relocation (UTF-8 without BOM `idea.properties` → verified after restart → unlock old C: cleanup) + one-click env-var relocation for Gradle, Maven, pip, uv, Cargo, Ollama, HuggingFace, ModelScope, npm, and pnpm.
- **Safe AppData Junction Mover**: Hardcoded redlines blocking OS/UWP/browser sandboxes, upfront parallel Restart Manager lock scan, real-time search & size threshold toggle, 4-thread chunked copy (pause/resume/cancel), native Win32 NTFS Junctions, **target-drive atomic sidecar manifests**, crash/interrupted backup recovery, and 1-click lossless restore.
- **Foolproof Native Personal Folders**: Relocates Desktop / Downloads / Documents / Pictures / Videos via official `SHSetKnownFolderPath`, blocking drive-root mistakes and OneDrive sync conflicts.
- **C: Partition Expansion Advisor**: Zero-elevation visual physical disk partition map + BitLocker pre-check + 5-scenario diagnosis + 1-click online native expand via Microsoft's official `Resize-Partition` whenever adjacent unallocated space exists (never performs risky raw-sector shifting).

---

## Quick Start

1. Download `DiskWise-vX.Y.Z-win-x64-portable.zip` from [Releases](https://github.com/HappinessTiger/DiskWise/releases).
2. Extract to any folder (e.g., `D:\Tools\DiskWise`) and run `DiskWise.exe` — zero installer and zero external VC++ runtime DLLs required.
3. Keep `portable.flag` beside `DiskWise.exe` to store audit logs, migration manifests, and local AI settings cleanly inside `diskwise-logs/`.

> **Windows SmartScreen Note**: Because unsigned open-source binaries may trigger a SmartScreen prompt on first launch, verify the release against `SHA256SUMS.txt` (or build from source below), then click **More info → Run anyway**.

---

## Development & Build

```powershell
pnpm install
pnpm tauri dev
```

### Verification & Release Build

```powershell
pnpm build
cd src-tauri
cargo clippy --all-targets -- -D warnings
cargo test
cd ..
pnpm tauri build --no-bundle
```

---

## Contributing & License

- See [CONTRIBUTING.md](CONTRIBUTING.md) and [docs/RULE_SCHEMA.md](docs/RULE_SCHEMA.md) to submit new safe cleanup rules or code improvements.
- See [SECURITY.md](SECURITY.md) for our safety boundaries and vulnerability reporting policy.
- Licensed under the [MIT License](LICENSE).
