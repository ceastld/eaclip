using System.IO;
using System.IO.Compression;
using System.Net.Http;
using System.Reflection;

namespace EaClip.Quicker.Installation;

internal static class Packages
{
    private const long MaxArchive = 512L * 1024 * 1024;
    internal const long MaxExpanded = 2 * MaxArchive;

    internal sealed class Offer
    {
        internal string Name = "";
        internal string Version = "";
        internal long Size;
        internal string[] Links = Array.Empty<string>();
    }

    internal static Version VersionOf(string? value, bool requireRevision = false)
    {
        if (value == null || value.Any(c => c != '.' && (c < '0' || c > '9'))
            || !Version.TryParse(value, out var v) || v.Build < 0 || requireRevision && v.Revision < 0)
            throw new InvalidDataException("Invalid EaClip package version.");
        return v.Revision < 0 ? new Version(v.Major, v.Minor, v.Build, 0) : v;
    }

    // Quicker authenticates its own lookup. No account state or HTTP headers
    // are copied to the independent download client. Release builds may rename
    // WebConnector, so also identify it by FindPackage's async state machine.
    internal static Offer Lookup(string name, string minimum)
    {
        var host = AppDomain.CurrentDomain.GetAssemblies().Single(a => a.GetName().Name == "Quicker");
        Type[] types;
        try { types = host.GetTypes(); }
        catch (ReflectionTypeLoadException ex) { types = ex.Types.OfType<Type>().ToArray(); }
        var lookup = ResolveLookup(types);
        // Start FindPackage off the dispatcher so the synchronous install entry
        // can wait for it even when called from Quicker's UI thread.
        var call = Task.Run(() => lookup.Invoke(null, new object[] { name, minimum }));
        var task = (Task)call.GetAwaiter().GetResult()!;
        task.GetAwaiter().GetResult();

        static object? Get(object? obj, string key) => obj?.GetType().GetProperty(key)?.GetValue(obj);
        var response = Get(task, "Result");
        var data = Get(response, "Data");
        if (Get(response, "IsSuccess") is not true || data == null
            || Get(data, "RunAsAdmin") is true || !string.IsNullOrWhiteSpace(Get(data, "InstallCommand") as string))
            throw new InvalidDataException("Quicker did not return a passive EaClip package.");
        return new Offer
        {
            Name = Get(data, "Name") as string ?? "",
            Version = Get(data, "Version") as string ?? "",
            Size = Convert.ToInt64(Get(data, "FileSize")),
            Links = (Get(data, "DownloadLinks") as IEnumerable<string>)?.ToArray() ?? Array.Empty<string>()
        };
    }

    internal static MethodInfo ResolveLookup(IEnumerable<Type> types) =>
        types.Select(t => t.Name.StartsWith("<FindPackage>d__", StringComparison.Ordinal)
                ? t.DeclaringType : t.FullName == "Quicker.Domain.Services.WebConnector" ? t : null)
            .OfType<Type>().Distinct().Where(t => t.IsAbstract && t.IsSealed && !t.ContainsGenericParameters)
            .SelectMany(t => t.GetMethods(BindingFlags.Static | BindingFlags.Public |
                BindingFlags.NonPublic | BindingFlags.DeclaredOnly))
            .Single(method =>
            {
                var args = method.GetParameters();
                var task = method.ReturnType;
                if (method.ContainsGenericParameters || args.Length != 2 || args.Any(a => a.ParameterType != typeof(string))
                    || !task.IsGenericType || task.GetGenericTypeDefinition() != typeof(Task<>)) return false;
                var result = task.GetGenericArguments()[0];
                return result.IsGenericType && result.GetGenericTypeDefinition().FullName == "Quicker.Common.Vm.ApiResult`1"
                    && result.GetGenericArguments()[0].FullName == "Quicker.Common.Vm.Depd.PackageInfoDto";
            });

