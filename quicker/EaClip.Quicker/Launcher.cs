using System.Windows;
using EaClip.Quicker;
using EaClip.Quicker.Installation;
using Quicker.PluginSdk.Host;
using Quicker.Public.Interfaces;

// The published actions resolve this type by its full name in the versioned DLL.
namespace IntelliTools;

public static class Launcher
{
    public static void RunRustWithInstallFromAction(IActionContext context, string defaultCommand,
        bool handleActionParam, bool alreadySent, string requiredVersion) =>
        Start(context, defaultCommand, handleActionParam, alreadySent, new Backend(Packages.VersionOf(requiredVersion)));

    public static void RunRustFromAction(IActionContext context, string defaultCommand,
        bool handleActionParam, bool alreadySent, string packageExecutable) =>
        Start(context, defaultCommand, handleActionParam, alreadySent, Backend.FromPackage(packageExecutable));

    // The ClipHost subprogram consumes a path synchronously. It neither runs a
    // command nor installs a persistent callback when only checking the files.
    public static string InstallRustBackend(string requiredVersion) =>
        new Backend(Packages.VersionOf(requiredVersion)).InstallOnly();

    public static bool TryToggleConnectedRustClipboard(IActionContext context) =>
        TryHot(context, "clip toggle", false);

    public static void Run(string args, IActionContext context, bool onUiThread, string clipHostExePath) =>
        RunRustFromAction(context, args, false, false, clipHostExePath);

    public static void Run(string args, IActionContext context, string clipHostExePath) =>
        RunRustFromAction(context, args, false, false, clipHostExePath);

    private static LaunchRequest Capture(IActionContext context, string command, bool useParameter)
    {
        if (useParameter && context.GetRootContext().GetVarValue("quicker_in_param") is string { Length: > 0 } parameter)
            command = parameter;
        var info = QuickerActionSnapshotFactory.TryCreate(context);
        return new LaunchRequest(command ?? "", info == null ? null : new LaunchContext(
            info.ActionId, info.TargetWindowHandle, info.TriggerChannel switch {
                QuickerTriggerChannel.Mouse => 1, QuickerTriggerChannel.Keyboard => 2, _ => 0
            }, info.IsAutomaticRun));
    }

    private static bool TryHot(object context, string command, bool useParameter)
    {
        if (context is not IActionContext action || !Desktop.HasSession || Backend.Last is not { } backend) return false;
        var request = Capture(action, command, useParameter);
        if (!request.IsHot) return false;
        backend.Enqueue(request, () => ActionRuntime.Publish(TryHot), ReportFailure);
        return true;
    }

    private static void Start(IActionContext context, string command, bool useParameter, bool alreadySent, Backend backend)
    {
        var request = Capture(context, alreadySent ? "" : command, !alreadySent && useParameter);
        if (!alreadySent && request.Command.Length == 0) return;
        if (request.Command == "quicker vote")
        {
            if (request.Context?.ActionId is string id) _ = VoteAsync(id);
            return;
        }
        if (request.Command is "使用说明" or "连续粘贴" or "清除版本信息")
        {
            Quicker.AssemblyLoader.PreProcess(request.Command, "");
            return;
        }
        backend.Enqueue(request, () => ActionRuntime.Publish(TryHot), ReportFailure);
    }

    private static async Task VoteAsync(string id)
    {
        try { await QuickerHost.Sharing.VoteAsync(id, false, CancellationToken.None); }
        catch (Exception error) { ReportFailure(error); }
    }

    private static void ReportFailure(Exception error)
    {
        void Notify()
        {
            try { ReflectionNotifyService.Instance.Warning("EaClip：" + error.Message); }
            catch (Exception ex) { System.Diagnostics.Trace.TraceWarning(ex.GetType().Name); }
        }
        var ui = Application.Current?.Dispatcher;
        if (ui != null && !ui.CheckAccess()) ui.BeginInvoke((Action)Notify);
        else Notify();
    }
}
