using System.Diagnostics;
using System.IO;
using System.Net.Http;
using System.Text;
using EaClip.Quicker.Installation;
using Newtonsoft.Json;
using Newtonsoft.Json.Linq;

namespace EaClip.Quicker;

/// <summary>Fixed Windows installation and loopback API. Called on launcher workers only.</summary>
internal static class Desktop
{
    private const string Service = "intellitools-cliphost-tauri";
    internal static readonly string InstallDirectory = ResolveInstallDirectory(Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Programs"));
    internal static string ResolveInstallDirectory(string programs)
    {
        var current = Path.Combine(programs, "EaClip");
        var previous = Path.Combine(programs, "ClipHostRust");
        foreach (var file in new[] { Installer.Executable, "dev-host.json" })
        {
            if (File.Exists(Path.Combine(current, file))) return current;
            if (File.Exists(Path.Combine(previous, file))) return previous;
        }
        return current;
    }
    internal static readonly string Executable = Path.Combine(InstallDirectory, Installer.Executable);
    private static readonly HttpClient Client = new(new HttpClientHandler {
        UseProxy = false, UseCookies = false, AllowAutoRedirect = false
    }) { BaseAddress = new Uri($"http://127.0.0.1:{HostProcess.Port}"), MaxResponseContentBufferSize = 1024 * 1024 };

    // Coordinate with already loaded launcher versions in the same Quicker process.
    private static readonly object Gate = DispatchGate();
    private static object DispatchGate()
    {
        const string key = "ClipHostRustDispatchGate";
        var domain = AppDomain.CurrentDomain;
        lock (domain)
        {
            if (domain.GetData(key) is object gate) return gate;
            var shared = new object();
            domain.SetData(key, shared);
            return shared;
        }
    }
    private static HostProcess? ready;
    internal static bool HasSession => Volatile.Read(ref ready) != null;

    private static bool Same(string? a, string? b) => string.Equals(a, b, StringComparison.OrdinalIgnoreCase);

    // The local developer registration authorizes reuse, never the launch of an arbitrary executable.
    internal static string? DevelopmentPath(JObject registration)
    {
        var profile = registration["profile"];
        var port = registration["apiPort"];
        if (profile != null && (profile.Type != JTokenType.String || !Same((string?)profile, "debug"))) return null;
        if (port != null && (port.Type != JTokenType.Integer || port.ToString() != HostProcess.Port.ToString())) return null;
        var path = AbsolutePath(registration["executable"]);
        return Same(Path.GetFileName(path), "cliphost-gpui.exe") ? path : null;
    }

    private static string? AbsolutePath(JToken? value)
    {
        if (value?.Type != JTokenType.String) return null;
        var path = value.ToString();
        if (!IsDrivePath(path) || path.IndexOfAny(Path.GetInvalidPathChars()) >= 0 || path.Contains('"')) return null;
        return Path.GetFullPath(path);

        static bool IsDrivePath(string p) => p.Length > 3 && char.IsLetter(p[0]) && p[1] == ':' && (p[2] == '\\' || p[2] == '/');
    }

    private static string? RegisteredDevelopmentHost()
    {
        const FileAttributes unavailable = (FileAttributes)0x541400;
        var file = Path.Combine(InstallDirectory, "dev-host.json");
        if (!File.Exists(file) || (File.GetAttributes(file) & unavailable) != 0) return null;
        var path = DevelopmentPath(JObject.Parse(File.ReadAllText(file)));
        return path != null && File.Exists(path) && (File.GetAttributes(path) & unavailable) == 0 ? path : null;
    }

    internal static bool Trusted(string image, string? development, JObject health) =>
        (string?)health["service"] == Service && (Same(image, Executable) ||
        Same(image, development) && health["isDebugConfiguration"]?.Type == JTokenType.Boolean &&
        health.Value<bool>("isDebugConfiguration"));

    private sealed class HostVerb(string line, LaunchContext? context)
    {
        [JsonProperty("line")] public readonly string Line = line;
        [JsonProperty("context")] public readonly LaunchContext? Context = context;
    }

    private static JObject Request(string path, object? body = null)
    {
        using var request = new HttpRequestMessage(body == null ? HttpMethod.Get : HttpMethod.Post, path);
        if (body != null)
            request.Content = new StringContent(JsonConvert.SerializeObject(body), Encoding.UTF8, "application/json");
        using var timeout = new CancellationTokenSource(body == null ? 800 : 3000);
        using var response = Client.SendAsync(request, timeout.Token).GetAwaiter().GetResult();
        response.EnsureSuccessStatusCode();
        var reply = JObject.Parse(response.Content.ReadAsStringAsync().GetAwaiter().GetResult());
        if (body != null && reply.Value<bool?>("ok") != true) throw new InvalidOperationException("EaClip 未接受指令。");
        return reply;
    }

    private static void Forget() => Interlocked.Exchange(ref ready, null)?.Dispose();

    // Distinguish an absent host from one that is still initializing.
    private enum Status { Absent, Starting, Busy, Ready }
    private static Status Probe()
    {
        if (ready != null && ready.OwnsPort() &&
            (Same(ready.Image, Executable) || Same(ready.Image, RegisteredDevelopmentHost()))) return Status.Ready;
        Forget();
        if (HostProcess.Listener() is not int pid) return Status.Absent;
        var process = new HostProcess(pid);
        try
        {
            var dev = Same(process.Image, Executable) ? null : RegisteredDevelopmentHost();
            if (!Same(process.Image, Executable) && !Same(process.Image, dev))
                throw new InvalidOperationException("EaClip 端口已被其他程序占用。");
            var health = Request("/api/health");
            if ((string?)health["service"] == Service && health.Value<bool?>("stateBusy") == true)
                return Status.Busy;
            if (!Trusted(process.Image, dev, health) || !process.OwnsPort())
                throw new InvalidOperationException("无法确认 EaClip 服务身份。");
            if (health.Value<bool?>("windowRuntimeReady") != true) return Status.Starting;
            Volatile.Write(ref ready, process);
            return Status.Ready;
        }
        catch (Exception e) when (e is HttpRequestException or OperationCanceledException)
        {
            return Status.Starting;
        }
        finally { if (ready != process) process.Dispose(); }
    }

    internal static bool TrustPipeServer(int pid)
    {
        // Never hold a queued action through a long installation or shutdown.
        if (!Monitor.TryEnter(Gate)) return false;
        try { return Probe() == Status.Ready && ready!.Id == pid; }
        finally { Monitor.Exit(Gate); }
    }

    internal static bool TrySend(LaunchRequest request)
    {
        lock (Gate)
        {
            // Return false only before the first POST. A transport failure can
            // mean an already-accepted command, especially for toggle.
            if (Probe() != Status.Ready) return false;
            Send(request, cold: false);
            return true;
        }
    }

    internal static void StartAndSend(LaunchRequest request)
    {
        lock (Gate)
        {
            var status = Probe();
            if (status != Status.Ready)
            {
                using var child = status == Status.Absent ? Start(request) : null;
                WaitUntilReady(() => Probe() == Status.Ready, child);
            }
            Send(request, cold: status is Status.Absent or Status.Starting);
        }
    }

    private static Process Start(LaunchRequest request) =>
        Process.Start(request.StartInfo()) ?? throw new InvalidOperationException("无法启动 EaClip。");

    internal static void Restart(LaunchRequest request)
    {
        lock (Gate) { using var process = Start(request); }
    }

    internal static void WaitUntilReady(Func<bool> probe, Process? child, int timeoutMs = 10000)
    {
        var clock = Stopwatch.StartNew();
        WaitUntilReady(probe, () => child is { HasExited: true } ? child.ExitCode : null,
            timeoutMs, () => clock.ElapsedMilliseconds, Thread.Sleep);
    }

    internal static void WaitUntilReady(Func<bool> probe, Func<int?> childExit, int timeoutMs,
        Func<long> elapsedMs, Action<int> sleep)
    {
        do
        {
            // A successful exit may be an elevation handoff. Only the verified
            // listener, not the child exit code, confirms readiness.
            if (childExit() is int code && code != 0)
                throw new InvalidOperationException($"EaClip 启动时退出，退出码 {code}。");
            if (probe()) return;
            // Poll quickly during normal startup. Slow probes count toward both
            // the backoff and the deadline, including time spent in /api/health.
            var elapsed = elapsedMs();
            if (elapsed >= timeoutMs) break;
            var delay = elapsed switch { < 200 => 20, < 800 => 40, _ => 80 };
            sleep((int)Math.Min(delay, timeoutMs - elapsed));
        } while (elapsedMs() < timeoutMs);
        throw new TimeoutException("等待 EaClip 窗口就绪超时。");
    }

    private static void Send(LaunchRequest request, bool cold)
    {
        try
        {
            foreach (var line in request.Lines(cold))
            {
                if (!ready!.OwnsPort()) throw new InvalidOperationException("EaClip 已切换进程。");
                if (line == "打开数据文件夹")
                {
                    var path = AbsolutePath(Request("/api/health/data-paths")["dataRoot"]);
                    if (path == null || !Directory.Exists(path)) throw new IOException("找不到 EaClip 数据目录。");
                    Open(path);
                    continue;
                }
                if (LaunchRequest.NeedsForeground(line)) HostProcess.AllowSetForegroundWindow(ready.Id);
                Request("/api/host/verb", new HostVerb(line, request.Context));
            }
        }
        catch { Forget(); throw; }
    }

    internal static bool StopForUpdate() => Stop(update: true, force: false);

    internal static bool Stop(bool update, bool force)
    {
        lock (Gate)
        {
            try
            {
                if (Probe() == Status.Absent)
                {
                    if (update) EnsureNoInstalledProcess();
                    return false;
                }
                if (ready == null || !ready.OwnsPort()) throw new InvalidOperationException("EaClip 尚未就绪。");
                if (update && !Same(ready.Image, Executable)) { EnsureNoInstalledProcess(); return false; }
                if (force && Same(ready.Image, Executable))
                {
                    using var process = Process.GetProcessById(ready.Id);
                    process.Kill();
                }
                else Request("/api/clip/chrome", new JObject { ["kind"] = "mainHostCommand", ["command"] = "exit" });
                if (!ready.Exited(10000)) throw new TimeoutException("EaClip 尚未退出，已停止更新。");
                if (update) EnsureNoInstalledProcess();
                return true;
            }
            finally { Forget(); }
        }
    }

    private static void EnsureNoInstalledProcess()
    {
        var processes = Process.GetProcessesByName(Path.GetFileNameWithoutExtension(Executable));
        try
        {
            foreach (var process in processes)
            {
                using var candidate = new HostProcess(process.Id);
                if (!candidate.Exited() && Same(candidate.Image, Executable))
                    throw new InvalidOperationException("已有 EaClip 实例仍在运行，未替换程序文件。");
            }
        }
        finally { foreach (var process in processes) process.Dispose(); }
    }

    internal static void Open(string path) => Process.Start(new ProcessStartInfo(path) { UseShellExecute = true })?.Dispose();
}
