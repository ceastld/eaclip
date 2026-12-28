using System.IO;
using System.Security.Cryptography;
using Newtonsoft.Json;
using Newtonsoft.Json.Linq;

namespace EaClip.Quicker.Installation;

// The published Quicker dependency is flat and currently x64, including on
// emulated hosts. The independent ARM64 distribution is paused.
internal sealed class Payload
{
    internal const string PackageName = "cea.cliphost.rust";
    internal readonly string Directory;
    internal readonly string Json;
    internal readonly Version Version;
    internal readonly bool HasIdentity;
    private readonly Version _launcher;
    private readonly bool _x64;
    private readonly Dictionary<string, (long Size, string Hash)> _files = new(StringComparer.OrdinalIgnoreCase);
    internal IEnumerable<string> Names => _files.Keys;

    internal static Payload Read(string directory, bool installed = false)
    {
        var path = Path.Combine(directory, Installer.Manifest);
        Installer.RejectLink(path);
        if (new FileInfo(path).Length > 4 * 1024 * 1024)
            throw new InvalidDataException("The EaClip manifest is too large.");
        try { return new Payload(directory, File.ReadAllText(path), installed); }
        catch (JsonException ex) { throw new InvalidDataException("Invalid EaClip manifest.", ex); }
    }

    private Payload(string directory, string json, bool installed)
    {
        Directory = directory;
        Json = json;
        var info = JObject.Parse(json);
        var identity = info.Value<string>("packageName");
        HasIdentity = !string.IsNullOrEmpty(identity);
        if (HasIdentity ? identity != PackageName && !(installed && identity == PackageName + ".arm64") : !installed)
            throw new InvalidDataException("Unexpected EaClip package identity.");
        // Older standalone manifests lack packageName. Preserve their version
        // and launcher floor even when replacing an old architecture.
        Version = ReadVersion("version");
        _launcher = ReadVersion("launcherVersion");
        Version ReadVersion(string key)
        {
            var raw = info.Value<string>(key);
            if (!HasIdentity && string.IsNullOrEmpty(raw)) return new Version(0, 0, 0, 0);
            return Packages.VersionOf(raw, requireRevision: HasIdentity);
        }
        _x64 = (!HasIdentity || identity == PackageName)
            && info.Value<string>("architecture") is null or "" or "x64"
            && info.Value<string>("target") is null or "" or "x86_64-pc-windows-msvc";
        if (info["files"] is not JArray files || files.Count is < 1 or > 128)
            throw new InvalidDataException("Invalid EaClip file list.");
        long remaining = Packages.MaxExpanded;
        foreach (var entry in files)
        {
            var name = entry.Value<string>("name") ?? "";
            var hash = entry.Value<string>("sha256") ?? "";
            var size = entry.Value<long?>("sizeBytes") ?? -1;
            // The standalone installer shares this directory. Its manifest can
            // also cover diagnostics and license text, never shipped via Quicker.
            if (!(IsBinary(name) || installed && IsStandaloneFile(name))
                || _files.ContainsKey(name) || size <= 0 || size > remaining
                || hash.Length != 64 || !hash.All(Uri.IsHexDigit))
                throw new InvalidDataException("Invalid EaClip file entry.");
            _files.Add(name, (size, hash.ToUpperInvariant()));
            remaining -= size;
        }
        if (!string.Equals(info.Value<string>("executable"), Installer.Executable, StringComparison.OrdinalIgnoreCase)
            || !_files.TryGetValue(Installer.Executable, out var exe)
            || !string.Equals(info.Value<string>("sha256"), exe.Hash, StringComparison.OrdinalIgnoreCase))
            throw new InvalidDataException("EaClip executable identity or checksum disagrees with the manifest.");
    }

    private static bool IsStandaloneFile(string name) => name is
        "Start-ClipHostDiagnostics.cmd" or "Start-ClipHostDiagnostics.ps1" or
        "THIRD_PARTY_NOTICES.md" or "LICENSE-RaiShot.txt" or "THIRD_PARTY_NOTICES-RaiShot.md" or
        "LICENSE-OmniTrigger.txt" or "LICENSE-GPUI-APACHE.txt" or "LICENSE-ONNXRuntime.txt" or "THIRD-PARTY-ONNXRuntime.txt";

    internal static bool IsBinary(string name)
    {
        if (Installer.Executable.Equals(name, StringComparison.OrdinalIgnoreCase)
            || "eaclip-cli.exe".Equals(name, StringComparison.OrdinalIgnoreCase)) return true;
        if (!name.EndsWith(".dll", StringComparison.OrdinalIgnoreCase) || name.Length <= 4
            || name.Any(c => !(c is >= 'a' and <= 'z' or >= 'A' and <= 'Z' or >= '0' and <= '9' or '_' or '-' or '.')))
            return false;
        var stem = name.Split('.')[0].ToUpperInvariant();
        return stem is not ("" or "CON" or "PRN" or "AUX" or "NUL")
            && !(stem.Length == 4 && (stem.StartsWith("COM", StringComparison.Ordinal)
                || stem.StartsWith("LPT", StringComparison.Ordinal)) && char.IsDigit(stem[3]));
    }

    internal bool SameFiles(Payload other) => HasIdentity && _x64 && Version == other.Version
        && _launcher == other._launcher && _files.Count == other._files.Count
        && _files.All(file => other._files.TryGetValue(file.Key, out var data) && data == file.Value);

    internal void Verify(string directory, Version launcher)
    {
        if (launcher < _launcher)
            throw new InvalidOperationException("EaClip requires launcher " + _launcher + " or later.");
        if (!_x64) throw new InvalidDataException("Expected an x64 EaClip package.");
        if (!_files.ContainsKey("vcruntime140.dll"))
            throw new InvalidDataException("Missing required VC runtime in the EaClip manifest.");
        foreach (var entry in _files)
        {
            var path = Path.Combine(directory, entry.Key);
            Installer.RejectLink(path);
            using var file = File.OpenRead(path);
            if (file.Length != entry.Value.Size || !IsStandaloneFile(entry.Key) && !IsX64(file))
                throw new InvalidDataException("Invalid EaClip binary: " + entry.Key);
            file.Position = 0;
            using var hash = SHA256.Create();
            if (BitConverter.ToString(hash.ComputeHash(file)).Replace("-", "") != entry.Value.Hash)
                throw new InvalidDataException("EaClip checksum mismatch: " + entry.Key);
        }
        var manifest = Path.Combine(directory, Installer.Manifest);
        Installer.RejectLink(manifest);
        if (File.ReadAllText(manifest) != Json) throw new InvalidDataException("EaClip manifest changed.");
    }

    private static bool IsX64(Stream file)
    {
        using var reader = new BinaryReader(file, System.Text.Encoding.UTF8, leaveOpen: true);
        if (file.Length < 64 || reader.ReadUInt16() != 0x5a4d) return false;
        file.Position = 0x3c;
        var offset = reader.ReadInt32();
        if (offset < 64 || offset > file.Length - 26) return false;
        file.Position = offset;
        if (reader.ReadUInt32() != 0x4550 || reader.ReadUInt16() != 0x8664) return false;
        file.Position = offset + 20L;
        var size = reader.ReadUInt16();
        return size >= 2 && size <= file.Length - offset - 24
            && (reader.ReadUInt16() & 2) != 0 && reader.ReadUInt16() == 0x20b;
    }
}
