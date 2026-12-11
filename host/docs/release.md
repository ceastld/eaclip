# Rust / GPUI 发布

Rust 源码、用户文档和发布说明在 eaclip 同一仓库评审。修改版本时，更新 `host/Cargo.toml` 和 `host/Cargo.lock`，并将面向用户的版本说明提交到 `release-notes/rust-v<版本>.md`。维护 [用户更新记录](../../docs/CHANGELOG.md) 时链接到相应 Release 及版本说明。

1. 验证 x64 及本次相关变更，选择 eaclip 的发布提交并创建匹配 Cargo 版本的 `rust-v<版本>` 标签。
2. 从该标签运行 [Rust Windows Release](https://github.com/ceastld/eaclip/actions/workflows/rust-release.yml)。推送标签默认构建，正式发布使用 `workflow_dispatch` 及 `publish=true`。默认 x64。发布 job 使用同仓的 GitHub Actions 令牌，Quicker、Bitiful 和更新 API 按各自配置读取凭据。
3. 检查对应标签 SHA、构建产物、扫描结果和分发验证回执。常规发行按所选范围上传 GitHub、Quicker 官方依赖与 Bitiful，随后更新两项 Quicker n10 动作。相同版本的恢复复用已验证产物。

维护者可从 eaclip 根执行 `pwsh ./release-cliphost-rust.ps1 plan -Scope full -SourceRef rust-v<版本>`，固定源码、版本说明、发布范围和兼容入口版本。包含 Quicker 动作的计划从同级 Quicker 工作区读取动作登记。只核对依赖可使用 `-Scope dependencies`。计划与回执默认位于仓库的 `.tmp/`。
