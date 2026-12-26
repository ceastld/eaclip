# 安装与配置

适用版本：EaClip 0.31.12 及以后（GPUI 原生界面），按 0.32.0 编写。当前最新公开版本见 [EaClip Releases](https://github.com/ceastld/eaclip/releases/latest)。

GPUI 版本**不需要 WebView2**，也不需要 .NET 运行时。**不安装 Quicker 也能使用**剪贴板历史与收藏，可通过独立安装包或便携包运行。

## 下载架构

0.31.28 起常规发布仅提供 Windows x64 包，适用于普通 Intel / AMD 64 位电脑。Quicker 安装入口统一选择 x64，暂时关闭 ARM64 自动判断和下载。

历史 ARM64 包仍可从旧版 Release 获取，本次不继续更新；Windows on ARM 的兼容运行未纳入验收，见 [已知问题](known-issues.md#arm64)。

## 方式一：通过 Quicker 动作「剪贴板」

1. 在 Quicker 中安装 [剪贴板](https://getquicker.net/Sharedaction?code=9ec53d43-5539-4571-6886-08d8c752bfcb)。已经安装同名动作时，直接更新原动作。
2. 首次运行时，Quicker 下载启动器。启动器检查本机的 EaClip，缺少程序、版本过低或文件损坏时才下载安装包。程序位于 `%LOCALAPPDATA%\Programs\ClipHostRust`。之后运行动作可显示或隐藏剪贴板窗口，右键菜单可打开超级菜单。
3. 在 EaClip 的「关于与更新」中检查并安装最新版。来自剪贴板 pre、剪贴板 n10 或超级菜单 n10 的用户可以改用这一个动作。若 Legacy 仍在运行，先退出旧版再切换。

## 方式二：便携包

1. 打开 [EaClip Releases](https://github.com/ceastld/eaclip/releases/latest)，下载 `eaclip-<版本>-windows-x64.zip`。
2. 可选：用同名的 `.SHA256SUMS.txt` 核对 ZIP 的 SHA-256。
3. **完整解压整个目录**，运行 `cliphost-app.exe`，不要单独拿出 EXE（同目录 DLL 需要保留）。

便携包里还附带启动诊断入口 `Start-ClipHostDiagnostics.cmd`，用法见 [常见问题](faq.md#启动失败或闪退)。

## 方式三：独立安装包

1. 在支持独立安装包的 [EaClip Release](https://github.com/ceastld/eaclip/releases/latest) 下载 `eaclip-<版本>-windows-x64-setup.exe`。可用同名的 `-setup.sha256` 文件核对 SHA-256。
2. 用普通用户权限运行安装包。默认目录为 `%LOCALAPPDATA%\Programs\ClipHostRust`。
3. 安装完成后从 Windows 开始菜单打开 **EaClip**。

## 首次使用引导

新用户第一次主动打开剪贴板时，可以用三步完成常用设置。登录 Windows 后在后台启动时不会弹出引导。升级时已有数据库或配置的用户可从 **设置 → 首页 → 程序管理 → 首次使用引导** 手动打开。

1. 选择跟随系统、浅色或深色，预览主题并决定是否开机自启。
2. 在 **打开与隐藏** 中确认快捷键，默认是 `Ctrl` 加反引号（通常在 `Esc` 下方）。点击 **录制快捷键** 可换成自己的组合键，按 `Esc` 取消录制。窗口失去焦点后默认按 **常规** 完全隐藏。想让窗口收在屏幕边缘可选 **贴边**，只想保留标题栏可选 **折叠**。
3. 选择单击粘贴、单击复制再双击粘贴，或仅双击粘贴。点击示例记录可以练习，练习不会更改系统剪贴板。

点击 **保存并打开剪贴板** 应用选择。也可以直接 **跳过引导**，保留原设置。下次打开剪贴板时会直接显示历史。

## 命令行工具

请先查看所选版本的 Release 附件。提供 `eaclip-<版本>-windows-x64-cli.zip` 的版本把命令行工具单独打包。可以下载该 ZIP，用同版本的 `-cli.sha256` 核对后完整解压，保留整个 `eaclip-cli` 文件夹。使用这类版本的安装包时，在安装目录的 `cli` 子目录中可找到同一工具。旧版发行附件可能不含 CLI。

在命令行工具所在目录打开 PowerShell。前两条命令只查看工具信息。最后一条只查询已经运行的宿主，不会启动宿主。

```powershell
.\eaclip-cli.exe --version
.\eaclip-cli.exe --help
.\eaclip-cli.exe status --json --no-start
```

使用便携宿主或自定义安装路径时，可以追加 `--host "D:\Apps\ClipHost-Rust\cliphost-app.exe"` 指定实际程序。不要把单个 CLI 文件复制到宿主根目录。主程序的便携更新不会同步升级独立的 CLI。需要换版本时，请使用对应版本的 CLI 完整目录或重新运行带 CLI 的安装包。

## 便携包与 Quicker 安装版能同时用吗？

按程序代码核对的结论：

- **不能同时运行两份。** 程序是"同一用户只允许一个实例"，与 EXE 放在哪里无关。已经有一份在运行时，再启动另一份（无论便携版还是安装版）只会把已运行的那份窗口唤出来，不会开第二个。
- **两者共用同一份数据。** 数据位置不跟随程序目录，而是由 `%LOCALAPPDATA%\BetterClipTauri` 里的位置记录决定（见下文"数据位置"），所以便携版和安装版看到的是同一份历史、收藏和配置。
- **开机自启指向最后一次启动的那份程序。** "开机自启"开启时，程序每次启动都会把自启项改写成当前这份 EXE 的路径。换用另一份程序后，先启动一次新的那份即可；删除某份程序目录前，见下文"卸载"。

## 升级

[查看最新正式版](https://github.com/ceastld/eaclip/releases/latest) · [GitHub 历史版本](https://github.com/ceastld/eaclip/releases) · [CNB 国内镜像](https://cnb.cool/alinko-downloads/eaclip/-/releases) · [线上更新清单](https://update.alinko.cc/eaclip/version.json)

**检查版本**时先读取 [EaClip 更新清单](https://update.alinko.cc/eaclip/version.json)，失败时再查询 GitHub 最新正式版。两个来源都不可用时，当前版本会提示检查失败，已安装的程序可以继续使用。

**点击「更新并重启」后**，下载顺序取决于正在运行的版本。

- 0.32.24 及更早的版本仍可能请求旧的备用下载地址。如果自动升级失败，可以从上方的 GitHub 或 CNB 入口手动更新。
- 从 0.32.25 起，客户端优先下载 [CNB](https://cnb.cool/alinko-downloads/eaclip/-/releases) 上同标签、同文件名的便携 ZIP。镜像暂未同步、下载失败或校验不通过时，改从 GitHub 下载。两处都使用同一份 SHA-256 校验，校验失败的文件不会安装。

在 CNB 手动下载时，选择 `eaclip-<版本>-windows-x64.zip`。名称以 `ClipHostRust` 开头的是 Quicker 宿主依赖包。

### 升级方式

- 用 Quicker 安装的，也通过 EaClip 的「关于与更新」检查并安装宿主新版。
- 用独立安装包安装的，可以从托盘退出程序，再运行新版安装包。
- 0.32.0 起可在 **设置 → 关于与更新** 检查新版本，点击 **更新并重启** 后在当前程序目录完成升级。自动检查不自动下载或安装。
- 旧版首次升级至 0.32.0：通过 Quicker 动作，或先从托盘退出程序，再下载新版本 ZIP 完整解压替换。
- 0.31.x 各版本说明均写明：升级**不移动用户数据**，继续读取原有历史、收藏、配置及图片目录，也不会自动迁移到实验中的新存储格式。
- 若启动提示数据库里有尚未升级的旧表，先用 Legacy 0.8 打开原库完成旧版转换，再退出旧版并启动 EaClip。
- 从 .NET 版 ClipHost 切换后，局域网互传会使用新的设备身份和会话列表，需要重新配对。旧会话记录和已接收的文件仍保存在原数据目录。

### 下载文件会自动清理吗？

支持内置更新的正式版会在启动后和后续检查更新时清理缓存。即使无法联网，也会先做本地清理。

- 更新包通过校验并解压后即删除 ZIP。程序目录下的 `.cliphost-updates` 最多保留最近两个成功更新版本的回滚备份。未保存的内容导致更新取消时，可直接重试。重新检查更新或下次启动后会清理已放弃的下载。
- `文档\Quicker\_packages` 中，旧启动器留下的 EaClip 安装包按架构、启动器按 Quicker 版本分别保留最高两个可识别的版本目录。同一目录的 DLL 修订版一起保留。其他动作的包不会被清理。
- 正在使用的文件会留到后续检查。未完成回滚的备份、无法确认归属的文件、链接和云端占位文件会保留。自行下载的安装包、历史、收藏和局域网收件箱也不在清理范围内。

## 数据位置

在 **设置 → 数据管理 → 数据文件夹** 查看或修改。

- 已运行过 Rust 版的用户继续使用已保存的位置。早期 Rust 版若只有默认目录里的数据库，升级时也会继续使用它。
- 首次从旧版切换时，程序会按顺序查找并原地打开数据库：旧版 ClipHost 记录的自定义位置 → `文档\Quicker\Ceastld` → `%LOCALAPPDATA%\BetterClip\userdata`。没有现有数据库时使用 `%LOCALAPPDATA%\BetterClipTauri`，并记住所选位置。
- 如果已保存的原库位于默认目录以外，且启动时找不到 `userdata.db`，EaClip 会临时使用默认目录 `%LOCALAPPDATA%\BetterClipTauri`，保留原路径。打开剪贴板时会有提示，在 **设置 → 数据管理** 可查看两个位置。
- 恢复原数据库后重启，EaClip 会重新打开原库。**临时使用期间的记录仍保存在默认目录，两边不会自动合并。** 如果希望一直使用默认目录，点击「更改…」，清空路径后保存并确认重启。
- 位置记录文件固定在 `%LOCALAPPDATA%\BetterClipTauri\application-data-root.json`。
- 如果原库就在默认目录里且文件缺失，或数据库被锁定、没有读取权限，请先恢复文件或访问权限再启动。
- 自定义位置需填写**程序目录以外**的绝对路径；保存时会确认并重启。**更改位置不会自动迁移数据**，需要的话请先退出程序、自行复制数据文件夹。
- 数据文件夹里主要有：`userdata.db`（历史与收藏数据库）、`Configs`（配置）、`Image`（图片，含缩略图缓存）、`blobs`、`logs`（日志）、`LanShare\Inbox`（局域网收到的文件）。

## 开机自启与权限

在 **设置 → 启动与外观 → 启动与权限**：

| 选项 | 默认 | 说明 |
| --- | --- | --- |
| 开机自启 | 开启 | 登录 Windows 时只在后台运行，不显示剪贴板、收藏或首次使用引导。即使选择了贴边隐藏或折叠，也要等第一次手动唤起后才显示窗口并恢复相应行为。注册表启动项为 `IntelliTools.ClipHost` |
| 以管理员身份运行 | 关闭 | 冷启动时尝试管理员权限；更改后按提示重启 |

## 卸载

1. **先在设置里关掉会改系统的选项**：
   - **设置 → 启动与外观 → 启动与权限 → 开机自启**：关闭，程序会删除注册表启动项。
   - 如果开过 **设置 → 快捷键与唤起 → 剪贴板与菜单 → Win+V 打开剪贴板**：先关闭它，程序会恢复系统 Win+V 剪贴板历史的注册表项，并提示重启资源管理器。
2. **退出程序**：托盘图标右键 → 退出。
3. **卸载程序。**
   - 独立安装版可在 **Windows 设置 → 应用 → 已安装的应用** 中卸载 **EaClip**。
   - 通过 Quicker 安装时，如果 Windows 中没有 EaClip 卸载入口，删除 `%LOCALAPPDATA%\Programs\ClipHostRust`。
   - 便携版：删除解压出来的整个目录。
4. **（可选）删除数据**——删除后历史、收藏、配置无法恢复，建议先备份：
   - 数据文件夹（以 **设置 → 数据管理** 显示的位置为准，默认 `%LOCALAPPDATA%\BetterClipTauri`）。
   - `%LOCALAPPDATA%\BetterClipTauri`（即使数据放在别处，这里也存有位置记录文件）。
   - `%LOCALAPPDATA%\ClipHostRust`（诊断输出等）。
5. （可选）在 Quicker 里删除「剪贴板」动作及曾安装的旧入口。

如果第 1 步之前程序已经被删掉：

- 自启项：在 `HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run` 里删除名为 `IntelliTools.ClipHost` 的值（也可在任务管理器"启动应用"里禁用）。
- Win+V：在 `HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced` 的 `DisabledHotkeys` 值里去掉字母 `V`，然后重启资源管理器。修改注册表有风险，不熟悉的话可以重新运行程序、关掉选项后再删除。

> 如果仍通过 Quicker 使用剪贴板，请保留依赖目录，避免下次使用时需要重新下载。
