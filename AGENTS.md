# eaclip 工程约定

## 开发策略

- 每完成一项功能或修复并通过相关测试，就自动提交本次改动，推送到 GitHub 的 `main` 分支并核对远端提交，无需再等用户下达推送指令。只提交本次任务的改动，保留工作区中其他未提交的内容。
- 发布时机由用户决定。日常推送的最后一条提交信息（包括合并提交）加上 `[skip release]`。只有用户明确要求发布时，才递增产品版本号、创建发布标签或启动[正式发布流程](host/docs/release.md)。

## 工程与发布约定

- [云端编辑器](https://alinko.cc/favorites)和收藏服务自 2026-12-14 起在 Alinko 主站仓库的 `services/favorites/` 统一开发，合入主分支后由 Alinko CI 发布。桌面端启动、同步和协议往返测试留在本仓库，见[网页编辑](host/docs/alinko-account.md#网页编辑)。

- 在 `main` 统一开发 EaClip。截图、标注、贴图和录屏在 `host/crates/rustshot` 维护，跟随主程序一起测试和发布。正式版使用 `rust-v` 标签，保留历史数据目录。
- Rust ClipHost + GPUI 在本仓库开发、审查和发布。历史 Legacy 0.8 与 C# 宿主留在私有仓库。公开提交只包含公开版源码、样例和资料，内部运维记录与凭据按私有约定保存。
- `host/` 的默认 Cargo 成员是 `cliphost-gpui`。Tauri 是显式回退，`frontend/` 用于设计预览和回退构建。
- Windows 开发与验证见 [SOURCE.md](SOURCE.md)。本地试用优先运行 `pwsh ./dev-cliphost-gpui.ps1 restart`，常规测试使用隔离数据根。运行原生宿主时保留产品单实例和现有数据位置。
- Host Bridge 改方法先改 [IDL](tools/host-bridge/host-bridge.idl.yaml)，然后运行 `pwsh ./tools/host-bridge/codegen.ps1`。新功能与变更行为以 Rust 为准，保留既有 API 和数据兼容性。
- 用户文档直接维护在 `docs/`，正式发布从本仓库匹配版本的标签构建。发版时同步更新 `docs/CHANGELOG.md`，官网从正式标签读取更新日志和下载版本。新增手册页面时在 [eaclip-docs](https://github.com/ceastld/eaclip-docs) 的 `scripts/sync-user-docs.mjs` 登记，详见 [Rust 发布](host/docs/release.md)。
- 剪贴板及其配套动作的问题和功能建议统一在 [eaclip Issues](https://github.com/ceastld/eaclip/issues) 查找、提交和跟踪。已解决的问题无需迁移或重新建档。
