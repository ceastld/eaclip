internal class ConnectionStub : IDisposable
{
    public bool Disposed { get; private set; }
    public void Dispose() => Disposed = true;
}

namespace IntelliTools.Rpc
{
    internal sealed class ClipHostTauriRpcClientHostedService : ConnectionStub { }
}

internal sealed class ActionStub
{
    public enum Trigger { NA, Extern }
    public int Calls { get; private set; }

    public (object?, object?, string?) ExecuteActionByIdOrName(string id, object? target, bool debug,
        bool wait, bool record, string parameters, Trigger trigger)
    {
        Calls++;
        if (target != null || debug || wait || !record || parameters != "参数" || trigger != Trigger.Extern)
            throw new Exception("Unexpected action flags");
        return (null, null, id == "accepted" ? null : "action not found");
    }
}
