# 贡献指南 / Contributing to DiskWise

欢迎参与 **DiskWise（明盘）** 的开源共建！无论是补充新软件的缓存识别规则、改进扫描与安全机制，还是优化界面交互，我们都非常欢迎。

## 贡献软件缓存规则（最简单、价值最高）

1. 阅读 [docs/RULE_SCHEMA.md](docs/RULE_SCHEMA.md) 了解声明式规则字段规范与安全分级标准。
2. 在 `rules/builtin/` 下选择对应的分类文件（如 `office-social.json`、`developer.json` 等），添加一条符合 `rules/schema.json` 的规则。
3. **安全第一原则**：
   - 任何可能包含用户个人文件、聊天记录、工程草稿、登录态/Cookie、数据库或虚拟磁盘的目录，**绝对禁止**设为 `safe` 或 `rebuildable`，必须设为 `guided`（🟠）并提供软件内清理/迁移步骤。
   - 必须提供准确的 `zh-CN` 和 `en-US` 双语文案。
   - 若清理时软件运行可能导致文件损坏或锁冲突，请务必填写 `preflight.processes` 和 `preflight.hot_file_minutes`。
4. 提交 PR 前请确保运行 `cargo test` 全部通过（内置单测会自动校验所有 JSON 规则文件的合法性、ID 唯一性与双语完整性）。

## 提交代码规范

- 前端变更请运行 `pnpm build`（包含 `vue-tsc --noEmit`）确认零类型错误。
- Rust 变更请运行 `cargo test` 和 `cargo clippy`，尤其涉及 `preflight/path_guard.rs` 或 `cleaner/executor.rs` 时必须补充对应边界单元测试。
