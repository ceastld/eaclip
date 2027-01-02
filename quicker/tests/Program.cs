using System.Net;
using System.Net.Sockets;
using System.Reflection;
using System.Reflection.Metadata;
using System.Reflection.PortableExecutable;
using EaClip.Quicker;
using System.Runtime.Loader;
using Newtonsoft.Json.Linq;

static void Check(bool condition, string detail)
{
    if (!condition) throw new InvalidOperationException(detail);
}

static void CheckAssembly(string file, string name, string type, params (string Name, int Count)[] methods)
{
    using var stream = File.OpenRead(file);
    using var pe = new PEReader(stream);
    var metadata = pe.GetMetadataReader();
    var definition = metadata.GetAssemblyDefinition();
    var identity = $"{name}.{definition.Version}";
    Check(metadata.GetString(definition.Name) == identity && Path.GetFileName(file) == identity + ".dll", "Wrong assembly identity");
    var entry = metadata.TypeDefinitions.Select(metadata.GetTypeDefinition)
        .Single(t => metadata.GetString(t.Namespace) == name && metadata.GetString(t.Name) == type);
    var exported = entry.GetMethods().Select(metadata.GetMethodDefinition)
        .Where(m => (m.Attributes & (MethodAttributes.Public | MethodAttributes.Static)) ==
            (MethodAttributes.Public | MethodAttributes.Static)).ToArray();
    foreach (var (method, count) in methods)
        Check(exported.Count(m => metadata.GetString(m.Name) == method && m.GetParameters().Count == count) == 1, method);
    var references = metadata.AssemblyReferences.Select(h => metadata.GetString(metadata.GetAssemblyReference(h).Name));
    Check(!references.Any(n => n.StartsWith("Cea", StringComparison.Ordinal) ||
        n.StartsWith("IntelliTools.Contracts", StringComparison.Ordinal) || n.StartsWith("Microsoft.Extensions.Hosting", StringComparison.Ordinal) ||
        n.Contains("QuickerExpressionEnhanced") || (name == "IntelliTools" && n == "Z.Expressions.Eval")), "Legacy dependency in launcher");
}

// Test the compiled SDK adapter against a stub. Some older SDK archives return
// success even when Quicker's ExecuteActionByIdOrName returned a rejection.
static void CheckDispatchErrors(string file)
{
    var loader = new AssemblyLoadContext("Quicker adapter test", isCollectible: true);
    try
    {
        var dll = loader.LoadFromAssemblyPath(Path.GetFullPath(file));
        var method = dll.GetType("Quicker.PluginSdk.Host.QuickerActionRunner", true)!
            .GetMethod("TryInvokeExecuteActionByIdOrName", BindingFlags.NonPublic | BindingFlags.Static)!;
        var target = new ActionStub();
        object? Call(string id) => method.Invoke(null, [target, id, "参数", false, true]);
        Check(Call("accepted") is true, "Accepted action rejected");
        try { Call("missing"); }
        catch (TargetInvocationException e) when (e.InnerException?.Message == "action not found")
        {
            Check(target.Calls == 2, "Unexpected repeat");
            return;
        }
        throw new Exception("The Quicker SDK ignored the action error. Update QUICKER_SDK_ROOT.");
    }
    finally { loader.Unload(); }
}

// Inspect the two versions without loading the Quicker host or running any action.
foreach (var folder in args)
{
    var main = Directory.EnumerateFiles(folder, "IntelliTools.*.dll")
        .Single(f => !Path.GetFileName(f).StartsWith("IntelliTools.Quicker."));
    var adapter = Directory.EnumerateFiles(folder, "IntelliTools.Quicker.*.dll").Single();
    CheckAssembly(main, "IntelliTools", "Launcher", ("RunRustWithInstallFromAction", 5), ("RunRustFromAction", 5),
        ("TryToggleConnectedRustClipboard", 1), ("InstallRustBackend", 1), ("Run", 4), ("Run", 3));
    CheckAssembly(adapter, "IntelliTools.Quicker", "AssemblyLoader", ("Register", 1), ("PreProcess", 2));
    CheckAssembly(adapter, "IntelliTools.Quicker", "Bootstrap", ("Run", 3));
    Check(AssemblyName.GetAssemblyName(main).Version == AssemblyName.GetAssemblyName(adapter).Version, "Mismatched adapter");
    if (folder.Contains("net10", StringComparison.OrdinalIgnoreCase)) CheckDispatchErrors(main);
    var loader = new AssemblyLoadContext("Action pipe test", isCollectible: true);
    try
    {
        var dll = loader.LoadFromAssemblyPath(Path.GetFullPath(main));
        await ActionPipeTests.RunAsync(dll.GetType("EaClip.Quicker.Rpc.ActionPipe", true));
        Console.WriteLine($"Action pipe passed for {Path.GetFileName(folder)}.");
    }
    finally { loader.Unload(); }
}

