# 更新日志 / Changelog

All notable changes to **DiskWise（明盘）** are documented in this file.

## [v0.1.0] - 2026-12-17

首个公开发布版本（MIT 开源 · Windows x64 单文件绿色便携版）。

### 核心扫描与诊断引擎
- 原生 Win32 多线程工作窃取扫描器（`FindFirstFileExW` + `FindExInfoBasic` + `FIND_FIRST_EX_LARGE_FETCH`），普通权限极速扫描。
- 严格跳过 NTFS 符号链接/Junction，云端占位符（OneDrive/iCloud）计 `0 B` 零唤醒，稀疏/压缩文件（`.vhdx`）通过 `GetCompressedFileSizeW` 校准真实占用。
- 分区真实空间对账面板，透明解释受保护目录与 `WinSxS` 硬链接差额。

### 四级安全清理与 5 项体检
- 内置 **55 条**中英双语声明式规则（覆盖 Windows 系统、办公社交、主流浏览器、显卡游戏、开发者工具），支持同级 `rules/custom/*.json` 自定义扩展。
- 5 项实时安全体检：存活进程检测 + **Windows Restart Manager 精准占用进程反查（不强杀）** + 显卡驱动版本比对 + 配置文件引用校验 + 热文件时间窗保护 + 底层不可绕过的红线黑名单。
- 支持彻底删除（多线程并行清理池 + 父子路径重叠去重）与批量移入回收站（`trash::delete_all`），每次清理生成前后对比 JSON 审计报告。
- 品牌机出厂驱动备份（`C:\eSupport` / `Drivers` / `SWSetup` / `Dell`）支持卡片内**一键安全迁移到目标盘**（复制校验通过后再删原目录）。

### 目录透视、大文件雷达与 AI 智能问诊
- **目录用途与软件透视**：支持任意盘符（C/D/E 等），关联 Windows 卸载注册表、Steam `.acf` 清单与 PE 可执行文件元数据，支持逐层钻取与一键启动官方卸载。
- **大文件雷达**：支持按分类与体积阈值筛选超大安装包、镜像、视频、虚拟盘与本地 AI 模型。
- **AI 智能问诊（BYOK）**：内置 DeepSeek / 通义千问 / 智谱 GLM / 硅基流动 / OpenAI / 本地 Ollama 等 7 种预设，仅发送 `<USER>` 脱敏元数据（绝不读文件内容），并提供免 Key 一键复制提示词兜底。

### 治本工具箱（系统瘦身、无痛迁移与 C 盘扩容助手）
- **按需 UAC 系统瘦身**：休眠文件 `hiberfil.sys` 关闭/精简、虚拟内存 `pagefile.sys` 查看与一键迁往本地非系统盘、Windows Update 缓存安全重置、可见终端官方 DISM WinSxS 瘦身、失败升级残骸 `$WINDOWS.~BT` 深度安全清理、VSS 卷影副本查询。
- **开发者原生迁移**：JetBrains 全家桶两阶段无痛迁移（UTF-8 无 BOM `idea.properties`），Gradle / Maven / pip / uv / Cargo / Ollama / HuggingFace / ModelScope / npm / pnpm 一键迁出 C 盘。
- **AppData 大户安全搬家**：原生 Win32 Junction 迁移、红线拦截系统/浏览器沙箱目录、进页自动并行检测占用进程、实时搜索与体积门槛切换、4 线程分块复制（暂停/继续/取消）、目标盘原子清单持久化、异常断电残骸一键恢复及随时无损还原回 C 盘。
- **个人文件夹防呆迁出**：调用官方 `SHSetKnownFolderPath` 无损迁出桌面/下载/文档/图片/视频，自动拦截盘符根目录误操作与 OneDrive 同步托管冲突。
- **C 盘扩容助手**：零提权绘制物理磁盘分区拓扑图 + BitLocker 状态预警 + 5 场景智能评估 + 紧邻未分配空间一键官方 `Resize-Partition` 在线无损扩容。

### 体验与工程质量
- 中英双语切换、明暗主题切换、Windows 系统无障碍文字缩放（`TextScaleFactor`）窗口自适应。
- 44 项 Rust 核心安全与边界单元测试全部通过，`cargo clippy --all-targets -- -D warnings` 零警告。