    internal static Payload Fetch(string work, Version minimum, Version launcher,
        Func<string, string, Offer> lookup, Action<Uri, string, long?> download)
    {
        var failures = new List<string>();
        Payload? TryFetch(string link, Version version, long? size)
        {
            try
            {
                var uri = Address(link);
                var attempt = Directory.CreateDirectory(Path.Combine(work, Guid.NewGuid().ToString("N"))).FullName;
                var zip = Path.Combine(attempt, "package.zip");
                download(uri, zip, size);
                var bytes = new FileInfo(zip).Length;
                if (bytes is <= 0 or > MaxArchive || size.HasValue && size != bytes)
                    throw new InvalidDataException("Invalid archive size.");
                var dir = Path.Combine(attempt, "payload");
                Extract(zip, dir);
                var package = Payload.Read(dir);
                if (package.Version != version) throw new InvalidDataException("Incorrect package version.");
                package.Verify(dir, launcher);
                return package;
            }
            catch (Exception ex)
            {
                // Exception messages can include signed links.
                failures.Add(ex.GetType().Name);
                return null;
            }
        }
        try
        {
            var offer = lookup(Payload.PackageName, minimum.ToString(3));
            var version = VersionOf(offer.Version);
            if (offer.Name != Payload.PackageName || version < minimum || offer.Size is <= 0 or > MaxArchive)
                throw new InvalidDataException("Unexpected Quicker package metadata.");
            foreach (var link in offer.Links)
                if (TryFetch(link, version, offer.Size) is { } package) return package;
        }
        catch (Exception ex) { failures.Add(ex.GetType().Name); }
        if (minimum.Revision == 0)
        {
            var mirror = "https://cnb.cool/alinko-downloads/eaclip/-/releases/download/rust-v"
                + minimum.ToString(3) + "/ClipHostRust." + minimum.ToString(4) + ".zip";
            if (TryFetch(mirror, minimum, null) is { } package) return package;
        }
        throw new IOException($"Could not obtain EaClip {minimum} ({string.Join(", ", failures)}).");
    }

    internal static void Extract(string path, string directory)
    {
        using var file = File.OpenRead(path);
        using var zip = new ZipArchive(file, ZipArchiveMode.Read);
        if (zip.Entries.Count is < 1 or > 128) throw new InvalidDataException("Invalid EaClip archive size.");
        var names = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        long remaining = MaxExpanded;
        Directory.CreateDirectory(directory);
        foreach (var entry in zip.Entries)
        {
            var name = entry.FullName;
            if (!(name is Installer.Manifest or "SHA256SUMS.txt" or "README.txt" || Payload.IsBinary(name))
                || !names.Add(name) || entry.Length > remaining
                || (entry.ExternalAttributes >> 16 & 0xf000) == 0xa000
                || (entry.ExternalAttributes & (int)(FileAttributes.ReparsePoint | FileAttributes.Directory)) != 0)
                throw new InvalidDataException("Invalid EaClip archive entry.");
            remaining -= entry.Length;
            using var input = entry.Open();
            CopyLimited(input, Path.Combine(directory, name), entry.Length, CancellationToken.None);
        }
    }

    internal static Uri Address(string link)
    {
        if (!Uri.TryCreate(link, UriKind.Absolute, out var uri) || uri.Scheme != Uri.UriSchemeHttps
            || !string.IsNullOrEmpty(uri.UserInfo)) throw new InvalidDataException("Expected an HTTPS package URL.");
        var host = uri.IdnHost.TrimEnd('.').ToLowerInvariant();
        if (host is "downloads.alinko.cc" or "bitiful.net" or "bitiful.com"
            || host.EndsWith(".bitiful.net", StringComparison.Ordinal) || host.EndsWith(".bitiful.com", StringComparison.Ordinal))
            throw new InvalidDataException("This package mirror is no longer supported.");
        return uri;
    }

    internal static void Download(Uri uri, string path, long? expected)
    {
        using var client = new HttpClient(new HttpClientHandler { AllowAutoRedirect = false, UseCookies = false });
        using var timeout = new CancellationTokenSource(TimeSpan.FromMinutes(5));
        for (var redirects = 0; redirects <= 5; redirects++)
        {
            using var response = client.GetAsync(uri, HttpCompletionOption.ResponseHeadersRead, timeout.Token).GetAwaiter().GetResult();
            if ((int)response.StatusCode is >= 300 and < 400 && response.Headers.Location is { } next)
            {
                uri = Address(new Uri(uri, next).AbsoluteUri);
                continue;
            }
            response.EnsureSuccessStatusCode();
            var length = response.Content.Headers.ContentLength;
            if (length > MaxArchive || length.HasValue && expected.HasValue && length != expected)
                throw new InvalidDataException("Unexpected download length.");
            using var input = response.Content.ReadAsStreamAsync().GetAwaiter().GetResult();
            CopyLimited(input, path, expected ?? length, timeout.Token);
            return;
        }
        throw new HttpRequestException("Too many EaClip download redirects.");
    }

    private static void CopyLimited(Stream input, string path, long? expected, CancellationToken token)
    {
        using var output = new FileStream(path, FileMode.CreateNew, FileAccess.Write, FileShare.None);
        var buffer = new byte[65536];
        int count;
        while ((count = input.ReadAsync(buffer, 0, buffer.Length, token).GetAwaiter().GetResult()) != 0)
        {
            if (output.Length + count > (expected ?? MaxArchive)) throw new InvalidDataException("Oversized EaClip file.");
            output.Write(buffer, 0, count);
        }
        if (expected.HasValue && output.Length != expected) throw new InvalidDataException("Incomplete EaClip file.");
    }
}
