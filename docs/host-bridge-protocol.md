# Host Bridge 协议

Host Bridge 使用 JSON 信封和方法名路由，支持宿主主动推送。

## 传输层

> **HTTP 镜像（`httpMirror` 列）** 仅作文档对照；SPA 与 Dev 浏览器应使用 Bridge。ClipHost 仅保留二进制流、health、UI picker 等 HTTP 端点。

| 环境 | Web → Host | Host → Web |
|------|------------|------------|
| **生产 WebView2** | `window.chrome.webview.postMessage(object)` | `CoreWebView2.PostWebMessageAsJson`（对齐 Quicker Headless） |
| **Dev 浏览器** | `POST /api/rpc`（回环 HTTP，Vite 同源代理） | `GET /api/events` (SSE) |
| **Quicker 插件** | 自有长度前缀命名管道协议（非本协议，见 `PipeRpcConnection`） | — |

前端入口：`frontend/src/bridge/hostClient.ts` → `callHost(method, params)`。

Rust 路由与契约位于 [cliphost-bridge](../host/crates/cliphost-bridge/src/)。

## 消息信封

### Web → Host (`HostRequest`)

```json
{
  "id": "uuid-or-nanoid",
  "method": "clip.items.search",
  "params": { }
}
```

| 字段 | 类型 | 说明 |
|------|------|------|
| `id` | string | 必填，关联响应 |
| `method` | string | 必填，见 Method 注册表 |
| `params` | object? | 可选，method 相关 |

### Host → Web 响应 (`HostResponse`)

```json
{
  "id": "same-as-request",
  "ok": true,
  "result": { }
}
```

```json
{
  "id": "same-as-request",
  "ok": false,
  "error": { "code": "NOT_FOUND", "message": "Item not found." }
}
```

### Host → Web 推送 (`HostPushEnvelope`)

```json
{
  "type": "event",
  "eventName": "clip.items.changed",
  "data": { }
}
```

> ocr-studio 使用字段 `event` + `payload`；ClipHost 使用 `eventName` + `data`。前端 `hostEvents.ts` 仅识别 ClipHost 形状。

## 错误码 (`HostBridgeErrorCodes`)

| Code | HTTP 类比 | 说明 |
|------|-----------|------|
| `BAD_REQUEST` | 400 | 缺少 id/method 或 JSON 无效 |
| `NOT_FOUND` | 404 | 资源不存在 |
| `NOT_SUPPORTED` | 501 | 未知 method |
| `INTERNAL_ERROR` | 500 | 未处理异常 |
| `RPC_UNAVAILABLE` | — | 前端：Bridge 不可用（Dev 需启动 ClipHost RPC） |

## Method 命名规范

```
{domain}.{resource}.{action}
```

域前缀：

| 前缀 | 说明 |
|------|------|
| `host.*` | 宿主元数据（ping、config shell） |
| `clip.*` | 剪贴板列表与窗口 |
| `favor.*` | 收藏（计划） |
| `settings.*` | 设置（计划） |
| `panel.*` | 超级面板 Host（计划） |

完整常量（**IDL 生成，勿手改**）：

- `tools/host-bridge/host-bridge.idl.yaml` — 单一事实来源
- `pwsh tools/host-bridge/codegen.ps1` — 生成 Rust / TypeScript 常量及协议表
- `host/crates/cliphost-bridge/src/methods.rs`
- `frontend/src/bridge/methods.ts`

## Method 注册表（当前实现）

<!-- HOST_BRIDGE_METHODS:BEGIN -->

