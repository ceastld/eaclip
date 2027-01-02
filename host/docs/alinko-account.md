# EaClip 的 Alinko 账号

Windows GPUI 主界面的首页提供登录和退出。登录后可发现同账号的在线电脑并通过 ClipLink 直连。剪贴板自动同步需在本机单独授权。用户操作见[设置说明](../../docs/settings.md#alinko-账号)。

## 登录与会话

- [账号服务](../crates/cliphost-core/src/alinko.rs) 由正常的 GPUI 宿主启动。隔离实例、无界面测试和验收构建不加载真实会话。设置页订阅账号状态，切换页面不会中断登录。
- [浏览器登录](../crates/cliphost-core/src/alinko/browser.rs) 在系统默认浏览器打开 `https://alinko.cc/account?app=eaclip`，浏览器已登录时可直接确认当前账号，也可切换账号或在同一页用邮箱注册。临时端口、state、nonce 和 PKCE S256 挑战值放在 URL 片段中。账号中心固定客户端、权限和本机回调路径，完成授权后仅向本机返回授权码、state 和发行方。每次申请使用独立的随机 state、nonce 和 verifier。只监听 `127.0.0.1` 的临时端口，回调路径是 `/oauth/callback`。用户取消或 5 分钟内未授权时停止等待。
- [OIDC 校验](../crates/cliphost-core/src/alinko/oauth.rs) 使用固定的 [Alinko 发行方](https://account.alinko.cc/.well-known/openid-configuration)、公开客户端 `eaclip` 和该发行方的 JWKS。校验签名、受众、用户标识、组织、时间和登录请求的绑定。客户端不持有应用密钥，也不接收用户密码。
- [本机保存](../crates/cliphost-core/src/alinko/vault.rs) 使用 Windows 当前用户 DPAPI，将会话原子写入 `%LOCALAPPDATA%\Alinko\BetterClip\<数据目录摘要>.session`。不同数据目录使用独立的文件和保护上下文。不要把这些文件纳入数据迁移、备份或跨设备同步。
- 有效会话在启动时直接恢复。临近过期的会话在恢复或请求授权时续期。没有常驻的账号轮询。网络不可用时保留加密会话，失效或身份不一致时停止使用。退出先清除本机凭据，再尝试撤销此应用的授权。

## 账号中心的登录设备

Alinko 主站向 EaClip 返回授权码时，在原有的「登录设备」列表中更新设备。按账号和授权浏览器的随机 Cookie 摘要去重，重复授权仅更新「最近活跃」。设备名称和 IP 不能作为撤销凭据。退出时用当前密码验证账号，再核对该设备关联的各个会话。主站只看到授权过程，无法据此判断桌面端是否收到回调或仍然在线。会话恢复、令牌续期和下方的设备登记均不会新增授权设备。

## 登录设备统计

[登记任务](../crates/cliphost-core/src/alinko/login_device.rs)在登录成功或启动时恢复有效会话后执行。它独立于设备发现、剪贴板同步和收藏同步开关。退出或换号会取消待发送的请求和重试。网络错误、限流和服务暂不可用时退避重试，最长间隔 15 分钟。登记成功后不再轮询，令牌续期也不会重复登记。登记失败不阻塞登录。

首次使用时，在 `%LOCALAPPDATA%\Alinko\BetterClip\login-device.v1` 原子创建 32 字节随机值，退出时保留。不同数据目录共用这个文件，勿随数据迁移或同步。客户端用该随机值和账号的 `Identity::storage_key()` 生成仅用于 EaClip 登录登记的 BLAKE3 摘要。切换 Windows 用户或清除该文件会产生新的设备记录。

桌面端携带 EaClip 访问令牌向 `https://account.alinko.cc/betterclip/v1/favorites/device-login` POST 仅含 `deviceId` 的 JSON 对象，值为 64 位小写十六进制摘要。无需申请收藏授权。Alinko 服务从令牌确定账号，按账号和设备摘要去重，记录服务器首次、最近登记时间。管理员在账号管理页查看累计设备数。离线或退出不扣减，旧版客户端升级并恢复登录后才会登记。

## 同账号设备发现

- [目录客户端](../crates/cliphost-core/src/alinko/devices.rs)只访问固定地址 `https://account.alinko.cc/betterclip/v1/devices`。每个在线实例使用独立的临时 X25519 密钥和会话标识。目录服务从有效的 EaClip 访问令牌确定账号，按账号隔离在线公钥和每个收件人的加密连接资料。单次长轮询最多 90 秒，成员变化立即返回，失败后退避重连。服务端只保留内存状态。
- 设备通过 X25519 和按账号、方向、用途区分的 BLAKE3 派生密钥，用 ChaCha20-Poly1305 加密设备名、标识、设备类型、证书指纹和 IPv4 端点。另外派生两个方向的 ClipLink 凭证。目录服务作为账号和公钥归属的信任源。不要向该接口添加剪贴板内容、手动配对码或传输令牌。
- [连接管理](../crates/cliphost-core/src/account_devices.rs)通过已固定指纹的 HTTPS 验证设备 ID 和本次会话密钥后才接入已有传输通道。VPN 隧道地址仅用于定向连接。账号连接不写入手动配对文件，旧凭证在退出、断开或换号后失效。手动配对优先，同账号同步授权和断开记录按账号分别保存在本机。
- [服务端](../../services/device-link/server.mjs)使用 Node.js 22 内置模块，监听回环地址。部署时只为上述路径开放 HTTPS POST，禁止缓存和记录请求内容，反向代理读超时需大于 90 秒。运行 `node --test services/device-link/server.test.mjs` 可离线验证账号隔离及在线状态变化。

## 账号收藏

[原生同步任务](../crates/cliphost-core/src/account_favorites.rs)随正常 GPUI 账号服务启动，用户确认启用后才访问固定的 `/betterclip/v1/favorites/`。每轮向收藏服务申请 `favorites:sync` 短效授权。服务核验发行方、应用受众和访问令牌，将授权绑定到该令牌。账号标识由服务端确定。服务维护和测试入口见[收藏服务](../../services/favorites/README.md)。

首版本机收藏库只绑定一个账号。同步偏好和上次确认的完整快照保存在已有数据库的 KV 中。原生编辑写入本机后通知任务。启用同步时，桌面端在托盘也可通过账号 SSE 接收收藏版本通知，连通后核对当前版本。推送断开或拉取失败时每 45 秒重试。远端变化时读取完整元数据，与本机及共同基线做三方合并。只上传变动条目、删除 ID、根目录顺序和云端缺少的附件。应用前复核本地修订，复用跨文件恢复日志，把待确认的请求和本机应用回执一起提交。遇到传输中断，先用原请求 ID 核实结果。

### 第二台设备首次合并

只有共同版本为 0 且条目和根顺序均为空时，才使用[首次合并规则](../crates/cliphost-core/src/account_favorites/merge.rs)。同 ID 记录同时比较便携数据、历史原文档与资源清单，比较时忽略时间以及旧版省略的空值和默认值。相同 ID 的目录采用云端名称和归属，保留两端成员引用。若图中出现循环或悬空引用，完整性校验会中止应用。已有共同版本后，仍按三方合并处理改名、移动和删除，不能把另一台设备的同步基线复制给新设备。

旧版动作收藏会把 `Item.ActionItem` 序列化到 `record.bodyText`。首次合并时，只有确认为该对象直接生成的正文才按对象比较，忽略 JSON 键顺序。执行参数、未知字段或动作内容不同仍保留冲突副本。普通文本即使恰好是 JSON，也按原文比较。

### 同步图片

账号收藏与 WebDAV 共用附件目录 `WebDavSync/attachments/<sha256>/<文件名>`。收藏缩略图和编辑器预览可直接读取已经下载的图片，校验目录、文件类型、大小和内容摘要。历史记录仍沿用原图库权限。若收藏图片无法显示，先核对接收端附件是否完整，无需删除原收藏或重新导入。

### 网页编辑

首页、收藏页和专栏收藏共用一个桌面端入口，在默认浏览器中打开 [alinko.cc/favorites](https://alinko.cc/favorites)。网页按 Alinko 主站的登录状态建立会话。服务端按当前版本计算变更，使用与桌面端相同的版本检查和事务。详见[网页编辑器](../../services/favorites/README.md#网页编辑器)。

编辑器和收藏服务随 Alinko 主站发布。登录、注册使用主站账号中心。令牌签发、校验、撤销和桌面同步接口继续使用账号服务域名。

在 `host/` 运行以下命令验证本地合并、设备登记及收藏同步的 HTTP 回环。回环测试需要将 `ALINKO_FAVORITES_DIR` 设置为 Alinko 主站检出目录下 `services/favorites` 的绝对路径，使用 Node.js 22 和临时签名、内存数据库。只测试本机逻辑时可省略 `--include-ignored`。

```powershell
rustup run 1.91.0 cargo test --locked -p cliphost-core --lib -- account_favorites webdav_favorites:: --include-ignored --test-threads=1
```

## 桌面设置同步

[设置任务](../crates/cliphost-core/src/account_settings.rs)由原生服务启动，独立于收藏、设备发现和剪贴板同步。只有用户在工作台确认启用后，才向账号域名的 `/betterclip/v1/favorites/grant` 申请 `settings:sync`。与收藏复用 HTTPS 入口，授权不可互换。主站服务为设置单独维护一份按账号加密的快照和单调版本号。网页编辑器不参与。

### 存储和选项边界

- 工作副本仍是 `GlobalConfig.json` 和 `ClipConfig.json`。沿用现有字段兼容和未知字段保留逻辑。全局外观以 GlobalConfig 为准，列表的显示模式由预设和自定义布局推导，迁移标记只写在本机。无需迁移旧目录。
- [Profile](../crates/cliphost-core/src/account_settings/profile.rs)是固定的第 1 版协议，逐项提取并校验 26 项偏好。颜色规范化成 `#AARRGGBB`，悬停动作限内置编号。新配置字段默认不上传。可同步项见[设置说明](../../docs/settings.md#设置同步)。扩展前同步更新主站 `services/favorites/settings.mjs` 和回环测试，保留旧协议，禁止旧客户端覆盖新字段。
- 数据根的 `account-settings.v1.json` 保存账号摘要、授权开关、上一次确认的快照和最近一次接收前的本机副本。没有访问令牌。不要把这份设备状态复制给新电脑。状态损坏时停止同步，保留原文件供检查。

### 同步和恢复

启用、登录和手动操作会唤醒任务。设置写入后等待 800 毫秒合并连续编辑，空闲时每 90 秒检查。每轮先读 `settings-read`。无共同基线时，版本 0 才创建云端快照，否则采用云端设置。有基线时逐字段比较，只有本机改过的字段才覆盖未变化的云端字段。相同字段发生冲突时保留已提交的云端值。完全相同则跳过写入。

`settings-commit` 带上读取的版本。遇到 409 重新读取合并，单轮最多尝试三次。云端版本倒退、同版本内容不符、字段不兼容时拒绝覆盖。网络请求不占用设置锁。落盘前核对账号、授权代次和基线，保留请求期间新增的本机修改，下轮再发送。应用时与普通设置写入共用锁，配置和基线一起暂存，替换失败时按逆序回滚。保存后才更新内存并通知界面。暂停后可在工作台恢复上一次本机副本。

从 `host/` 运行 `rustup run 1.91.0 cargo test --locked -p cliphost-core --lib -- account_settings --test-threads=1`。参照上方网页编辑测试配置 `ALINKO_FAVORITES_DIR` 并追加 `--include-ignored`，验证两台隔离宿主的首次同步、重启和跨端合并。

### Windows 按键同步

[快捷键同步](../crates/cliphost-core/src/account_settings/shortcuts.rs)使用同一轮的设置授权，单独访问 `settings-keys-read` 和 `settings-keys-commit`。按键快照和普通偏好的版本相互独立。旧授权没有 `keys`，需要用户在工作台选择加入。只发送内置键盘动作和便捷粘贴操作键的规范键名，空字符串表示明确解绑。系统 Win+V 接管、鼠标手势与脚本不参与。没有截图模块的构建保留已有的截图按键。

每个动作分别记录上次云端值和本机实际值。被占用时保留原键，下一轮不会将它当作本机新修改。先按整组目标检查互换、重复、便捷粘贴主键和额外截图组合，再通过原生监听器注册。注册失败时撤下失败项，并重新检查其旧键占用。沿用触发设置的保存路径，批量写入按键、兼容配置和同步状态，写入失败恢复原绑定。冲突原因和还原副本只保存在本机。工作台可单项重试、保留本机或跳转修改。

## 接入新的同步功能

1. 原生业务模块从 `HostState::alinko()` 获取账号。未启用时返回 `None`。用 `Account::subscribe()` 获取当前状态并监听变化，只有 `AccountState::SignedIn` 可启动新任务。是否传输哪类数据还需用户独立开启。
2. 每个任务绑定登录时的 `Identity.subject`，使用 `Identity::storage_key()` 隔离本机的同步游标、待处理变更和冲突记录。显示名称可能变化，不参与身份匹配。退出、换号时取消原任务，应用远端结果前再次核对账号。
3. 在原生任务中调用 `account.authorization_for(&subject).await`。返回值是标记为敏感的 HTTP 授权头，过期时由账号服务串行续期，切换账号后旧任务无法取得新账号的凭据。不要把授权头传给网页、脚本、Host Bridge、日志或任意用户填写的服务地址。
4. 新增同步服务时单独定义服务的可信源、令牌受众和数据权限。服务端验证令牌并从中确定用户，不能直接信任客户端提交的用户 ID。现有登录授权仅用于身份认证，不包含云端数据读写权限。

## 本地验证

在 `host/` 下执行以下命令。测试使用临时账号数据、本机回环和测试签名，不需要真实账号或线上密码。

```powershell
cargo test --locked -p cliphost-core -p cliphost-http --lib -- alinko:: account_devices device_sync storage_v2::protected_archive:: --test-threads=1
cargo check --locked -p cliphost-gpui --all-targets
```
