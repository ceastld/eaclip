# 截图与贴图引擎

本库源自 [RaiShot 989e4d7](https://github.com/ceastld/raishot/tree/989e4d785d51282481f8bf5699c5650780969c0a)，在 EaClip 的 Cargo 工作区内直接维护。宿主通过本地路径依赖启用 `embedded-host`，统一提供主窗口、托盘、触发设置和更新。截图与贴图工作进程使用宿主程序的 `--raishot-worker` 入口。

Windows 在 `host` 目录运行以下命令检查库及嵌入接口。

```powershell
cargo check --locked -p rustshot --features embedded-host --lib
cargo test --locked -p rustshot --features embedded-host --lib -- embedded_
```

macOS 使用 [ScreenCaptureKit](src/macos_capture.rs) 抓屏和录屏，AppKit 承载选区标注、贴图与图片工具。[滚动截图](src/macos_scroll.rs) 与 Windows 共用像素结构、固定栏检测及双向接缝拼接。屏幕操作由用户发起，Vision 在本机识别文字。

在 Apple Silicon Mac 的 `host/` 下运行以下检查。第一条命令覆盖合成帧、录屏配置、拼接、贴图与独立剪贴板，第二条在进程主线程验证离屏标注、预览与识别。实际鼠标操作、屏幕和麦克风权限仍需单独验收，见 [macOS 适配](../../docs/macos.md)。

```bash
cargo test --locked -p rustshot --lib --features embedded-host
cargo run --locked -p rustshot --example macos_workspace --features embedded-host,smoke-tests
```

`src/` 包含引擎和嵌入界面，`crates/gif-codec/` 处理 GIF 编码，`dependencies/` 固定按需下载的 OCR 资源。GPUI 补丁由工作区统一提供。测试图像及其来源说明位于 `tests/data/` 和 `fixtures/table/`。

自有代码沿用 [MIT 许可](LICENSE)。第三方许可和资源来源见 [第三方声明](THIRD_PARTY_NOTICES.md)。
