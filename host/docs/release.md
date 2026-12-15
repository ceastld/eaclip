# Rust / GPUI 发布

Rust 源码、用户文档和发布说明在 eaclip 同一仓库评审。修改版本时，更新 `host/Cargo.toml` 和 `host/Cargo.lock`，并将面向用户的版本说明提交到 `release-notes/rust-v<版本>.md`。维护 [用户更新记录](../../docs/CHANGELOG.md) 时链接到相应 Release 及版本说明。

1. 验证 x64 及本次相关变更，选择 eaclip 的发布提交并创建匹配 Cargo 版本的 `rust-v<版本>` 标签。
2. 从该标签运行 [Rust Windows Release](https://github.com/ceastld/eaclip/actions/workflows/rust-release.yml)。推送标签默认构建，正式发布使用 `workflow_dispatch` 及 `publish=true`。默认 x64。发布 job 使用同仓的 GitHub Actions 令牌，Quicker、Bitiful 和更新 API 按各自配置读取凭据。
3. 检查对应标签 SHA、构建产物、扫描结果和分发验证回执。常规发行按所选范围上传 GitHub、Quicker 官方依赖与 Bitiful，随后更新两项 Quicker n10 动作。相同版本的恢复复用已验证产物。

只通过软件更新渠道发布时，设置 `publish=true`、`draft=false`、`publish_quicker=false` 和 `mirror_host_dependencies=false`。保留 `upload_bitiful=true` 可镜像 GitHub 安装包和便携包，同时保持 Quicker 官方依赖、镜像依赖版本与动作不变。更新清单面向使用常规更新源的客户端，安装需用户确认。

推送标签后可立即从同一标签手动发起正式发布。自动任务在申请 Windows runner 前检查队列，若同一标签、同一 SHA 已有手动任务排队，就让手动任务完成构建。若自动构建已经开始，后来的手动任务仍要等待。自动构建本身不会发布。

## 并行验证与缓存

每种架构的回归测试和 Release 构建使用独立的 Windows runner，并按 `host/rust-toolchain.toml` 固定编译器。构建后独立扫描原始文件。所有选定架构的回归、构建及扫描都通过后才允许分发和发布。测试日志与打包日志分别保存在带有 `test-logs` 和 `logs` 的附件中。

主分支的依赖、工具链或缓存配置变化时，[Warm Windows Release dependencies](../../.github/workflows/rust-release-cache.yml) 预热 x64 Release 依赖。也可在 `main` 手动运行。发布标签只读取缓存，缺失时正常编译。预热任务不打包、不分发，不替代正式标签构建。

## 确认用户可更新

GitHub Release 发布后，通知任务读取对应 x64 ZIP 的摘要和大小，通知 `app-updates` 并回读公开版本清单。清单须与该版本的 ZIP 摘要、大小和下载地址相符，迟到的通知允许线上已有更高版本。只有发布端短时等待清单生效，客户端检查频率不变。若通知任务超时，先检查更新服务的运行记录，恢复后只重跑通知任务，保留已发布的文件。

GitHub Release 为每个所选架构提供便携 ZIP、构建信息与便携校验文件，以及 `eaclip-<版本>-windows-<架构>-setup.exe` 和对应的 `-setup.sha256`。Windows runner 使用 Inno Setup 6 把已验证的便携载荷编入安装包。Defender 扫描安装 EXE 和两种 ZIP，发布 job 校验安装包摘要，上传后下载复核。

公开发布默认启用 `upload_bitiful`。在 eaclip 的 Actions Secrets 配置 `BITIFUL_ACCESS_KEY`、`BITIFUL_SECRET_KEY`、`BITIFUL_BUCKET_NAME`。CI 先上传和回读便携及安装附件，再分发宿主依赖 ZIP 和推进其 Bitiful 版本指针。镜像附件位于 `eaclip/rust-v<版本>/`。更新 API 对照已发布 GitHub Release 的摘要验证 Bitiful ZIP 和校验文件，验证通过后将 Bitiful 作为软件内更新首选，GitHub 作为后备。

补传已发布版本时，从对应 Actions run 取回原资产、依赖回执和 Defender 记录。核验标签 SHA 与摘要后，使用 `Publish-GitHubAssetsToBitiful.ps1` 上传原附件，有原始安装附件时传入 `-IncludeInstallers`。使用 `Import-PreparedPublication.ps1` 校验并重定位宿主依赖，再通过 `Publish-Dependency.ps1 -UploadPrepared -OssOnly` 补传 Bitiful。镜像回读通过后可从 eaclip 手动运行 **Notify update API**，输入原 Release 标签以刷新更新源。

维护者可从 eaclip 根执行 `pwsh ./release-cliphost-rust.ps1 plan -Scope full -SourceRef rust-v<版本>`，固定源码、版本说明、发布范围和兼容入口版本。包含 Quicker 动作的计划从同级 Quicker 工作区读取动作登记。只核对依赖可使用 `-Scope dependencies`。计划与回执默认位于仓库的 `.tmp/`。

### 更新 Quicker V2 动作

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
