using System.ComponentModel;
using System.Net;
using System.Runtime.InteropServices;
using System.Text;
using Microsoft.Win32.SafeHandles;

namespace EaClip.Quicker;

// Hold the process handle across the ownership check and the HTTP request.
// Process.MainModule would require VM_READ, unavailable for an elevated host.
internal sealed class HostProcess : IDisposable
{
    internal const int Port = 28965;
    internal int Id { get; }
    internal string Image { get; }
    private readonly SafeProcessHandle handle;

    internal HostProcess(int id)
    {
        Id = id;
        handle = OpenProcess(0x00100000 | 0x1000, false, id); // SYNCHRONIZE | QUERY_LIMITED_INFORMATION
        if (handle.IsInvalid) throw new Win32Exception();
        try
        {
            var buffer = new StringBuilder(32768);
            var length = buffer.Capacity;
            if (!QueryFullProcessImageName(handle, 0, buffer, ref length)) throw new Win32Exception();
            Image = buffer.ToString();
        }
        catch { Dispose(); throw; }
    }

    internal bool Exited(int waitMs = 0) => WaitForSingleObject(handle, (uint)waitMs) switch
    {
        0 => true,
        258 => false,
        _ => throw new Win32Exception()
    };

    internal bool OwnsPort() => !Exited() && Listener() == Id && !Exited();

    internal static int? Listener(int port = Port)
    {
        // IPv4 TCP_TABLE_OWNER_PID_LISTENER. A wildcard listener also covers loopback.
        var size = 0;
        var error = GetExtendedTcpTable(null, ref size, false, 2, 3, 0);
        for (int attempt = 0; attempt < 3 && error == 122; attempt++)
        {
            var table = new byte[size];
            error = GetExtendedTcpTable(table, ref size, false, 2, 3, 0);
            if (error != 0) continue;
            int? owner = null;
            int rows = BitConverter.ToInt32(table, 0);
            for (int i = 0, offset = 4; i < rows; i++, offset += 24)
            {
                if ((table[offset + 8] << 8 | table[offset + 9]) != port) continue;
                var address = BitConverter.ToUInt32(table, offset + 4);
                if (address != 0 && !IPAddress.Loopback.Equals(new IPAddress(address))) continue;
                var pid = BitConverter.ToInt32(table, offset + 20);
                if (pid <= 0 || owner.HasValue && owner.Value != pid)
                    throw new InvalidOperationException("无法确定 EaClip 监听端口的进程。");
                owner = pid;
            }
            return owner;
        }
        throw new Win32Exception((int)error);
    }

    public void Dispose() => handle.Dispose();

    [DllImport("iphlpapi.dll")]
    private static extern uint GetExtendedTcpTable([Out] byte[]? table, ref int size, bool sort, int family, int kind, uint reserved);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern SafeProcessHandle OpenProcess(uint access, bool inherit, int pid);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool QueryFullProcessImageName(SafeProcessHandle process, int flags, StringBuilder path, ref int length);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern uint WaitForSingleObject(SafeProcessHandle process, uint timeout);
    [DllImport("user32.dll")]
    internal static extern bool AllowSetForegroundWindow(int pid);
}
