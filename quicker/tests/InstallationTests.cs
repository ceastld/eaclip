using System.IO;
using System.IO.Compression;
using System.Security.Cryptography;
using EaClip.Quicker.Installation;
using Newtonsoft.Json.Linq;

internal static class InstallationTests
{
    private static readonly Version Launcher = new(1, 0, 0, 0);

    public static void Run()
    {
        var root = Path.Combine(Path.GetTempPath(), "eaclip-install-test-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(root);
        try
        {
            Check(Packages.VersionOf("1.2.3") == new Version(1, 2, 3, 0), "normalize stable version");
            foreach (var value in new[] { "1.0", "1.2.3-rc", "1.2.3/../../", "1.2.3.4.5" })
                Reject(() => Packages.VersionOf(value));
            foreach (var link in new[] { "http://example.test/x", "https://user@example.test/",
                "https://downloads.alinko.cc/x", "https://cdn.bitiful.net./x", "https://bitiful.com" })
                Reject(() => Packages.Address(link));
            var old = Package(root, "old", "1.0.0.0");
            var next = Package(root, "new", "1.0.1.0");
            InstallAndRepair(root, next);
            RollbackAndUpgrade(root, old, next);
            RejectBadPackages(root);
        }
        finally { Directory.Delete(root, true); }
    }

    private static void InstallAndRepair(string root, string package)
    {
        var archive = Path.Combine(root, "offline.zip");
        ZipFile.CreateFromDirectory(package, archive);
        var installed = Path.Combine(root, "installed");
        var version = new Version(1, 0, 1);
        int lookups = 0, downloads = 0, stops = 0;
        bool mirror = false;
        string Ensure() => Installer.EnsureFrom(version, Launcher, installed, () => { stops++; return false; },
            () => throw new Exception("Unexpected restart"), (name, minimum) =>
            {
                lookups++;
                Check(name == "cea.cliphost.rust" && minimum == "1.0.1", "official package identity");
                if (mirror) throw new IOException("Simulated lookup failure");
                return new Packages.Offer
                {
                    Name = name, Version = minimum, Size = new FileInfo(archive).Length,
                    Links = new[] { "http://example.test/ignored", "https://official.example.test/p.zip" }
                };
            }, (uri, path, expected) =>
            {
                downloads++;
                if (mirror)
                    Check(expected == null && uri.AbsoluteUri ==
                        "https://cnb.cool/alinko-downloads/eaclip/-/releases/download/rust-v1.0.1/ClipHostRust.1.0.1.0.zip",
                        "CNB stable fallback");
                else Check(uri.Host == "official.example.test" && expected == new FileInfo(archive).Length, "official URL");
                File.Copy(archive, path);
            });
        var exe = Ensure();
        Check(exe == Path.Combine(installed, Installer.Executable) && File.Exists(exe), "first install");
        Check(Ensure() == exe && lookups == 1 && stops == 1 && downloads == 1, "offline reuse");
        File.Delete(Path.Combine(installed, "vcruntime140.dll"));
        mirror = true;
        Check(Ensure() == exe && downloads == 2 && stops == 2, "repair incomplete install");
        Check(File.Exists(Path.Combine(installed, "vcruntime140.dll")), "runtime restored");
        File.Delete(exe);
        mirror = false;
        using var locked = File.Open(Path.Combine(installed, "vcruntime140.dll"), FileMode.Open, FileAccess.Read, FileShare.Read);
        Reject(() => Ensure());
        Check(downloads == 3 && !File.Exists(exe), "installation error must not retry download");
    }

    private static void RollbackAndUpgrade(string root, string old, string next)
    {
        var target = Path.Combine(root, "upgrade");
        var exe = Path.Combine(target, Installer.Executable);
        int stops = 0, restarts = 0;
        void Prepare(string dir) => Installer.Prepare(Path.Combine(dir, Installer.Executable), Launcher, target,
            () => { stops++; return File.Exists(exe); }, () => restarts++);
        Prepare(old);
        var preserved = Path.Combine(target, "application-data-root.json");
        File.WriteAllText(preserved, "preserve");
        using (File.Open(Path.Combine(target, "vcruntime140.dll"), FileMode.Open, FileAccess.Read, FileShare.Read))
            Reject(() => Prepare(next));
        Check(restarts == 1 && File.ReadAllBytes(exe).SequenceEqual(File.ReadAllBytes(Path.Combine(old, Installer.Executable))),
            "failed replacement restores files and restarts previous host");
        Prepare(next);
        Prepare(old);
        Check(stops == 3 && Payload.Read(target).Version == new Version(1, 0, 1, 0), "never downgrade");
        Check(File.ReadAllText(preserved) == "preserve", "unmanaged data retained");
        var path = Path.Combine(target, Installer.Manifest);
        var info = JObject.Parse(File.ReadAllText(path));
        var script = "Start-ClipHostDiagnostics.cmd";
        var content = "test-data"u8.ToArray();
        File.WriteAllBytes(Path.Combine(target, script), content);
        ((JArray)info["files"]!).Add(new JObject
        {
            ["name"] = script, ["sizeBytes"] = content.Length,
            ["sha256"] = Convert.ToHexString(SHA256.HashData(content))
        });
        File.WriteAllText(path, info.ToString());
        var reused = Installer.EnsureFrom(new Version(1, 0, 1), Launcher, target,
            () => throw new Exception("Unexpected stop"), () => throw new Exception("Unexpected restart"),
            (_, _) => throw new Exception("Unexpected lookup"), (_, _, _) => throw new Exception("Unexpected download"));
        Check(reused == exe, "standalone installer can share the program directory");
        Prepare(target);
        Check(stops == 3, "installed path from the ClipHost subprogram must not trigger reinstallation");
        Reject(() => Payload.Read(target));
        info.Remove("packageName");
        File.WriteAllText(path, info.ToString());
        Prepare(old);
        Check(stops == 3, "standalone version floor");
    }

    private static void RejectBadPackages(string root)
    {
        int stops = 0;
        void Prepare(string dir) => Installer.Prepare(Path.Combine(dir, Installer.Executable), Launcher,
            Path.Combine(root, "rejected"), () => { stops++; return false; }, () => { });
        var damaged = Package(root, "damaged", "1.0.0.0");
        File.WriteAllBytes(Path.Combine(damaged, Installer.Executable), Image(2));
        Reject(() => Prepare(damaged));
        var incomplete = Package(root, "incomplete", "1.0.1.0");
        var manifest = Path.Combine(incomplete, Installer.Manifest);
        var info = JObject.Parse(File.ReadAllText(manifest));
        info["files"]!.Single(f => (string?)f["name"] == "vcruntime140.dll").Remove();
        File.WriteAllText(manifest, info.ToString());
        Reject(() => Prepare(incomplete));
        Reject(() => Prepare(Package(root, "arm64", "1.0.1.0", machine: 0xaa64)));
        Reject(() => Prepare(Package(root, "launcher", "1.0.1.0", launcher: "2.0.0.0")));
        Check(stops == 0, "invalid package must not stop host");
        foreach (var name in new[] { "../a.dll", "C:bad.dll", "x/y.dll", "NUL.dll", "file.dll.", "a.db", "dev-host.json" })
        {
            var archive = Path.Combine(root, Guid.NewGuid().ToString("N") + ".zip");
            using (var zip = ZipFile.Open(archive, ZipArchiveMode.Create)) zip.CreateEntry(name);
            Reject(() => Packages.Extract(archive, Path.Combine(root, "unpack")));
        }
    }

    private static string Package(string root, string name, string version, ushort machine = 0x8664, string launcher = "1.0.0.0")
    {
        var directory = Directory.CreateDirectory(Path.Combine(root, name)).FullName;
        var files = new JArray();
        foreach (var file in new[] { Installer.Executable, "vcruntime140.dll" })
        {
            var bytes = Image((byte)Version.Parse(version).Build, machine);
            File.WriteAllBytes(Path.Combine(directory, file), bytes);
            files.Add(new JObject { ["name"] = file, ["sizeBytes"] = bytes.Length,
                ["sha256"] = Convert.ToHexString(SHA256.HashData(bytes)) });
        }
        var manifest = new JObject
        {
            ["packageName"] = Payload.PackageName, ["version"] = version, ["launcherVersion"] = launcher,
            ["executable"] = Installer.Executable, ["architecture"] = "x64", ["target"] = "x86_64-pc-windows-msvc",
            ["sha256"] = files[0]!["sha256"], ["files"] = files
        };
        File.WriteAllText(Path.Combine(directory, Installer.Manifest), manifest.ToString());
        return directory;
    }

    private static byte[] Image(byte marker, ushort machine = 0x8664)
    {
        var bytes = new byte[160];
        using var writer = new BinaryWriter(new MemoryStream(bytes));
        writer.Write((ushort)0x5a4d);
        writer.BaseStream.Position = 0x3c;
        writer.Write(64);
        writer.Write(0x4550);
        writer.Write(machine);
        writer.BaseStream.Position = 84;
        writer.Write((ushort)2);
        writer.Write((ushort)2);
        writer.Write((ushort)0x20b);
        writer.Write(marker);
        return bytes;
    }

    private static void Check(bool ok, string label)
    {
        if (!ok) throw new Exception("Failed installation check: " + label);
    }

    private static void Reject(Action work)
    {
        try { work(); }
        catch (Exception ex) when (ex is InvalidDataException or IOException or InvalidOperationException) { return; }
        throw new Exception("Unexpected acceptance of an invalid installation.");
    }
}
