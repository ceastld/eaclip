# Alinko 云端收藏

[打开编辑器](https://alinko.cc/favorites) · [试用示例收藏](https://alinko.cc/favorites#demo) · [使用说明](../../docs/usage.md#云端收藏)

收藏服务、网页编辑器和签名登录在 Alinko 主站仓库的 `services/favorites/` 统一维护，合入主分支后由 Alinko CI 自动测试和发布。桌面端的同步和冲突合并在[账号收藏模块](../../host/crates/cliphost-core/src/account_favorites.rs)维护。

## 网页编辑器

桌面端在默认浏览器中打开编辑器，网页使用 Alinko 主站登录。服务端按账号和版本检查变更，支持字段编辑、新建、移动、创建副本、管理引用和删除。已部署的旧版桌面端仍可使用原有账号域名。

跨项目测试在本机回环上执行，使用临时签名和内存数据库。将 `ALINKO_FAVORITES_DIR` 指向 Alinko 中的服务目录，按[测试说明](../../host/docs/alinko-account.md#网页编辑)运行。
