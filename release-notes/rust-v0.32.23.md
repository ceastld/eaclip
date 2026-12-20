# ClipHost 0.32.23 修复企业微信图片粘贴，减少复制图片时的卡顿

- 修复从剪贴板历史或收藏向企业微信粘贴单张静态图片时，输入框可能没有反应的问题。截图和单张图片文件都支持，动图保留原文件。
- 从企业微信复制图片时，若已有可用的临时图片文件，剪贴板会直接保存图片，减少等待企业微信生成位图造成的卡顿。临时文件已失效时，仍会尝试读取位图。

[下载安装包](https://github.com/ceastld/eaclip/releases/download/rust-v0.32.23/eaclip-0.32.23-windows-x64-setup.exe) · [下载便携包](https://github.com/ceastld/eaclip/releases/download/rust-v0.32.23/eaclip-0.32.23-windows-x64.zip) · [下载命令行工具](https://github.com/ceastld/eaclip/releases/download/rust-v0.32.23/eaclip-0.32.23-windows-x64-cli.zip)
