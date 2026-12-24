# EaClip（Cea 剪贴板）使用文档

EaClip 是开源的 Windows 剪贴板管理器。你可以搜索复制过的文字、图片和文件，收藏常用内容，或在设备之间传送内容。

第一次使用可以从[安装与配置](install.md)开始。已经安装的用户可以打开主窗口的 **帮助**，查看版本、重新打开首次使用引导或搜索命令示例。

| 文档 | 内容 |
| --- | --- |
| [安装与配置](install.md) | Quicker「剪贴板」安装、x64 便携包、与安装版共存、数据位置、开机自启、卸载 |
| [使用说明](usage.md) | 打开窗口、托盘、粘贴、便捷粘贴、收藏、聚合搜索、超级菜单、局域网配对 / 互传与设备同步 |
| [收藏 PNG 图片](favorite-image.md) | 从资源管理器选图、截图或命令行收藏，核对重复请求和回执 |
| [功能清单](features.md) | 按设置页列出当前版本的功能，以及尚未开放的功能 |
| [快捷键](hotkeys.md) | 全局快捷键默认值、窗口内按键、CapsLock 引导键、鼠标操作 |
| [设置说明](settings.md) | 设置页各分类的选项、默认值和取值范围 |
| [用 RaiShot 识别文字、贴图或编辑](raishot.md) | 校对历史或收藏图片中的文字，另存到收藏夹 |
| [常见问题](faq.md) | 打不开、闪退诊断、安全软件告警、从旧动作迁移 |
| [已知问题](known-issues.md) | 当前版本已知限制、尚未确认根因的问题、旧版（0.30.x）问题 |
| [更新记录](CHANGELOG.md) | EaClip 公开发布的版本（0.31.12 起） |

## 名称对照

| 名称 | 说明 |
| --- | --- |
| EaClip | 剪贴板产品的公开发布名。当前下载包名为 `eaclip-<版本>-windows-x64.zip`；历史 ARM64 包保留 |
| `cliphost-app.exe` | 程序本体（Rust + GPUI 原生界面，不需要 WebView2，也不需要 .NET） |
| [剪贴板](https://getquicker.net/Sharedaction?code=9ec53d43-5539-4571-6886-08d8c752bfcb) | Quicker 里安装、唤起 EaClip 的动作，右键可打开超级菜单 |
| 旧版 ClipHost（0.30.x） | 以前的 .NET + WebView 版本，已被 0.31.x 取代，不再更新 |

## 下载与反馈

- 下载：[EaClip Releases](https://github.com/ceastld/eaclip/releases/latest)
- 在 [EaClip Issues](https://github.com/ceastld/eaclip/issues) 反馈问题或提出功能建议
