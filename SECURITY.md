# 安全策略与隐私边界 / Security & Privacy Policy

**DiskWise（明盘）** 是一款直接与 Windows 文件系统交互的桌面工具，我们将「数据安全」与「隐私最小化」置于一切功能之上。

## 硬性安全边界（代码底层不可绕过）

1. **红线路径保护（`src-tauri/src/preflight/path_guard.rs`）**
   - 底层硬编码禁止任何删除 API 触碰盘符根目录、系统核心子树（`System32`、`WinSxS`、`DriverStore`、`WindowsApps`、`System Volume Information`）、分页/休眠/引导文件、浏览器配置根及个人数据目录（桌面、文档、图片、微信/QQ 聊天目录等）。
2. **绝不穿越重解析点与云占位符**
   - 扫描器与清理器均强制识别 `FILE_ATTRIBUTE_REPARSE_POINT`（NTFS Junction / 符号链接）与云盘占位符属性（OneDrive / iCloud），绝不跨链接统计/删除，绝不触发云端文件下载。
3. **只读进程检测（绝不强杀）**
   - 占用检测使用 Windows 官方 Restart Manager（`rstrtmgr.dll`）只读反查，绝不调用 `taskkill /F` 强制结束用户正在运行的应用，防止数据库损坏或未保存文档丢失。
4. **AI 智能问诊隐私保障**
   - 仅收集用户名脱敏（替换为 `<USER>`）后的路径、体积、文件数、样例文件名与常见后缀；**绝不读取、解析或上传任何用户文件内容**。
   - API Key 仅明文保存在本机 `ai-config.json`（已列入 `.gitignore` 且绝不打包进分享 ZIP）。
   - AI 问诊结果严格为只读参考，绝不会触发自动删除或绕过任何底层红线。
5. **零后台常驻 & 零遥测**
   - 不写开机自启、不驻留后台托盘、不收集任何使用遥测数据；除非用户主动触发「AI 智能问诊」调用其自行配置的 LLM 接口，程序不发起任何网络请求。

---

## 漏洞上报 / Reporting a Vulnerability

如果你在 DiskWise 中发现了以下类型的高危安全问题：
- 路径穿越或红线防护（`path_guard.rs`）可被绕过；
- 某条内置清理规则存在误删用户数据/登录态/工程文件的风险；
- 迁移/提权命令中存在命令注入或权限提升漏洞；

**请勿直接在公开 Issue 中披露完整复现细节**，请通过 GitHub 仓库的 **Security → Advisories → Report a vulnerability（Private Vulnerability Reporting）** 提交，我们将在第一时间核查并修复。

对于普通的规则建议、界面 Bug 或兼容性问题，请直接使用对应的 GitHub Issue 模板反馈。