| Method | 说明 | HTTP 镜像（历史 REST，迁移完成后可弃用） |
|--------|------|------------------------------------------|
| `host.ping` | 连通性检测 | — |
| `clip.webSession.create` | 创建剪贴板列表 Web 会话 | `POST /api/clip/web-sessions` |
| `clip.webSession.delete` | 释放 Web 会话 | `DELETE /api/clip/web-sessions/{sessionId}` |
| `clip.items.search` | 分页搜索剪贴板项 | `POST /api/clip/items/search` |
| `clip.items.paste` | 粘贴单项到目标 | `POST /api/clip/items/{id}/paste` |
| `clip.items.paste.batch` | 批量粘贴 | `POST /api/clip/items/paste` |
| `clip.items.paste.plainText` | 以纯文本粘贴多项 | `POST /api/clip/items/paste/plain-text` |
| `clip.items.paste.standardText` | 以标准文本粘贴多项 | `POST /api/clip/items/paste/standard-text` |
| `clip.items.pin.toggle` | 切换置顶 | `POST /api/clip/items/{id}/pin/toggle` |
| `clip.items.delete` | 删除单项 | `DELETE /api/clip/items/{id}` |
| `clip.items.clear.all` | 清空全部（延迟提交，可撤销） | `DELETE /api/clip/items/all` |
| `clip.items.clear.nonTop` | 清空非置顶（延迟提交，可撤销） | `DELETE /api/clip/items/non-top` |
| `clip.items.clear.cancel` | 撤销待执行的剪贴板清空 | `POST /api/clip/items/clear/cancel` |
| `clip.items.clear.pending.get` | 查询待执行的剪贴板清空 | `GET /api/clip/items/clear/pending` |
| `clip.items.copy` | 复制到系统剪贴板 | `POST /api/clip/items/copy` |
| `clip.items.detail.get` | 剪贴板项详情 | `GET /api/clip/items/{id}/detail` |
| `clip.items.getByIds` | 按 id 批量取列表行 DTO（SourceCache 补齐） | `POST /api/clip/items/get-by-ids` |
| `clip.items.patch` | 更新剪贴板项 | `PATCH /api/clip/items/{id}` |
| `clip.items.files.list` | 剪贴板项文件列表 | `GET /api/clip/items/{id}/files` |
| `clip.items.addText` | 添加文本剪贴项 | `POST /api/clip/items/add-text` |
| `clip.items.pinOverlay` | Snipaste/PixPin 钉图 | `POST /api/clip/items/pin-overlay` |
| `clip.items.copyGif` | 复制 GIF | `POST /api/clip/items/{id}/copy-gif` |
| `clip.items.splitLines` | 按行拆分 | `POST /api/clip/items/{id}/split-lines` |
| `clip.items.splitFiles` | 按文件拆分 | `POST /api/clip/items/{id}/split-files` |
| `clip.items.reveal` | 资源管理器定位 | `POST /api/clip/items/{id}/reveal` |
| `clip.items.openPath` | 打开剪贴项内路径 | `POST /api/clip/items/{id}/open-path` |
| `clip.shell.openPath` | Shell 打开本地路径 | `POST /api/clip/shell/open-path` |
| `clip.shell.revealPath` | Shell 在资源管理器中定位本地路径 | `POST /api/clip/shell/reveal-path` |
| `clip.shell.openUri` | Shell 打开 URI | `POST /api/clip/shell/open-uri` |
| `clip.pathExistence.get` | 检查本地路径是否存在 | `GET /api/clip/path-existence` |
| `clip.items.distinct` | 去重剪贴项 | `POST /api/clip/items/distinct` |
| `clip.config.get` | 读取剪贴板 UI 配置 | `GET /api/clip/config` |
| `clip.filterView.get` | 读取分类标签与高级筛选视图 | `GET /api/clip/filter-view` |
| `clip.pinOverlay.status.get` | Snipaste/PixPin 可用状态 | `GET /api/clip/pin-overlay/status` |
| `clip.sourceProcesses.list` | 来源进程列表 | `GET /api/clip/source-processes` |
| `clip.processFilterPresets.get` | 读取共享进程筛选预设及修订（仅 Rust） | `GET /api/clip/process-filter-presets` |
| `clip.processFilterPresets.save` | 按修订保存共享进程筛选预设（仅 Rust） | `PUT /api/clip/process-filter-presets` |
| `clip.processFilterPresets.import` | 合并已读取的旧 WebView 进程筛选预设并保留恢复源（仅 Rust） | `POST /api/clip/process-filter-presets/import` |
| `clip.window.hide` | 隐藏剪贴板窗口 | `POST /api/clip/window/hide` |
| `clip.fifo.preview` | 预览先进先出连续粘贴队列 | `POST /api/clip/fifo/preview` |
| `clip.fifo.arm` | 武装先进先出连续粘贴队列 | `POST /api/clip/fifo/arm` |
| `clip.fifo.cancel` | 取消先进先出连续粘贴 | `POST /api/clip/fifo/cancel` |
| `clip.fifo.status` | 查询先进先出连续粘贴状态 | `GET /api/clip/fifo/status` |
| `clip.items.favorite` | 将剪贴板项加入收藏 | `POST /api/clip/items/{id}/favorite` |
| `favor.search` | 搜索收藏项 | `POST /api/clip/favorites/search` |
| `favor.tree.get` | 收藏树（Rust 追加只读 orderedRootItems / childrenById） | `GET /api/clip/favorites/tree` |
| `favor.item.get` | 收藏项详情 | `GET /api/clip/favorites/{id}` |
| `favor.item.getByIds` | 按 id 批量取收藏列表行（SourceCache 补齐） | `POST /api/clip/favorites/get-by-ids` |
| `favor.item.copy` | 复制收藏到剪贴板 | `POST /api/clip/favorites/{id}/copy` |
| `favor.item.paste` | 粘贴收藏项 | `POST /api/clip/favorites/{id}/paste` |
| `favor.item.delete` | 删除收藏项 | `DELETE /api/clip/favorites/{id}` |
| `favor.item.update` | 更新收藏项（Rust 支持文件夹标题，保留目录结构） | `PATCH /api/clip/favorites/{id}` |
| `favor.folder.create` | 新建收藏文件夹 | `POST /api/clip/favorites/folders` |
| `favor.paths.add` | 添加路径到收藏 | `POST /api/clip/favorites/add-paths` |
| `favor.textItems.add` | 添加文本项到收藏 | `POST /api/clip/favorites/add-text-items` |
| `favor.link.add` | 从浏览器标签页添加链接 | `POST /api/clip/favorites/add-link` |
| `favor.clipboardPasteOptions.get` | 从剪贴板添加收藏的选项 | `GET /api/clip/favorites/clipboard-paste-options` |
| `favor.fromClipboard.add` | 从系统剪贴板添加到收藏 | `POST /api/clip/favorites/add-from-clipboard` |
| `favor.batchDelete` | 批量删除收藏 | `POST /api/clip/favorites/batch-delete` |
| `favor.addText` | 收藏工作流添加文本剪贴 | `POST /api/clip/favorites/add-text` |
| `settings.catalog.get` | 设置页配置目录 | `GET /api/clip/configs` |
| `settings.form.get` | 读取设置表单 | `GET /api/clip/configs/{configId}/form` |
| `settings.form.update` | 保存设置表单 | `PUT /api/clip/configs/{configId}/form` |
| `settings.processOptions.search` | 设置页进程筛选选项 | `GET /api/settings/process-options` |
| `clip.config.update` | 更新剪贴板快捷配置 | `PUT /api/clip/config` |
| `clip.filters.get` | 剪贴板分类标签列表 | `GET /api/clip/filters` |
| `panel.catalog.get` | 超级面板目录 | `GET /api/panel/catalog` |
| `panel.layout.get` | 面板布局 | `GET /api/panel/layout` |
| `panel.page.get` | 面板页数据 | `GET /api/panel` |
| `panel.item.invoke` | 执行面板项 | `POST /api/panel/items/{itemId}/invoke` |
| `panel.reorder` | 重排面板子项 | `POST /api/panel/reorder` |
| `panel.move` | 移动面板子项到另一收藏夹 | `POST /api/panel/move` |
| `panel.show` | 显示面板 Host 窗 | `POST /api/panel/show` |
| `panel.contextMenu` | 显示面板上下文菜单 | `POST /api/panel/context-menu` |
| `favor.cloudSync.status.get` | 收藏云同步状态 | `GET /api/clip/cloud-sync/favor/status` |
| `favor.cloudSync.progress.get` | 云同步进度 | `GET /api/clip/cloud-sync/favor/progress` |
| `favor.cloudSync.logs.get` | 云同步日志 | `GET /api/clip/cloud-sync/favor/logs` |
| `favor.cloudSync.run` | 手动云同步 | `POST /api/clip/cloud-sync/favor/sync` |
| `favor.cloudSync.cleanup` | 云同步清理 | `POST /api/clip/cloud-sync/favor/cleanup` |
| `favor.cloudSync.purge` | 清空云端收藏同步数据 | `POST /api/clip/cloud-sync/favor/purge-cloud` |
| `clip.ui.pickFolder` | 系统文件夹选择对话框 | `POST /api/clip/ui/pick-folder` |
| `clip.ui.pickFiles` | 系统文件多选对话框 | `POST /api/clip/ui/pick-files` |
| `clip.ui.pickDirectories` | 系统文件夹多选对话框 | `POST /api/clip/ui/pick-directories` |
| `favor.collectDraft.get` | 读取收藏草稿（collect 流程） | `GET /api/clip/collect/drafts/{draftId}` |
| `favor.collectDraft.commit` | 提交收藏草稿 | `POST /api/clip/collect/drafts/{draftId}/commit` |
| `favor.collectDraft.discard` | 丢弃收藏草稿 | `DELETE /api/clip/collect/drafts/{draftId}` |
| `quicker.steps.summary.get` | 解析 Quicker 步骤剪贴板 JSON 的摘要 | `POST /api/quicker/steps/summary` |
| `quicker.steps.presentation.get` | 解析 Quicker 步骤剪贴板 JSON 的结构化展示 | `POST /api/quicker/steps/presentation` |
| `quicker.action.metadata.batch.get` | 批量解析 Quicker 动作元数据 | `POST /api/quicker/action-metadata/batch` |
| `textAction.list.get` | 文本操作列表 | `GET /api/clip/text-actions` |
| `textAction.item.upsert` | 新建或更新文本操作 | `PUT /api/clip/text-actions/{id}` |
| `textAction.item.delete` | 删除文本操作 | `DELETE /api/clip/text-actions/{id}` |
| `mobileSync.status.get` | 读取 Rust 手机剪贴板同步状态（仅 Rust） | `GET /api/clip/mobile-sync` |
| `mobileSync.config.update` | 更新 Rust 手机剪贴板同步开关与方向（仅 Rust） | `POST /api/clip/mobile-sync` |
| `mobileSync.invitation.get` | 获取手机配对连接信息（仅 Rust） | `GET /api/clip/mobile-sync/invitation` |
| `mobileSync.client.forget` | 撤销手机同步客户端凭据（仅 Rust） | `DELETE /api/clip/mobile-sync/clients/{deviceId}` |
| `deviceSync.status.get` | 读取 Windows 局域网剪贴板同步总开关、全局文本图片选项与设备状态（仅 Rust） | — |
| `deviceSync.config.update` | 配置 Windows 局域网剪贴板同步总开关及全局文本图片选项（仅 Rust） | — |
| `lan.status.get` | 读取局域网互传状态与本机身份 | — |
| `lan.config.update` | 更新并应用局域网互传配置；Rust 的 receivedFilesToHistory 控制收到文件后加入剪贴板列表；deviceKindOverride 设置本机图标，peerDeviceKindOverrides 按设备 ID 局部更新已配对设备的图标覆盖，auto 恢复自动识别 | — |
| `lan.pairingCode.refresh` | 刷新本机配对码 | — |
| `lan.peers.list` | 列出已发现及已配对设备 | — |
| `lan.peers.discover` | 主动扫描局域网设备 | — |
| `lan.peer.pair` | 使用配对码建立双向信任 | — |
| `lan.peer.forget` | 解除设备配对 | — |
| `lan.conversations.list` | 列出所有设备群聊和设备私聊 | — |
| `lan.messages.list` | 读取局域网会话消息 | — |
| `lan.message.send` | 发送文本和文件消息 | — |
| `lan.clipItems.send` | 将剪贴板条目发送到局域网会话 | — |
| `lan.message.retry` | 重试失败的消息投递 | — |
| `lan.message.cancel` | 取消消息投递 | — |
| `lan.conversation.read` | 将会话标记为已读 | — |
| `lan.attachment.open` | 打开已接收或已暂存附件 | — |
| `lan.attachment.reveal` | 在资源管理器中定位附件 | — |

