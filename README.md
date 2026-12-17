<div align="center">

# DiskWise（明盘）

**看得懂 · 敢下手 · 不断根**

面向普通用户、游戏玩家与开发者的开源、绿色便携版 Windows 空间智能诊断、四级安全清理与无痛迁移管家

[![License: MIT](https://img.shields.io/badge/License-MIT-emerald.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/Platform-Windows%2010%20%2F%2011%20x64-blue.svg)](#快速开始--下载使用)
[![Stack](https://img.shields.io/badge/Built%20with-Tauri%202%20%2B%20Rust%20%2B%20Vue%203-indigo.svg)](#本地开发与构建)
[![Portable](https://img.shields.io/badge/Portable-~4.5%20MB%20%E5%8D%95%E6%96%87%E4%BB%B6-violet.svg)](#快速开始--下载使用)

[English README](./README_EN.md) · [更新日志](./CHANGELOG.md) · [安全声明](./SECURITY.md) · [规则贡献指南](./CONTRIBUTING.md) · [设计文档](./docs/DESIGN.md)

</div>

---

## 为什么做 DiskWise（明盘）？

市面上不少清理软件要么「黑盒一键清理」误删聊天记录、浏览器登录态或系统还原点，要么捆绑后台常驻进程和广告。**DiskWise（明盘）** 坚持 **零后台常驻、单文件绿色便携（~4.5 MB）、先解释再动手、底层硬编码红线防护**，把每一 GB 空间的来龙去脉用人话讲清楚，并提供真正「治本」的无损迁移工具箱。

## 实机界面预览

<p align="center">
  <img src="docs/screenshots/dashboard.jpg" width="49%" alt="空间总览与真实空间对账" />
  <img src="docs/screenshots/ai-diagnose.jpg" width="49%" alt="AI 智能问诊" />
</p>
<p align="center">
  <img src="docs/screenshots/insights.jpg" width="49%" alt="目录用途与软件透视" />
  <img src="docs/screenshots/toolbox-appdata.jpg" width="49%" alt="AppData 大户安全搬家与进程占用反查" />
</p>

---

## 核心特性

### 1. 防踩坑的高速 Win32 扫描引擎
- **原生多线程 Win32 遍历**：基于 `FindFirstFileExW`（`FindExInfoBasic` + `FIND_FIRST_EX_LARGE_FETCH`）与工作窃取线程池，普通权限即可极速完成全盘扫描。
- **绝不穿越 NTFS 符号链接 / Junction**：严格识别 `FILE_ATTRIBUTE_REPARSE_POINT`，彻底杜绝统计翻倍死循环及顺着软链接误删其他盘文件。
- **云端占位符零唤醒**：精准识别 OneDrive / iCloud 按需云端文件，本地占用计 `0 B` 且绝不触发后台下载。
- **稀疏与压缩文件真实体积**：通过 `GetCompressedFileSizeW` 校准 `.vhdx` 等虚拟磁盘真实物理占用。
- **分区真实空间对账（反虚标）**：对比「分区实际已用」与「扫描物理合计」，透明解释 `System Volume Information`、`WinSxS` 硬链接等差额。

### 2. 四级安全分级 + 5 项实时体检 + 并行安全清理
内置 **55 条**双语声明式规则（覆盖 Windows 系统、办公社交、主流浏览器、显卡游戏与开发者工具，支持 `rules/custom/*.json` 扩展）：
- 🟢 **一档 · 放心直清**：纯缓存、临时文件、WER 崩溃归档、Defender 历史扫描日志、INetCache、NVIDIA 膨胀日志与历史安装包等，默认勾选。
- 🟡 **二档 · 重建型清理**：IDE 索引、着色器缓存、资源管理器缩略图缓存、浏览器本地 AI 模型等，明确标注副作用，默认不勾选。
- 🟠 **三档 · 引导清理 / 迁移**：微信/QQ/企业微信、剪映草稿、指纹浏览器、WSL 虚拟盘、休眠文件、品牌机出厂驱动备份（支持**一键安全迁往 D 盘**）等，禁止盲删。
- 🔴 **四档 · 系统与数据红线**：`System32`、`WinSxS`、`DriverStore`、`pagefile.sys`、个人文件夹等，代码底层硬编码禁止任何删除 API 触碰。
- **清理前 5 项体检**：存活进程检测 + **Windows Restart Manager 精准占用反查（只提示、绝不强杀）** + 显卡驱动版本比对 + 配置文件引用校验（VS Code `extensions.json` / Windows `RebootRequired`）+ 热文件时间窗保护。
- **多线程并行清理池 & 审计报告**：自动合并去重重叠路径，大批量文件并行删除提速；每次清理自动保存前后空间对比 JSON 审计日志。

### 3. AI 智能问诊（BYOK · 隐私脱敏 · 免 Key 可用）
在「目录透视」和「大文件雷达」中遇到不认识的巨型文件夹或陌生文件，点击 **「AI 智能问诊」** 即可获得保守、易懂的安全诊断：
- **隐私优先**：仅采集脱敏后的元数据（Windows 用户名自动替换为 `<USER>`、体积、文件数、样本文件名与后缀），**绝不读取或上传任何用户文件内容**，发送前可展开查看完整原文。
- **自带 Key（BYOK）**：内置 **DeepSeek、通义千问、智谱 GLM、硅基流动、OpenAI、本地 Ollama（免费免 Key）** 及任意 OpenAI 兼容接口预设，支持一键「测试连接」；配置仅保存在本机 `ai-config.json`。
- **零成本兜底**：不配置任何 API Key 也可一键复制脱敏问诊提示词，粘贴到任意网页版 AI 免费咨询。
- **只读建议边界**：AI 结果仅供决策参考，绝不会绕过底层红线或自动执行删除。

### 4. 目录用途与软件透视 & 大文件雷达
- **多盘全透视**：支持切换 C / D / E 等任意盘符，自动关联 Windows 已安装软件注册表、Steam `.acf` 清单、绿色软件 PE 元数据与代码/媒体特征，支持逐层钻取并一键拉起官方卸载程序。
- **大文件雷达**：快速揪出巨型安装包、系统镜像、视频、虚拟盘（`.vhdx`）和本地 AI 模型权重，支持按类型、体积阈值筛选并直达「AI 智能问诊」。

### 5. 治本工具箱：按需 UAC 系统瘦身 + 无痛迁移 + C 盘扩容助手
- **系统瘦身（按需 UAC）**：平时以普通权限运行，仅点击具体操作时按需提权——支持休眠文件 `hiberfil.sys` 关闭/精简、**虚拟内存 `pagefile.sys` 查看与安全迁往 D 盘**、Windows Update 缓存安全重置、官方 DISM WinSxS 瘦身、失败升级残骸 `$WINDOWS.~BT` 深度清理与 VSS 卷影副本查询。
- **开发者原生迁移**：JetBrains 全家桶两阶段闭环迁移（UTF-8 无 BOM 写 `idea.properties` → 重启校验新盘生效且旧缓存停写 → 点亮删除 C 盘旧缓存）；Gradle / Maven / pip / uv / Cargo / Ollama / HuggingFace / ModelScope / npm / pnpm 环境变量与全局目录一键迁出。
- **AppData 大户安全搬家**：严禁搬系统/UWP/浏览器沙箱目录；自动并行 Restart Manager 占用检测、目标盘空间预检、实时搜索与体积门槛筛选、4 线程分块复制（支持暂停/继续/取消）、原生 Win32 Junction 创建、**目标盘原子清单持久化（换目录运行也能自动识别还原）**、异常断电残骸一键恢复与随时一键无损还原。
- **个人文件夹防呆原生迁出**：调用微软官方 `SHSetKnownFolderPath` 无损迁出桌面 / 下载 / 文档 / 图片 / 视频，自动拦截盘符根目录误操作并检测 OneDrive 同步托管状态防冲突。
- **C 盘扩容助手**：零提权绘制每块物理硬盘的真实分区顺序图并检测 **BitLocker 加密状态**，智能识别 5 种磁盘拓扑——若 C 盘右侧存在紧邻未分配空间，支持一键调用微软官方 `Resize-Partition` 在线无损扩容；若被 D 盘或恢复分区阻挡，清晰排雷并给出零翻车替代方案（绝不做高危底层扇区硬搬）。

---

## 安全底线承诺（DiskWise 绝不做的事）

| 风险行为 | DiskWise 的态度 |
| :--- | :--- |
| 静默强杀用户软件（`taskkill /F`） | **绝不执行** — 仅用 Restart Manager 只读提示占用进程 |
| 关闭 Windows Defender 或禁用系统更新 | **绝不执行** — 不破坏系统安全基线 |
| 全盘递归盲删 `*.tmp` / `*.log` / 还原点 | **绝不执行** — 仅按精确规则清理并强制启用热文件时间窗 |
| 穿越 NTFS 软链接 / 唤醒云盘占位文件 | **绝不执行** — 底层扫描与清理均硬隔离重解析点与云占位符 |
| 高危底层扇区平移 / 自动删 D 盘扩 C 盘 | **绝不执行** — 仅使用微软官方在线 `Resize-Partition` |
| 后台常驻托盘 / 开机自启 / 遥测上报 | **绝不执行** — 纯净便携，用完即走，零遥测 |

---

## 快速开始 / 下载使用

1. 前往本仓库 [Releases](https://github.com/HappinessTiger/DiskWise/releases) 页面，下载最新的绿色便携包 `DiskWise-vX.Y.Z-win-x64-portable.zip`。
2. 解压到任意目录（推荐 D 盘，如 `D:\Tools\DiskWise`），直接双击 `DiskWise.exe` 即可运行（无需安装 VC++ 运行库，Windows 10/11 内置 WebView2 即可开箱使用）。
3. 便携包内自带 `portable.flag`，所有清理审计日志、迁移记录与本地 AI 配置均保存在同目录 `diskwise-logs/` 中，不写入 C 盘，可随时整包带走。

> **关于 Windows SmartScreen 提示**：由于开源项目初期尚未购买商业代码签名证书，首次运行未签名的 `.exe` 时 Windows 可能会提示「Windows 已保护你的电脑」。你可以核对 Release 附带的 `SHA256SUMS.txt` 校验值（或自行从源码构建），确认无误后点击「更多信息」→「仍要运行」。

---

## 本地开发与构建

### 前置依赖
- Windows 10 / 11（64 位，内置 WebView2 Runtime）
- Node.js 20+ & pnpm 10/11
- Rust stable（`x86_64-pc-windows-msvc`）& Visual Studio C++ Build Tools

### 开发与验证命令
```powershell
# 安装前端依赖
pnpm install

# 启动开发模式（前后端热重载）
pnpm tauri dev

# 前端类型检查与打包
pnpm build

# 运行 Rust 单元测试（44 项）与严格 Clippy 静态检查
cd src-tauri
cargo clippy --all-targets -- -D warnings
cargo test

# 构建单文件正式版（不打安装包）
cd ..
pnpm tauri build --no-bundle
```

---

## 参与贡献 & 开源协议

- 欢迎提交新软件的安全清理规则或 Bug 反馈，请参阅 [CONTRIBUTING.md](CONTRIBUTING.md) 与 [docs/RULE_SCHEMA.md](docs/RULE_SCHEMA.md)。
- 安全边界与漏洞反馈请查阅 [SECURITY.md](SECURITY.md)。
- 本项目基于 [MIT License](LICENSE) 开源。
