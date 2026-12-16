# Rust / GPUI 发布

Rust 源码、用户文档和发布说明在 eaclip 同一仓库评审。修改版本时，更新 `host/Cargo.toml` 和 `host/Cargo.lock`，并将面向用户的版本说明提交到 `release-notes/rust-v<版本>.md`。维护 [用户更新记录](../../docs/CHANGELOG.md) 时链接到相应 Release 及版本说明。

## 自动发布 Windows x64 软件包

1. 一次推送或合并包含递增的三段数字版本、锁文件和对应的发布说明。Rust Workspace Check 对比整次推送前后的版本，检查说明标题和正文。PR 只校验，合入 `main` 后才登记发布请求。
2. CI 通过且提交仍是 `main` 最新提交后，[Auto Release](../../.github/workflows/auto-release.yml) 自动创建 `rust-v<版本>` 并从该标签启动一次 [Rust Windows Release](https://github.com/ceastld/eaclip/actions/workflows/rust-release.yml)。无需另推标签或再手动运行。分发和公开前会复核远端标签提交。
3. 自动发布仅面向软件更新渠道。x64 安装包和便携包在 GitHub 发布并下载复核后，更新通知和 Bitiful 镜像并行执行。Quicker 官方依赖、镜像依赖和账号动作保持不变。分别确认检查、自动打标签和发布任务的结果，核对扫描和分发回执。

## 暂缓、恢复和其他渠道

需要暂缓、生成草稿、选择其他架构或同步发布 Quicker 依赖时，在推送的最后一条提交信息中加入 `[skip release]`（PR 合并时写入合并提交）。确认目标提交已通过检查，手动创建匹配的标签并从该标签运行正式发布。若 CI 失败后另推了修复提交或主分支已前进，也可按此方式发布选定的已验证提交。

自动流程不会移动或重复发布已有标签。若已建标签但调度失败，先核对标签提交、任务队列、草稿与远端分发状态。尚未开始分发时，可用以下命令恢复同样的软件更新渠道，替换其中的版本号。已开始分发的运行应保留原始产物和回执，只重跑失败的分发或发布任务。

```powershell
gh workflow run rust-release.yml --ref rust-vX.Y.Z -f publish=true -f architectures=x64 -f draft=false -f upload_bitiful=true -f mirror_host_dependencies=false -f publish_quicker=false
```

只通过软件更新渠道发布时，设置 `publish=true`、`draft=false`、`publish_quicker=false` 和 `mirror_host_dependencies=false`。保留 `upload_bitiful=true` 可镜像 GitHub 安装包和便携包，同时保持 Quicker 官方依赖、镜像依赖版本与动作不变。更新清单面向使用常规更新源的客户端，安装需用户确认。

手动推送标签默认只构建。可以立即从同一标签发起正式发布。标签构建在申请 Windows runner 前检查队列，若同一标签、同一 SHA 已有手动任务排队，就让手动任务完成构建。若标签构建已经开始，后来的手动任务仍要等待。

## 并行验证与缓存

每种架构的回归测试和 Release 构建使用独立的 Windows runner，并按 `host/rust-toolchain.toml` 固定编译器。构建后独立扫描原始文件。所有选定架构的回归、构建及扫描都通过后才允许分发和发布。测试日志与打包日志分别保存在带有 `test-logs` 和 `logs` 的附件中。

主分支的依赖、工具链或缓存配置变化时，[Warm Windows Release dependencies](../../.github/workflows/rust-release-cache.yml) 预热 x64 Release 依赖。也可在 `main` 手动运行。发布标签只读取缓存，缺失时正常编译。预热任务不打包、不分发，不替代正式标签构建。

## 确认用户可更新

常规 x64 软件发布在 GitHub 附件复核通过后启动以下任务。

- `notify-update-api` 通知 `app-updates` 并回读公开版本清单。ZIP 摘要、大小和下载地址匹配后即可确认客户端能检查到更新。镜像未就绪时先使用 GitHub，客户端检查频率不变。
- `mirror` 核对标签提交、原始构建附件和公开 Release 的摘要。安装包与便携包并行上传，各自回读校验后再上传对应校验文件。镜像失败时已公开的 GitHub 下载仍可使用，发布工作流会报告失败。
- 两者成功后，`refresh-mirror` 检查清单，仍在使用 GitHub 时再通知一次，并确认 ZIP 和校验文件地址都已切换到 Bitiful。清单已指向校验通过的镜像或已验证的更高版本时跳过重复通知。

若镜像失败，核对回执后在原运行中单独重跑 `mirror`，沿用同一次构建的附件。已存在且一致的文件会跳过，内容冲突时停止写入。若通知超时，先检查更新服务运行记录，恢复后只重跑失败的通知任务。保留已发布文件和原始构建，避免重跑整个工作流。

GitHub Release 为每个所选架构提供便携 ZIP、构建信息与便携校验文件，以及 `eaclip-<版本>-windows-<架构>-setup.exe` 和对应的 `-setup.sha256`。Windows runner 使用 Inno Setup 6 把已验证的便携载荷编入安装包。Defender 扫描安装 EXE 和两种 ZIP，发布 job 校验安装包摘要，上传后下载复核。

公开发布默认启用 `upload_bitiful`。在 eaclip 的 Actions Secrets 配置 `BITIFUL_ACCESS_KEY`、`BITIFUL_SECRET_KEY`、`BITIFUL_BUCKET_NAME`。选择其他架构或同时分发 Quicker 依赖时仍先完成所选分发，再公开 GitHub Release。启用宿主依赖镜像时，先上传和回读便携及安装附件，再分发宿主依赖 ZIP 和推进其 Bitiful 版本指针。镜像附件位于 `eaclip/rust-v<版本>/`。更新 API 对照已发布 GitHub Release 的摘要验证 Bitiful ZIP 和校验文件，验证通过后将 Bitiful 作为软件内更新首选，GitHub 作为后备。

手动补传已发布版本时，从对应 Actions run 取回原资产、相关回执和 Defender 记录。核验标签 SHA 与摘要后，使用 `Publish-GitHubAssetsToBitiful.ps1` 上传原附件，有原始安装附件时传入 `-IncludeInstallers`。仅在需要补传宿主依赖时，使用 `Import-PreparedPublication.ps1` 校验并重定位宿主依赖，再通过 `Publish-Dependency.ps1 -UploadPrepared -OssOnly` 补传 Bitiful。镜像回读通过后可从 eaclip 主分支手动运行 **Notify update API**，输入原 Release 标签并勾选 `prefer_mirror` 以刷新和验证镜像地址。

维护者可从 eaclip 根执行 `pwsh ./release-cliphost-rust.ps1 plan -Scope full -SourceRef rust-v<版本>`，固定源码、版本说明、发布范围和兼容入口版本。包含 Quicker 动作的计划从同级 Quicker 工作区读取动作登记。只核对依赖可使用 `-Scope dependencies`。计划与回执默认位于仓库的 `.tmp/`。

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

在本机启动 Quicker Next 的 `npm start`，通过凭据管理器将账号访问令牌注入当前进程的 `QUICKER_ACCOUNT_TOKEN`。服务默认位于 `http://127.0.0.1:5088`。也可用 `node cli.mjs serve --api-only` 启动独立接口，调用端设置 `$env:QUICKER_NEXT_SERVER = 'http://127.0.0.1:5089'`。无需运行 Quicker.exe。

动作登记默认沿用 `actionId`、`sharedActionId`。如果 V2 对应其他条目，可在生成计划前为相应动作填写 `v2ActionId`、`v2SharedActionId`。计划生成后不会再跟随登记表变化。

```powershell
# $tag 为已发布宿主的标签，已有 full 或 actions 计划时直接复用它的 planPath
$plan = pwsh ./release-cliphost-rust.ps1 plan -Scope actions -SourceRef $tag | ConvertFrom-Json
$preview = pwsh ./release-cliphost-rust.ps1 update-actions-v2 -PlanPath $plan.planPath | ConvertFrom-Json
$preview.actions
$preview.items
# 已核对宿主包、启动器可用性和更新日志后执行。仅写回账号可把 publish 改成 apply
pwsh ./release-cliphost-rust.ps1 update-actions-v2 -PlanPath $plan.planPath -ActionMode publish -ExpectedPlan $preview.plan
```

默认只预览。写入前检查发布标签仍指向计划提交。两个入口共用的 CeaCore_Run、ClipHost 只写回一次，其他引用它们的账号动作也会使用新宿主。只更新 `rust_version`，启动器低于最低版本或入口调用参数不符时停止。发布使用冻结的公开说明，保留已有分享的展示信息与可见范围。成功回执保存在计划旁的 `checks/v2-apply` 或 `checks/v2-publish`，可用 `status` 查看。

账号保存与两次分享分别提交。中断后先核对账号和已有分享。若错误提示中给出 `-ResumeFrom` 路径，可按下面的流程继续。脚本从原计划读取更新日志，只提交未完成的分享，先前的成功回执会合并保留。没有收到完整响应或账号保存结果未确认时，不能直接续发。

```powershell
$status = pwsh ./release-cliphost-rust.ps1 status -PlanPath $plan.planPath | ConvertFrom-Json
$receipt = $status.checks | Where-Object { $_.kind -eq 'v2-publish' -and $_.status -eq 'interrupted' }
if (!$receipt) { throw '没有可用的续发回执' }
$retry = @('update-actions-v2', '-PlanPath', $plan.planPath, '-ResumeFrom', $receipt.receipt)
$review = pwsh ./release-cliphost-rust.ps1 @retry | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or !$review.plan) { throw '请核对远端修订号和动作依赖' }
$review.actions
pwsh ./release-cliphost-rust.ps1 @retry -ActionMode publish -ExpectedPlan $review.plan
```

动作、公共子程序或分享已经变化时，续发会停止。若服务实际已完成提交但回执丢失，先核对当前分享，避免重复创建版本。V2 回执不替代 `verify-actions` 的证据，也不表示依赖分发、安装和运行验证已完成。
