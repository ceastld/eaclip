using IntelliTools.Quicker;
using Quicker.Public.Interfaces;

internal static class BootstrapTests
{
    private sealed class Context : IActionContext
    {
        public readonly List<string> Hosts = new();
        public void Record(string command, bool useParam, bool sent, string host)
        {
            Check(command == "clip toggle" && useParam && !sent, "Changed clipboard action parameters");
            Check(!Monitor.IsEntered(AppDomain.CurrentDomain), "Dispatched under lock");
            Hosts.Add(host);
        }
    }

    public static void Run()
    {
        const string key = "EaClip.Clipboard.v1";
        var domain = AppDomain.CurrentDomain;
        var previous = domain.GetData(key);
        var version = typeof(Bootstrap).Assembly.GetName().Version!;
        CheckWrongPair(version);
        var first = new Context();
        var next = new Context();
        try
        {
            domain.SetData(key, Tuple.Create(new Version(0, 1, 0, 0),
                new Action<object, string>((_, _) => throw new Exception("Stale launcher reused"))));
            foreach (var invalid in new[] { "1.0.0.1", "1.0", "bad" })
            {
                try { Bootstrap.Run(first, "0.34.9.0", invalid); }
                catch (InvalidOperationException) { continue; }
                throw new Exception("Invalid launcher floor accepted");
            }
            Bootstrap.Run(first, "0.34.9.0", "0.9.0.0");
            var cached = (Tuple<Version, Action<object, string>>)domain.GetData(key)!;
            Check(cached.Item1 == version, "Cached the floor instead of the installed launcher");
            cached.Item2(next, "0.35.0.0");
            Bootstrap.Run(next, "0.36.0.0", version.ToString());
            Check(ReferenceEquals(cached, domain.GetData(key)), "Replaced equal launcher");
            Check(first.Hosts.SequenceEqual(["0.34.9.0"]) && next.Hosts.SequenceEqual(["0.35.0.0", "0.36.0.0"]),
                "Context or host version was cached, or a command was dispatched twice");

            int calls = 0;
            var newer = Tuple.Create(new Version(2, 0, 0, 0), new Action<object, string>((_, _) =>
            {
                calls++;
                throw new IOException("Synthetic dispatch failure");
            }));
            domain.SetData(key, newer);
            try { Bootstrap.Run(next, "0.37.0.0", version.ToString()); }
            catch (IOException) when (calls == 1 && ReferenceEquals(newer, domain.GetData(key)))
            {
                Check(next.Hosts.Count == 2, "Fell back after dispatch");
                return;
            }
            throw new Exception("Newer launcher replaced or failure suppressed");
        }
        finally { domain.SetData(key, previous); }
    }

    private static void CheckWrongPair(Version version)
    {
        var folder = Directory.CreateTempSubdirectory("eaclip-launcher-test-");
        try
        {
            var path = Path.Combine(folder.FullName, $"IntelliTools.{version}.dll");
            File.Copy(typeof(Bootstrap).Assembly.Location, path);
            try { Bootstrap.Bind(folder.FullName, version); }
            catch (InvalidDataException) { return; }
            throw new Exception("Launcher with wrong assembly identity accepted");
        }
        finally { folder.Delete(true); }
    }

    private static void Check(bool ok, string detail)
    {
        if (!ok) throw new Exception(detail);
    }
}
