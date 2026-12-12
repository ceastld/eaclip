# BetterClip 的 Alinko 账号

Windows GPUI 主界面的首页提供登录和退出。账号仅用于身份管理，现有局域网、WebDAV 和其他同步机制不因登录自动启用。用户操作见[设置说明](../../docs/settings.md#alinko-账号)。

## 登录与会话

- [账号服务](../crates/cliphost-core/src/alinko.rs) 由正常的 GPUI 宿主启动。隔离实例、无界面测试和验收构建不加载真实会话。设置页订阅账号状态，切换页面不会中断登录。
- [浏览器登录](../crates/cliphost-core/src/alinko/browser.rs) 使用系统默认浏览器、授权码和 PKCE S256。每次申请使用独立的随机 state、nonce 和 verifier。只监听 `127.0.0.1` 的临时端口，回调路径是 `/oauth/callback`。用户取消或 5 分钟内未授权时停止等待。
- [OIDC 校验](../crates/cliphost-core/src/alinko/oauth.rs) 使用固定的 [Alinko 发行方](https://account.alinko.cc/.well-known/openid-configuration)、公开客户端 `eaclip` 和该发行方的 JWKS。校验签名、受众、用户标识、组织、时间和登录请求的绑定。客户端不持有应用密钥，也不接收用户密码。
- [本机保存](../crates/cliphost-core/src/alinko/vault.rs) 使用 Windows 当前用户 DPAPI，将会话原子写入 `%LOCALAPPDATA%\Alinko\BetterClip\<数据目录摘要>.session`。不同数据目录使用独立的文件和保护上下文。不要把这些文件纳入数据迁移、备份或跨设备同步。
- 有效会话在启动时直接恢复。临近过期的会话在恢复或请求授权时续期。没有常驻的账号轮询。网络不可用时保留加密会话，失效或身份不一致时停止使用。退出先清除本机凭据，再尝试撤销此应用的授权。

## 接入新的同步功能

1. 原生业务模块从 `HostState::alinko()` 获取账号。未启用时返回 `None`。用 `Account::subscribe()` 获取当前状态并监听变化，只有 `AccountState::SignedIn` 可启动新任务。是否传输哪类数据还需用户独立开启。
2. 每个任务绑定登录时的 `Identity.subject`，使用 `Identity::storage_key()` 隔离本机的同步游标、待处理变更和冲突记录。显示名称可能变化，不参与身份匹配。退出、换号时取消原任务，应用远端结果前再次核对账号。
3. 在原生任务中调用 `account.authorization_for(&subject).await`。返回值是标记为敏感的 HTTP 授权头，过期时由账号服务串行续期，切换账号后旧任务无法取得新账号的凭据。不要把授权头传给网页、脚本、Host Bridge、日志或任意用户填写的服务地址。
4. 新增同步服务时单独定义服务的可信源、令牌受众和数据权限。服务端验证令牌并从中确定用户，不能直接信任客户端提交的用户 ID。现有登录授权仅用于身份认证，不包含云端数据读写权限。

## 本地验证

在 `host/` 下执行以下命令。测试使用临时账号数据、本机回环和测试签名，不需要真实账号或线上密码。

```powershell
cargo test --locked -p cliphost-core --lib -- alinko:: storage_v2::protected_archive:: --test-threads=1
cargo check --locked -p cliphost-gpui --all-targets
```
