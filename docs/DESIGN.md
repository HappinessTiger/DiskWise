# DiskWise（明盘）— Windows 磁盘智能诊断、安全清理与缓存迁移工具设计文档

> **项目定位**：面向长期打磨的开源桌面工具（首选解决 Windows **C 盘爆满**这一最高频痛点，架构上天然支持扩展至任意磁盘分区与社区规则库）。
>
> 本文档沉淀自一次真实的 C 盘爆满排查实战（300 GB C 盘从仅剩 103 GB 定位出近 90 GB 缓存与升级残骸，并安全释放 41 GB+ 及完成开发环境缓存无痛迁往 D 盘），同时补充了面向普通用户、游戏玩家与开发者的常见盲区和防踩坑机制，可直接作为新会话的开发蓝图。

---

## 1. 背景与产品定位

### 1.1 为什么大家自己清理 C 盘总是“清不出空间”？
1. **传统清理软件治标不治本**：只扫系统 Temp、浏览器缓存等常规项，往往只释放 1~2 GB，扫不到真正吃掉几十 GB 的大头（如失败的 Windows 升级残骸、IDE 膨胀索引、本地 AI 模型、WSL 虚拟盘、显卡旧安装包、剪映/Adobe 媒体缓存、休眠文件等）。
2. **磁盘分析工具门槛太高**：WizTree / SpaceSniffer 虽然扫得快，但只展示原始路径和体积。普通用户看到 `$WINDOWS.~BT`、`WinSxS`、`OptGuideOnDeviceModel`、`WXWork\upgrade`、`ext4.vhdx` 根本不知道是什么、能不能删，要么不敢动，要么误删导致系统异常或聊天记录丢失。
3. **只清不迁，反复爆满**：即使清掉了 IDE 索引、开发包缓存或软件默认下载目录，不改路径的话，过一两个月 C 盘又会重新被撑满。

### 1.2 DiskWise（明盘）核心理念
打造一款 **“看得懂、敢下手、不断根”的开源、绿色便携版 Windows 磁盘空间管家**：
- **看得懂（明）**：极速全盘扫描 + **人话语义化解释**（不仅告诉你占了多大，还告诉你它是哪个软件产生的、为什么这么大）。
- **敢下手（智）**：**四级安全分级** + **清理前实时体检**（进程检测、版本核对、引用校验、符号链接防护），绝不把电脑清崩。
- **不断根（治本）**：内置 **“一键无痛迁移到其他盘”** 与 **系统瘦身向导**，把持续膨胀的缓存彻底挪出 C 盘。
- **可扩展（开源）**：声明式规则库解耦，方便社区持续贡献新软件缓存识别规则，架构上支持 C 盘默认诊断并可扩展至 D/E 盘及外接盘分析。

---

## 2. 系统总体架构与工作流

```mermaid
flowchart TD
    A["用户启动 DiskWise (绿色便携版 / 默认普通权限)"] --> B["全盘极速扫描引擎 (支持 C 盘默认与多盘扩展)"]
    B --> C["空间总览 & 大文件雷达 (>500MB)"]
    B --> D["声明式规则知识库匹配 (JSON/YAML 规则包)"]
    D --> E["清理前实时体检引擎 (Pre-flight Checks)"]
    E --> F["四级安全分级视图"]
    F --> G1["🟢 一档: 放心直清 (一键勾选)"]
    F --> G2["🟡 二档: 重建型清理 (明示副作用)"]
    F --> G3["🟠 三档: 软件内清理 / 迁移引导 (禁直删)"]
    F --> G4["🔴 四档: 系统与数据红线 (仅展示解释)"]
    G1 --> H["安全执行器 (按需 UAC 提权 + 审计快照日志)"]
    G2 --> H
    G3 --> I["无痛迁移与系统瘦身工具箱 (迁往 D 盘 / DISM / 休眠 / VHDX 压缩)"]
```

---

## 3. 核心功能模块与关键避坑设计

### 3.1 模块一：极速且精准的扫描引擎（最容易踩的 5 个技术坑）

