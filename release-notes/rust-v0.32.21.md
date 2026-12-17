# ClipHost 0.32.21 暂停窗口缩略图，改善与部分应用的兼容性

修复了关闭窗口缩略图后，切换窗口时仍在后台抓取预览的问题。为避免触发部分应用的绘图错误，本版暂停超级菜单的窗口缩略图，并移除相关开关。即使之前开启过，更新后也会自动停用，无需修改设置。

窗口切换、悬停操作和右键查看窗口信息仍可使用。剪贴板历史、图片收录和图片预览不受影响。

[下载安装包](https://github.com/ceastld/eaclip/releases/download/rust-v0.32.21/eaclip-0.32.21-windows-x64-setup.exe) · [下载便携包](https://github.com/ceastld/eaclip/releases/download/rust-v0.32.21/eaclip-0.32.21-windows-x64.zip) · [下载命令行工具](https://github.com/ceastld/eaclip/releases/download/rust-v0.32.21/eaclip-0.32.21-windows-x64-cli.zip)