<!-- HOST_BRIDGE_METHODS:END -->

### Rust 收藏树的只读关系投影

Rust 的 `favor.tree.get` 保留原 `rootItems`（父目录为空的 ID 按 ID 排序）和 `items` 列表行形状，额外返回 `orderedRootItems` 与 `childrenById`。旧 C# 宿主可不返回这两个字段，客户端须兼容缺失字段。

- `orderedRootItems` 按已保存的 `FavorConfig.RootChildren` 顺序取有效根目录，再追加未列出的根目录及无父项目；已被子项关系引用的记录不重复冒到该根列表。计算只读，不保存派生顺序。
- `childrenById` 为每个已有 ID 提供子项 ID 数组，包括显式空数组；保留原 `Children` 顺序、共享引用、重复 ID、缺失引用及循环边。旧数据仅有 `ParentId` 的关系在原数组之后按 `SubIndex`、创建时间、ID 升序补齐，不重复追加已存在的边，也不修改记录。
- 新字段是关系快照，不包含展开、选中、滚动或布局状态。客户端按显示路径维护独立 UI 状态，在祖先路径遇到循环时停止展开；不能通过读取或渲染整理、覆盖原收藏关系。

未列出的 `/api/clip/*` 路由仍仅 HTTP；迁移时在本表追加行并在 Router 实现。

