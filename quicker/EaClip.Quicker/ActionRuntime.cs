using System.Windows;
using System.Windows.Threading;
using EaClip.Quicker.Rpc;
using Quicker.PluginSdk.Host;

namespace EaClip.Quicker;

internal static class ActionRuntime
{
#if NETFRAMEWORK
    private const string PipeName = "IntelliTools_ClipHost_Tauri_PipeRpc_ITCP2026";
#else
    private const string PipeName = "IntelliTools_ClipHost_Tauri_PipeRpc_V2_ITCP2026";
#endif

    internal static void Publish(Func<object, string, bool, bool> launch) =>
        ActionEntry.Publish(Backend.Version, launch, () =>
        {
            var pipe = new ActionPipe(PipeName, Desktop.TrustPipeServer, Invoke);
            pipe.Start();
            return pipe;
        });

    private static Task Invoke(string id, string input, CancellationToken cancellation)
    {
        var ui = Application.Current?.Dispatcher ?? throw new InvalidOperationException("Quicker 尚未就绪。");
        return ui.InvokeAsync(() =>
        {
            cancellation.ThrowIfCancellationRequested();
            return QuickerActionRunner.Instance.RunAsync(id, input, wait: false, record: true, cancellationToken: cancellation);
        }, DispatcherPriority.Normal, cancellation).Task.Unwrap();
    }
}