很多自研扫描工具要么慢到卡死，要么算出来的大小比硬盘还大，开发时必须从底层处理好以下细节：

| 痛点 / 陷阱 | 表现 | 必须采用的技术方案 |
| :--- | :--- | :--- |
| **扫描速度慢** | 普通递归枚举 150 万文件需 3~5 分钟 | **双引擎设计**：普通权限下使用 Win32 `FindFirstFileExW` + `FindExInfoBasic` + `FIND_FIRST_EX_LARGE_FETCH` + 多线程（约 20~40 秒）；管理员权限下可选直接读取 NTFS `$MFT`（2~5 秒扫完整个 SSD）。 |
| **符号链接 / Junction 死循环与重复统计** | `Documents and Settings`、`Application Data` 等连接点导致统计翻倍，**更致命的是递归删除会顺着链接误删目标盘数据！** | 扫描与删除时必须严格跳过 `FILE_ATTRIBUTE_REPARSE_POINT`（`0x400`），严禁穿越符号链接和目录联接。 |
| **云盘占位符虚高** | OneDrive / iCloud Files On-Demand 文件逻辑大小几十 GB，实际占本地 `0 B` | 检测 `FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS`、`RECALL_ON_OPEN`、`OFFLINE`，计为 `0 B` 本地占用并单独标示「云端文件」，**绝不打开文件触发自动下载**。 |
| **稀疏文件 / 压缩文件不准** | `.vhdx` 虚拟磁盘、NTFS 压缩文件逻辑大小远大于实际占用 | 对含 `SPARSE_FILE` / `COMPRESSED` 标记的大文件，调用 Win32 `GetCompressedFileSizeW` 获取真实物理占用字节数。 |
| **NTFS 硬链接与无权限目录差额** | `C:\Windows\WinSxS` 含大量硬链接导致视觉虚大；普通权限无法扫描 `System Volume Information` 与 `WindowsApps` | 在总览页对比 **“扫描合计” vs “分区实际已用”**，透明展示未扫描受保护目录差额，并标注 `WinSxS` 含硬链接不可手动删。 |

---

### 3.2 模块二：全场景规则知识库（覆盖四大人群）

将扫描规则抽离为独立的 **JSON / YAML 规则库**（开源社区可通过 PR 持续补充各软件规则），覆盖以下所有高频爆满源：

#### A. Windows 系统级空间黑洞（往往占 20~100 GB）
1. **升级失败/历史升级残骸**：
   - `C:\$WINDOWS.~BT`、`C:\$WINDOWS.~WS`、`C:\Windows.old`
   - **智能诊断**：自动解析 `C:\Windows\SoftwareDistribution\ReportingEvents.log` 和 `RebootRequired` / `SystemSetupInProgress` 注册表项，判断是 **“等待重启安装”** 还是 **“历史升级失败回滚残留”**，给出明确原因和官方清理方式。
2. **Windows 更新与传递优化缓存**：
   - `C:\Windows\SoftwareDistribution\Download`、`Download.bak`
   - `C:\Windows\ServiceProfiles\NetworkService\AppData\Local\Microsoft\Windows\DeliveryOptimization`
3. **休眠文件 `C:\hiberfil.sys`**（很多人没注意到的超级大头，常占 **12~32 GB**）：
   - 检测文件大小，提供「关闭休眠 (`powercfg /h off`)」或「精简休眠模式 (`powercfg /h /type reduced`)」一键切换（台式机或不用休眠的笔记本瞬间省几十 GB）。
4. **系统还原点 / 卷影副本（VSS）**：
   - 位于受保护的 `C:\System Volume Information`，管理员模式下通过 `vssadmin list shadowstorage` 查看实际占用，常默默吃掉 20~50 GB。
5. **系统崩溃转储文件**：
   - `C:\Windows\MEMORY.DMP`、`C:\Windows\Minidump`、`%LOCALAPPDATA%\CrashDumps`（一次蓝屏就能留几个 GB）。