BootstrapTests.Run();
Console.WriteLine("Isolated clipboard bootstrap tests passed.");

var old = new ConnectionStub();
var current = new ConnectionStub();
var legacy = new IntelliTools.Rpc.ClipHostTauriRpcClientHostedService();
AppDomain.CurrentDomain.SetData("ClipHostRustLocalConnector", legacy);
var v1 = new Version(1, 0, 0, 0);
var v2 = new Version(1, 0, 1, 0);
int dispatched = 0;
bool Launch(object context, string command, bool useParameter)
{
    dispatched++;
    return command == "clip toggle" && useParameter;
}
ActionEntry.Publish(v1, Launch, () => old);
Check(legacy.Disposed, "The old Rust callback must not reconnect");
ActionEntry.Publish(v1, Launch, () => throw new Exception("Duplicate connection"));
ActionEntry.Publish(v2, Launch, () => current);
ActionEntry.Publish(v1, Launch, () => throw new Exception("Downgrade"));
Check(old.Disposed && !current.Disposed, "Connector replacement");
var entry = (Tuple<Version, Func<object, string, bool, string, bool>>)AppDomain.CurrentDomain.GetData("ClipHost.ActionEntry.rust")!;
Check(!entry.Item2(new object(), "clip toggle", true, "2.0.0.0"), "Minimum launcher version ignored");
Check(entry.Item2(new object(), "clip toggle", true, v2.ToString()) && dispatched == 1, "Hot dispatch");

var manual = new LaunchContext("test-id", 42, 2, false);
var command = new LaunchRequest("clip toggle\r\nclip toggle", manual);
Check(command.Lines(true).SequenceEqual(["clip show", "clip toggle"]), "Only first cold toggle becomes show");
Check(command.Lines(false).SequenceEqual(["clip toggle", "clip toggle"]), "Hot toggle must remain unchanged");
Check(!command.IsHot && !LaunchRequest.NeedsForeground("search show\nclip hide"), "Never grant focus for a batch");
Check(new LaunchRequest("clip show_or_hide", manual).Lines(true).Single() == "clip show", "Legacy cold command");
Check(!new LaunchRequest("clip toggle", manual).StartInfo().UseShellExecute, "Shell activation");
Check(command.StartInfo().Arguments == "" && command.StartInfo().FileName == Desktop.Executable, "Manual startup");
Check(new LaunchRequest("clip toggle", new LaunchContext(null, 0, 0, true)).StartInfo().Arguments == "--background", "Automatic startup");
Check(JObject.FromObject(manual).Properties().Select(p => p.Name).Order()
    .SequenceEqual(["ActionId", "IsAutomaticRun", "TargetWindowHandle", "TriggerType"]), "Unexpected action context");
foreach (var line in new[] { "search", "ceabox show", "search toggle -t all", "search show --focus-search --tab favorites" })
    Check(new LaunchRequest(line, manual).IsHot && LaunchRequest.NeedsForeground(line) &&
          new LaunchRequest(line, manual).StartInfo().Arguments == "--background", $"Search handoff: {line}");
foreach (var line in new[] { "search hide", "search none", "clip show", "searching", "search --tab", "search show wrong" })
    Check(!LaunchRequest.NeedsForeground(line), $"Unexpected foreground permission: {line}");

