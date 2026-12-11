# Rust / GPUI 发布

Rust 源码、用户文档和发布说明在 eaclip 同一仓库评审。修改版本时，更新 `host/Cargo.toml` 和 `host/Cargo.lock`，并将面向用户的版本说明提交到 `release-notes/rust-v<版本>.md`。维护 [用户更新记录](../../docs/CHANGELOG.md) 时链接到相应 Release 及版本说明。

1. 验证 x64 及本次相关变更，选择 eaclip 的发布提交并创建匹配 Cargo 版本的 `rust-v<版本>` 标签。
2. 从该标签运行 [Rust Windows Release](https://github.com/ceastld/eaclip/actions/workflows/rust-release.yml)。推送标签默认构建，正式发布使用 `workflow_dispatch` 及 `publish=true`。默认 x64。发布 job 使用同仓的 GitHub Actions 令牌，Quicker、Bitiful 和更新 API 按各自配置读取凭据。
3. 检查对应标签 SHA、构建产物、扫描结果和分发验证回执。常规发行按所选范围上传 GitHub、Quicker 官方依赖与 Bitiful，随后更新两项 Quicker n10 动作。相同版本的恢复复用已验证产物。

GitHub Release 为每个所选架构提供便携 ZIP、构建信息与便携校验文件，以及 `eaclip-<版本>-windows-<架构>-setup.exe` 和对应的 `-setup.sha256`。Windows runner 使用 Inno Setup 6 把已验证的便携载荷编入安装包。Defender 扫描安装 EXE 和两种 ZIP，发布 job 校验安装包摘要，上传后下载复核。

公开发布默认启用 `upload_bitiful`。在 eaclip 的 Actions Secrets 配置 `BITIFUL_ACCESS_KEY`、`BITIFUL_SECRET_KEY`、`BITIFUL_BUCKET_NAME`。CI 先上传和回读便携及安装附件，再分发宿主依赖 ZIP 和推进其 Bitiful 版本指针。镜像附件位于 `eaclip/rust-v<版本>/`。更新 API 对照已发布 GitHub Release 的摘要验证 Bitiful ZIP 和校验文件，验证通过后将 Bitiful 作为软件内更新首选，GitHub 作为后备。

补传已发布版本时，从对应 Actions run 取回原资产、依赖回执和 Defender 记录。核验标签 SHA 与摘要后，使用 `Publish-GitHubAssetsToBitiful.ps1` 上传原附件，有原始安装附件时传入 `-IncludeInstallers`。使用 `Import-PreparedPublication.ps1` 校验并重定位宿主依赖，再通过 `Publish-Dependency.ps1 -UploadPrepared -OssOnly` 补传 Bitiful。镜像回读通过后可从 eaclip 手动运行 **Notify update API**，输入原 Release 标签以刷新更新源。

维护者可从 eaclip 根执行 `pwsh ./release-cliphost-rust.ps1 plan -Scope full -SourceRef rust-v<版本>`，固定源码、版本说明、发布范围和兼容入口版本。包含 Quicker 动作的计划从同级 Quicker 工作区读取动作登记。只核对依赖可使用 `-Scope dependencies`。计划与回执默认位于仓库的 `.tmp/`。