6. **WinSxS 组件存储 & 冗余旧驱动**：
   - 严禁手动删文件；提供官方 `Dism /Online /Cleanup-Image /StartComponentCleanup` 入口清理过时更新组件。
   - 对 `DriverStore\FileRepository` 仅做体积展示（或高级模式下通过 `pnputil` 识别重复旧版驱动，不做激进删除）。
7. **回收站 & 系统临时目录**：`$Recycle.Bin`、`C:\Windows\Temp`、`%TEMP%`。

#### B. 普通办公与国人高频软件痛点（朋友最常见）
1. **微信 / 新版微信 `xwechat` / 企业微信 `WXWork` / QQ / NTQQ / 钉钉 / 飞书**：
   - 🟢 **安全清**：`WXWork\upgrade`（历史升级镜像包，常达 2+ GB）、各客户端 `Log` 日志、旧版安装补丁（如 `ProgramData\Tencent\WeType\patch`）。
   - 🟠 **严禁直删（改为识别 + 迁移引导）**：`WeChat Files`、`Tencent Files`、钉钉/飞书文件接收目录——展示准确大小并提示如何在客户端内「设置 → 文件管理 / 存储空间」清理或改存 D 盘。
2. **浏览器全家桶（Chrome / Edge / 夸克 / Firefox）**：
   - 特别检测 **本地端侧 AI 模型**：`Chrome\User Data\OptGuideOnDeviceModel\*\weights.bin`（单个文件近 **4 GB**！）及 Edge 类似组件。
   - 🟢 **安全清**：`GoogleUpdater\crx_cache`、`component_crx_cache`、缓存子目录（如 `Default\Cache\Cache_Data`、`Code Cache`、`GPUCache`）。
   - 🔴 **绝不碰**：`User Data\Default` 根目录（含书签、密码、Cookie、插件数据）。
3. **WPS / Microsoft Office**：
   - `Program Files\Microsoft Office\Updates\Download`、Temp 中的 `wct*.tmp` 残留、WPS 备份与缓存。
4. **音视频创作与娱乐软件（极易爆满！）**：
   - **剪映（JianyingPro / CapCut）**：默认把缓存、代理文件、草稿放在 C 盘 `AppData\Local\JianyingPro`，动辄 **30~100 GB**！标注缓存可清、草稿可迁移。
   - **Adobe 全家桶（PR / AE / PS）**：`AppData\Roaming\Adobe\Common\Media Cache*` 媒体缓存常占几十 GB。
   - **网易云音乐 / QQ 音乐 / 百度网盘 / 夸克网盘**：客户端音频缓存与下载临时目录。
5. **Electron / 桌面应用通病：`*-updater` 残留**：
   - 自动扫描 `%LOCALAPPDATA%\*-updater`（如 `adspower_global-updater`、`apifox-updater`、`netcatty-updater`、`antigravity-updater` 等），清理旧安装包但**自动保留当天刚下载的 `pending` 待装更新**。
6. **品牌机出厂驱动备份**：
   - 识别 `C:\eSupport`（华硕）、`C:\Drivers`（联想）、`C:\SWSetup`（惠普）、`C:\Dell`（戴尔），**不建议直接删**，改为推荐「一键剪切备份到 D 盘」。

#### C. 游戏玩家专属痛点
1. **NVIDIA / AMD 驱动解压残留**：
   - `ProgramData\NVIDIA Corporation\NVIDIA App\UpdateFramework\ota-artifacts`、`Downloader`、`C:\NVIDIA`、`C:\AMD`。
   - **智能校验**：读取 `Win32_VideoController.DriverVersion` 对比安装包版本号，确认驱动已安装完成后才标为 🟢 安全可清。
2. **着色器缓存（🟡 标注重建成本，默认不勾选）**：
   - `%LOCALAPPDATA%Low\NVIDIA\PerDriverVersion`、`AMD\DxCache`、`%LOCALAPPDATA%\D3DSCache`、各虚幻引擎游戏 `.ushaderprecache`（如黑神话悟空 `AppData\Local\b1\Saved`）。
