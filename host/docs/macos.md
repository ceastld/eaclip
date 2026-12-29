# EaClip 与 RustShot 的 macOS 适配

目标是从同一套 Rust 工作区发布包含 RustShot 的 EaClip。首个构建目标为 Apple Silicon，部署目标暂定 macOS 15.0。Mac 版仍在开发中，尚未发布。Windows 的默认构建、版本标签和更新源保持独立。

## 如何判断进度

| 范围 | 当前分支的实现 | 完整发布前还需验证或实现 |
| --- | --- | --- |
| [宿主](../crates/cliphost-gpui/src/main.rs)与窗口 | GPUI 启用 Mac 字体后端，支持 Dock、菜单栏、会话快捷键、同一数据目录的进程锁和原生文件选择 | 在有 Metal 设备的桌面实测中文输入法、Retina、焦点、快捷键冲突与多桌面。补齐命令行二次唤起和开机启动 |
| [历史采集](../crates/cliphost-core/src/macos_clipboard.rs)与[写回](../crates/cliphost-core/src/macos_clipboard_write.rs) | 每次启动默认暂停。开启后采集新复制的文字、HTML、RTF、单张或多张图片及文件 URL，按来源应用排除。复用 SQLite、去重和搜索，支持多选复制 | Finder、浏览器、办公软件的往返与授权变更。自动回贴需单独授权并复核目标 |
| [截图](../crates/rustshot/src/macos_capture.rs)与[标注](../crates/rustshot/src/macos_editor.m) | 主屏复制、单屏和跨屏选区、横向与纵向滚动截图、图形、文字、序号、取色、遮盖、撤销重做、保存、复制和本机中英文 OCR 与扫码 | 实机授权、混合缩放下的跨屏拖动、连续滚动及识别质量 |
| [便捷粘贴](../crates/cliphost-core/src/macos_quick_paste.rs)、[队列](../crates/cliphost-core/src/macos_fifo.rs)和[设置](../crates/cliphost-gpui/src/settings_macos.rs) | 不抢焦点的预览、松键提交、便捷复制、记录选择记忆、队列预览和逐项粘贴 | 实测系统授权、焦点切换、不同应用的菜单语义、输入源、快捷键冲突与重启后的偏好 |
| [聚合搜索](../crates/cliphost-gpui/src/ceabox.rs)和[结果处理](../crates/cliphost-core/src/macos_ceabox.rs) | 同时搜索本地历史和收藏，按来源筛选，复制选中记录或进入收藏夹 | 在桌面实测中文组合输入、焦点切换、长列表翻页、拖动和重复唤起 |
| [本地图库](../crates/rustshot/src/macos_gallery.m) | 已保存或手动添加的本地媒体、缩略图、搜索、分类、星标、定位、播放、视频截帧、多选管理和图片工具 | 实测外接盘断开、文件被移动、权限变更与批量导入 |
| [贴图](../crates/rustshot/src/macos_pin.m)与[图片工具](../crates/rustshot/src/macos_image_tools.m) | 图文贴图、识字打码、分组、平铺、恢复最近关闭的贴图、手动保存和恢复快照。图片调整、对比、拼接、分割、PDF、GIF 和批量导出 | 实测全屏应用、不同色彩空间和多屏重排后的快照恢复 |
| [录屏](../crates/rustshot/src/macos_record.m) | 整屏或选区，帧率、尺寸、鼠标、系统音频、麦克风与实时标注独立设置，分段暂停、继续和保存 H.264 MP4，从图库截取 GIF | 实录音画同步、暂停边界、标注图层与窗口过滤、麦克风拒权、断屏、磁盘不足和退出恢复 |
| [账号](../crates/cliphost-core/src/alinko/vault.rs)和同步 | 保留现有数据模型与协议。Mac 文本采集不向设备同步交付原始快照 | 用 [Keychain](https://developer.apple.com/documentation/security/adding-a-password-to-the-keychain) 保存凭据，补齐授权回调、注销、离线恢复、设备互传、历史导入与备份还原 |
| [构建检查](../../.github/workflows/macos-probe.yml)和[打包](../scripts/macos_release_bundle.py) | 检查默认的 `fusion`、`rustshot/embedded-host` 和 `gpui/font-kit`，测试独立粘贴板，链接后组装及临时签名开发包。正式脚本默认仅离线预检 | 确认正式标识、Developer ID 签名、公证、干净系统首次安装与升级回退 |

`--no-default-features` 只用于区分宿主与引擎错误。完整检查始终编译带 RustShot 的主程序。Windows 的工作进程、钩子、触发器与工作台页面保留在 Windows 后端。Mac 缺少的页面不能用空实现通过功能验收。

## 在 Mac 上验证

在 `host/` 下使用仓库固定的 Rust 工具链、Xcode 和 Metal 编译工具。先用专用测试账户，关闭远程桌面的剪贴板同步。以下步骤使用 Debug 数据目录和临时生成的应用包。脚本拒绝覆盖已有包，也不会安装或发布。

```bash
export MACOSX_DEPLOYMENT_TARGET=15.0
cargo test --locked -p rustshot-gif-codec --lib
cargo test --locked -p rustshot --lib --features embedded-host
cargo run --locked -p rustshot --example macos_workspace --features embedded-host,smoke-tests
cargo test --locked -p cliphost-core --lib -- macos_ clipboard_payload::macos::tests:: clip_dedupe::tests:: active_window::tests::
cargo build --locked -p cliphost-gpui --bin cliphost-gpui
version=$(cargo metadata --no-deps --locked --format-version 1 | python3 -c 'import json, sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"] == "cliphost-gpui"))')
app="$(mktemp -d)/EaClip Dev.app"
python3 scripts/macos_dev_bundle.py --binary target/debug/cliphost-gpui --output "$app" --version "$version"
"$app/Contents/MacOS/cliphost-gpui" --fixture --inspect --language zh-CN --type text --query 快速复制
```

`--fixture --inspect` 在创建窗口和启动真实宿主之前返回，只检查随包样例。可先用 `"$app/Contents/MacOS/cliphost-gpui" --fixture --language zh-CN --exit-after-ms 30000` 观察字体和缩放。完整桌面试用执行 `open "$app"`。临时签名不能替代真实分发签名，权限复测应使用稳定安装路径和签名身份。

1. **启动与记录**。新账户首次启动应直接进入历史窗口。焦点在列表时，即使鼠标移出，主窗也应保持可见。从窗口左下角开启本次剪贴板记录。系统询问时按 [AppKit 的访问策略](https://developer.apple.com/documentation/appkit/nspasteboard/accessbehavior-swift.enum) 处理。macOS 15.4 及以上只有持续允许才开始后台记录。拒绝、撤销或取消时应保持暂停，不能反复弹窗。开启前已有的内容不入库。
2. **搜索与复制**。在两个应用中先后复制中文、多行和 emoji。用 ⌘F 搜索第一条，选中后按 ⌘C，回到其他应用按 ⌘V。确认自身写回不重复入库，随后一次外部复制仍可记录。暂停、退出重启后复查历史和当前开关。现有 180 毫秒去抖会合并部分连续复制，应记录漏记情况。
3. **格式与隐私**。在 Finder 多选文件和目录，在浏览器复制带格式文字，在预览中复制图片。分别检验列表、搜索、收藏和写回。用合成内容测试跳过 [Concealed、Transient 等标记](https://nspasteboard.org/)、远程剪贴板、来源排除项和过期写入。来源应用可能不加标记，不能保证过滤所有敏感内容。开发测试不要使用真实密码或把正文写入日志。
4. **截图**。从“截图”菜单点“复制主屏幕截图”。测试拒绝录屏权限、授权后重试、显示器切换和复制后在预览中从剪贴板新建。检查 PNG 尺寸、色彩、指针和 Retina 比例。截图期间外部复制导致版本变化时应取消写回。AppKit 的版本检查与取得写入权分开执行，仍需实测并发。分别在记录打开和暂停时检查图片历史。
5. **数据与实例**。Debug 默认使用 `~/Library/Application Support/EaClip Dev`，Release 预留 `~/Library/Application Support/EaClip`。检查重启、目录丢失和只读目录。显式隔离根仍优先，禁止写入应用包。用同一数据目录直接启动两个进程，确认只有一个进程能打开数据库，进程退出后可以重启。`--test-instance` 不覆盖正常菜单、系统弹窗与 Dock 点击。

## 桌面操作与验收

正常启动后从菜单栏剪贴板图标打开历史、选区截图、贴图或录屏。选中“本次启用全局快捷键”后，⌥⌘V 打开历史，⌥⌘S 选区截图，⌥⌘P 贴出剪贴板。三项中有冲突时整组保持关闭。未开启全局快捷键时，EaClip 前台仍可用 ⇧⌘S 截图和 ⇧⌘P 贴图。隔离实例和样例模式不安装这些入口。截图和录屏使用 ScreenCaptureKit 排除当前 EaClip 进程的窗口，验收时要检查历史、贴图、标注窗口与录制过程中新开的窗口。

- **历史操作**　首次授权时可先复制一段非敏感文字，允许持续访问后再开启记录。用 ⌘ 点选多条，Shift 连选，列表聚焦时 ⌘A 全选。历史右键支持按选择顺序复制、倒序复制、收藏、置顶和删除。全部选中项为文字时可“复制为纯文本”。回车、点击和悬浮按钮使用复制，在目标应用按 ⌘V 完成粘贴。

- **选区与标注**　从指针所在屏拖选，拖动选框或四角调整范围，右键重选，⌘A 全选，空格隐藏或显示工具栏。颜色和粗细按钮循环切换。取色工具单击使用原图颜色，双击复制十六进制值。隐私内容应使用实心遮盖。⌘Z 撤销，⇧⌘Z 重做，回车或 ⌘C 复制，⌘S 保存 PNG，⌘P 贴图，Esc 取消。
- **图片与识别**　“截图”菜单可标注剪贴板、所选记录或本地静态图片。OCR 与扫码只分析当前选区，结果可编辑并手动复制，扫码结果不会自动打开。历史或收藏中右键单张图片可识别文字并打开收藏草稿，用户确认才保存。识别期间切换选区或移动原图时应丢弃过期结果。检查中文、英文和网址。用无文字样例、损坏图片和多帧 GIF 检查失败提示。
- **富文本**　HTML 或 RTF 没有纯文本副本时，按可见文字生成可搜索内容。测试中文、表情、换行、加粗、斜体、删除线和颜色，再用纯文本复制确认不残留格式。RTF 转换为文字和 HTML 存储，写回时按基础样式重新生成，附件、字段和复杂排版不保留。
- **滚动截图**　在未添加标注的屏幕选区点“长图”，先选纵向或横向，再在原窗口慢慢滚动，保持相邻画面有重叠。可以启用固定栏识别。看预览的绿色框确认位置，若提示重叠不足，回滚至上一次成功位置。暂停和撤销会停止当前采集流，点“继续”重新取帧。完成后返回标注，取消回到原截图。测试反向滚动、快速连续滚动、尺寸变化和断屏。单帧上限 1600 万像素，合成长图上限 3200 万像素，单边最多 65535 像素。
- **查看长图**　在长图或本地图片的标注窗口捏合，或按住 ⌘ 滚动缩放。滚动平移，⌘0 适合窗口，⌘1 按原始像素显示。核对放大后标注的位置、裁剪边缘、导出尺寸和颜色。
- **贴图**　从历史或收藏右键贴出一条文字或库中图片。检查滚轮缩放、锁定、透明度、鼠标穿透、再次标注和复制。右键可裁剪、旋转、翻转、取色、编辑文字、撤销或重做一步，并另存 PNG 或 TXT。管理器可以按组隐藏和显示，平铺时保留锁定贴图的位置。穿透后通过“贴图”菜单恢复位置并解锁。
- **拼图与 GIF**　从“截图”菜单选择本地静态图，调整顺序、间距和列数，分别导出横拼、竖拼、网格、等宽长图与多帧 GIF。长图按最窄的原图等比拼接，重叠区域需事先裁剪。
- **从历史拼图**　反向点选多张静态图，核对预览顺序、手动调序和导出帧序。历史输入使用受管图片的内存快照，最多 4096 张，编码后合计 64 MiB。测试选择变化、取消、混入损坏图片及超限整批拒绝。
- **单图复制为 GIF**　历史和收藏分别测试静图方向、透明像素和原 GIF 字节保留。原 GIF 逐帧验证，最多 1024 帧、累计 1.6 亿像素。检查输入输出 32 MiB 限制、APNG 和动态 WebP 拒绝、过期页面和其他应用抢先复制。确认只写 GIF 表示且不产生导出文件。
- **录屏**　选择显示器，或在尚未添加标注的屏幕选区使用“录屏”。选择新的 MP4 文件名，设置帧率、分辨率上限和是否显示光标。系统音频与麦克风默认关闭，勾选麦克风并确认保存后才请求访问。分别验证静音、仅系统音频、仅麦克风和两路混合。检查拒绝后不继续录制、状态栏停止或取消、同名文件保护和异常恢复。正式与临时 Release 签名都仅加入[音频输入权限](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.security.device.audio-input)。

- **多图采集**　用多张 PNG、GIF、JPEG 或 TIFF 检查顺序和去重。每批上限 20 张、8000 万像素、规范化后 64 MiB。损坏、超限、剪贴板版本失效和取消都应回滚并清理缓存。文件 URL 优先于同一项的缩略图。混合独立文件与图片时整批跳过。
- **跨屏截图**　显式选择“跨屏截图与标注”，逐屏取帧，最多 16 块、合计 8000 万像素。拖选或 ⌘A 后回车，按选区涉及的最高像素密度合成，输出上限 4000 万像素，单边最多 32768 像素。检查负坐标、上下排列、透明间隙、接缝和捕获途中断屏。长图和录屏仍从单屏选区进入。
- **本地图库**　验证明确保存后才登记。取消、失败、单纯复制、文字贴图和录制临时文件不得入库。数据根下的 `RustShotGallery/index.json` 保存本地文件路径及元数据。验证清空索引后原件仍能打开，移动或移除原件不导致崩溃。
- **录屏实时标注**　默认关闭。分别测试整屏和区域录制。仅以当前进程的画布窗口作为过滤例外。检查笔迹、箭头和矩形进入成片，工具栏、历史和贴图保持隐藏。右键穿透后继续操作原窗口，测试显示器断开时停止和善后。
- **退出与保存**　从 Dock 退出时也要等待本地写入完成。检查录屏、标注和图库保存期间的保护提示。应用先取消系统终止请求，再按普通退出流程处理，因此系统注销或重新启动可能需要再次发起。强制退出无法保证保存。

- **图片文字搜索**　确认未开启记录时不扫描历史。开启后在本地图库中测试中英文、空白图、内容哈希变化、超过 16 MiB 的大图和不可访问文件。切换记录开关后不得写入旧会话结果。搜索应命中已索引的图片，原始记录内容保持不变。另测主动识字和手动收藏。
- **收藏与拆分**　检查历史多选保存、共享子目录的完整路径、最近目录、搜索无结果、取消、保存后撤销和目录版本冲突。确认“＋”可新建目录、批量录入文字或选择本地文件，重命名和移动后层级正确。测试含 CR、LF 的多行文字和多个 Finder 文件分别拆分。
- **选区尺寸**　用 ⌘K 或点尺寸提示输入原图像素坐标与宽高。测试 1 × 1 右下边界、非整数、溢出、取消与缩放。对比导出尺寸。多边形、多孔和松手快存时不应弹出输入框。
- **对象编辑**　用 V 切换工具，测试形状轮廓、重叠对象命中、文字二次编辑、方向键微调、拖动取消、删除与重做。测试 Shift 约束画笔直线、箭头和等比图形，检查偏移选区的边界。马赛克与遮盖不允许直接拖改。确认导出不含选中标记。
- **多边与多孔**　测试靠近起点、双击和回车闭合，⌥ 拖动扣除后重新添加区域，撤销、重做、取消与重新编辑。检查标注对齐、复制与保存的透明孔洞、贴图和 OCR 的拼接范围。限制为 256 个顶点或 32 次多孔操作，拼接后单边不超过 32768 像素，合计不超过 3200 万像素。检查录屏和长图入口不可用。
- **菜单和编辑器**　从菜单栏分别打开历史与收藏。检查列表、搜索框、富文本和原生面板各自的 ⌘A、⌘C、⌘X、⌘V、⌘Z 与 ⇧⌘Z，测试输入法组字、只读、纯文本、HTML 和仅含 RTF 的粘贴、图片缩放、⌘S 保存及 ⇧⌘S 截图。收藏列表只复制单条，历史列表可全选。
- **Finder 定位**　历史和收藏分别验证受管图片、本地文件与目录。单条记录最多 128 项。检查含空格及特殊字符的路径、失效票据、替换的文件、云盘和链接，失败时不打开部分文件。
- **Finder 拖入**　拖动混合文件和目录到历史或当前收藏夹，核对顺序与条目数。确认只记录引用，不更改剪贴板。覆盖 50 项限制、链接、云盘、文件被替换、窗口切页和收藏目录版本冲突，整批提交或回滚。
- **悬停预览**　历史、收藏和侧栏分别测试长文本、链接、中文与表情、带方向的静图和文件行。悬停文件仅显示列表路径或前八个文件名。受管 GIF 在后台按合成帧缩放，保留帧延时，最多 1024 帧、累计 1.6 亿像素，保留的像素缓冲总计不超过 24 MiB。核对切换、滚动、弹窗和隐藏后旧预览消失，动图只提供原图复制，便捷面板只取首帧。
- **单文件命令**　历史、收藏和侧栏右键单条本机文件。测试 UTF-8、带 BOM 的 UTF-16、查找前后回绕、选字复制和只读窗口关闭。确认 HTML 不执行脚本、不打开链接。用旋转 JPEG 核对取色和测距。用 MP4、MOV 和 M4V 检查无声预览、截帧和 GIF 导出，确认原视频未自动登记。对照过滤后只剩一个匹配的多文件记录、过期菜单、替换、云占位、链接和超限文件，均不得打开。文件记录只保存路径，打开指令校验的是操作当时的身份。
- **拆分与清空**　用 500、501 个非空行夹入空行和重复内容，核对默认确认边界、取消、拆分顺序以及确认期间编辑原文时的回滚。勾选免确认后仅底栏垃圾桶清空非置顶可略过询问。全量清空始终选择范围。检查撤销、待撤销保护、配置和历史变化。
- **水印**　在文字与本地标志间切换，检查平铺角度、边距、四角、透明通道以及多边形和孔洞，核对合成结果与遮盖顺序、撤销重做和移除。批量导出 PNG、JPEG 时检查首图预览与不同输出尺寸、取消、同名保护，以及选择目录后目录发生替换的处理。
- **预览操作**　跨过鼠标和预览之间的缝隙，分别点击复制、贴图和图片标注。核对原行、文字全文、列表多选和搜索框焦点。切换页面、替换内容、打开菜单或开始拖动后旧卡片不可操作。
- **局部填充**　检查矩形和周围 2 像素采样圈在选区内，合计不超过 3200 万像素。测试透明图、已有标注、边缘不足和多孔选区拒绝，右键或 Esc 取消后不应提交迟到结果。检查撤销、重做和导出。
- **批量贴图**　检查多张静图在负坐标显示器上的位置与顺序。混入损坏图片、超过 64 MiB 输入、超过 24 个窗口或内存预算时不得留下半批贴图。测试解码过程中关闭全部与拔出外接显示器。

- **快速保存**　单独测试框选后直接保存、编辑器 ⌥⌘S、贴图右键与普通另存为。首次保存默认使用系统“图片”目录下的 `RaiShot`，仅在明确选择时更新默认目录。核对同名递增、同目录并发保存、不可写或已移动的目录、普通截图取消不落盘和图库登记。

### 多选、贴图和录屏验收

- **便捷复制与粘贴**　在没有辅助功能权限时先检查菜单便捷复制。单独开启 Option 加反引号，确认只在预览期间注册操作键。按住 Option 测试 ↑、↓、数字键、反引号、滚轮和触控板，松开时应只执行一次。按 F 只准备队列，按 Esc 或右键取消。检查快速松手、延迟加载、重按、失去焦点、快捷键冲突和工作区切换。面板会话最长 30 秒，确认没有旧窗口、原图或标题残留。
- **时序与权限**　只在已启动的便捷粘贴手势中读取[当前修饰键状态](https://developer.apple.com/documentation/appkit/nsevent/modifierflags-swift.type.property)，不监听任意输入。观察[工作区切换和休眠](https://developer.apple.com/documentation/appkit/nsworkspace)时取消未完成操作。两个独立 AppKit 测试分别用模拟输入校验提交时机、用隐藏窗口校验深浅色和滚动。还需真实应用验证快捷键注册、授权、焦点切换和实际接收。
- **标注多选**　在 V 编辑工具中用 Shift 选择不连续的对象。检查整组移动、键盘微调、删除、改样式、图层顺序、撤销和重做。用交叉线验证上下层颜色。检查 ⇧⌘C 和 ⇧⌘V 不读写系统剪贴板，⌘C 仍导出。遮盖后不能从画布缓存重新粘贴遮盖前的对象。

- **聚合搜索**　在主程序按 ⇧⌘F 或启用本次全局快捷键后按 ⌥⌘B。模拟快捷键冲突，确认历史、截图和贴图快捷键仍可用。按 ⌘1/2/3 和 Tab 切换来源，检查中文拼音搜索、组合输入、敏感文字、选中查询文本后的 ⌘C 以及固定窗口。验证[按下鼠标拖动标题栏](https://developer.apple.com/documentation/appkit/nswindow/performdrag%28with%3A%29)时不覆盖输入框选区。替换相同摘要的富文本、更换文件、重新复制或隐藏窗口后旧请求不得写入。收藏夹打开收藏页，文件和链接只复制。
- **恢复一张贴图**　分别单独关闭图片和文字，检查分组、隐藏和穿透。只恢复最近关闭的一张，重复恢复、显式清除、关闭全部、退出、取消或撤销打码后均不能取回旧图。检查容量不足和恢复失败时不丢失桌面。清除最近关闭记录不删除已保存的快照。

- **连续粘贴**　单条从终点推算，多选按时间升序。预览中裁掉前缀，在两个输入框间逐项复制或粘贴。启用本次全局快捷键后仅在队列有效时注册 ⌥⌘N，确认长按不重复、冲突不影响前三项、取消和超时后释放。暂停采集时也要检测剪贴板版本变化。删除队首、编辑富文本、切换窗口或撤销授权后不得误发下一项。
- **切换焦点和取消**　按下 ⌥⌘N 时[同时获取焦点窗口和控件](https://developer.apple.com/documentation/applicationservices/1462051-axuielementcopymultipleattribute)。在同一窗口换框后再松开快捷键，确认不会向新框粘贴。处理期间点取消，即使操作恰好结束也要取消余下的队列。已交给目标程序的操作无法撤回。
- **目标应用**　只有主动点“粘贴下一项”或按队列快捷键才可触发[辅助功能授权](https://developer.apple.com/documentation/applicationservices/1459186-axisprocesstrustedwithoptions)。确认目标的 PID、焦点窗口、焦点控件、菜单名称及 ⌘V，执行应用自己的粘贴命令。用合成内容检查安全文本框、禁用菜单、延迟响应和未授权路径。未确认时不自动重试。“复制下一项”不使用辅助功能。
- **设置**　检查 ⌘,、菜单栏和齿轮打开剪贴板页。修改主题、排除应用、纯文本模式、列表外观和队列三项参数，重启复核。调低历史上限只用隔离数据根，检查取消、失焦、跳转页面和确认后实际保留条数。
- **图库多选**　检查 ⌘ 点击、Shift 范围、⌘A、筛选刷新、顺序编号、批量加星及移出。混入已替换的文件后整批拒绝。移出索引前确认，原文件不变。核对单图、双图和多图菜单与选择顺序。
- **历史和收藏**　确认数字键只在历史列表聚焦且搜索为空时复制前十条，检查按键重复、组合输入及设置开关。把图片命令移到一级、二级或隐藏，检查文字贴图、图片预览和多图拼接仍按相应类型处理。收藏页从剪贴板取文字时测试取消、敏感标记、超出长度、富文本和目录切换。
- **原贴图标注**　从图片贴图进入标注后检查 ⌘↩ 应用、⌘P 新建、单步撤销和重做。裁剪、隐藏、锁定、开始打码或关闭原贴图后，原编辑器应拒绝写回。普通截图或图库打开的编辑器不得显示“应用”。
- **贴图快照**　默认不保存，不自动恢复。确认保存后检查数据根的 `PinSession/Current.eapins`。目录和文件权限分别为 0700 和 0600，快照未加密，最大 256 MiB。检查隐藏项、穿透、分组、锁定、缩放和拔屏纠偏。恢复应整批追加。测试损坏文件、链接替换、清除确认、隐藏缩略图和打码后的像素，不保存识别缓存或历史撤销内容。

- **历史与收藏**　打开侧栏，分别拖入多选历史及跨标签页保存。检查 ⌘ 选择、⌥ 复制、目标目录、撤销、换页时过期操作和拖动中不调整行高。冷启动进入收藏，检查受管图片缩略图和悬停预览的 EXIF 方向。拖动文件引用时不得扫描原文件内容。
- **图片转 PDF**　历史和本地文件各测单张、多张与混合方向，收藏页测单条。核对原图尺寸、A4、Letter、边距、页序、同名保护、不完整输入、取消及无残留输出。最多 128 页，每页 3200 万像素，合计 2.56 亿像素。PDF 不写入媒体图库。
- **图片调整**　分别从本地、历史与收藏打开。使用有方向信息和透明度的图片，核对锁定比例、旋转和镜像顺序、亮度、对比度、饱和度和 JPEG 质量。快速改动参数和关窗后不得展示或保存过期预览。每张输入和结果各限 3200 万像素，受管输入和编码结果各限 64 MiB。
- **查看与对比**　测试有透明边的不同尺寸图，检查取色与测距使用原图像素，双图按左上角对齐，缩放、分界线、平移和空格切换后保持位置。缩放期间跨 Retina 和普通显示器拖动窗口。
- **分割与批量导出**　对照 Windows 分割计划核验等分、像素余数、比例和编号。检查 PNG 透明、JPEG 白底、尺寸限制、取消、同名、路径替换和末项损坏。输入每张最多 32 MiB、合计 64 MiB，单张 3200 万像素、合计 2.56 亿像素，输出最多 128 项、合计 512 MiB。仅在整批完成后发布子目录，不自动导入图库。
- **贴图选字**　E 开启本地识别，测试反向拖选、中英文、换行、表情、⌘A、⌘C 和取消。识别上限 16384 个 UTF-16 单元和 128 处隐私候选。检查复选预览与实心遮挡像素、导出后透明通道、单级撤销及取消后的过期回调。使用合成内容，不拿真实隐私数据做样例。
- **暂停与恢复**　检查暂停时系统屏幕与麦克风采集停止，暂停后直接保存、连续暂停、切换显示器、拒绝麦克风和启动期间退出。合并沿用各段媒体时长，验证成片视频及音轨。已存在的目标不能覆盖。验证磁盘满、文件替换、清理失败和手动恢复。
- **视频截帧**　选中一个无保护、系统可解码的本地 MP4、MOV 或 M4V，单视频轨，最大 512 MiB、6 小时。以实际帧时间核对旋转与变帧率视频，确认另存 PNG、复制、贴图和标注使用原尺寸。测试重名、替换源文件、撤销和剪贴板变化。
- **视频转 GIF**　预览静音。选段包含起点，不含终点。5、10 或 15 帧每秒，最长边可选 320、640、960、1280 像素。最多 30 秒、300 帧、累计 6400 万像素，输出最多 64 MiB。验证旋转、变帧率、非整数时基、导出取消、目录改名与图库登记。

## RustShot 的发布要求

- **抓屏与标注**。按显示器处理逻辑点、物理像素、负坐标和不同缩放，测试拖选、取消、多屏、旋转、长截图和休眠恢复。共享选区几何、图像变换和标注文档。覆盖撤销重做、复制、保存到图库及错误恢复。
- **贴图和图片工具**。用 AppKit 窗口承载置顶、穿透、缩放和分组，验证全屏应用与桌面切换。覆盖取色、裁剪、GIF、拼图和批量导出。几何、像素和调色板测试只能证明对应计算正确。
- **录屏与 OCR**。用 [ScreenCaptureKit](https://developer.apple.com/documentation/screencapturekit/capturing-screen-content-in-macos) 采集画面和音频，独立处理麦克风授权，验证录制标注、音画同步、断开设备、磁盘不足、取消和成片可播放。对 [Vision](https://developer.apple.com/documentation/vision/recognizetextrequest) 实测中英文、离线识别、文字位置与耗时，按结果再决定是否需要额外的本地模型。
- **平台集成**。对 Quicker、资源管理器、Win+V 等入口逐项选择 Mac 等价交互或明确标记 Windows 专属。跨应用回贴需要检查[事件发送权限](https://developer.apple.com/documentation/coregraphics/cgpreflightposteventaccess())。权限不足、目标窗口变化或剪贴板版本不符时停止发送按键。

## 在 Windows 上推进

```powershell
Set-Location host
rustup run 1.91.0 cargo check --locked --target-dir target/macos-probe-win-191 -p cliphost-gpui --bin cliphost-gpui
rustup run 1.91.0 cargo test --locked --target-dir target/macos-probe-win-191 -p cliphost-core --lib -- macos_ active_window::tests:: clip_dedupe::tests::
rustup run 1.91.0 cargo tree --locked -p cliphost-gpui --target aarch64-apple-darwin -e normal --depth 1 --format '{p} {f}'
python -B -m unittest discover -s scripts -p 'test_macos*py'
```

依赖树只验证特性解析。[GPUI 构建脚本](../vendor/gpui/build.rs) 与原生桥接库需要在 Mac 上执行。专用分支 `codex/macos-probe` 推送会启动 [GitHub 托管的 Apple Silicon 检查](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)。默认 macOS 15，也可手动选择 26。工作流不上传应用，不触发 Windows 发布。核对日志时区分各阶段与最终任务结果。

运行 Quicker 动作仅支持 Windows。macOS 保留已有收藏的动作 ID 和参数，不连接 Quicker 插件，也不调用 `quicker:` 协议。工作流会核对 [`quicker_action::tests::non_windows_quicker_launch_is_unavailable`](../crates/cliphost-core/src/quicker_action.rs) 已实际运行并通过。

## 如何发布

| 阶段 | 产物与用途 | 进入下一阶段的条件 |
| --- | --- | --- |
| 构建验证 | 原生 Debug 可执行文件，仅在测试环境运行。无需发布证书 | 核心检查、链接和样例搜索通过。单独确认 GPUI 文字能显示 |
| 开发试用 | 本机生成的 `EaClip Dev.app`，用独立开发标识和测试数据 | 完成剪贴板、RustShot、账号、权限与多实例桌面验收 |
| 公开预览 | Developer ID 签名、公证过的只读 DMG，放到 GitHub Pre-release | 在干净环境用浏览器下载同一份 DMG，实测安装、首次启动和升级 |
| 稳定版 | 沿用通过验证的分发方式，独立的 Mac 下载入口 | 每个宣称支持的架构和最低系统有实测记录，能撤回有问题的版本 |

个人开发和在自己的设备上测试可先不加入付费计划。准备向其他人发包时，再落实 [Apple Developer Program](https://developer.apple.com/help/account/membership/programs-overview/)、团队归属和正式 Bundle ID。普通会员[年费为 99 美元或当地价格](https://developer.apple.com/help/account/membership/program-enrollment/)。首版建议站外分发，便于单独验证快捷键和跨应用回贴。若以后上 Mac App Store，需要另验 [App Sandbox](https://developer.apple.com/macos/distribution/) 下的功能。

### 发布候选包

在 Apple Silicon Mac 上，先运行 `python3 -B scripts/verify_macos_release.py`，核验完整 Release 构建、图标转换、动态库、临时签名、中文样例和只读 DMG 校验和。[打包验证工作流](../../.github/workflows/macos-package-probe.yml)在独立分支的打包脚本变更时执行同样的检查。它使用独立标识，不需要开发者凭据，测试结束即清理应用和镜像，不测试 Gatekeeper 的首次下载行为。

在 `host/` 下使用 Python 3.11 或更新版本。下面的预检只读取项目版本、特性、图标和标识，不提交公证，也不会创建安装包。

```bash
python3 -B scripts/macos_release_bundle.py --dry-run --build-number 1 --format dmg --notarize
```

脚本沿用宿主的 `net.getquicker.cliphost.tauri`，签名前须在开发者账号确认归属和可用性。构建图标来自现有 Fusion ICO，建议在正式发行前核对高分辨率显示效果。在已配置签名身份和钥匙串公证档案的 Apple Silicon 发布机，确认提交、构建号和目标目录后执行下面的命令。可将 `dmg` 换成 `zip`，预览另传 `--beta N`。

```bash
python3 -B scripts/macos_release_bundle.py --execute --build-number "$BUILD_NUMBER" \
  --format dmg --identity "$DEVELOPER_ID" --notarize --keychain-profile "$NOTARY_PROFILE"
```

签名和公证路径会使用 Apple 服务。输出位于 `target/macos-dist/` 下的新目录，包含审计记录和校验和。只有签名、尚未公证的包会标记为 `unnotarized`。脚本不会安装应用、创建 Git 标签或发布 Release。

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
