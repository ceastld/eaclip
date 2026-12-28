using System.IO;
using System.Text;

namespace EaClip.Quicker.Installation;

// The launcher owns the startup mutex and process lifetime. Installation runs
// on its worker, never on Quicker's dispatcher.
internal static class Installer
{
    internal const string Executable = "cliphost-app.exe";
    internal const string Manifest = "build-info.json";

    internal static string Ensure(Version minimum, Version launcherVersion, string directory,
        Func<bool> stop, Action restart) =>
        EnsureFrom(minimum, launcherVersion, directory, stop, restart, Packages.Lookup, Packages.Download);

    internal static string EnsureFrom(Version minimum, Version launcherVersion, string directory,
        Func<bool> stop, Action restart, Func<string, string, Packages.Offer> lookup,
        Action<Uri, string, long?> download)
    {
        var root = LocalDirectory(directory);
        var installed = Installed(root);
        minimum = Packages.VersionOf(minimum.ToString());
        if (installed != null && installed.Version >= minimum)
        {
            // Repair a damaged newer installation only from its version or later.
            minimum = installed.Version;
            try
            {
                installed.Verify(root, launcherVersion);
                if (installed.HasIdentity) return Path.Combine(root, Executable);
            }
            catch (IOException) { }
            catch (InvalidDataException) { }
        }

        var work = LocalDirectory(Path.Combine(Path.GetTempPath(), "EaClip-" + Guid.NewGuid().ToString("N")));
        try
        {
            var package = Packages.Fetch(work, minimum, launcherVersion, lookup, download);
            // A local installation failure must never trigger a second download or stop.
            Install(package, launcherVersion, root, stop, restart);
            return Path.Combine(root, Executable);
        }
        finally { Clean(work); }
    }

    internal static void Prepare(string packageExe, Version launcherVersion, string directory,
        Func<bool> stop, Action restart)
    {
        if (!string.Equals(Path.GetFileName(packageExe), Executable, StringComparison.OrdinalIgnoreCase))
            throw new InvalidDataException("Expected an EaClip executable.");
        var source = LocalDirectory(Path.GetDirectoryName(packageExe) ?? "");
        var root = LocalDirectory(directory);
        // ClipHost can pass the path just returned by InstallRustBackend.
        // Only that exact directory may contain standalone diagnostics.
        var installed = string.Equals(source, root, StringComparison.OrdinalIgnoreCase);
        var package = Payload.Read(source, installed);
        package.Verify(source, launcherVersion);
        if (!installed) Install(package, launcherVersion, root, stop, restart);
    }

    private static Payload? Installed(string directory)
    {
        var manifest = Path.Combine(directory, Manifest);
        RejectLink(manifest);
        return File.Exists(manifest) ? Payload.Read(directory, installed: true) : null;
    }

    private static void Install(Payload source, Version launcher, string root, Func<bool> stop, Action restart)
    {
        var current = Installed(root);
        if (current != null && current.Version > source.Version)
        {
            current.Verify(root, launcher);
            return;
        }
        if (current != null && current.SameFiles(source))
        {
            try { current.Verify(root, launcher); return; }
            catch (IOException) { }
            catch (InvalidDataException) { }
        }
        if (string.Equals(root, source.Directory, StringComparison.OrdinalIgnoreCase))
            throw new InvalidOperationException("The package and installation directories must be separate.");

        // Stage on the same volume. Replace individual files by rename so
        // unmanaged files, user data and the previous bytes survive a failed update.
        var work = LocalDirectory(root + ".update-" + Guid.NewGuid().ToString("N"));
        var backup = Path.Combine(work, "backup");
        var changes = new Stack<(string Path, string? Backup)>();
        bool stopped = false, keepBackup = false;
        try
        {
            Directory.CreateDirectory(backup);
            foreach (var name in source.Names)
            {
                var from = Path.Combine(source.Directory, name);
                RejectLink(from);
                File.Copy(from, Path.Combine(work, name));
            }
            File.WriteAllText(Path.Combine(work, Manifest), source.Json, new UTF8Encoding(false));
            source.Verify(work, launcher);
            stopped = stop();
            LocalDirectory(root);
            Directory.CreateDirectory(root);
            foreach (var name in source.Names.Concat(new[] { Manifest }))
            {
                var staged = Path.Combine(work, name);
                var target = Path.Combine(root, name);
                RejectLink(target);
                if (File.Exists(target))
                {
                    var old = Path.Combine(backup, name);
                    changes.Push((target, old));
                    File.Replace(staged, target, old);
                }
                else
                {
                    File.Move(staged, target);
                    changes.Push((target, null));
                }
            }
            source.Verify(root, launcher);
        }
        catch (Exception error)
        {
            var failures = new List<Exception> { error };
            foreach (var change in changes)
            {
                try
                {
                    RejectLink(change.Path);
                    if (change.Backup == null) File.Delete(change.Path);
                    else if (File.Exists(change.Backup))
                    {
                        if (File.Exists(change.Path)) File.Replace(change.Backup, change.Path, null);
                        else File.Move(change.Backup, change.Path);
                    }
                }
                catch (Exception restoreError) { failures.Add(restoreError); }
            }
            if (failures.Count != 1)
            {
                keepBackup = true;
                throw new AggregateException("EaClip rollback incomplete. Backups retained at " + backup, failures);
            }
            if (stopped)
            {
                try { restart(); }
                catch (Exception restartError)
                {
                    throw new AggregateException("EaClip was restored but could not restart.", error, restartError);
                }
            }
            throw;
        }
        finally { if (!keepBackup) Clean(work); }
    }

    private static void Clean(string work)
    {
        try { Directory.Delete(work, recursive: true); }
        catch (IOException) { }
        catch (UnauthorizedAccessException) { }
    }

    private static string LocalDirectory(string path)
    {
        if (path.Length < 3 || path[1] != ':' || (path[2] != '\\' && path[2] != '/'))
            throw new InvalidDataException("Expected an absolute local EaClip directory.");
        var full = Path.GetFullPath(path).TrimEnd('\\');
        if (full.Length <= 3) throw new InvalidDataException("A drive root is not an installation directory.");
        for (string? current = full; current != null; current = Path.GetDirectoryName(current))
            RejectLink(current);
        return full;
    }

    internal static void RejectLink(string path)
    {
        FileAttributes attributes;
        try { attributes = File.GetAttributes(path); }
        catch (FileNotFoundException) { return; }
        catch (DirectoryNotFoundException) { return; }
        if ((attributes & (FileAttributes.ReparsePoint | FileAttributes.Offline | (FileAttributes)0x440000)) != 0)
            throw new InvalidOperationException("The EaClip package path contains a link or offline file.");
    }
}
