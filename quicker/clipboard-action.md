# 剪贴板动作体积与触发验证

普通 EaClip 更新沿用当前启动器和动作。应用自行更新。需要提高最低宿主版本时，只改主动作中 `rust_version` 的默认值。DLL 协议、安装逻辑或兼容性变化才需要另发启动器。

## 体积

用第 303 版的账号源和两份公共子程序生成原生分享制品，最低 Quicker 版本按已发布的 `1.39.0` 计算。两份原制品与留存的发布样本逐字节一致。Quicker 分享窗口分别计算各格式 `Payload` 的 UTF-8 字节数，取所选格式的最大值。V1 包含转义后的内层动作 JSON。账号导出文件、网络压缩、图标和首次下载的依赖另计。

| 动作 | V1 字节 | V2 字节 | 最大值相对原版减少 |
| --- | ---: | ---: | ---: |
| 原版，嵌入 CeaCore_Run 和 ClipHost | 24,230 | 19,176 | — |
| 兼容版，沿用 0.32.28.0 启动器，使用宿主版本变量 | 4,723 | 4,563 | 80.51% |
| [第 304 版](https://getquicker.net/Sharedaction?code=9ec53d43-5539-4571-6886-08d8c752bfcb)，启动器最低 0.34.11.0 | 3,569 | 3,591 | 85.18% |
| 第 305 版，使用宿主版本变量，默认 0.34.11.0 | 3,845 | 3,722 | 84.13% |

原版的两个公共子程序占 V2 动作逻辑约 97%，其中包括主动作不执行的旧后端和重复加载逻辑。精简版仅替换剪贴板主动作的步骤和变量，保留右键菜单、参数、单实例和分享身份。其他快捷方式继续用原公共子程序。

## 首次运行和后续触发

1. 动作先用 `sys:if` 查询当前 Quicker 进程的入口。稳定版只缓存启动器实际版本和委托。每次都传入新的动作上下文和最低宿主版本。命中后直接调用一次，跳过依赖检查。
2. 入口缺失或启动器太旧时，`sys:dependencycheck` 选择 V1 或 V2 包。已有符合版本的本地包可以复用。动作校验适配器文件名、程序集身份和版本，再用 `Assembly.LoadFrom` 加载。`Bootstrap.Run` 验证并绑定同目录同版本的主 DLL，保留较新的缓存入口。兼容版由动作表达式完成两个 DLL 的加载和绑定。
3. 启动器接收默认命令 `clip toggle` 并读取 `quicker_in_param`。宿主退出、安装不完整或版本不够时，由启动器处理。只有新启动器的 `Backend` 路径会在会话及版本满足时跳过重复安装校验。委托调用报错后不重放切换命令。

稳定入口版要求先分别验证两个正式依赖包可下载且包含 `IntelliTools.Quicker.Bootstrap.Run`。本地 `-Package` 仅生成测试包。官方库 0.34.11 的 V1 / V2 ZIP 分别为 52,641 / 52,705 字节，供同一 Quicker 版本的后续触发复用。

宿主包名为 `cea.cliphost.rust`。官方库查询接受最低版本，可能返回更新的包。例如补发 0.34.11 后，以 0.34.9 或 0.34.11 查询都返回 0.34.11。已经安装且校验通过的宿主只要达到动作的最低版本即可复用。第 304 版的最低版本是 0.34.9.0。

保留 `sys:if` 的显式空数组 `elseSteps: []`。缓存命中时没有后续步骤，V1 1.45.5 的调试日志会读取该数组的长度，缺省值会引发空引用错误。

## 在真实客户端复测

在仓库根运行 [Test-ClipboardAction.ps1](Test-ClipboardAction.ps1)。需要 PowerShell 7.4+、下文的原生制品生成环境、已登录的 `quicker` CLI、V1 的 qkrpc 插件和已登录同一账号的 V2 Debug 客户端。脚本会调用真实剪贴板，可能下载依赖、升级宿主并短暂显示或隐藏窗口。在测试期间请勿手动切换剪贴板。

```powershell
pwsh ./quicker/Test-ClipboardAction.ps1
```

脚本先查找 V1 会话和 V2 本机 RPC 端口，缺少时才启动客户端，结束后保留会话。V2 默认读取同级 Quicker 源码树的 `Tools/temp/headless-shell.exe.path`，也可用 `-V2Exe` 指定 Debug 构建或用 `-V2Port` 选择现有接口。客户端启动时可能按自己的设置自动同步。脚本不会主动同步设备、编辑账号或发布动作。

若只想复用当前客户端，加 `-ReuseOnly`。已导出待测正文时可再加 `-CatalogFile <账号导出.json>` 跳过在线导出。脚本会核对 V2 客户端目录里的正文和两份原生制品，再由 V2 确认窗口就绪，分别在 V2 账号动作和 V1 内存动作上执行八个用例。V1 无需覆盖本机动作。运行记录、窗口采样和两份制品都保存在独立的 `.tmp/quicker/live-*` 目录。两端通过后生成 `verified.json`，包含账号修订、宿主和启动器版本、运行次数及制品摘要。

## 离线复测

在仓库根目录运行。准备 Python 3.10+、[构建环境](README.md#构建和测试)和一个未混淆的 Quicker V2 桌面构建。可将 `QUICKER_SHARE_HOST` 设为含 `Quicker.dll` 的输出目录。默认在同级 `quickerorg/Quicker` 查找 x64 Debug 输出。

复现三组对照需要迁移前留存的 V2 账号源，原主动作命名为 `clipboard.json`，两个引用的公共子程序分别命名为 `core.json`、`cliphost.json`。导出包含账号并发信息，只保存在忽略的临时目录中。第 304 版起主动作已无子程序，单独计量时直接用下文的 `MeasureAction`。

```powershell
$src = '.tmp/quicker/lean-clipboard'
$out = Join-Path $src ('compare-' + [guid]::NewGuid().ToString('N'))
python -X utf8 host/scripts/compare_quicker_clipboard.py $src $out --min-version 1.39.0 --benchmark
python -B -m unittest discover -s host/scripts -p test_rust_release_actions.py
pwsh ./quicker/build.ps1 -Package
```

[比较脚本](../host/scripts/compare_quicker_clipboard.py)生成 `sizes.json`、两个账号草稿 `current.json` 和 `stable.json`，以及每种方案的 `v1.json`、`v2.json`。它逐项对比菜单和动作元数据，并验证两种原生格式的入口、依赖版本、参数和分支。全部命令均不写账号、不上传、不启动真实剪贴板。

`--benchmark` 在 .NET 10 中使用 Quicker 的 QkEval 引擎、实际适配器和隔离的模拟启动器。只对已审核的原加载表达式运行，其他版本可省略该参数。先预热 30 次，再对 500 次触发检查单次派发并统计中位数和第 95 百分位数。原版从已取得依赖目录开始，新版从命中缓存开始，计时到调用模拟启动器为止。未计入客户端调度、首次下载、HTTP 和窗口绘制。不要分发 `tools/ProbeAction` 的输出。

## 本机实测范围

一次对照中，原加载表达式的中位数为 580 微秒，兼容版缓存命中为 27 微秒，稳定入口版为 38 微秒。稳定入口版把版本检查、配对和绑定放进 DLL，后续调整安装策略时可以保留动作入口。两版均验证了更换动作上下文、只提升宿主版本、每次触发只派发一次。

另用 0.34.9.0 发行宿主和稳定入口版做独立窗口试验。测试副本指定隔离安装目录、数据目录、端口、互斥锁和管道，宿主以 `--test-instance --background` 启动。用模拟动作上下文执行 V2 表达式，通过系统窗口可见标记观测目标进程的主窗口，按约 1 毫秒间隔采样。一次冷启动 1,468 毫秒，5 次热显示中位数 11.69 毫秒，6 次热隐藏中位数 11.08 毫秒。依赖已经下载，窗口可见只表示系统已显示窗口。此试验未测真实 Quicker 快捷键调度、首次联网安装或最后一帧绘制。

第 304 版和第 305 版均在 Quicker 1.45.5.0 与 2.3.7.0 中验证。V1 使用客户端原生执行器在内存运行兼容制品，V2 运行同一动作。每端分别执行 8 次，默认切换、显式显示、重复显示和隐藏均符合预期。第 305 版另用 `-ReuseOnly` 复测，两个客户端均能复用原进程。

## 只改宿主版本

主动作的 `rust_version` 是文本变量，默认值为四段数字，例如 `0.34.11.0`。关闭「保存状态」，不要设为输入或输出。首次加载和缓存命中均直接传 `{rust_version}`。两个位置都不加引号。依赖检查中的 `0.34.11` 和表达式中用于匹配程序集的 `0.34.11.0` 属于启动器，即使数字碰巧与宿主相同，也不要全局替换。

精简版生效后，从最新账号导出生成草稿。下面用示例版本演示，实际使用已验证可安装的宿主版本。

```powershell
python host/scripts/quicker_clipboard.py "$src/standalone.json" "$src/next.json" --host 0.34.12.0
dotnet run --project quicker/tools/MeasureAction -c Release -- "$src/next-preview" "$src/next.json" --min-version 1.39.0
quicker action catalog-apply --file "$src/next.json" --dry-run
```

从第 304 版首次迁移时，脚本添加变量并改写两处调用。此后 `--host` 只修改该变量的 `defaultValue`，保留所有动作步骤、DLL 依赖和缓存。仅从旧双子程序入口迁移时需要 `--core`。只有明确提高启动器基线才传 `--launcher`。脚本拒绝降级和无法识别的入口。后续沿用[双格式发布流程](../host/docs/release.md#从-quicker-v2-发布兼容动作)。旧版按公共子程序更新的 Next 工具不适用于这个独立入口。
