using System.Diagnostics;
using System.Text.RegularExpressions;

namespace EaClip.Quicker;

// Only these four values cross the process boundary. Never keep a live
// IActionContext after the Quicker action has returned.
internal sealed class LaunchContext(string? actionId, long target, int trigger, bool automatic)
{
    public string? ActionId { get; } = actionId;
    public long TargetWindowHandle { get; } = target;
    public int TriggerType { get; } = trigger;
    public bool IsAutomaticRun { get; } = automatic;
}

internal sealed class LaunchRequest(string command, LaunchContext? context)
{
    internal readonly string Command = command.Trim();
    internal readonly LaunchContext? Context = context;

    private static readonly Regex Search = new(
        @"\A(?:search|ceabox)(?:[ \t]+(?<action>show|toggle|show_or_hide|hide|none|close|import_old_data))?" +
        @"(?:[ \t]+(?:--focus-search|(?:(?:--source|-t|--tab)[ \t]+)?(?:all|clip|clipboard|favor|favorites?|actions?)))*\z",
        RegexOptions.IgnoreCase | RegexOptions.CultureInvariant, TimeSpan.FromMilliseconds(100));

    internal bool IsHot => Command.ToLowerInvariant() is "clip toggle" or "clip show" or "clip hide"
        || Search.IsMatch(Command);

    internal static bool NeedsForeground(string line)
    {
        var match = Search.Match(line);
        return match.Success && match.Groups["action"].Value.ToLowerInvariant() is "" or "show" or "toggle" or "show_or_hide";
    }

    internal ProcessStartInfo StartInfo()
    {
        var verb = Command.Split((char[]?)null, 2, StringSplitOptions.RemoveEmptyEntries).FirstOrDefault();
        var background = Context?.IsAutomaticRun == true || verb?.ToLowerInvariant() is "ceabox" or "search";
        return new ProcessStartInfo(Desktop.Executable, background ? "--background" : "") {
            CreateNoWindow = true, UseShellExecute = false, WorkingDirectory = Desktop.InstallDirectory
        };
    }

    internal IEnumerable<string> Lines(bool cold)
    {
        foreach (var raw in Command.Split('\r', '\n'))
        {
            var line = raw.Trim();
            if (line.Length == 0) continue;
            // The first frame is already visible after an ordinary cold start.
            yield return cold
                ? Regex.Replace(line, @"^clip[ \t]+(?:toggle|show_or_hide)(?=\s|$)", "clip show",
                    RegexOptions.IgnoreCase | RegexOptions.CultureInvariant)
                : line;
            cold = false;
        }
    }
}
