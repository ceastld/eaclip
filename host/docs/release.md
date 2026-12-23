# Rust / GPUI 发布

Rust 源码、用户文档和发布说明在 eaclip 同一仓库评审。修改版本时，更新 `host/Cargo.toml` 和 `host/Cargo.lock`，并将面向用户的版本说明提交到 `release-notes/rust-v<版本>.md`。维护 [用户更新记录](../../docs/CHANGELOG.md) 时链接到相应 Release 及版本说明。

## 发布页排版

在 `release-notes/rust-v<版本>.md` 首行写 `# ClipHost <版本>`。正文按需使用 `### 新增`、`### 改进` 和 `### 修复`，每条写明用户能看到的变化。省略空分类以及手写下载链接。示例见 [0.32.24](../../release-notes/rust-v0.32.24.md)。

发布时，[排版脚本](../scripts/release_notes.py) 根据校验通过的附件清单生成下载表，每种已构建的 Windows 架构占一列。安装版和便携版各占一行，表下显示北京时间的发布日期和更新说明。独立 CLI、构建信息和校验文件仍可在 Assets 中下载。应用内的更新说明只显示正文。

## 自动发布 Windows x64 软件包

1. 一次推送或合并包含递增的三段数字版本、锁文件和对应的发布说明。Rust Workspace Check 对比整次推送前后的版本，检查说明标题和正文。PR 只校验，合入 `main` 后才登记发布请求。
2. CI 通过且提交仍是 `main` 最新提交后，[Auto Release](../../.github/workflows/auto-release.yml) 自动创建 `rust-v<版本>` 并从该标签启动一次 [Rust Windows Release](https://github.com/ceastld/eaclip/actions/workflows/rust-release.yml)。无需另推标签或再手动运行。分发和公开前会复核远端标签提交。
3. x64 安装包和便携包在 GitHub 发布并下载复核后，更新通知、Bitiful 镜像和 CNB 镜像并行执行。分别确认检查、自动打标签和发布任务的结果，核对扫描和分发回执。

## 暂缓、恢复和其他渠道

需要暂缓、生成草稿、选择其他架构或同步发布 Quicker 依赖时，在推送的最后一条提交信息中加入 `[skip release]`（PR 合并时写入合并提交）。确认目标提交已通过检查，手动创建匹配的标签并从该标签运行正式发布。若 CI 失败后另推了修复提交或主分支已前进，也可按此方式发布选定的已验证提交。

自动流程不会移动或重复发布已有标签。若已建标签但调度失败，先核对标签提交、任务队列、草稿与远端分发状态。尚未开始分发时，可用以下命令恢复同样的软件更新渠道，替换其中的版本号。已开始分发的运行应保留原始产物和回执，只重跑失败的分发或发布任务。

```powershell
gh workflow run rust-release.yml --ref rust-vX.Y.Z -f publish=true -f architectures=x64 -f draft=false -f upload_cnb=true -f upload_bitiful=true -f mirror_host_dependencies=false -f publish_quicker=false
```

## Quicker 安装入口

主入口是 [剪贴板](https://getquicker.net/Sharedaction?code=9ec53d43-5539-4571-6886-08d8c752bfcb)，登记为 `eaclip/clipboard`。它负责首次安装和唤起，右键可打开超级菜单。原「超级菜单」及配套的分类、搜索和操作动作沿用各自的分享链接，作为共用 eaclip 的快捷方式。剪贴板老版本、剪贴板 n10 和超级菜单 n10 的页面保留迁移入口。

- **更新应用**走常规流程。GitHub Release 的说明也是应用内的更新说明。
- **更新安装依赖**时勾选 `publish_quicker`。需要 Bitiful 备用依赖时同时勾选 `mirror_host_dependencies`。确认启动器和依赖可下载后，再按需提高动作指定的安装基线。
- **更新动作**仅在对应入口的安装、唤起、命令或菜单变化时进行。配套快捷方式沿用主动作的安装基线，应用发版时无需重发。

### 从 Quicker V2 发布兼容动作

1. 按原分享 ID 核对 V2 账号源动作、修订和命令。用独立 `quicker` CLI 的 `catalog-export`、`catalog-apply --dry-run` 和 `catalog-apply` 修改并回读账号源。改名时同步核对源标题与分享标题。公共子程序保持引用，只写回一次。
2. 主程序、分支和所有引用的子程序仅用 1.x 支持的模块与选项。校验启动器、宿主依赖及最低客户端版本。不要从旧 V1 本机动作或旧下载快照生成更新。
3. 从 V2 完整分享窗口或等价的 V2 发布接口更新原分享，同时选择 1.x 兼容制品和 2.0 原生制品。检查 V2 实际待发内容与账号回读一致，解决 1.x 兼容诊断后提交。只发布选定动作。
4. 公开页及统一发布状态应显示此次修订。分别从 1.x 和 2.0 下载入口验证同一修订、标题、命令、菜单和依赖版本。

手动推送标签默认只构建。可以立即从同一标签发起正式发布。标签构建在申请 Windows runner 前检查队列，若同一标签、同一 SHA 已有手动任务排队，就让手动任务完成构建。若标签构建已经开始，后来的手动任务仍要等待。

## 并行验证与缓存

每种架构的回归测试和 Release 构建使用独立的 Windows runner，并按 `host/rust-toolchain.toml` 固定编译器。构建后独立扫描原始文件。所有选定架构的回归、构建及扫描都通过后才允许分发和发布。测试日志与打包日志分别保存在带有 `test-logs` 和 `logs` 的附件中。

主分支的依赖、工具链或缓存配置变化时，[Warm Windows Release dependencies](../../.github/workflows/rust-release-cache.yml) 预热 x64 Release 依赖。也可在 `main` 手动运行。发布标签只读取缓存，缺失时正常编译。预热任务不打包、不分发，不替代正式标签构建。

## 独立的命令行附件

工作流使用 `Build-Standalone.ps1 -SeparateCli`。同一次 Cargo 构建产出宿主和命令行工具。主程序目录保留旧布局，单独的 `<输出目录>-cli` 保存 `eaclip-cli.exe` 和同架构的 VC 运行库。每个原生构建任务执行 `--version`，核对三段版本。`Prepare-GitHubRelease.ps1 -CliDirectory` 验证文件集合、PE 架构及运行库摘要，生成 CLI 自己的 build-info.json、`eaclip-<版本>-windows-<架构>-cli.zip` 和 `-cli.sha256`。安装器校验暂存目录并把工具放在 `cli` 子目录中。

不要在正式流程用本地选项 `-IncludeCli` 把命令行文件混进主程序包。0.32.4 至 0.32.6 的便携更新器拒绝该文件名。保留主程序 ZIP 和原有两行 SHA256SUMS 格式，启动器依赖也只收主程序目录。主程序升级时不会更新独立的命令行目录，脚本需要单独确认工具版本。

在仓库根运行 `pwsh ./host/scripts/Test-CliRelease.ps1` 可用两种架构的合成文件核对附件。安装了 Inno Setup 6 时可加 `-CompileInstaller` 验证安装器编译和摘要。测试不会运行生成的安装器。发布校验使用 `rust_release_assets.py local` 和 `remote` 的 `--require-installers --require-cli`，每种架构必须有七份附件。镜像补传时，带独立 CLI 的批次在 `Publish-GitHubAssetsToBitiful.ps1` 中同时传 `-IncludeCli`。旧批次按原始附件核验，不补造缺少的文件。

## 确认用户可更新

常规 x64 软件发布在 GitHub 附件复核通过后启动以下任务。

- `notify-update-api` 通知 `app-updates` 并回读公开版本清单。ZIP 摘要、大小和下载地址匹配后即可确认客户端能检查到更新。清单中的 ZIP 和校验文件固定使用 GitHub Release 地址，保持旧客户端兼容。
- `mirror` 核对标签提交、原始构建附件和公开 Release 的摘要。安装包与便携包并行上传，各自回读校验后再上传对应校验文件。镜像失败时已公开的 GitHub 下载仍可使用，发布工作流会报告失败。
- `mirror-cnb` 复核并同步便携 ZIP 和 Quicker 依赖 ZIP。支持 CNB 的客户端根据已验证的版本号构造同名下载地址，优先尝试 CNB，其次是 GitHub。镜像同步无需改写更新清单。

若镜像失败，核对回执后在原运行中单独重跑 `mirror`，沿用同一次构建的附件。已存在且一致的文件会跳过，内容冲突时停止写入。若通知超时，先检查更新服务运行记录，恢复后只重跑失败的通知任务。保留已发布文件和原始构建，避免重跑整个工作流。

纯 ARM64 的手动发行不设置为 Latest，也不触发仅受理 x64 附件的更新通知。选中 x64 或双架构时，通知仍使用原来的 x64 便携 ZIP。

GitHub Release 为每个所选架构提供便携 ZIP、构建信息与便携校验文件、独立 CLI 及其摘要，以及 `eaclip-<版本>-windows-<架构>-setup.exe` 和对应的 `-setup.sha256`。Windows runner 使用 Inno Setup 6 打包。Defender 扫描安装 EXE 和三种 ZIP，发布任务校验附件摘要，上传后下载复核。

公开发布默认启用 `upload_bitiful`。在 eaclip 的 Actions Secrets 配置 `BITIFUL_ACCESS_KEY`、`BITIFUL_SECRET_KEY`、`BITIFUL_BUCKET_NAME`。选择其他架构或同时分发 Quicker 依赖时仍先完成所选分发，再公开 GitHub Release。启用宿主依赖镜像时，先上传和回读便携及安装附件，再分发宿主依赖 ZIP 和推进其 Bitiful 版本指针。镜像附件位于 `eaclip/rust-v<版本>/`。Bitiful 保留给旧客户端和独立分发渠道。0.32.24 在清单指定的 GitHub 下载失败后仍会尝试 Bitiful。

手动补传已发布版本时，从对应 Actions run 取回原资产、相关回执和 Defender 记录。核验标签 SHA 与摘要后，使用 `Publish-GitHubAssetsToBitiful.ps1` 上传原附件，有原始安装附件时传入 `-IncludeInstallers`。仅在需要补传宿主依赖时，使用 `Import-PreparedPublication.ps1` 校验并重定位宿主依赖，再通过 `Publish-Dependency.ps1 -UploadPrepared -OssOnly` 补传 Bitiful。如需补发版本通知，从 eaclip 主分支手动运行 **Notify update API** 并输入原 Release 标签，核对[公开清单](https://update.alinko.cc/eaclip/version.json)中的 GitHub 链接和摘要。

官方与镜像分发在上传前都按架构导入。手工补传单架构宿主时，给 `Import-PreparedPublication.ps1` 同时传入 `-ExpectedVersion`（四段版本）和 `-ExpectedArchitecture x64` 或 `-ExpectedArchitecture arm64`。本地校验只接受一个对应架构的宿主包，核对版本清单、ZIP 内构建信息和文件摘要。失败时保留原回执。未指定架构的通用导入仍可处理旧包、启动器和组合包。可运行 `pwsh ./host/scripts/Test-NextPackage.ps1` 离线验证。

## CNB Release 镜像

GitHub Release 的附件复核通过后，`mirror-cnb` 将所选架构的 EaClip 便携 ZIP 和 ClipHost Rust 依赖 ZIP 同步到 [`alinko-downloads/eaclip`](https://cnb.cool/alinko-downloads/eaclip/-/releases)。镜像使用同一次构建的产物和同名标签。ARM64 的依赖附件名为 `ClipHostRust-arm64.<版本>.0.zip`，与 x64 依赖分开。镜像任务独立于软件更新通知和 Quicker 动作发布。

CNB 仓库使用社区免费额度。将具有 `repo-release:rw` 权限的 CNB 令牌存入 GitHub Actions Secret `CNB_RELEASE_TOKEN`。默认开启 `upload_cnb`，手动发布时可关闭。任务会匿名回读公开附件并核对 SHA-256，一致时复用，发现同名内容冲突时停止。报告保存在 `rust-cnb-mirror-attempt-*`。

需要补传或重新校验时，可在保留原始构建附件的 14 天内运行 **Mirror Windows ZIPs to CNB**，填入 GitHub Release 标签和原 **Rust Windows Release** 的 run ID。勾选 `verify_only` 时只验证公开下载，无需令牌。补传会复用已有附件，无需重建、重发 GitHub Release 或调整动作版本。

## x64 软件镜像上传 API

常规 x64 软件发布使用独立的 [HTTPS 中转服务](../scripts/bitiful_relay_worker.py)。GitHub runner 先核对公开 Release 和原始构建产物，再检查 Bitiful 对象。已有文件的大小和 SHA-256 一致时直接复用，发现冲突时停止写入。其他架构和显式依赖分发沿用原有路径。

对每个缺失附件，[发布端](../scripts/bitiful_relay.py) 签发有效期 300 秒、限定对象路径、Content-MD5 和 `If-None-Match: *` 的 PUT，通过 HTTPS 向 `POST /v1/eaclip/mirror` 发送 JSON。请求携带目标键、大小、SHA-256、MD5、预签名参数、时间戳和随机数。服务校验 HMAC、60 秒时间窗口和重复请求，只从本仓库的固定公开下载地址取回对应版本的 x64 附件。核对内容后上传至固定存储桶，runner 再从公开地址回读确认。服务不持有 Bitiful 长期密钥或 GitHub 令牌。

### 部署和轮换

1. 在 Linux 主机准备 Python 3.11 以上版本、aiohttp 和无登录权限的系统用户 `eaclip-relay`。将 `host/scripts/bitiful_relay_worker.py` 安装到 `/opt/eaclip-relay/worker.py`，由 root 管理。服务监听 TCP 9443，最多同时处理 4 个上传，每个附件上限 128 MiB。
2. 在仅 root 可读的 `/etc/eaclip-relay/` 中放置 `cert.pem`、`key.pem` 和 `hmac`。证书须包含服务器 IPv4 地址的 IP SAN，HMAC 密钥使用独立生成的 32 字节随机数，以十六进制保存。TLS 私钥只留在服务器上。
3. 将 [systemd 单元](../scripts/eaclip-relay.service) 安装到 `/etc/systemd/system/`，执行 `systemctl daemon-reload` 和 `systemctl enable --now eaclip-relay`。更新程序或凭据后执行 `systemctl restart eaclip-relay`。用对应证书验证 `GET /healthz` 返回 200，未签名的 JSON 上传请求应返回 401。
4. 在 GitHub Actions 的 `EACLIP_MIRROR_API` Secret 中保存 JSON 对象，字段为 `host`（IPv4 地址）、`cert`（固定信任的 PEM 证书）和 `hmac`（同一十六进制密钥）。轮换证书或 HMAC 时在无发布任务的时段同步更新两端。发布不需要服务器登录权限。

### 故障处理

日志中的 `Relay PUT 200` 分别列出取回和上传耗时。未配置 Secret 或签名依赖准备失败时使用原有直接上传工具。若 API 在建立连接前不可达，可从 runner 直接发送同一笔签名 PUT。证书校验或认证失败时检查两端配置。发送请求后若响应丢失，先回读核对，无法确认时保留回执并停止，不自动重复上传。修复后单独重跑 `mirror`。

## 更新 Quicker V2 动作

需要固定证据时，执行 `pwsh ./release-cliphost-rust.ps1 plan -SourceRef rust-v<版本>`。默认计划只覆盖应用发布。`-Scope dependencies` 核对依赖，`-Scope actions` 从同级 Quicker 工作区读取唯一动作登记。计划与回执默认位于仓库的 `.tmp/`。

### 将宿主依赖交给 Quicker Next

**从官方发布获取清单**。在匹配版本的标签上手动运行 **Rust Windows Release**，勾选 `publish` 和 `publish_quicker`，关闭 `draft`。官方依赖分发和 GitHub Release 发布均成功后，从同一次 Actions 运行下载 `rust-windows-next-<版本>-attempt-<次数>`（保留 14 天）。解压后按所选架构得到 `clip-x64.json`、`clip-arm64.json` 中的一份或两份。推送标签、构建演练、草稿、仅上传镜像、跳过官方分发或发布失败时都不会生成这个附件。

独立的 `next-package` 任务会核对每个架构的冻结依赖和官方回读记录，要求包名、版本、架构与 ZIP 摘要一致。官方首次上传和已经存在且内容相同的包都可使用。任何一个架构验证失败都会阻止整个附件上传。若仅此任务失败，可在原始附件保留期内单独重跑该任务，它会沿用成功分发时的回执，无需重发依赖。

**在 Next 中预览**。在网页「发布动作 → 从依赖清单更新」中选择解压后的 JSON。也可在 Next 仓库中使用网页导出的 Clip 动作配置 `targets.json` 和本次审核过的更新日志。单架构只传对应的一个 `--package`。

```powershell
node cli.mjs update-manifest targets.json --package clip-x64.json --package clip-arm64.json --notes public-notes.md --out update.json
```

附件只包含 `clip` 数组中的包标识和版本字段，不含回执、下载链接、本机路径或账号信息。请核对动作目标、公共子程序影响范围和更新日志，再单独确认保存和发布。发布工作流不会修改账号动作。

**从本地冻结包导出**。已有 `rust-windows-dependency-x64` 或 `rust-windows-dependency-arm64` 时，指定含 `publication.json` 的目录即可。每个架构单独导出，输出文件不能已存在。

```powershell
pwsh ./host/scripts/Export-NextPackage.ps1 -PublicationDirectory .tmp/dependencies/rust-windows-dependency-x64 -NextPackageOut .tmp/clip-x64.json
```

脚本按发布记录核对 ZIP 和 `version.json` 的 SHA-256、宿主构建信息、文件清单及启动器兼容版本。上面的本地命令只校验冻结文件，请另行确认构建来源和线上依赖可用性。运行 `pwsh ./host/scripts/Test-NextPackage.ps1` 可离线验证两个架构的本地导出和官方回执检查。

### Quicker Next 的 V2 专用工具

下面的 Next 工具可预览或写回账号。其 `publish` 仅提交原生 V2 制品，不能用于上述兼容发布。常规动作发布使用[从 Quicker V2 发布兼容动作](#从-quicker-v2-发布兼容动作)。

在本机启动支持 `clipHost.upgradeOnly` 的 Quicker Next 发布服务，通过凭据管理器将账号访问令牌注入当前进程的 `QUICKER_ACCOUNT_TOKEN`。`npm start` 默认在 `http://127.0.0.1:5088` 提供服务。也可用 `node cli.mjs serve --api-only` 启动独立接口，调用端设置 `$env:QUICKER_NEXT_SERVER = 'http://127.0.0.1:5089'`。无需运行 Quicker.exe。旧服务若不认识该字段，请先更新并重启服务。

动作登记默认沿用 `actionId`、`sharedActionId`。如果 V2 对应其他条目，可在生成计划前为相应动作填写 `v2ActionId`、`v2SharedActionId`。计划生成后不会再跟随登记表变化。

```powershell
# $tag 为已发布宿主的标签，已有 full 或 actions 计划时直接复用它的 planPath
$plan = pwsh ./release-cliphost-rust.ps1 plan -Scope actions -SourceRef $tag | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$plan.planPath) { throw '创建发布计划失败' }
$preview = pwsh ./release-cliphost-rust.ps1 update-actions-v2 -PlanPath $plan.planPath | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$preview.plan) { throw '预览失败，停止写入' }
$preview.actions
$preview.items
# 已核对宿主包、启动器可用性和更新日志后执行。仅写回账号可把 publish 改成 apply
pwsh ./release-cliphost-rust.ps1 update-actions-v2 -PlanPath $plan.planPath -ActionMode publish -ExpectedPlan $preview.plan
if ($LASTEXITCODE -ne 0) { throw '发布未确认，请检查本次处理记录和远端状态' }
```

默认只预览。写入前检查发布标签仍指向计划提交，并重新预览，核对 `-ExpectedPlan`。显式传空值会报错。首次发布或没有 `pendingShare` 的续发仍可省略此参数，脚本将自动使用本次预览的摘要。人工发布建议始终传入审核过的摘要。

先 `apply` 再 `publish` 时，请在写回后重新预览。发布前会核对上次写回的整批账号修订和每个动作的子程序引用。若修订或引用已变，或预览仍有待写回的改动，脚本就会停止。旧版 `apply` 回执缺少依赖记录，请核对远端后另建计划。

CeaCore_Run、ClipHost 是公共子程序，其他引用它们的账号动作也会使用新宿主。脚本只升级或保留 `rust_version`。子程序已有更高版本、启动器版本过低或入口调用参数不符时会停止。发布使用冻结的公开说明，保留已有分享的展示信息与可见范围。

账号保存与两次分享分别提交。脚本在提交前先把 `unconfirmed` 写入计划旁的 `checks/v2-apply` 或 `checks/v2-publish`，同一计划目录不能同时写入。中断后先用 `status` 核对记录，并检查远端账号和分享。只有最新一次写入留下 `interrupted` 回执时，才可按以下流程续发。若有 `pendingShare`，先确认该分享尚未成功，再用 `-ResumeFrom` 只读预览，续发必须传入本次审核的 `-ExpectedPlan`。若再次中断，待发正文摘要须与上次一致，否则结果记为 `unconfirmed`。

```powershell
$status = pwsh ./release-cliphost-rust.ps1 status -PlanPath $plan.planPath | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$status.checks) { throw '未能读取发布记录' }
$receipt = $status.checks | Where-Object { $_.kind -eq 'v2-publish' -and $_.status -eq 'interrupted' }
if (!$receipt) { throw '没有可用的续发回执' }
$retry = @('update-actions-v2', '-PlanPath', $plan.planPath, '-ResumeFrom', $receipt.receipt)
$review = pwsh ./release-cliphost-rust.ps1 @retry | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$review.plan) { throw '请核对远端修订号和动作依赖' }
$review.actions
pwsh ./release-cliphost-rust.ps1 @retry -ActionMode publish -ExpectedPlan $review.plan
if ($LASTEXITCODE -ne 0) { throw '续发未确认，请重新核对本次记录和远端状态' }
```

新版处理记录（`schemaVersion: 2`）保留整批账号动作、引用的公共子程序及其修订号。续发时先只读复核已完成项和待发项的账号修订、依赖关系及分享修订，另核对待发项的元数据版本和正文摘要。发现变化就停止。提交时只发送剩余条目，按顺序核对分享 ID 和高于预览值的修订号，成功回执保留整批修订。旧版记录仍可通过 `status` 查看。旧中断记录缺少整批修订，须按下述方式人工核对后重新建计划。

若最新记录仍为 `unconfirmed`，请求可能还在执行，也可能已成功但丢失回执。脚本不会自动重试，也不会使用更早的中断记录。请先确认原进程已结束并逐项核查远端结果。若确有未完成的动作，保留原记录，另选新的 `-OutputDirectory`，用 `-ActionKeys` 限定未完成项并重新审核。不同计划目录之间不共享提交状态。V2 回执不替代 `verify-actions` 的证据，也不表示依赖分发、安装和运行验证已完成。
