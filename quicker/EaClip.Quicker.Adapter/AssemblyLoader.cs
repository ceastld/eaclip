using System.Diagnostics;
using Z.Expressions;

namespace IntelliTools.Quicker;

/// <summary>Compatibility entry for Quicker action expressions. Never evaluates clipboard data.</summary>
public static class AssemblyLoader
{
    private const string Docs = "https://clip.alinko.cc/docs/";

    public static bool Register(EvalContext eval)
    {
        var version = typeof(AssemblyLoader).Assembly.GetName().Version;
        eval.RegisterType(Type.GetType($"IntelliTools.Launcher, IntelliTools.{version}", true)!);
        return true;
    }

    public static string PreProcess(string command, string defaultValue)
    {
        if (string.IsNullOrEmpty(command)) return defaultValue;
        switch (command)
        {
            case "清除版本信息": return "";
            case "使用说明": OpenFileOrUrl(Docs); return "";
            case "连续粘贴": OpenFileOrUrl(Docs + "usage/#连续粘贴"); return "";
            default: return command;
        }
    }

    public static void OpenFileOrUrl(string target) =>
        Process.Start(new ProcessStartInfo(target) { UseShellExecute = true });
}
