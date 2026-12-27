# 用命令行收藏 PNG 图片

平时保存图片，可以直接点[剪贴板记录旁的星标](favorites.md)。本页介绍如何用脚本导入图片、指定收藏夹和核对结果。

适用于 Windows 版 CLI 和 EaClip 0.32.20 及以上版本。从资源管理器选图还需要 CLI 支持 `inspect-image`。请先启动自己的 EaClip，确认它使用的数据目录。导入会保存一份图片副本，不改原文件、剪贴板或剪贴板历史。需要快捷键时可以直接跳到[配置 OmniTrigger 动作](#配置-omnitrigger-动作)。

## 导入示例

下面用 PowerShell 收藏一张本地截图。把四个路径替换为本机绝对路径。数据目录请在 EaClip 的「数据管理」中查看「剪贴板数据」下方的路径，或点该行的「打开目录」后复制资源管理器地址栏路径。无需改动或保存设置。

```powershell
$cli = 'D:\工具\Clip\cli\eaclip-cli.exe'
$app = 'D:\工具\Clip\cliphost-app.exe'
$root = 'D:\数据\Clip'
$png = 'D:\截图\订单.png'
$ready = & $cli status --host $app --expected-data-root $root --no-start --json | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or $ready.ok -ne $true -or $ready.state -cne 'ready' -or
    $ready.result.testProfile -ne $false -or $ready.result.started -ne $false -or
    $ready.result.favoriteImageVersion -ne 1 -or $ready.result.expectedHostPidSupported -ne $true -or
    $ready.result.processId -lt 1 -or $ready.result.processId -gt [uint32]::MaxValue) {
    throw '请核对运行中的 Clip、命令行工具版本和数据目录。'
}
$clipProcessId = [uint32]$ready.result.processId
$probe = & $cli --json inspect-image $png | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or $probe.ok -ne $true -or $probe.state -cne 'inspected' -or
    $probe.submitted -ne $false -or $probe.result.scope -cne 'local_png' -or $probe.result.schemaVersion -ne 1 -or
    $probe.result.requestId -cnotmatch '\A[a-f0-9]{32}\z' -or $probe.result.sha256 -cnotmatch '\A[a-f0-9]{64}\z') {
    throw '请检查 PNG 和 CLI 版本，尚未提交收藏。'
}
$probe.result | Select-Object width, height, byteLength, sha256
$id = $probe.result.requestId
$hash = $probe.result.sha256
```

`inspect-image` 只读这张本地图片，检查 PNG 结构和尺寸，计算 SHA-256 并生成新请求编号。它不连接宿主，完整解码由宿主在收藏时执行。如果只想验证参数格式，在 `--json` 后加 `--check-args`，此时不读取图片，也没有摘要。

确认要收藏后，继续使用同一次检查返回的编号和摘要。文件在两次命令间被替换时，CLI 会因摘要不符停止提交。

```powershell
$reply = & $cli favorite-image $png --request-id $id --sha256 $hash --title '订单截图' `
    --host $app --expected-data-root $root --expected-host-pid $clipProcessId --no-start --json
$exit = $LASTEXITCODE
$result = $reply | ConvertFrom-Json
if ($exit -eq 6 -and $result.state -ceq 'failed' -and $result.ok -eq $false -and
    $result.submitted -eq $false -and $result.error.code -ceq 'host_changed') {
    throw 'Clip 进程已变更，本次未提交收藏。请保留原图并重新核对运行实例。'
}
if ($exit -ne 0 -or $result.ok -ne $true -or $result.state -ne 'confirmed' -or
    $result.result.processId -ne $clipProcessId -or
    $result.result.scope -ne 'favorite_png_verified' -or
    $result.result.requestId -cne $id -or $result.result.sha256 -cne $hash) {
    throw "收藏没有得到确认，请保留源文件，核对请求 $id 和返回状态 $($result.state)"
}
$result.result | Select-Object favoriteId, replayed, width, height, byteLength
```

- 参数 `--parent-id` 接受已有收藏夹 ID，省略时放在顶层。在收藏页侧栏点「全部」即可查看。指定的收藏夹不存在时会拒绝导入。
- 标题可用 `--title 文本` 或 `--title=文本`，只能指定一次。标题以 `--` 开头时，请把等号和原文放在同一个参数中，例如 PowerShell 中的 `'--title=--订单 A=1 🧪'`。传参数数组时用 `["--title=--订单 A=1 🧪"]`，无需在值中再加引号。
- 标题限 1 至 200 个 Unicode 码点，不能有首尾空白或控制字符。省略时采用请求编号前八位生成默认标题。命令行参数可能对本机其他进程可见，请避免在标题中写敏感信息。
- 接受静态 PNG，文件最大 32 MiB，长宽各不超过 65,535 像素，总像素数不超过 3,200 万。请使用普通本地文件，避开网络盘、链接和云盘占位文件。
- 对接截图工具时，优先使用该次截图回执里的请求编号和 SHA-256。请求编号为 32 位小写十六进制，摘要为 64 位小写十六进制。一次截图使用同一个编号。不同截图即使内容相同也可分别收藏。

## 如何判断结果

快捷键动作会先按上面的示例核对宿主和 CLI 能力。只有本机实例支持收藏并且 CLI 报告 `expectedHostPidSupported: true` 时，才进入截图或选图确认。旧版 CLI 需更新后再使用这些动作。

`favorite-image` 和 `favorite-image-status` 都接受可选的 `--expected-host-pid`，取值为 1 至 4294967295 的十进制进程号。传入预检得到的 `processId` 后，CLI 在读取 PNG 或查询收藏前核对实际进程号，写入后还应核对回执。进程号无法区分系统复用同一 PID 的情况。`--check-args` 仅检查参数格式。

| 返回状态 | 含义与处理 |
| --- | --- |
| `confirmed` | 宿主已将原图保存到图库并从收藏中回读核对。回执包含收藏 ID、摘要、大小和尺寸。只有调用方可以决定是否释放自己拥有的源图。 |
| `failed`，退出码 6，`error.code: "host_changed"` 且 `submitted: false` | 实际进程号与预检不符，未提交本次收藏。保留原图，重新确认运行实例。 |
| `failed` | 本地校验、连接或能力检查失败，或宿主明确拒绝。检查 `error.code` 和 `error.message`。例如 `invalid_favorite_image_parent` 表示目标收藏夹无效。 |
| `unknown` 或没有有效回执 | 提交可能已生效。保留原图并在 Clip 中复核，避免自动重试或换编号再次导入。 |

重复执行写入命令时，只有图片、目标和标题都吻合才返回 `replayed: true`。收藏被删除后，当前数据库会保留请求摘要以防旧请求恢复图片。若写入图库后数据库提交中断，可能留下一张未关联的 PNG。需要核对结果时，请使用下面的只读命令。

确认仅代表本机收藏已回读。若开启收藏同步，后续传输遵循 Clip 的同步设置。脚本应只在**已确认且拥有原文件**时才通过截图工具的释放接口清理，CLI 本身始终保留输入文件。

## 回执丢失后只读核对

如果收藏超时，使用**原请求编号**查询。编号来自首次检查或动作输出里的 `requestId`，再次检查图片会产生新编号。沿用上文的路径和 `$id`，就算源文件已经移走，也可以查本机收藏。

```powershell
$reply = & $cli favorite-image-status --request-id $id --host $app --expected-data-root $root --json
$exit = $LASTEXITCODE
$checked = $reply | ConvertFrom-Json
if ($exit -ne 0 -or $checked.ok -ne $true -or $checked.state -cne 'checked' -or
    $checked.submitted -ne $false -or $checked.result.requestId -cne $id -or
    $checked.result.scope -cne 'favorite_png_status') {
    throw '未能完成核对，请保留原图并查看 Clip 收藏。'
}
$checked.result | Select-Object status, favoriteId
```

退出码 0 表示查询成功。**只有 `result.status` 为 `verified` 才能确认当前仍有完整收藏。** `submitted: false` 仅描述这次查询。查询不会启动 Clip、读取源图、重新导入或恢复已删除的记录。

| `result.status` | 含义 |
| --- | --- |
| `verified` | 已核对本机图片、标题和收藏位置，返回 `favoriteId`。 |
| `not_found` | 尚未看到已提交的记录，原请求仍可能完成。请勿据此自动重试。 |
| `deleted` | 有导入凭据，当前收藏已删除。 |
| `changed` | 图片、标题、位置或本次提供的核对信息与原请求不符。 |
| `unverified` | 文件不可读、数据库忙或证据不足，保留原图并手动查看收藏。 |

只传编号时不会返回摘要、尺寸或收藏夹。若还保留原始参数，可附加 `--sha256 $hash` 并带上当时的 `--parent-id` 和 `--title`。原来省略的参数继续省略。此时核对成功还会返回图片摘要、字节数、尺寸和父目录 ID。

预检报告 `result.favoriteImageStatusVersion` 为 `1` 时，截图和选图动作遇到写入超时或传输中断会自动核对一次。核对成功的动作返回 `state: "confirmed"` 和 `verifiedByLookup: true`，保留原图，即使已开启自动释放。无法核实、收到矛盾回执或旧版本不支持查询时，不会自动重发。

## 配置 OmniTrigger 动作

[动作示例](../examples/omnitrigger-favorite/)有三个入口，共用 `main.mjs` 顶部的配置。示例默认关闭各入口，不预设快捷键。OmniTrigger 的 Script 宿主需支持包内模块、文件状态查询和进程采集。选图还需支持读取资源管理器选区和显示选择窗口，无需 RaiShot。

### 生成本机动作包

在仓库根目录用 Node.js 和 PowerShell 7.4 以上运行以下命令，打开生成的单文件配置页。按原样填写 CLI、宿主和数据目录三个本机路径。默认只打开检查。需要选图时，勾选「启用资源管理器选图收藏」，再点「下载动作包」。页面只检查路径格式。ZIP 含有本机路径，请勿公开分享。

```powershell
node tools/omnitrigger-favorite/build.mjs > clip-setup.html
```

将 `action.json`、`main.mjs`、`selected.mjs`、`check.mjs` 解压到 OmniTrigger 配置文件同级的 `actions` 下的独立子目录。升级时暂停旧绑定，整个目录更新，只保留一份 `local.capture-favorite`。启动 Clip，在 OmniTrigger 的「动作库」重新加载「Clip 图片收藏」。各动作输入保持空对象 `{}`。

也可手动复制示例目录，在副本的 `main.mjs` 顶部填写 `cli`、`host`、`dataRoot`。JS 字符串中的反斜杠写成 `\\`。可选填 `title` 和 `parentId`。选图、检查和截图分别由 `selectionEnabled`、`checkEnabled` 和 `enabled` 控制。

### 收藏选中的 PNG 到 Clip

1. 为「收藏选中的 PNG 到 Clip」绑定快捷键。手动配置时请先打开 `selectionEnabled`。
2. 在资源管理器中选中一张本地静态 PNG，按快捷键。核对文件名、尺寸和大小，选择「保存图片副本」。取消、超时、失焦或选区变化时不会提交。
3. 收到保存成功通知后，在 Clip 的收藏中查看副本。若提示未收到完整回执，先查看收藏再决定是否重新操作。每次主动运行都会取得新编号，可能产生另一份副本。

文件路径作为单个参数传给本机 CLI，其他本机进程可能看见它。选图入口始终保留原文件，即使截图入口开启了自动释放。开启收藏同步时，副本遵循 Clip 的同步设置。

### 检查截图收藏

仅使用选图收藏时可跳过本节。截图时启用 OmniTrigger 的 RaiShot 插件，打开 `checkEnabled`，保持 `enabled: false`。选择「检查截图收藏」，在「设置触发」中用 `{}` 运行当前草稿，无需保存快捷键。

检查只查询本机文件状态、执行一次 `status --no-start` 并调用可用的 `ctx.desktop.checkRaiShotResult()`。它不会启动 Clip 宿主、框选截图、操作剪贴板、写入收藏或释放图片。旧版 Script 宿主缺少只读探测接口时，仍会检查 Clip，保留原有截图动作。

查看返回的 `state`，以及 `clip` 和 `raishot` 各自的 `state`、`advice`。`clip.advice` 还会说明丢失回执时能否自动核对。脚本执行结束不代表检查通过。

| 检查结果 | 下一步 |
| --- | --- |
| `ready` | 已核对指定 Clip 实例、图片收藏接口和 RaiShot 文件结果协议。实际保存时仍会检查目标收藏夹和 PNG。 |
| `unverified` | Clip 就绪，当前 Script 宿主尚不能只读核实 RaiShot。请检查 OmniTrigger 与 Script 宿主版本。 |
| `blocked` | 至少一端有问题。按对应的 `advice` 核对路径、运行实例、插件或协议版本。 |
| `disabled` / `invalid_input` | 尚未开始检查。请核对示例开关、本机配置和空输入。 |

RaiShot 的普通截图入口和文件结果协议分别校验。能打开截图工具时，仍须确认所选完整安装包的版本受 OmniTrigger 支持，并能通过 `--capture-result-capabilities` 探测。检查不验证目标收藏夹是否存在，也不保证后续截图尺寸符合 Clip 的 32 MiB 限制。

### 截图收藏到 Clip

检查通过并核对旧绑定后，将 `enabled` 设为 `true` 并重新加载，按需为「截图收藏到 Clip」绑定快捷键。

默认保留临时原图。确定收藏可读后，可将 `releaseOnConfirmed` 设为 `true`，只释放本次已确认的临时 PNG。会话目录仍会保留。截图取消、校验失败或导入结果不明确时不会自动释放、重截或重复提交。

快捷键会提示收藏结果。只有宿主确认用户主动取消且没有开始写图时，动作才会静默结束。超时、状态未知或回执相互矛盾时，即使标为取消，也会提示截图结果未确认，不提交收藏或清理图片。

提示中不显示路径、请求编号或底层错误。通知不可用时，仍可查看动作输出中的 `state` 和 `release`。若 `state` 为 `confirmed` 但 `release` 为 `unknown`，请单独核对临时文件，避免再次收藏。

| 动作状态 | 处理 |
| --- | --- |
| `unavailable` | 核对 Clip 是否已运行、数据目录是否匹配、CLI 和宿主是否支持图片收藏。 |
| `raishot_unavailable` 或 `capture_result_unsupported` | 检查插件选择的完整安装包和文件结果能力。动作不会回退到写剪贴板的截图。 |
| `capture_result_busy` 或 `capture_session_limit` | 等其他截图结束，或核对同一宿主持有的会话。保留图片会占用会话名额。不要批量删除会话目录。 |
| `capture_owned_file_unavailable` | 检查会话路径及目录是否可用。 |
| `import_rejected` | 核对目标收藏夹和图片。 |
| `host_changed` | 确认期间 Clip 进程号变化，CLI 已在提交前停止。保留原图，不自动重试。 |
| `image_unavailable` | 源文件无法读取或已变化，未提交。 |
| `capture_unconfirmed` 或 `import_unconfirmed` | 先核对截图和收藏是否产生，避免自动重试。 |

开发时用 Node.js 22.2 以上在仓库根运行 `node --test tests/omnitrigger-favorite.test.mjs tests/omnitrigger-setup.test.mjs` 可离线验证脚本和打包流程，测试不读用户剪贴板或启动桌面程序。