## 前端调用约定

```typescript
import { callHost } from "../bridge/hostClient";
import { HostBridgeMethods } from "../bridge/methods";

const config = await callHost<ClipConfigDto>(HostBridgeMethods.ClipConfigGet);
```

ClipHost WebView 使用 `postMessage`（对象，不是 JSON 字符串）；Tauri、强制 HTTP 和外部客户端使用同一个信封发往 `POST /api/rpc`。WebView 的原生 RPC 不依赖 loopback 端口。HTTP `28865`（`ClipHostLocalApi.DefaultPort`）还服务二进制图、health 和 Dev 浏览器；**不要**再用 `18765`（Quicker MCP）。宿主在 document-created 时注入 `__INTELLITOOLS_HOST_BOOT__`（对齐 Quicker `__QK_HOST_BOOT__`）。

### HTTP 编辑文档租约

需要持有编辑草稿的 HTTP 客户端先发送 `host.ping`，参数为 `{ "documentLease": "open" }`。ClipHost 返回 `documentId` 与 `leaseSeconds`（当前为 120 秒）。之后每个 `/api/rpc` 信封在顶层带该 `documentId`；任何成功进入宿主的请求都会续租，空闲客户端至少每 30 秒发送一次带 ID 的普通 `host.ping`。每个浏览器文档只使用自己的服务端签发 ID，不能复用另一个窗口的 ID。