var dev = Path.Combine(Path.GetTempPath(), "registered host", "cliphost-gpui.exe");
var registration = new JObject { ["executable"] = dev, ["profile"] = "debug", ["apiPort"] = 28965 };
var health = new JObject { ["service"] = "intellitools-cliphost-tauri", ["isDebugConfiguration"] = true };
Check(Desktop.Trusted(dev, Desktop.DevelopmentPath(registration), health), "Dev registration");
health["isDebugConfiguration"] = false;
Check(!Desktop.Trusted(dev, dev, health) && Desktop.Trusted(Desktop.Executable, null, health), "Release image restriction");
health["service"] = "other";
Check(!Desktop.Trusted(Desktop.Executable, null, health), "Wrong service");
foreach (var invalid in new[] { "cliphost-gpui.exe", @"C:\dev\fake.exe", "C:\\x\" --exit\\cliphost-gpui.exe" })
    Check(Desktop.DevelopmentPath(new JObject { ["executable"] = invalid }) == null, "Invalid registration");
registration["apiPort"] = "28965";
Check(Desktop.DevelopmentPath(registration) == null, "Wrong registration type");
var programsRoot = Directory.CreateTempSubdirectory("eaclip-install-").FullName;
var currentInstall = Path.Combine(programsRoot, "EaClip");
var oldInstall = Path.Combine(programsRoot, "ClipHostRust");
Check(Desktop.ResolveInstallDirectory(programsRoot) == currentInstall, "Fresh install path");
Directory.CreateDirectory(oldInstall);
File.WriteAllText(Path.Combine(oldInstall, "cliphost-app.exe"), "");
Check(Desktop.ResolveInstallDirectory(programsRoot) == oldInstall, "Reuse existing install");
Directory.CreateDirectory(currentInstall);
File.WriteAllText(Path.Combine(currentInstall, "cliphost-app.exe"), "");
Check(Desktop.ResolveInstallDirectory(programsRoot) == currentInstall, "Prefer current install");
Directory.Delete(programsRoot, true);
using (var listener = new TcpListener(IPAddress.Loopback, 0))
{
    listener.Start();
    Check(HostProcess.Listener(((IPEndPoint)listener.LocalEndpoint).Port) == Environment.ProcessId, "Listener identity");
    using var me = new HostProcess(Environment.ProcessId);
    Check(!me.Exited() && string.Equals(me.Image, Environment.ProcessPath, StringComparison.OrdinalIgnoreCase), "Held process identity");
}

// A simulated clock keeps readiness checks deterministic even on a busy build machine.
long elapsed = 0;
var delays = new List<int>();
void Sleep(int delay) { delays.Add(delay); elapsed += delay; }
Desktop.WaitUntilReady(() => elapsed >= 850, () => 0, 1000, () => elapsed, Sleep);
Check(delays.SequenceEqual(Enumerable.Repeat(20, 10).Concat(Enumerable.Repeat(40, 15)).Append(80)),
    "Elevation handoff must wait for a verified listener with bounded backoff");
elapsed = 0;
delays.Clear();
try
{
    Desktop.WaitUntilReady(() => { elapsed += 6; return false; }, () => null, 43, () => elapsed, Sleep);
    throw new Exception("Readiness timeout ignored");
}
catch (TimeoutException)
{
    Check(delays.SequenceEqual([20, 11]) && elapsed == 43, "Probe time must count toward the deadline");
}
try
{
    Desktop.WaitUntilReady(() => throw new Exception("Probe after failed launch"), () => 7,
        1000, () => elapsed, Sleep);
    throw new Exception("Failed process exit ignored");
}
catch (InvalidOperationException error) when (error.Message.Contains("7")) { }

var queue = new Backend.Queue();
var completed = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
var order = new List<int>();
queue.Post(() => { order.Add(1); throw new IOException("synthetic"); }, _ => order.Add(2));
queue.Post(() => { order.Add(3); completed.SetResult(); }, ex => completed.SetException(ex));
await completed.Task.WaitAsync(TimeSpan.FromSeconds(3));
Check(order.SequenceEqual([1, 2, 3]), "FIFO recovery after failure");
Console.WriteLine($"Launcher contracts passed ({args.Length} output directories).");
InstallationTests.Run();
Console.WriteLine("Isolated installer tests passed.");
if (args.Length == 0)
{
    await ActionPipeTests.RunAsync();
    Console.WriteLine("Isolated action pipe tests passed.");
}
