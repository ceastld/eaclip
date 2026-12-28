# 源码与构建

在本仓库直接开发和审查 Rust ClipHost / GPUI 版。Legacy 0.8 已结束常规维护，其源码和旧 Git 历史保留在原私有仓库。

## Windows x64

需要 Rust 1.91.0、Visual Studio C++ Build Tools / Windows SDK 和 PowerShell 7。

Quicker V1、V2 启动器的[构建和测试](quicker/README.md#构建和测试)在 `quicker/` 中独立维护。运行 `pwsh ./quicker/build.ps1 -Check` 查看 SDK 和两套宿主引用，运行 `pwsh ./quicker/build.ps1 -Package` 编译、测试并生成两个本地 ZIP。构建主程序无需安装 Quicker SDK。

```powershell
pwsh ./dev-cliphost-gpui.ps1 check
pwsh ./dev-cliphost-gpui.ps1 restart
```

日常 `restart` 构建 Debug 版并启动后台进程。当前若已有另一个检出目录的开发宿主，先从托盘正常退出。隔离试用使用 `pwsh ./dev-cliphost-gpui.ps1 start -TestInstance -DataRoot (Join-Path $PWD '.tmp/test-data') -Port 29065`。

在 `host/` 运行下面的命令可手工构建 Release 版。

```powershell
cd host
cargo build --locked --release -p cliphost-gpui --bin cliphost-gpui --target x86_64-pc-windows-msvc
```

正式发布由本仓库的 `Rust Windows Release` GitHub Actions 工作流从对应版本标签构建、验证与扫描。
构建输出位于 `host/target/x86_64-pc-windows-msvc/release/`；发行便携包从 Releases 下载。

正式构建使用公开功能配置，`private-sync` 保留给私用。
示例只使用占位地址；实际服务入口应通过转发域名配置，凭据保存在部署环境或 Actions Secrets 中。

用户文档直接维护在 [docs/](docs/README.md)，版本说明写入 `release-notes/rust-v<版本>.md`。发布工作流从同仓版本标签读取说明，README 的下载入口指向 GitHub 最新 Release。见 [发布说明](host/docs/release.md)。

[Host Bridge IDL](tools/host-bridge/README.md) 管理 Rust 与 WebView 预览共用的接口名。`frontend/` 提供 UI 设计预览和 Tauri 回退界面，`ui-design/` 提供共享外观和素材。

## macOS 开发验证

Apple Silicon 开发分支使用同一个 GPUI 入口和 RustShot 引擎。原生构建、开发包、权限测试及完整发布前的功能清单见 [macOS 适配](host/docs/macos.md)。目前还没有 Mac 正式安装包。

## 选图收藏的离线验证

在仓库根运行 `node --test tests/omnitrigger-favorite.test.mjs tests/omnitrigger-setup.test.mjs`，检查动作、拒绝路径和离线生成的 ZIP。使用 Node.js 22.2 以上。

要在 Windows 验证实际 CLI、隔离宿主与数据库，另开一个临时 PowerShell 进程，在 `host/` 运行下列命令。测试只启用临时数据目录的专用管道，使用合成 PNG 和模拟选区。脚本会丢弃一次真实保存回执，验证动作只查一次、没有重复写入或释放文件。另测进程号变化、图片被替换、移除源文件后核对收藏以及同一请求的幂等性。

```powershell
cargo build --locked -p cliphost-cli --bin eaclip-cli
if ($LASTEXITCODE -ne 0) { throw 'CLI 构建失败' }
$target = (cargo metadata --format-version 1 --no-deps --locked | ConvertFrom-Json).target_directory
$env:EACLIP_TEST_CLI = Join-Path $target 'debug/eaclip-cli.exe'
$env:EACLIP_TEST_ADAPTER = (Resolve-Path -LiteralPath ../tools/omnitrigger-favorite/roundtrip.mjs).Path
$env:CLIPHOST_TAURI_VERB_PIPE = '1'
cargo test --locked -p cliphost-core --lib -- favorite_image_real_cli_roundtrip favorite_image_node_adapter_roundtrip --ignored --nocapture --test-threads=1
```

## 账号与同步开发

Windows 原生宿主的 Alinko 登录、会话恢复和同步任务身份约定见 [Alinko 账号](host/docs/alinko-account.md)。

## 目录

`host/` 是 Rust 工作区，默认成员为 `crates/cliphost-gpui`。在 EaClip 的 `main` 统一开发剪贴板与截图功能。Windows x64 默认构建包括同仓的 [截图引擎](host/crates/rustshot/README.md)，共享一个 Cargo.lock、一份 GPUI 和一个应用入口。截图引擎使用已有的数据目录与消息类标识。更改引擎后直接在此仓库测试并发布。

```text
host/
  crates/cliphost-gpui/    # GPUI 主程序
  crates/                # 核心、HTTP、Bridge 与更新器
  shared/windows/        # 两宿主共用的原生代码与测试资源
  resources/             # 产品图标
  src-tauri/             # 显式选择的 Tauri 回退
```

在 `host/` 直接运行 `cargo build` 默认构建 GPUI。设计预览在 `frontend/` 执行 `npm ci` 和 `npm run dev`。显式构建 Tauri 回退时先安装前端依赖，再从仓库根执行 `pwsh ./host/Build-Standalone.ps1 -Renderer Tauri`。
