#if NETFRAMEWORK
namespace Quicker.PluginSdk.Host;

// Quicker.Sdk 1.0's sharing helper uses the string overload added in .NET Core.
internal static class FrameworkCompatibility
{
    internal static bool Contains(this string text, string value, StringComparison comparison) =>
        text.IndexOf(value, comparison) >= 0;
}
#endif