3. **游戏平台下载缓存 & 隐藏游戏目录**：
   - Steam `appcache` / `downloading`、WeGame 缓存、`C:\XboxGames`、`C:\Program Files\WindowsApps`（微软商店游戏）。

#### D. 开发者专属痛点
1. **JetBrains 全家桶**（IDEA / WebStorm / PyCharm / GoLand / DataGrip / CLion）：
   - 识别 `%LOCALAPPDATA%\JetBrains\*` 中膨胀的 `index` / `caches` / `log` / `jcef_cache`。
   - 自动发现**已淘汰的旧版本残留目录**（例如本机只装了 `2026.2`，但 `2025.3` 的缓存还占着 10 GB）。
2. **Docker Desktop & WSL2 虚拟磁盘（`ext4.vhdx` / `docker_data.vhdx`）**：
   - **核心痛点**：在 Linux/Docker 里删完镜像后，Windows 上的 `.vhdx` 文件不会自动变小！
   - 提供检测 + 一键/引导瘦身（`wsl --shutdown` + `Optimize-VHD` / `diskpart compact vdisk`）以及 WSL 发行版迁往 D 盘（`wsl --export` / `--import`）。
3. **VS Code / Cursor / Windsurf 等编辑器**：
   - `Code\CachedExtensionVSIXs`、`Code\CachedData`、`chatDictationModels`。
   - `.vscode\extensions` 中以 `.` 开头且**未在 `extensions.json` 引用**的废弃扩展残留目录。
4. **语言包管理器 & AI 本地大模型**：
   - `.gradle`、`.m2`、`pnpm-cache`、`npm-cache`、`pip` / `uv` / `conda`、`.cargo`、`.nuget`、`go/pkg/mod`、`Android AVD 模拟器`。
   - **本地 AI 模型雷达**：`.ollama\models`、`.cache\huggingface`、`.cache\modelscope`、`ComfyUI` 模型等，单独高亮提醒（不自动删，建议迁往其他盘）。
5. **Java / 原生库 Temp 泄露**：`Temp` 中大量未回收的 `librocksdbjni*`、`netty_tcnative*`、`poifiles`。

---

### 3.3 模块三：四级安全分级与“清理前实时体检”（核心护城河）

面向不懂电脑的朋友和开源用户，**安全性永远大于多清出 1 GB**。系统必须强制执行四级分类与清理前自动体检：

| 安全等级 | UI 标识 | 默认勾选 | 清理策略 | 典型例子 |
| :--- | :--- | :---: | :--- | :--- |
| **一档：放心直清** | 🟢 绿色 | 是 | 可一键删除（支持先移回收站或直接删） | `Temp` 旧文件、已装完的 NVIDIA 驱动包、`WXWork\upgrade`、VS Code VSIX 缓存、旧 `*-updater`、废弃扩展目录 |
| **二档：重建型清理** | 🟡 黄色 | **否** | 需用户主动勾选，明确展示副作用（如“首次打开项目需重建索引 1~2 分钟”） | JetBrains 缓存/索引、`pnpm`/`gradle` 缓存、游戏着色器、休眠文件、Chrome 本地 AI 模型 |
| **三档：引导清理 / 迁移** | 🟠 橙色 | **禁用删除** | 仅提供「打开目录」「软件内清理步骤」「一键迁移到其他盘」按钮 | 微信/QQ 数据目录、浏览器 `Default`、剪映草稿、WSL `.vhdx`、品牌机 `eSupport` |
| **四档：系统红线** | 🔴 红色 | **锁定不可选** | 仅用于空间占比科普展示，代码层写死白名单禁止任何删除 API 触碰 | `Windows\System32`、`WinSxS`、`DriverStore`、`pagefile.sys`、用户桌面/文档/照片 |

