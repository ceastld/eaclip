<h1 align="center">
  <img src="host/resources/fusion.svg" width="80" height="80" alt=""><br>
  EaClip
</h1>

<p align="center">
  <strong>剪贴板、截图与录屏工具</strong>
</p>

<p align="center">
  <a href="https://github.com/ceastld/eaclip/releases/latest"><img alt="GitHub 最新正式版" src="https://img.shields.io/github/v/release/ceastld/eaclip?logo=github&amp;label=release&amp;color=0969da"></a>
  <a href="docs/install.md"><img alt="Windows x64" src="https://img.shields.io/badge/Windows-x64-0078D4"></a>
  <a href="host/Cargo.toml"><img alt="Rust 工作区采用 MIT 许可" src="https://img.shields.io/badge/Rust%20workspace-MIT-0d9488?logo=rust"></a>
  <a href="https://github.com/ceastld/eaclip/actions/workflows/rust-check.yml"><img alt="main 分支构建检查" src="https://img.shields.io/github/actions/workflow/status/ceastld/eaclip/rust-check.yml?branch=main&amp;label=build&amp;logo=githubactions&amp;logoColor=white"></a>
</p>

<p align="center">
  <a href="https://github.com/ceastld/eaclip/releases/latest"><strong>Windows 正式版</strong></a> ·
  <a href="https://github.com/ceastld/eaclip/releases/tag/mac-v0.34.19-beta.1"><strong>Mac 测试版（未公证）</strong></a> ·
  <a href="docs/quick-start.md">快速入门</a> ·
  <a href="docs/README.md">文档</a> ·
  <a href="https://github.com/ceastld/eaclip/issues">反馈</a> ·
  <a href="https://clip.alinko.cc/">官网</a>
</p>

![EaClip 功能示意图，左侧是文字、图片和链接的剪贴板历史，右侧是截图选区与标注工具栏](.github/assets/overview.svg)

## 主要功能

- **[剪贴板历史](docs/usage.md)**　搜索复制过的文字、图片和文件，按选中顺序一次粘贴多条记录。
- **[收藏与同步](docs/favorites.md)**　把常用回复存进收藏夹，也可以[同步到另一台电脑](docs/cloud.md)。
- **[截图与标注](docs/screenshot.md)**　滚动截长图，画箭头、打马赛克，或用 [OCR](docs/raishot.md) 提取图中文字。
- **[贴图与拼图](docs/pin.md)**　把图片或文字钉在窗口上方对照，也可以在[图库](docs/fusion.md#在同一个窗口里处理素材)拼接多张截图。
- **[录屏与 GIF](docs/recording.md)**　录下操作和讲解，保存为 MP4，或截取片段导出动图。

## 快速开始

Apple Silicon 用户可在 macOS 15 或更高版本上试用剪贴板和 RustShot 截图。[Mac 安装与使用说明](docs/macos.md)包含首次打开和权限设置。

从 [GitHub 最新正式版](https://github.com/ceastld/eaclip/releases/latest) 下载 Windows x64 版本。剪贴板、收藏和截图无需登录。

- **安装版**　运行文件名以 `-setup.exe` 结尾的安装包，从开始菜单打开 EaClip。
- **便携版**　完整解压 `eaclip-<版本>-windows-x64.zip`，运行 `cliphost-app.exe`。[CNB 国内镜像](https://cnb.cool/alinko-downloads/eaclip/-/releases) 也提供便携版。

先复制一个网址，再复制「周六 09:00 在湖边集合」。回到输入框，按 <kbd>Ctrl</kbd>+<kbd>&#96;</kbd>（反引号）打开历史，单击刚才的网址就能粘贴。

单击托盘图标也能打开剪贴板。要截图或录屏，右键单击图标，打开[工作台](docs/fusion.md)。

[安装与更新](docs/install.md) · [快捷键](docs/hotkeys.md) · [常见问题](docs/faq.md) · [更新记录](docs/CHANGELOG.md)

<details>
<summary>历史版本、命令行工具与 SHA-256 校验</summary>

[全部 Releases](https://github.com/ceastld/eaclip/releases) 提供各版本的下载文件、独立命令行工具和校验文件。镜像同步期间可从 GitHub 下载。[应用内更新清单](https://update.alinko.cc/eaclip/version.json) 列出了版本号、下载地址、文件大小和 SHA-256，下载顺序见[升级说明](docs/install.md#升级)。

</details>

## 开发与贡献

EaClip 桌面端用 Rust 和 GPUI 构建。按[构建指南](SOURCE.md)配置 Windows x64 开发环境后，在仓库根目录运行以下命令，检查项目并启动调试版。

```powershell
pwsh ./dev-cliphost-gpui.ps1 check
pwsh ./dev-cliphost-gpui.ps1 restart
```

从 [GPUI 主程序](host/crates/cliphost-gpui)、[剪贴板核心](host/crates/cliphost-core) 或[截图引擎](host/crates/rustshot) 开始阅读代码。

欢迎在 [Issues](https://github.com/ceastld/eaclip/issues) 报告问题或提出建议，也欢迎提交 Pull Request 改进代码和[使用手册](docs/README.md)。

## 许可

[Rust 工作区](host/Cargo.toml) 采用 MIT 许可。各依赖的许可见[第三方组件声明](THIRD_PARTY_NOTICES.md)。
