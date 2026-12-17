# ClipHost 0.32.17 修复旧版分类导致的启动失败，改进粘贴和账号注册

- 修复部分用户升级后因旧版分类字段为空而无法启动的问题。直接使用旧数据目录和导入旧版数据时都能识别这些分类，无需删除配置。
- 从历史或收藏粘贴时，如果 Windows 没有接收到任何按键，程序会在原窗口、焦点和剪贴板内容保持不变时短暂重试。仍然受阻时，会尝试向受支持的文本框发送粘贴命令，或提示手动粘贴。

- 首页按钮简化为「登录」，从系统浏览器打开 [Alinko 账号中心](https://alinko.cc/account)。
- 第一次使用时，点击「用邮箱注册」即可创建账号并登录 EaClip，无需返回桌面重新发起授权。
- 登录页和授权结果页换用新图标，统一显示 EaClip 名称。原有登录状态和收藏不受影响。

[下载安装包](https://github.com/ceastld/eaclip/releases/download/rust-v0.32.17/eaclip-0.32.17-windows-x64-setup.exe) · [下载便携包](https://github.com/ceastld/eaclip/releases/download/rust-v0.32.17/eaclip-0.32.17-windows-x64.zip)
