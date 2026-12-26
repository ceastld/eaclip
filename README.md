# EaClip

EaClip 是 Windows 剪贴板管理器。这是 Rust / GPUI 版的主开发仓库，也是安装包、便携包和更新说明的发布仓库。

[EaClip 融合版](docs/fusion.md) 在一个窗口里管理剪贴板、图库、贴图、图片工具和快捷动作，支持截图、标注、文字识别与录屏，提供[单独的 Windows x64 安装包和便携版](https://github.com/ceastld/eaclip/releases/tag/fusion-v0.34.6)。

## 下载与版本记录

| 入口 | 可以查看或下载的内容 |
| --- | --- |
| [GitHub 最新正式版](https://github.com/ceastld/eaclip/releases/latest) · [全部 Releases](https://github.com/ceastld/eaclip/releases) | 安装包、便携 ZIP、独立命令行工具、SHA-256 校验文件和更新说明 |
| [CNB 国内镜像](https://cnb.cool/alinko-downloads/eaclip/-/releases) | 按同名标签查找便携 ZIP 和 Quicker 宿主依赖包 |
| [应用内更新清单](https://update.alinko.cc/eaclip/version.json) | 查看线上版本号、下载地址、文件大小和 SHA-256 |

Windows x64 用户安装时选 `-setup.exe`。免安装使用请下载 `eaclip-<版本>-windows-x64.zip`，完整解压后运行 `cliphost-app.exe`。镜像同步期间可到 GitHub 下载同一版本。详见[安装与配置](docs/install.md)和[应用内更新的下载顺序](docs/install.md#升级)。

## 项目导航

- [源码与构建](SOURCE.md)
- [在 Quicker 中安装「剪贴板」](https://getquicker.net/Sharedaction?code=9ec53d43-5539-4571-6886-08d8c752bfcb)
- [更新记录](docs/CHANGELOG.md)
- [问题反馈与功能建议](https://github.com/ceastld/eaclip/issues)
- [使用说明与常见问题](docs/README.md)
