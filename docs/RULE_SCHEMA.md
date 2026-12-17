# DiskWise 声明式规则库编写规范 (Rule Schema v1)

所有规则文件遵循 [rules/schema.json](../rules/schema.json)，内置规则存放于 `rules/builtin/*.json`，便携版用户也可在可执行文件同级的 `rules/custom/*.json` 中放入自定义规则包。

## 安全分级（`tier`）铁律

| `tier` 值 | 级别 | 默认勾选 | 后端允许删除 | 适用场景 |
| :--- | :--- | :---: | :---: | :--- |
| `safe` | 🟢 一档：放心直清 | 是 | 允许 | 纯临时文件、旧版安装包、升级残留包、明确安全的纯缓存子目录 |
| `rebuildable` | 🟡 二档：重建型清理 | 否 | 允许 | IDE 索引、包管理器缓存、着色器、媒体渲染缓存、端侧模型（必须写明 `side_effect`） |
| `guided` | 🟠 三档：引导 / 迁移 | 否 | **硬禁止** | 微信/QQ 数据、剪映草稿、WSL `.vhdx`、本地 AI 模型、休眠文件、品牌机出厂驱动（需填写 `guide_steps`） |
| `protected` | 🔴 四档：系统红线 | 否 | **硬禁止** | `WinSxS`、`DriverStore`、`pagefile.sys`、浏览器 `Default` 根、个人桌面/文档等 |

## 路径模板与模式

支持常见 Windows 环境变量占位符（大小写不敏感）：
- `%USERPROFILE%`, `%LOCALAPPDATA%`, `%APPDATA%`, `%TEMP%`
- `%SYSTEMDRIVE%`, `%WINDIR%`, `%PROGRAMDATA%`, `%PROGRAMFILES%`, `%PROGRAMFILES(X86)%`

`targets[].mode` 说明：
- `directory_contents`：清空该目录内的子文件和子目录，**保留目录本身**。
- `directory_self`：删除整个匹配目录本身（仅用于废弃的独立子目录，如旧版 JetBrains 目录或废弃扩展目录）。
- `file`：匹配单个文件。
- `glob_dirs`：展开含 `*` 通配符的多个目录（如 `%LOCALAPPDATA%\Google\Chrome\User Data\*\Cache\Cache_Data`），清理时按 `directory_contents` 处理。
- `glob_files`：展开含 `*` 通配符的多个文件（如 `%LOCALAPPDATA%\Packages\*\LocalState\ext4.vhdx`）。

## 体检配置（`preflight`）

```json
"preflight": {
  "processes": ["chrome"],
  "hot_file_minutes": 15,
  "require_admin": false,
  "check_reboot_pending": false,
  "check_gpu_driver_version": false
}
```
- `processes`：清理前与实时扫描时检测的进程名（不区分大小写，可省略 `.exe`）。若进程存活，自动锁定该项。
- `hot_file_minutes`：清理时自动跳过最近 N 分钟内修改过的文件。
- `require_admin`：标记系统级受保护目录，普通权限下自动锁定并提示需管理员权限。
