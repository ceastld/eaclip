using System.IO;
using EaClip.Quicker.Installation;

namespace EaClip.Quicker;

// Preserve action order across startup, visibility changes and exit. Reuse a
// live, verified installation without hashing the executable on every click.
internal sealed class Backend(Version minimum, string? package = null)
{
    internal static readonly Version Version = typeof(Backend).Assembly.GetName().Version!;
    private static readonly Mutex Startup = new(false, @"Local\ClipHostRust_Startup_28965");
    private static readonly Queue Commands = new();
    private static Backend? last;
    internal static Backend? Last => Volatile.Read(ref last);
    private Version Minimum => minimum;
    private string? Package => package;

    internal static Backend FromPackage(string path)
    {
        if (string.IsNullOrEmpty(path) || !Path.IsPathRooted(path) || Path.GetPathRoot(path)!.Length < 3 ||
            !Installer.Executable.Equals(Path.GetFileName(path), StringComparison.OrdinalIgnoreCase))
            throw new ArgumentException("需要完整的 EaClip 依赖包程序路径。", nameof(path));
        return new Backend(new Version(0, 0, 0, 0), Path.GetFullPath(path));
    }

    private bool CanReuse => Last is { } previous && previous.Minimum >= minimum && Desktop.HasSession
        && string.Equals(previous.Package, package, StringComparison.OrdinalIgnoreCase);

    internal void Enqueue(LaunchRequest request, Action publish, Action<Exception> error) =>
        Commands.Post(() =>
        {
            if (request.Command is "cliphost exit" or "cliphost exit --force")
            {
                WithStartupLock(() => Desktop.Stop(update: false, force: request.Command.EndsWith("--force", StringComparison.Ordinal)));
                return;
            }
            if (request.Command != "打开依赖文件夹" && CanReuse && Desktop.TrySend(request)) return;
            WithStartupLock(() =>
            {
                Install(request);
                if (request.Command != "打开依赖文件夹") Desktop.StartAndSend(request);
            });
            if (request.Command == "打开依赖文件夹")
            {
                Desktop.Open(package == null ? Desktop.InstallDirectory : Path.GetDirectoryName(package)!);
                return;
            }
            publish();
            Volatile.Write(ref last, this);
        }, error);

    internal string InstallOnly()
    {
        WithStartupLock(() => Install(new LaunchRequest("", null)));
        return Desktop.Executable;
    }

    private void Install(LaunchRequest request)
    {
        void Restart() => Desktop.Restart(request);
        if (package == null)
            Installer.Ensure(minimum, Version, Desktop.InstallDirectory, Desktop.StopForUpdate, Restart);
        else
            Installer.Prepare(package, Version, Desktop.InstallDirectory, Desktop.StopForUpdate, Restart);
    }

    private static void WithStartupLock(Action action)
    {
        try
        {
            if (!Startup.WaitOne(TimeSpan.FromMinutes(6))) throw new TimeoutException("EaClip 安装任务尚未完成。");
        }
        catch (AbandonedMutexException) { /* current thread owns the mutex */ }
        try { action(); }
        finally { Startup.ReleaseMutex(); }
    }

    internal sealed class Queue
    {
        private Task tail = Task.CompletedTask;

        internal void Post(Action work, Action<Exception> report)
        {
            lock (this)
                tail = tail.ContinueWith(_ =>
                {
                    try { work(); }
                    catch (Exception ex) { report(ex); }
                }, CancellationToken.None, TaskContinuationOptions.None, TaskScheduler.Default);
        }
    }
}
