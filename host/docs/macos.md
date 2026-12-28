# eaclip 的 macOS 首版方案

这是一份可行性方案。首轮建议沿用 Rust + GPUI，先做 Apple Silicon 版。先用 GitHub Actions 拿到原生编译结果，再借用或短租一台能操作桌面、有 Metal 图形设备的 Mac 验收。暂定以 macOS 15.0 为部署目标，最低支持版本要等对应系统验证后再公布。

首个可试用版本应能完成一件事。用户在「文本编辑」复制一段中文，在另一应用复制第二段，打开历史搜索第一段，选中后按 ⌘V 能贴回原文。退出重开后两条记录都在。自动回贴可以单独关闭。

## 如何发布

| 阶段 | 产物与用途 | 进入下一阶段的条件 |
| --- | --- | --- |
| 构建验证 | 原生 Debug 可执行文件，仅在测试环境运行。无需发布证书 | 核心检查、链接和样例搜索通过。单独确认 GPUI 文字能显示 |
| 开发试用 | 本机生成的 `eaclip.app`，用独立开发标识和测试数据 | 完成文本流程、权限拒绝与恢复、退出重启和重复启动测试 |
| 公开预览 | Developer ID 签名、公证过的只读 DMG，放到 GitHub Pre-release | 在干净环境用浏览器下载同一份 DMG，实测安装、首次启动和升级 |
| 稳定版 | 沿用通过验证的分发方式，独立的 Mac 下载入口 | 每个宣称支持的架构和最低系统有实测记录，能撤回有问题的版本 |

