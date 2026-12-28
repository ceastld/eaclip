namespace EaClip.Quicker;

// AppDomain entries cross versioned DLL boundaries, so use only BCL types.
// The hot delegate is called directly by previously published actions.
internal static class ActionEntry
{
    private const string EntryKey = "ClipHost.ActionEntry.rust";
    private const string PipeKey = "EaClip.Quicker.ActionPipe.v1";
    private const string LegacyKey = "ClipHostRustLocalConnector";

    internal static void Publish(Version version, Func<object, string, bool, bool> launch, Func<IDisposable> connect)
    {
        var domain = AppDomain.CurrentDomain;
        IDisposable? retired = null, legacy = null;
        lock (domain)
        {
            if (domain.GetData(EntryKey) is Tuple<Version, Func<object, string, bool, string, bool>> entry &&
                entry.Item1 > version) return;
            var previous = domain.GetData(PipeKey) as Tuple<Version, IDisposable>;
            if (previous != null && previous.Item1 >= version) return;
            var pipe = connect();
            retired = previous?.Item2;
            if (previous == null)
                domain.ProcessExit += (_, _) => (domain.GetData(PipeKey) as Tuple<Version, IDisposable>)?.Item2.Dispose();

            // Retire only the old Rust-specific connector. The C# host owns
            // separate DI services and must keep its own connection.
            if (domain.GetData(LegacyKey) is IDisposable old &&
                old.GetType().FullName == "IntelliTools.Rpc.ClipHostTauriRpcClientHostedService")
            {
                legacy = old;
                domain.SetData(LegacyKey, null);
                domain.SetData(LegacyKey + "Service", null);
            }
            domain.SetData(PipeKey, Tuple.Create(version, pipe));
            domain.SetData(EntryKey, Tuple.Create(version, new Func<object, string, bool, string, bool>(
                (context, command, useParam, required) => Version.TryParse(required, out var floor) &&
                    version >= floor && launch(context, command, useParam))));
        }
        retired?.Dispose();
        legacy?.Dispose();
    }
}