#### 清理前 5 项必做自动化体检（Pre-flight Checks）
1. **进程与加载模块检测**：扫描待删目录关联的进程是否存活；若存活（如 IDEA/WebStorm/VS Code/企业微信正在运行），自动锁定该项并提示关闭，或校验进程加载的模块（DLL）确认未引用目标目录。
2. **版本号比对**：清理显卡驱动/软件升级包前，核对当前已安装版本 ≥ 安装包版本。
3. **配置文件引用校验**：如删 VS Code `.` 开头的旧扩展前，解析 `extensions.json` 确认无引用；删系统更新前，查 `RebootRequired` 注册表确认无待重启升级。
4. **热文件时间窗保护**：清理 `Temp`、日志、updater 目录时，自动跳过最近 **15~30 分钟内** 修改过的文件，防止误删正在运行的安装任务或当前软件临时数据。
5. **路径硬编码黑名单防护**：删除引擎底层做强制路径前缀防御（禁止删除根目录、`C:\Windows\System32`、`C:\Users\<user>` 根、`Desktop`、`Documents` 等任何核心路径），从代码层面杜绝“写错路径删库”的可能。

---

### 3.4 模块四：治本能力 — “一键无痛迁移到其他盘”

清理是一次性的，**迁移才是根治**。内置两个高频迁移工具箱：

#### 1. 开发者缓存无痛迁移（两阶段安全闭环）
- **JetBrains 全家桶迁移**：
  - 自动探测本机已安装的 JetBrains 产品目录（`%APPDATA%\JetBrains\*`），自动以 **UTF-8 无 BOM** 格式写入各自的 `idea.properties`（`idea.system.path` + `idea.log.path` 指向目标盘，**不动配置和插件**）。
  - **两阶段校验（关键！）**：如果 IDE 正在运行，只写配置不删旧缓存；等用户重启 IDE 后，工具自动检测目标盘新目录已写入文件 **且** C 盘旧目录已停止写入，再点亮「一键删除 C 盘旧缓存」按钮！
- **包管理器与环境变量一键迁移**：
  - 自动配置用户环境变量（`GRADLE_USER_HOME`、`PIP_CACHE_DIR`、`HF_HOME`、`OLLAMA_MODELS`、`CARGO_HOME` 等）和 `pnpm config set cache-dir --location=global`、`npm config set cache`。

#### 2. 普通用户大户迁移引导
- **Windows 个人文件夹迁移**：检测 `桌面 / 下载 / 文档 / 视频` 是否仍在 C 盘且占用 > 5 GB，引导通过 Windows 原生「属性 → 位置 → 移动」安全迁移（不破坏系统壳层路径）。
- **大文件雷达**：独立页签列出全盘 Top 100 单文件（> 500 MB），支持按类型筛选（安装包 `.exe`/`.msi`、镜像 `.iso`、压缩包 `.zip`/`.7z`、视频 `.mp4`、虚拟盘 `.vhdx`、AI 模型 `.bin`/`.gguf`/`.onnx`），一键定位所在文件夹。

---

## 4. 技术选型与开源工程设计

既然目标是作为**长期打磨的开源作品**并方便发给朋友使用，**安装包极小、绿色免安装、不占 C 盘、UI 现代直观、杀软误报低、代码结构易贡献** 是核心考量：

| 方案 | 优势 | 劣势 | 推荐指数 |
| :--- | :--- | :--- | :---: |
| **Tauri 2 (Rust + Vue/React)** | 安装包/单文件仅 **5~10 MB**（复用 Win10/11 自带 WebView2）；Rust 调 Win32 API 速度极快、零依赖；开源社区极受欢迎，前端可做出极现代的图表与引导卡片 | 需写 Rust 调用 Windows API（可用 `windows-rs` crate，生态成熟） | ⭐⭐⭐⭐⭐ **首选（开源质感最佳）** |
| **C# / .NET 8 (WPF / Avalonia)** | Windows 原生生态最丝滑（WMI、注册表、UAC、COM、`cleanmgr` 调用极方便）；大厂生态，杀软误报率通常最低 | 单文件自包含打包约 60~80 MB；若依赖系统 .NET 运行时则部分朋友电脑需先装运行库 | ⭐⭐⭐⭐ **次选（若更熟 Java/C# 风格）** |
| **Electron / Python (PyInstaller)** | 开发上手快 | Electron 自身 150 MB+ 占空间；PyInstaller 极易被 Windows Defender / 360 报毒，且 Python 扫描百万文件太慢 | ⭐⭐ 不推荐用于分发 |

