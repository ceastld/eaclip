using System.IO;
using System.Reflection;
using System.Runtime.CompilerServices;
using Quicker.Public.Interfaces;

namespace IntelliTools.Quicker;

/// <summary>Bind the paired launcher once. Every call supplies its own Quicker context and host floor.</summary>
public static class Bootstrap
{
    private const string Key = "EaClip.Clipboard.v1";

    public static void Run(object context, string host, string launcher)
    {
        var adapter = typeof(Bootstrap).Assembly;
        var version = adapter.GetName().Version!;
        if (!Version.TryParse(launcher, out var minimum) || minimum.Revision < 0 || version < minimum)
            throw new InvalidOperationException("EaClip 启动器版本不符合要求。");

        var domain = AppDomain.CurrentDomain;
        var entry = domain.GetData(Key) as Tuple<Version, Action<object, string>>;
        if (entry == null || entry.Item1 < version)
        {
            // Loading a DLL can run arbitrary module initialization. Never hold
            // the AppDomain lock across it or across a Quicker action.
            var dispatch = Bind(Path.GetDirectoryName(adapter.Location), version);
            lock (domain)
            {
                entry = domain.GetData(Key) as Tuple<Version, Action<object, string>>;
                if (entry == null || entry.Item1 < version)
                {
                    entry = Tuple.Create(version, dispatch);
                    domain.SetData(Key, entry);
                }
            }
        }
        entry.Item2(context, host);
    }

    internal static Action<object, string> Bind(string? directory, Version version)
    {
        if (string.IsNullOrEmpty(directory) || !Path.IsPathRooted(directory))
            throw new InvalidDataException("无法确定 EaClip 启动器目录。");
        var name = "IntelliTools." + version;
        var path = Path.Combine(directory, name + ".dll");
        void Verify(AssemblyName identity)
        {
            if (identity.Name != name || identity.Version != version)
                throw new InvalidDataException("EaClip 启动器程序集与适配器版本不匹配。");
        }
        Verify(AssemblyName.GetAssemblyName(path));
        var assembly = Assembly.LoadFrom(path);
        Verify(assembly.GetName());
        if (!string.Equals(assembly.Location, path, StringComparison.OrdinalIgnoreCase))
            throw new InvalidDataException("EaClip 启动器与适配器不在同一目录。");
        RuntimeHelpers.RunModuleConstructor(assembly.ManifestModule.ModuleHandle);

        var method = assembly.GetType("IntelliTools.Launcher", true)!
            .GetMethod("RunRustWithInstallFromAction", BindingFlags.Public | BindingFlags.Static)
            ?? throw new MissingMethodException("IntelliTools.Launcher", "RunRustWithInstallFromAction");
        var run = (Action<IActionContext, string, bool, bool, string>)method.CreateDelegate(
            typeof(Action<IActionContext, string, bool, bool, string>));
        return (context, host) => run((IActionContext)context, "clip toggle", true, false, host);
    }
}
