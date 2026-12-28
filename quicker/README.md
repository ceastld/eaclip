# EaClip.Quicker

Windows 上的 Quicker 启动器。在 [EaClip.Quicker.slnx](EaClip.Quicker.slnx) 中维护启动器、旧动作适配器和隔离测试。主程序和 macOS 构建不依赖这个解决方案。

## 从哪里看起

| 入口 | 职责 |
| --- | --- |
| [Bootstrap.cs](EaClip.Quicker.Adapter/Bootstrap.cs) | 剪贴板动作入口，加载同目录的启动器并复用进程内委托 |
| [Launcher.cs](EaClip.Quicker/Launcher.cs) | 接收 Quicker 动作请求，在动作结束前提取动作 ID、前台窗口、触发类型和自动运行标志 |
| [Backend.cs](EaClip.Quicker/Backend.cs) | 按到达顺序调度命令，复用已验证的运行实例，首次启动时检查安装 |
| [Installation](EaClip.Quicker/Installation) | 从 Quicker 官方依赖和备用源取得 x64 宿主，核验版本、架构及文件摘要，更新失败时回滚 |
| [Desktop.cs](EaClip.Quicker/Desktop.cs) | 检查监听进程和健康状态，通过本机 HTTP 转发命令。只从固定安装位置启动，已注册的开发实例只允许复用 |
| [ActionEntry.cs](EaClip.Quicker/ActionEntry.cs) | 在同一个 Quicker 进程的不同版本 DLL 之间共享快速入口与连接 |
| [ActionPipe.cs](EaClip.Quicker/Rpc/ActionPipe.cs) | 仅接受手动运行收藏动作的请求，按请求 ID 防重，断线后重新连接，不重放旧请求 |

## 动作表达式和剪贴板处理

Quicker 动作需要执行 C# 表达式时，子程序 `QExpr` 会加载 `cea.quicker-expression-enhanced`，再调用 `QuickerExpressionEnhanced.ExpressionRunner.RunExpression`。该插件在 `quicker-workspace/packages/platform/expression-enhanced` 独立维护。

当前 `CeaCore_Run` 和 `ClipHost` 的 Rust 分支直接加载两个 DLL，调用 `IntelliTools.Launcher`。启动器无需安装 QExpr。[兼容适配器](EaClip.Quicker.Adapter/AssemblyLoader.cs) 保留旧动作的 `Register(EvalContext)` 类型注册和 `PreProcess` 命令入口。

反向管道只接受 `quicker.invokeAction`。启动器不处理表达式、动作枚举、浏览器查询或剪贴板事件。手动启动的回执只表示已派发，动作可以在 Quicker 中继续运行。遇到超时或断线，先核实执行情况再重试。

自动采集后的文本转换由 EaClip 在本地完成。即使启动器在线，也不会把复制内容发送给 Quicker 执行表达式。不支持的规则、空结果或非字符串结果保留原文。

## 构建和测试

在 Windows 上安装 .NET 10 SDK 后，可从仓库根目录运行隔离测试。测试覆盖引导入口、宿主安装和动作管道，使用临时目录和模拟动作。

```powershell
dotnet run --project quicker/tests -c Release
```

完整构建还需要 PowerShell 7、.NET Framework 4.7.2 引用程序集，以及已配置的 `Quicker.Sdk/1.0.0` NuGet 源。Quicker SDK 和编译用宿主程序集需单独取得。设置 `QUICKER_HOST_ROOT` 指向含 `net472` 和 `net10` 的编译宿主目录。已有 Quicker SDK 源码时，可设置 `QUICKER_SDK_ROOT` 指向含 `build` 和 `src` 的目录。

从仓库根目录构建两个框架目标并验证输出程序集。

```powershell
pwsh ./quicker/build.ps1
pwsh ./quicker/build.ps1 -Package
```

加上 `-Package` 后，[依赖打包脚本](../host/scripts/Publish-Dependency.ps1) 会将两个 ZIP 和 `publication.json` 写到新的 `quicker/artifacts/` 子目录。启动器版本可通过 `-Version` 单独指定四段数字。官方库按前三段识别版本，发布新内容时使用未占用的三段版本。

| Quicker | 目标框架 | 依赖包 |
| --- | --- | --- |
| V1 | net472 | `cea.clip.quicker.rust` |
| V2 | net10.0-windows10.0.19041.0 | `cea.clip.quicker.rust.net10` |

两个包都只包含 `IntelliTools.<版本>.dll` 和 `IntelliTools.Quicker.<版本>.dll`。现有动作按这两个名称检查程序集身份，重命名项目时需保留这项约定。启动器检查与应用发布相互独立，发布步骤见 [Quicker 安装入口](../host/docs/release.md#quicker-安装入口)。
