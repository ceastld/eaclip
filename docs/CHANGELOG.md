# 更新日志

只列出在 [ceastld/eaclip](https://github.com/ceastld/eaclip/releases) 公开发布的版本。每版完整说明见对应 Release 页面。

0.31.18、0.31.19、0.31.20、0.31.22、0.31.25、0.31.27、0.32.9 和 0.32.26 是未公开发布的候选版本，其内容分别由 0.31.21、0.31.23、0.31.26、0.31.28、0.32.10 和 0.32.27 承接，因此不单独列出。

融合版 0.34.2 为未公开发布的候选版本，菜单调整已合入 0.34.3。

0.34.7 在安装升级验证中发现兼容性问题，未公开发布。

0.34.16 在书签回归测试中未通过，未公开发布，相关改动由 0.34.17 承接。

0.34.20 未通过发布前回归测试，未公开发布，相关改动由 0.34.21 承接。

0.34.22 未通过设置布局回归测试，未公开发布，相关改动由 0.34.23 承接。

## [EaClip 0.34.24](https://github.com/ceastld/eaclip/releases/tag/rust-v0.34.24)

- 截图工具栏和贴图窗口跟随剪贴板的主题、配色和界面语言，已打开的窗口也会自动更新。
- 小贴图默认优先拖动，按 E 切换文字选择。修复了选字后无法正常关闭贴图，以及超级菜单按键传给前台应用的问题。
- 点击标题栏的更新按钮即可在下载时查看更新说明，安装完成后自动重启。详见[完整更新说明](../release-notes/rust-v0.34.24.md)。

## [EaClip 0.34.23](https://github.com/ceastld/eaclip/releases/tag/rust-v0.34.23)

- 换电脑时，在两台电脑的工作台登录同一账号并开启「设置同步」，即可恢复外观、列表、粘贴偏好和快捷键。冲突按键单独提示，其他按键照常生效。
- 超级菜单可固定默认分类、用按键切换应用，也可改为点击时才展开窗口操作。文件菜单移动文件时会明确提示移动方向，并避免覆盖同名文件。
- 提供四套明暗配色，可选在复制网页图片时下载原图。修复了部分旧路径无法识别和录屏工具栏无法拖动的问题。详见[完整更新说明](../release-notes/rust-v0.34.23.md)。

## [EaClip 0.34.21](https://github.com/ceastld/eaclip/releases/tag/rust-v0.34.21)

- 工作台、首次使用引导和截图工具统一了浅色与深色主题。剪贴板设置集中到一个侧栏入口，便捷粘贴支持自定义操作键。
- 在剪贴板顶部打开图库，可按日期和时间查找截图、贴图和录屏。也可以直接截图到当前收藏夹。详见[完整更新说明](../release-notes/rust-v0.34.21.md)。

## [EaClip 0.34.19](https://github.com/ceastld/eaclip/releases/tag/rust-v0.34.19)

- 精简首次使用引导。通过 Quicker 全新安装时默认隐藏托盘图标，可在第二步「打开与隐藏」中开启。独立安装版和便携版仍默认显示，升级保留原有选择。
- 修复了预览 YAML、INI 等配置文件时，引号内的井号被误标为注释的问题。详见[完整更新说明](../release-notes/rust-v0.34.19.md)。

## [EaClip 0.34.18](https://github.com/ceastld/eaclip/releases/tag/rust-v0.34.18)

- 剪贴板顶部移除了截图按钮。点底部的齿轮即可到工作台截图，也可以在工作台或首次使用引导里关闭「截图与录屏」。
- 新增剪贴板历史备份与导入，支持向 Excel 拖入或粘贴单张图片，修复向 QQ 和微信拖出图片的问题。详见[完整更新说明](../release-notes/rust-v0.34.18.md)。

## [EaClip 0.34.17](https://github.com/ceastld/eaclip/releases/tag/rust-v0.34.17)

- 在贴图上直接选字后，取消选择即可使用右上角悬浮按钮，按 `Esc` 或双击空白处可关闭贴图。双击文字选词，三击选中整行。
- 新增本地收藏迁移和单条浏览器书签删除，简化书签连接，粘贴进程和剪贴板黑名单支持搜索多选。详见[完整更新说明](../release-notes/rust-v0.34.17.md)。

## [EaClip 0.34.15](https://github.com/ceastld/eaclip/releases/tag/rust-v0.34.15)

- 超级菜单悬停窗口直接显示操作，右键查看详情，相似标题会突出区别。书签页直接显示 Chrome 书签栏。
- 剪贴板历史支持可编辑的文本悬浮窗和多选粘贴工具栏。设备互传可批量删除本机记录，减少了图片预览和截图待命的内存占用。详见[完整更新说明](../release-notes/rust-v0.34.15.md)。

## [EaClip 0.34.14](https://github.com/ceastld/eaclip/releases/tag/rust-v0.34.14)

- 「框选即保存」可直接设置全局快捷键。重新设计截图保存窗口，方便改名、切换最近用过的文件夹和选择格式。
- 剪贴板图片预览支持原位置顶标注，图钉更靠近鼠标。改进最近关闭的文件夹列表和排除规则管理。详见[完整更新说明](../release-notes/rust-v0.34.14.md)。

## [EaClip 0.34.13](https://github.com/ceastld/eaclip/releases/tag/rust-v0.34.13)

- 在历史记录中输入截图里的文字即可找到并粘贴原图。右键多张图片可分别贴到屏幕、拼接、转为 PDF 或批量导出。
- 改进图片查看和标注，分类栏可切换为仅图标，修复更新进度条空白和设置搜索结果重叠。详见[完整更新说明](../release-notes/rust-v0.34.13.md)。

## [EaClip 0.34.12](https://github.com/ceastld/eaclip/releases/tag/rust-v0.34.12)

- 双栏悬停预览优先从各自的外侧展开。移到图片旁的图标上，可以直接贴图、复制或标注。
- 区域截图支持多边形选区和多孔自动拼接。详见[完整更新说明](../release-notes/rust-v0.34.12.md)。

## [EaClip 0.34.11](https://github.com/ceastld/eaclip/releases/tag/rust-v0.34.11)

- 图片工具和视频转 GIF 根据窗口宽度调整布局。时间轴显示 GIF 选区，批量导出和转 PDF 时可查看进度。
- 修复录屏标注松手后消失的问题。按一次 Esc 即可恢复鼠标操作，保留已完成的标注。详见[完整更新说明](../release-notes/rust-v0.34.11.md)。

## [EaClip 0.34.10](https://github.com/ceastld/eaclip/releases/tag/rust-v0.34.10)

- 工作台直接显示「托盘与关闭」。在设置中搜索首次使用引导、本地命令接口或日志，可直接定位到对应功能。
- 单击贴图中自动识别出的文字后，不再出现常驻的「敏感文字」按钮，按一次 Esc 即可关闭贴图。

## [EaClip 0.34.9](https://github.com/ceastld/eaclip/releases/tag/rust-v0.34.9)

- OCR 运行库、模型和字典按需下载并校验，优先 CNB，精简安装包和便携包。
- 恢复旧更新包文件布局，完整保留许可。0.32.28 可优先通过「关于与更新」检查升级。
- 原数据库缺失时临时使用默认库；改善剪贴板图片色彩配置与透明度。

## [EaClip 0.34.8](https://github.com/ceastld/eaclip/releases/tag/rust-v0.34.8)

- 图库根据所选素材显示底部操作和右键菜单，工作台根据窗口宽度铺满内容区。
- 在正式版内使用截图、贴图、标注、文字识别、录屏与图库。
- 「动作与触发」合并动作编辑、按键录入与托盘显隐，支持按动作添加组合触发。
- 升级保留历史、偏好、贴图和已有按键。从旧版首次升级请使用安装包。

## 0.34.6 融合版（2026-12-26）

[版本说明](../release-notes/fusion-v0.34.6.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/fusion-v0.34.6) · Windows x64

- 便捷粘贴、复制通知和超级菜单用内置贴图打开选中的单张图片。框选识别与图片识别按输出用途区分。
- 「快捷键与唤起」统一管理普通键位、附加组合和动作快捷键。「快捷动作」保留流程编辑和运行，折叠与主菜单重复的原始预设。
- 数据管理统一查看剪贴板、截图、贴图和录屏的目录与用量，明确清理范围。

## 0.34.5 融合版（2026-12-26）

[版本说明](../release-notes/fusion-v0.34.5.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/fusion-v0.34.5) · Windows x64

- 修复旧文字贴图和图片标注的撤销历史无法读取，导致新贴图报错的问题。复制贴图时保存的原位和倍率也可正确读取。
- 使用全局快捷键或托盘截图时保留主窗口，只有从主窗口内点击截图才先收起它。

## 0.34.4 融合版（2026-12-26）

[版本说明](../release-notes/fusion-v0.34.4.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/fusion-v0.34.4) · Windows x64

- 图库和图片工具共用单行筛选栏，窄窗口自动精简按钮。主窗口按显示器工作区和缩放调整初始大小。
- 无位置记录的图片和文字贴图默认在当前屏幕工作区居中。保留截图原位和已有贴图的位置，原区域脱离所有屏幕时重新适配。
- 工作台键位直达对应编辑页，统一截图设置入口，标明剪贴板数据的存储范围。

## 0.34.3 融合版（2026-12-26）

[版本说明](../release-notes/fusion-v0.34.3.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/fusion-v0.34.3) · Windows x64

- 融合版改用蓝绿图标，取景框与剪贴板夹扣合为一个标记，托盘使用单独绘制的小尺寸版本。
- 工作台的「剪贴板菜单」按钮跟随超级菜单的「剪贴板」分类显示或隐藏。首次使用默认隐藏，已保存的分类选择保持不变。

## 0.34.1 融合版（2026-12-26）

[版本说明](../release-notes/fusion-v0.34.1.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/fusion-v0.34.1) · Windows x64

- [托盘菜单](fusion.md#托盘菜单) 恢复图标，截图、录屏、识别文字和剪贴板贴图可直接启动。剪贴板功能合并到一个子菜单。
- 工作台明确标出「剪贴板贴图」，与截图后贴图和贴图管理分开。

## 0.34.0 融合版（2026-12-26）

[版本说明](../release-notes/fusion-v0.34.0.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/fusion-v0.34.0) · Windows x64

- [工作台](fusion.md) 内可浏览图库、管理贴图、处理图片和运行快捷动作。各项截图设置与帮助直接在主窗口打开。
- 保留现有键位，补充前缀键和鼠标组合、冲突检查、贴图恢复及快捷动作托盘菜单。

## 0.33.1 融合版（2026-12-26）

[版本说明](../release-notes/fusion-v0.33.1.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/fusion-v0.33.1) · Windows x64

- [融合版](fusion.md) 加入截图、贴图、文字识别和录屏工作台，剪贴板工具栏与托盘可直接截图。
- 重做「快捷键与唤起」，保留原来的剪贴板快捷键，新增八个可绑定的截图动作。

## 0.32.28（2026-12-26）

[版本说明](../release-notes/rust-v0.32.28.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.32.28) · Windows x64

- 版本检查改用 EaClip 更新清单和 GitHub，更新包通过 CNB 和 GitHub 下载，停止访问缤纷云。

## 0.32.27（2026-12-24）

[版本说明](../release-notes/rust-v0.32.27.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.32.27) · Windows x64

- 文件菜单支持双栏浏览和预览，可记住上次打开的剪贴板或收藏页签。
- 改进 QQ、微信图文混合粘贴，显示更新下载进度并清理过期缓存。
- 修复后台启动意外弹窗和部分字体匹配失败的问题。

## 0.32.25（2026-12-24）

[版本说明](../release-notes/rust-v0.32.25.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.32.25) · Windows x64

- 软件中显示的产品名统一为 EaClip，原有程序路径、历史记录和设置保持不变。
- 应用内更新优先从 CNB 下载，失败时自动切换到 GitHub。

## 0.32.24（2026-12-23）

[版本说明](../release-notes/rust-v0.32.24.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.32.24) · Windows x64

- 设置侧栏按用途分组，剪贴板常用选项放在最上方。搜索支持旧名称和常用说法，可直接修改折叠分组里的设置。
- 首次使用引导增加窗口隐藏方式。新用户默认「常规」，升级保留已有选择。修复修改隐藏方式后重启可能恢复贴边的问题。

## 0.32.23（2026-12-20）

[版本说明](../release-notes/rust-v0.32.23.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.32.23) · Windows x64

- 修复从剪贴板历史或收藏向企业微信粘贴单张静态图片时，输入框可能没有反应的问题。
- 从企业微信复制图片时，若已有可用的临时图片文件，减少等待企业微信生成位图造成的卡顿。

## 0.32.22（2026-12-19）

[版本说明](../release-notes/rust-v0.32.22.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.32.22) · Windows x64

- 恢复剪贴板历史的红蓝标记。最近复制的条目显示红色，粘贴或使用后变为浅蓝色，10 分钟后自动消失。
- 修复从剪贴板历史复制或粘贴文件夹时目录被跳过的问题，置顶文件夹也能正常粘贴。

## 0.32.21（2026-12-17）

[版本说明](../release-notes/rust-v0.32.21.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.32.21) · Windows x64

- 修复关闭窗口缩略图后仍在后台抓取预览的问题。为避免部分应用出现绘图错误，暂时停用超级菜单的窗口缩略图。剪贴板历史和图片预览不受影响。

## 0.32.20（2026-12-17）

[版本说明](../release-notes/rust-v0.32.20.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.32.20) · Windows x64

- [同账号设备](devices.md#连接同账号设备)可以跨网络发现彼此，支持直连互传和按需开启的剪贴板同步。
- 支持用 [RaiShot](raishot.md) 识别图片文字并收藏、贴图或编辑。提供独立命令行工具，可从[本地 PNG 创建收藏](favorite-image.md)。
- 精简数据管理页面，超级菜单支持实时调整显示尺寸。聚合搜索只查本机历史与收藏，复制时不再自动运行旧版配置的 Quicker 动作。

## 0.32.19（2026-12-17）

[版本说明](../release-notes/rust-v0.32.19.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.32.19) · Windows x64

- [超级菜单](settings.md#超级菜单含文件菜单文本操作)可以选择显示哪些分类。默认按数量显示图文或图标，只保留一项时直接打开该分类。
- 滚轮和贴顶入口只切换勾选的分类。隐藏的分类仍可用专用命令打开。

## 0.32.17（2026-12-17）

[版本说明](../release-notes/rust-v0.32.17.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.32.17) · Windows x64

- 修复旧版分类中部分字段为空时无法启动或导入的问题，保留原有分类配置。
- 改进历史和收藏的粘贴操作，按键未送达时可自动重试，失败时显示具体提示。
- 从首页点击「登录」即可在浏览器里[用邮箱注册或登录](settings.md#alinko-账号)。

## 0.32.16（2026-12-16）

[版本说明](../release-notes/rust-v0.32.16.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.32.16) · Windows x64

- 在右下角「列表显示设置 → 列表外观」中可调整[列表字体大小](settings.md#剪贴板)。剪贴板历史、收藏列表和收藏侧栏共用字号，切换外观预设时保留。

## 0.32.15（2026-12-16）

[版本说明](../release-notes/rust-v0.32.15.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.32.15) · Windows x64

- 新增[首次使用引导](install.md#首次使用引导)，可设置主题、开机自启和快捷键，并用示例记录练习不同的粘贴方式。已有用户可在设置首页打开。

## 0.32.14（2026-12-16）

[版本说明](../release-notes/rust-v0.32.14.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.32.14) · Windows x64

- Alinko 登录授权页显示授权结果和账号权限，支持深色模式，并在登录链接无效时提示如何重新登录。

## 0.32.13（2026-12-15）

[版本说明](../release-notes/rust-v0.32.13.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.32.13) · Windows x64

- 首页可开启云端收藏，登录同一 Alinko 账号的电脑可以同步收藏和图片。
- 首页、收藏页和专栏收藏都可打开[网页编辑器](https://alinko.cc/favorites)。
- 开启同步后，桌面端在托盘中也能接收更新通知。重连后自动核对版本。

## 0.32.12（2026-12-12）

[版本说明](../release-notes/rust-v0.32.12.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.32.12) · Windows x64

- 剪贴板和收藏窗口的标题栏新增更新入口，「关于与更新」支持 Markdown 更新说明和可点击链接。
- 首页支持通过系统浏览器登录 Alinko，登录用于确认身份。
- Windows x64 提供独立安装包和便携 ZIP。

## 0.32.11（2026-12-11）

[版本说明](../release-notes/rust-v0.32.11.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.32.11) · Windows x64

- 收藏页和双列收藏侧栏的字符数、文件数与条目正文底部对齐，省去独立的统计行。

## 0.32.10（2026-12-09）

[版本说明](../release-notes/rust-v0.32.10.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.32.10) · Windows x64

- 简化文件菜单的自定义目录设置。支持多选添加、直接编辑和拖动，次要操作收进「⋯」。
- 超级菜单书签接入 OmniTrigger Browser，并优先显示浏览器缓存的网站图标。
- 双列剪贴板的顶部搜索框居中，收藏标题只显示总条数。

## 0.32.8（2026-11-18）

[版本说明](../release-notes/rust-v0.32.8.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.32.8) · Windows x64

- 开启「遮挡疑似密码和密钥」后，仅在收藏页和双列收藏侧栏中模糊敏感片段。
- 修复悬浮提示出现白块的问题。悬浮预览和剪贴板历史显示原文。

## 0.32.7（2026-11-17）

[版本说明](../release-notes/rust-v0.32.7.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.32.7) · Windows x64

- 双列收藏支持快捷入口、共用搜索和批量拖入收藏，图片与悬浮预览和剪贴板列表对齐。
- 新增可选的疑似密码与密钥遮挡。编辑、复制和存储仍使用原文。
- 屏幕顶边入口改为超级菜单，修复长内容和行尾统计重叠。

## 0.32.6（2026-10-31）

[版本说明](../release-notes/rust-v0.32.6.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.32.6) · Windows x64

- 修复唤出剪贴板后可能马上消失的窗口焦点与隐藏竞态。
- 优化历史图片缩略图尺寸与缓存；自动回顶默认开启，隐藏超过 0.5 秒后回顶并清除选中，快速重开保留位置。
- 修复便捷粘贴的选择记忆，并在设置搜索中标明选项所属页面。
- 贴顶晾衣绳支持展开延迟，超级菜单书签可在菜单内切换来源；改进自动更新检查。

## 0.32.5（2026-10-29）

[版本说明](../release-notes/rust-v0.32.5.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.32.5) · Windows x64

- 修复贴顶晾衣绳首次展开时触发内部错误、导致程序退出的问题。
- 修复固定纸片、收起晾衣绳后的窗口与点击区域更新，避免收起区域继续拦截鼠标。
- 通过 16 项相关单元测试与 9 阶段 Windows 原生窗口回归；第三方应用拖放、多屏及混合缩放的完整体验未在本次回归中重新验收。

## 0.32.3（2026-10-29）

[版本说明](../release-notes/rust-v0.32.3.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.32.3) · Windows x64

- 修复隐藏剪贴板、菜单和提示窗后残留置顶状态的问题，同时保留可见主窗的置顶，并恢复伴随窗折叠、展开后的正确层级。
- 超级菜单分类栏调整到菜单上方，切换分类和打开浏览栏时保持位置；设置按钮并入分类栏，右键分类可直达对应设置。
- 新增默认关闭的「贴顶晾衣绳」，可在「设置 → 超级菜单 → 文件菜单」开启；支持悬停浏览、固定纸片、标签排序、拖入文件夹、拖出文件，以及取下、撤销和键盘操作。
- 缩短平滑滚动的拖尾，减少缩略图重复解码，改善列表滚动响应。

## 0.32.2（2026-10-28）

[版本说明](../release-notes/rust-v0.32.2.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.32.2) · Windows x64

- 减少后台轮询和空闲重绘，降低持续运行开销。
- 文件菜单支持固定浏览与双目录，改进资源管理器重开历史的搜索、移除、撤销和排除目录。
- 改进整行拖动预览、多选及复制／移动提示。
- 修复图片首次加载和滚动时的闪烁，以及数据库未完成事务的启动恢复。

## 0.32.1（2026-10-25）

[版本说明](../release-notes/rust-v0.32.1.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.32.1) · Windows x64

- 修复超级菜单意外展开贴边隐藏的剪贴板；改进悬浮预览的切换、位置、文件卡片和文本／代码内容。
- 重做进程筛选与自定义分类弹层，保持操作按钮可见。
- 便捷粘贴改为 Q 上一条、反引号下一条、F 准备连续粘贴。

## 0.32.0（2026-10-24）

[版本说明](../release-notes/rust-v0.32.0.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.32.0) · Windows x64

- 首页、设置、帮助与设备管理集中到统一主界面，新增软件内检查更新与升级。
- 升级超级菜单剪贴板双栏、窗口操作与就地设置，以及文本操作和历史列表快捷键。

## 0.31.31（2026-10-22）

[版本说明](../release-notes/rust-v0.31.31.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.31.31) · Windows x64

- 修复便捷粘贴加载期间快速操作丢失或错序、连续粘贴准备后的行操作，以及 E 和系统组合键的接管。
- 修复松键后立即按 Esc 仍粘贴、单键快捷键和输入中断后的会话残留。

## 0.31.29（2026-10-22）

[版本说明](../release-notes/rust-v0.31.29.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.31.29) · Windows x64

- 兼容异常旧记录并改进数据库启动恢复，保留异常内容的只读保护。

## 0.31.28（2026-10-21）

[版本说明](../release-notes/rust-v0.31.28.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.31.28) · Windows x64

- 修复历史外观字段的新旧名称共存时启动失败；读取兼容旧名，保存时统一为单一字段，保留未知配置。
- 窗口分类恢复普通列表与级联信息菜单，悬停查看和复制，右键进行窗口管理，移除窗口图片轮播。
- 查看信息保持外部窗口的输入焦点，激活窗口通过明确菜单命令执行。
- 常规发布仅提供 x64；Quicker V1 / V2 入口更新至 `0.31.27.1`，统一选择 x64 宿主，暂停 ARM64 自动判断和下载。
- 继续使用原历史、收藏与配置。

## 0.31.26（2026-10-21）

[版本说明](../release-notes/rust-v0.31.26.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.31.26) · Windows x64 / ARM64

- 设备同步直接放入设置界面，一个总开关控制；初始开启，文本和图片分别可选，配对后直接使用。
- 移除逐设备方向和接收动作的重复配置，旧的明确暂停状态保留。
- 同图重新编码或增加标准 PNG 附加信息时，精确判重并抑制同步回声；不同像素仍作为新内容。

## 0.31.24（2026-10-21）

[版本说明](../release-notes/rust-v0.31.24.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.31.24) · Windows x64 / ARM64

- 新增聚合搜索窗口，可同时查找收藏、剪贴板历史及已安装的 Quicker 动作，支持关键词与拼音；结果分批显示，较慢的动作查询不阻塞本地结果。
- 改进搜索窗口的唤起聚焦、搜索栏拖动、默认居中和中英文显示；保留查询及同一会话内调整过的窗口位置。
- 保全截图软件等产生的已知临时图片，避免原文件回收后历史记录无法使用；普通文件和多文件记录继续保留原引用。
- 文件历史仅在展示时检查；普通未置顶记录全部失效并超过 24 小时后，再次确认才清理，保留收藏与外部文件。
- 修复部分 Windows 位图的读取兼容性，改进局域网图片同步的像素一致性；文本、图片和第三方重复写入继续按内容去重。
- 调整超级菜单展开按钮与行高，改善文件级联菜单的紧凑布局。
- 剪贴板 n10 与超级菜单 n10 使用宿主 `0.31.24.0`；Quicker V1 / V2 入口更新为 `0.31.24.1`，基本宿主兼容下限不变。

## 0.31.23（2026-10-20）

[版本说明](../release-notes/rust-v0.31.23.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.31.23) · Windows x64 / ARM64

- 修复部分电脑开机早期自动启动时，可能提示 `overflow when subtracting duration from instant` 并退出的问题。
- 修正采集状态及全局采集抑制状态的初始化，默认仍立即允许采集。
- 改进设置窗口打开失败时的诊断信息。
- 剪贴板 n10 与超级菜单 n10 要求宿主 `0.31.23.0`；入口 DLL 继续复用 `0.31.14.1`。

## 0.31.21（2026-10-20）

[版本说明](../release-notes/rust-v0.31.21.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.31.21) · Windows x64 / ARM64

- 新增 Windows 设备间可选剪贴板同步（文本、静态图片），总开关及每台设备的发送、接收初始关闭。
- 每台设备可分别选择是否保存到历史、是否替换当前剪贴板；文件继续手动互传。
- 新增「收到文件后加入剪贴板列表」（初始关闭）。
- 局域网互传贴附剪贴板右侧，与编辑共用右栏；精简消息、文件卡片与输入框。
- 超级菜单六分类切换栏移到当前屏幕顶部居中；修复「全局菜单设置」误打开剪贴板；超级菜单相关设置合并为一个侧栏分类。
- 优化数字键粘贴与外部输入衔接，补充状态及暂停原因；历史搜索框更紧凑。
- 修复部分显示缩放下短消息只显示首字，以及右栏打开时靠屏边拖动主窗口回跳。

## 0.31.17（2026-10-19）

[版本说明](../release-notes/rust-v0.31.17.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.31.17) · Windows x64 / ARM64

- 修正显卡设备重建时的资源释放顺序，降低显示器恢复、显卡驱动重置时的崩溃风险。
- 增加主窗口关闭、主动退出及正常结束的诊断记录（不含剪贴板正文）。
- 完善原生局域网设备与传输界面。
- 历史列表删除后局部更新，减少连续删除时的跳动；调整暗色图标、文本编辑等细节。

## 0.31.16（2026-10-18）

[版本说明](../release-notes/rust-v0.31.16.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.31.16) · Windows x64 / ARM64

- 历史条目使用更紧凑的右键菜单，整合常用操作、收藏和局域网发送。
- 收藏支持保存到总目录、悬停选择指定目录和路径搜索，保存后显示位置并可撤销。
- 列表常用设置改为右下角紧凑弹层；恢复返回顶部按钮，新增默认关闭的闲置回顶选项。
- 图片列表按可见内容加载并共享缓存预算；显示缩图不改写原图。
- 补充启动失败提示和可导出的诊断信息。

## 0.31.15（2026-10-16）

[版本说明](../release-notes/rust-v0.31.15.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.31.15) · Windows x64 / ARM64

- 文件对话框目录跳转不再向第三方进程加载辅助 DLL。
- 限制本地 API 的浏览器访问来源，阻止外部网页读取剪贴板接口。
- 补齐程序的 Windows 产品名称和文件版本信息；发布流程增加文件身份检查和 Defender 扫描。
- 尚无可信发布者代码签名，也未取得卡巴斯基复测确认。

## 0.31.14（2026-10-16）

[版本说明](../release-notes/rust-v0.31.14.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.31.14) · Windows x64 / ARM64

- 修复按住 Alt 连续便捷粘贴时浮窗不出现或提前关闭；修复超级菜单窗口分类空闲后卡住。
- 修正显示器断连 / 恢复时隐藏窗口被错误显示。
- 编辑窗口吸附在剪贴板右侧，编辑器分"内容 / 属性"两页。
- 搜索移入标题栏，剪贴板与收藏用图标切换，暂停和设置移到底栏。
- 新增"网址"分类；"富文本"加入出厂分类；文字提示中的网址可点击。
- 改进收藏拖放提示、Chrome 等另存为窗口的目录跳转与文件名保留，减少复制提示闪烁。

## 0.31.13（2026-10-15）

[版本说明](../release-notes/rust-v0.31.13.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.31.13) · Windows x64 / ARM64

- 新增 Windows ARM64 原生便携包。
- 发布 Quicker 入口 DLL `0.31.14.1`：由 DLL 按系统原生架构选择并下载宿主，支持官方依赖与 Bitiful 两个来源。
- 改进"打开 / 另存为"窗口的文件夹跳转，保留已填写的文件名。
- 完善资源管理器设置；收藏、面板、自定义目录和分类支持拖拽整理。
- 修复长 HTML、纯数字内容及聊天富文本的预览与保留问题；修复连续便捷粘贴的后续快捷键提交。

## 0.31.12（2026-10-15）

[版本说明](../release-notes/rust-v0.31.12.md) · [Release](https://github.com/ceastld/eaclip/releases/tag/rust-v0.31.12) · Windows x64

- 修复 Windows 程序文件与窗口缺少应用图标；托盘改用剪贴板产品图标。
- 修正 Quicker V2 的旧宿主版本，使用 GPUI 原生界面。

## 更早版本

0.31.12 之前的 Rust 版本（0.31.0–0.31.11）和 .NET 10 时代的 0.30.x 未在 eaclip 发布，本页不逐版列出。0.30.x 已被 0.31.x 取代，遇到旧版问题请直接升级，详见[安装与更新](install.md#升级)。

> 待确认：是否需要补充 0.30.x 与 Rust 0.31.0–0.31.11 的逐版用户向更新记录。