```json
{ "id": "open-1", "method": "host.ping", "params": { "documentLease": "open" } }
{ "id": "edit-1", "method": "clip.webSession.create", "params": { "pendingClipId": "item-1" }, "documentId": "<open 返回的 documentId>" }
{ "id": "save-1", "method": "clip.items.patch", "params": { "id": "item-1", "expectedRevision": "<detail 返回的 revision>", "title": "新标题" }, "documentId": "<同一 documentId>" }
{ "id": "close-1", "method": "host.ping", "params": { "documentLease": "close" }, "documentId": "<同一 documentId>" }
```

客户端在展示编辑草稿前创建对应条目的 `clip.webSession.create`；正常关闭编辑器时用同一 `documentId` 调用 `clip.webSession.delete`。文档卸载时发送 `documentLease: "close"`。显式关闭或租约超时后，宿主拒绝这个 ID 的新请求，等待已进入的 RPC 和 Clip/Favor 落盘栅栏，再释放仅属于该文档的会话。关闭请求返回成功表示栅栏已通过；关闭请求丢失时由租约超时补偿。旧 ID 不会自动重新打开，客户端需重载文档并重新创建编辑会话。

版本化持久化开启时，`clip.items.patch` 和 `favor.item.update` 必须同时提供当前 `expectedRevision` 及同文档、同条目的待编辑会话；否则返回 `WRITE_CONFLICT`，不修改条目。`clip.webSession.create/delete` 也要求活动文档租约。版本化持久化关闭时，旧 HTTP 客户端可继续省略 `documentId` 和修订，沿用显式删除会话的 API；新客户端仍可使用租约协议。

## 与 ocr-studio 差异摘要

| 项 | ocr-studio | ClipHost |
|----|------------|----------|
| JSON 库 | Newtonsoft `JToken` | System.Text.Json `JsonElement` |
| 推送字段 | `event`, `payload` | `eventName`, `data` |
| Dev RPC | 有 | `ClipHostDevRpcHttpServer` |
| Method 前缀 | `capture.*`, `ocr.*` | `clip.*`, `host.*` |

新增 Host 应用应复制 ClipHost 模式并优先扩展 `HostBridgeMethods`，避免再引入第三套信封。


### 原生界面语言

分类 DTO（`clip.filters.get` / `clip.filterView.get` 与设置 `FilterItems`）沿用 `displayName`：空字符串表示按内容类型和当前界面语言自动生成名称，生成结果不写回配置；非空值为用户自定义名称，类型或语言变化不改写。Rust 默认与新建分类保存空名称，历史非空值保留，不按默认文字推断来源。`settings.form.update` 保存及重新读取必须保留该空值；兼容前端仅在显示时取类型默认名，不补写名称。请求方法和字段结构不变，无需新增 IDL 方法。

Rust 的 `clip.config.get` / `clip.config.update` 增加可选展示偏好 `uiLanguage`，wire 值为 `system`、`zh-CN`、`en`。`settings.form.get/update` 的 `global` 页使用 `UiLanguage` 字段，两入口保存同一个有效偏好并发送 `clipConfigChanged`。既有方法名、请求结构及用户数据值保持原约定；旧 C# 宿主可不返回此属性。GPUI 消费偏好并刷新原生窗口，兼容前端的 DTO 将该属性声明为可选。

Rust 原生表单另消费 `nativeSettingsChanged`，载荷仅为 `{ "configId": "menu_global" }` 这样的分类标识，不广播用户字段值。标准设置提交成功后发送此通知，文件菜单的快捷入口与设置页共用其成功提交通知；失败保存不发送。GPUI 保留已打开的表单实体，并重新读取未修改字段；正在编辑、组合输入、待保存或保存失败的字段继续保留草稿。已有 `clipConfigChanged` 和事件丢失恢复同样触发值刷新。旧前端可忽略这个通知，无新增 Bridge 方法。