个人开发和在自己的设备上测试可先不加入付费计划。准备向其他人发包时，再落实 [Apple Developer Program](https://developer.apple.com/help/account/membership/programs-overview/)、团队归属和正式 Bundle ID。普通会员[年费为 99 美元或当地价格](https://developer.apple.com/help/account/membership/program-enrollment/)。首版选站外分发，便于单独验证快捷键和跨应用回贴。若以后上 Mac App Store，需要另验 [App Sandbox](https://developer.apple.com/macos/distribution/) 下的功能。

### 发布候选包

1. 另建受保护的 Mac 发布任务，只处理核对过的提交和版本。预览建议用 `mac-vX.Y.Z-beta.N`，GitHub 标记为预发布且不设 Latest。记录 Cargo 版本、预览序号与 SHA。沿用已有 Cargo 版本，避免为 Mac 试包触发 Windows 版本递增流程。保留 [Windows 工作流](../../.github/workflows/rust-release.yml)、[更新通知](../../.github/workflows/notify-update-api.yml) 和 Quicker 分发的现有约定。
2. 在原生 Mac 上用锁文件构建 Release。把主程序放进 `eaclip.app/Contents/MacOS/`，资源放在 `Contents/Resources/`。核对 `Info.plist` 的可执行文件名、稳定的 Bundle ID、三段版本、递增构建号和最低系统，检查 Mach-O 架构及动态库路径。开发版与发行版分开标识。权限回归用与发行一致的签名身份和安装位置。
3. 用 **Developer ID Application** 从内到外签名，启用 Hardened Runtime 和安全时间戳。用 `codesign --verify --deep --strict --verbose=2 eaclip.app` 核验。打成带 Applications 快捷方式的只读 DMG，再给 DMG 签名。签名证书私钥及公证凭据仅注入受保护的发布任务，结束时移除临时钥匙串。[Apple 签名与公证要求](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution)
4. 公证最外层 DMG，确认状态为 `Accepted` 并检查日志。将票据附加到 DMG 后再算摘要，保留提交编号、SHA-256 和构建记录。上传后重新下载核对。任何一步失败都保留上一版下载入口。[Apple 打包和验收流程](https://developer.apple.com/documentation/xcode/packaging-mac-software-for-distribution)

以下命令用于已签名的候选包。先在发布机的钥匙串配置公证档案，`DMG` 指向待发布文件。

```bash
xcrun notarytool submit "$DMG" --keychain-profile "$NOTARY_PROFILE" --wait
# 确认 Accepted 并审阅日志后继续
xcrun stapler staple "$DMG"
xcrun stapler validate "$DMG"
shasum -a 256 "$DMG"
```

首版由用户退出应用后替换整个 `.app`。禁用 [Windows 更新器](../crates/cliphost-updater/src/lib.rs) 的检查和安装入口。回退演练要验证旧版能否读取新版数据，必要时先恢复升级前备份。等升级与回退跑通，再评估独立签名更新源、Homebrew 和 Intel 支持。

## 如何在 Windows 上推进

[xtool 2.0 beta](https://github.com/xtool-org/xtool/pull/449) 可以交叉构建 macOS 应用，[beta.2](https://github.com/xtool-org/xtool/releases/tag/2.0.0-beta.2) 还加入了 [Linux 上经 Wine 使用 Metal 编译器](https://github.com/xtool-org/xtool/pull/471) 的支持。可用它做独立 Swift 试验。eaclip 的入口是 Cargo。[本仓 GPUI 构建脚本](../vendor/gpui/build.rs) 用构建主机的 `cfg(target_os = "macos")` 启用绑定和着色器生成。单加 Darwin target 会跳过这段。即使交叉链接成功，剪贴板权限、前台焦点和 Gatekeeper 仍需在 macOS 上验证。

**本地每天做的检查**包括共享逻辑测试、Windows 回归和 Mac 依赖树检查。下列命令在仓库根运行。最后一条只解析依赖，不编译 Mac 程序。

```powershell
Set-Location host
rustup run 1.91.0 cargo test --locked --target-dir target/macos-probe-win-191 -p cliphost-core --lib clip_dedupe::tests::
rustup run 1.91.0 cargo tree --locked -p cliphost-gpui --target aarch64-apple-darwin -e normal --depth 1 --format '{p} {f}'
```

**云端编译**用独立的 [macOS build probe](../../.github/workflows/macos-probe.yml)。将工作流随专用分支 `codex/macos-probe` 推送即可首次试跑，进入默认分支后也能[手动运行](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/manually-run-a-workflow)。使用 [GitHub 托管的 macos-26 ARM64 环境](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)。公开仓库使用这种标准运行器免费。任务只读检出，没有发布步骤。首次运行先收集编译错误，暂不设为 Windows 合并条件。

检查顺序为工具链、GPUI 特性、核心库、[Metal 工具链](https://developer.apple.com/documentation/xcode/downloading-and-installing-additional-xcode-components)、主程序链接、中文样例搜索、去重测试和 Quicker 动作的平台限制测试。按首个失败阶段修复并保留同一提交的日志。`--fixture --inspect` 在 [main.rs](../crates/cliphost-gpui/src/main.rs) 创建窗口前返回，只能证明二进制能运行并查到样例。`--headless` 会抑制系统交互，但主程序仍可能创建 GPUI 窗口。

运行 Quicker 动作仅支持 Windows。macOS 保留已有收藏的动作 ID 和参数，不连接 Quicker 插件，也不调用 `quicker:` 协议。工作流会核对 [`quicker_action::tests::non_windows_quicker_launch_is_unavailable`](../crates/cliphost-core/src/quicker_action.rs) 已实际运行并通过。

## 开发顺序与验收

### 1. 让主窗口真正可用

- [GPUI 依赖](../crates/cliphost-gpui/Cargo.toml) 关闭了默认特性，当前 Mac 依赖树只给 GPUI 启用 `windows-manifest`。[Mac 后端](../vendor/gpui/src/platform/mac/platform.rs) 缺少 `font-kit` 时使用 `NoopTextSystem`。先为 macOS 单独启用 `font-kit`，保留 Windows 配置，审查锁文件变化。用真实窗口确认中英文、emoji、中文输入法候选和 Retina 缩放。
- [渲染器](../vendor/gpui/src/platform/mac/metal_renderer.rs) 找不到 Metal 设备会退出。租用远程 Mac 前确认能登录图形桌面并使用 Metal。SSH 用于编译，屏幕共享用于窗口、键盘和系统弹窗。远程工具的剪贴板同步会产生额外写入，测试时关闭该同步。
- 先在 Mac 的 `host/` 运行下列命令。第一条不打开窗口，第二条显示样例窗口。两条都不采集系统剪贴板。

```bash
cargo run --locked -p cliphost-gpui --bin cliphost-gpui -- --fixture --inspect --type text --query 快速复制
cargo run --locked -p cliphost-gpui --bin cliphost-gpui -- --fixture --language zh-CN --exit-after-ms 30000
```

### 2. 打通本地文本历史

保留现有 `ClipboardSnapshot → ClipRecord → AppStore` 与搜索、去重、收藏逻辑。用平台模块隔离 AppKit 与 Win32，共享层只收发 Rust 数据。GPUI 主线程负责 AppKit 对象和窗口，后台处理数据转换和 SQLite。以下各项按顺序实现，并在 Windows 保持原有测试。

| 现有入口 | macOS 首版工作 |
| --- | --- |
| [数据路径](../crates/cliphost-core/src/paths.rs)、[位置解析](../crates/cliphost-core/src/data_location.rs) | 从用户 Application Support 目录定位 eaclip，保留数据库布局和显式测试根。避免依赖 `LOCALAPPDATA`、写入应用包或扫描 Windows 旧目录 |
| [实例管理](../crates/cliphost-gpui/src/instance.rs)、[服务](../crates/cliphost-gpui/src/service.rs) | 非 Windows 分支只有进程内集合。增加按用户与数据根区分的进程锁和唤起通道，第二次启动激活已有窗口。暂不启动 Windows 管道、登录和同步 |
| [采集](../crates/cliphost-core/src/clipboard.rs)、[等待](../crates/cliphost-core/src/clipboard_monitor_wait.rs) | 当前非 Windows 序号为 0，读取为空。用户明确开启记录后，以 [NSPasteboard.changeCount](https://developer.apple.com/documentation/appkit/nspasteboard/changecount) 建基线，只在变化时读文本。复用现有去抖和去重，读前后复核版本。连续变化时丢弃失效快照，测量短间隔复制的合并情况 |
| [写入](../crates/cliphost-core/src/clipboard_payload.rs) | 在生成 Win32 格式之前分派到 Mac 文本写入。用自身写入后的版本抑制重复采集，避免固定时长屏蔽下一次外部复制。失败时显示错误 |
| [菜单栏](../crates/cliphost-gpui/src/tray.rs)、[快捷键](../crates/cliphost-core/src/global_hotkey.rs)、[窗口](../crates/cliphost-gpui/src/platform.rs) | 从菜单栏先实现打开、暂停、恢复和退出。再加可配置全局快捷键，冲突时保留菜单入口。按 ⌘ 习惯调整界面提示和文本编辑键位 |
| [跨应用粘贴](../crates/cliphost-core/src/paste.rs) | 默认选中即复制。自动回贴单独启用，预先记录原目标，隐藏窗口后复核焦点、剪贴板版本与[事件发送权限](https://developer.apple.com/documentation/coregraphics/cgpreflightposteventaccess())。目标变化、无法确认或权限不足时停止发键，明确提示手动粘贴 |

权限要分开说明。后台读取遵循当前系统的 [NSPasteboard.accessBehavior](https://developer.apple.com/documentation/appkit/nspasteboard/accessbehavior-swift.enum/default)，按 API 可用性处理。在需要询问时从用户操作发起，拒绝后暂停并提供恢复入口，避免定时器反复触发提示。拒绝自动回贴不影响已获准的采集。对 [Concealed、Transient 等标志](https://nspasteboard.org/) 默认跳过整项。标志依赖来源应用，不能保证识别所有敏感文本。提供暂停和清除入口，不把剪贴板正文写入日志或测试附件。

### 3. 分层验收

| 环境 | 操作 | 通过标准 |
| --- | --- | --- |
| Windows 与 Mac 单元测试 | 用模拟读写端覆盖版本改变、自写后外部立即复制、暂停恢复、重复文本、敏感标记 | 失效与敏感内容零入库，自写不循环，用户下一次复制仍被采集 |
| macOS 集成测试 | 用 [独立命名的粘贴板](https://developer.apple.com/documentation/appkit/nspasteboard/init%28name%3A%29) 和临时数据库测试中文、多行、emoji、空内容及读写失败 | 校验往返文本与数据库条数，全程不改通用剪贴板。此项不能覆盖系统隐私弹窗 |
| 有图形桌面的 Mac | 专用测试用户中用「文本编辑」、Safari 和 VS Code 轮流复制。测试拒绝、撤销、重新允许、快捷键冲突、切换桌面、休眠唤醒和目标关闭 | 重启后能搜到原文。拒绝后无循环弹窗，失焦不误贴，重复启动只有一个采集进程。记录空闲 CPU、唤起延迟、复制间隔与漏记情况 |
| 发行候选包 | 最低目标系统和当前系统分别测试。全新账户或干净快照用 Safari 下载 DMG，断网后拖入 Applications 并首次启动，再做旧版覆盖升级 | Gatekeeper 正常放行，无需手工清除隔离属性。权限状态可解释、历史与收藏保留、无重复实例。记录系统、架构、版本及下载摘要 |

[隔离宿主](../crates/cliphost-gpui/src/service.rs) 可在仓库根已存在的 `.tmp/` 下使用独立子目录，配合 `--test-instance --data-root <绝对路径> --api-port 0`。该模式跳过正式托盘与部分启动逻辑，也不隔离系统剪贴板。菜单栏、真实权限和单实例必须用专用测试账户中的完整应用再验一次。

### 4. 扩大范围

文本流程稳定后依次做图片、文件 URL、富文本和收藏同步。同步启用前需接入 Keychain 并验证注销和凭据丢失。Quicker 动作、资源管理器、Win+V、RaiShot 等 Windows 入口按平台隐藏，保留共享协议兼容性。首轮不承诺 Intel、商店上架或自动更新。