### 权限、分发与开源生态要点
- **按需提权（Split-Privilege）**：默认以**普通用户权限**启动，直接完成 95% 目录扫描、分析与用户级缓存清理；仅当用户点击「管理员极速 MFT 扫描」「重置 Windows Update 缓存」「开关休眠文件」「DISM 组件清理」时，通过提权 Helper 弹出一次 UAC 确认。
- **绿色便携版 + GitHub Releases 自动构建**：通过 GitHub Actions 自动产出便携版与安装包，发给朋友解压即用、不写多余注册表启动项。
- **中英双语（i18n）预留**：规则库描述和 UI 文案从第一天就抽离为语言包，便于开源后触达海外用户。
- **清理记录与审计报告**：每次清理自动生成可读的本地日志（清理前可用空间、清理后可用空间、逐项明细与跳过原因），安全透明可追溯。

---

## 5. 推荐迭代路线图（MVP → 长期开源演进）

### Phase 1：MVP 核心可用版（最快跑通、立即可给朋友用）
- [ ] 多线程 Win32 `FindFirstFileExW` 全盘扫描引擎（正确处理 ReparsePoint、云端占位符、稀疏文件）。
- [ ] C 盘空间总览页（占比图表 + “为什么空间少了”一句话智能诊断摘要）+ 大文件雷达（> 500 MB）。
- [ ] 声明式 JSON 规则库 + 首批核心规则（Windows 更新残骸、Temp、NVIDIA/AMD 驱动包、Chrome/Edge 缓存与端侧 AI 模型、微信/企业微信/QQ、VS Code、JetBrains、Electron `*-updater`、休眠文件）。
- [ ] 四级安全分级展示 + 核心 Pre-flight 体检（进程检测、版本核对、15 分钟热文件跳过、路径红线防御）。
- [ ] 一档 & 二档安全清理执行器 + 实时进度条 + 清理前后空间对比报告。

### Phase 2：治本迁移与系统工具箱（形成差异化竞争力）
- [ ] 系统级一键工具箱（按需 UAC）：唤起 `cleanmgr` / 一键重置 `SoftwareDistribution` / 检测并清理失败的 `$WINDOWS.~BT` / 休眠文件开关 / `DISM` 清理 / 查看卷影副本占用。
- [ ] 开发者无痛迁移向导：JetBrains 两阶段安全迁移、Gradle / pnpm / npm / pip / Ollama / HuggingFace 缓存路径一键迁往其他盘。
- [ ] 微信 / QQ / 剪映 / Adobe / 个人文件夹迁移可视化引导卡片。

### Phase 3：极致体验与开源生态
- [ ] 管理员极速模式：NTFS `$MFT` 直读引擎（5 秒内完成全盘扫描）。
- [ ] 扩展支持任意盘符（D/E 盘及移动硬盘）空间可视化（Treemap / Sunburst）与重复大文件查找。
- [ ] WSL2 / Docker `.vhdx` 一键压缩瘦身与迁移。
- [ ] 社区规则包外部加载 / 在线更新机制 + 历史扫描趋势对比（一眼看出“最近一个月是谁偷偷长大了”）。

---

## 6. 开源项目演进说明

本项目已按上述设计完成 Phase 1 (MVP) 与 Phase 2（治本迁移与系统工具箱）全部核心里程碑，并在真实使用反馈中进一步扩展了「目录用途与软件透视」「AI 智能问诊（BYOK / 脱敏元数据）」「虚拟内存迁出」「C 盘扩容评估与官方原生扩容」及「品牌机出厂驱动一键迁移」能力。最新功能清单请参阅根目录 [README.md](../README.md) 与 [CHANGELOG.md](../CHANGELOG.md)。
