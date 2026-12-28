# EaClip.Quicker

Windows 上的 Quicker 启动器。在 [EaClip.Quicker.slnx](EaClip.Quicker.slnx) 中维护启动器、旧动作适配器和隔离测试。主程序和 macOS 构建不依赖这个解决方案。

## 构建和测试

在 Windows 上用 PowerShell 7，从 `eaclip` 仓库根目录执行。首次使用先看[准备环境](#准备环境)。

| 要做的事 | 命令 |
| --- | --- |
| 查看启动器版本、SDK 源码路径和两套 Quicker 引用 | `pwsh ./quicker/build.ps1 -Check` |
| 编译 V1、V2 并运行隔离测试 | `pwsh ./quicker/build.ps1` |
| 一次完成编译、测试、生成两个本地 ZIP | `pwsh ./quicker/build.ps1 -Package` |
| 仅测试引导、安装、命令和管道逻辑，只需 .NET 10 SDK | `dotnet run --project quicker/tests -c Release` |

每次构建使用独立的 `quicker/artifacts/<四段版本>/<本次构建 ID>/` 目录。两个框架目录各有一对 DLL。`-Package` 会打印两个 ZIP 的完整路径、字节数和本地回执 `packages/publication.json` 的路径。

| 编译目标 | 对应的 ZIP 目录 |
| --- | --- |
| Quicker V1 · `net472` | `packages/cea.clip.quicker.rust/` |
| Quicker V2 · `net10.0-windows10.0.19041.0` | `packages/cea.clip.quicker.rust.net10/` |

默认版本来自 [Launcher.props](Launcher.props)。用 `-Version` 可临时指定四段数字。每个 ZIP 只包含 `IntelliTools.<版本>.dll` 和 `IntelliTools.Quicker.<版本>.dll`。正式上传时官方库按前三段识别版本，新内容须使用未占用的版本，见 [Quicker 安装入口](../host/docs/release.md#quicker-安装入口)。

## 准备环境

完整编译需要 .NET 10 SDK、.NET Framework 4.7.2 引用程序集和以下两项 Quicker 依赖。

1. **Quicker.Sdk**。MSBuild 先从 NuGet 缓存或已配置的包源解析 `Quicker.Sdk/1.0.0`，再加载 SDK 的构建规则和共享源码。维护者首次配置时，按同级 `quicker-workspace/sdk/README.md` 中的 EaClip 步骤准备缓存。若自行指定源码目录，设 `QUICKER_SDK_ROOT` 指向含 `build` 和 `src` 的 `Quicker.Sdk` 目录。这个变量在解析 NuGet 入口后生效。
2. **Quicker 编译引用**。准备 V1、V2 两套完整的宿主程序集。默认读取同级 `quicker-workspace/tools/quicker-host/` 下的 `net472/Quicker.exe`、`net10/Quicker.dll` 及同目录依赖。其他位置可用 `QUICKER_HOST_ROOT` 指向这两个子目录的父目录，也可分别用 `QUICKER_V1_DLL_PATH`、`QUICKER_V2_DLL_PATH` 指定具体目录。

运行 `-Check` 核对 MSBuild 实际选中的目录和关键文件。如果报 `MSB4236`，先检查 Quicker.Sdk 的 NuGet 入口。如果引用目录不对，检查优先级更高的单版本路径和 `QUICKER_DLL_PATH`。完整构建会继续验证两套 DLL 的入口、V2 动作返回错误和管道收发。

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
