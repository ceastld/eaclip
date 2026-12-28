# 截图与贴图引擎

本库源自 [RaiShot 989e4d7](https://github.com/ceastld/raishot/tree/989e4d785d51282481f8bf5699c5650780969c0a)，在 EaClip 的 Cargo 工作区内直接维护。宿主通过本地路径依赖启用 `embedded-host`，统一提供主窗口、托盘、触发设置和更新。截图与贴图工作进程使用宿主程序的 `--raishot-worker` 入口。

Windows 在 `host` 目录运行以下命令检查库及嵌入接口。

```powershell
cargo check --locked -p rustshot --features embedded-host --lib
cargo test --locked -p rustshot --features embedded-host --lib -- embedded_
```

macOS 在同一库中通过 [ScreenCaptureKit 后端](src/macos_capture.rs) 采集单个显示器。权限和 PNG 写回在主线程处理，屏幕枚举和截图在后台处理。在 Mac 上运行 `cargo test --locked -p rustshot --lib --features embedded-host` 测试几何、颜色、尺寸换算和独立剪贴板。图形桌面验收与尚待适配的功能见 [macOS 适配](../../docs/macos.md)。

`src/` 包含引擎和嵌入界面，`crates/gif-codec/` 处理 GIF 编码，`dependencies/` 固定按需下载的 OCR 资源。GPUI 补丁由工作区统一提供。测试图像及其来源说明位于 `tests/data/` 和 `fixtures/table/`。

自有代码沿用 [MIT 许可](LICENSE)。第三方许可和资源来源见 [第三方声明](THIRD_PARTY_NOTICES.md)。
