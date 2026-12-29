using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Runtime.Loader;
using System.Text;
using System.Text.Json;
using Newtonsoft.Json;
using Quicker.AccountData;
using Quicker.Common.ActionPayloads.XAction;
using Quicker.Common.V2;
using Quicker.Common.V2.Sharing;
using Quicker.Domain.Actions.X;
using Quicker.View.Share;

internal static class Program
{
    [STAThread]
    private static int Main(string[] args)
    {
        string? minVersion = null;
        if (args.Length >= 4 && args[^2] == "--min-version" && Version.TryParse(args[^1], out _))
        {
            minVersion = args[^1];
            args = args[..^2];
        }
        if (args.Length < 2 || args.Any(s => s.StartsWith("--", StringComparison.Ordinal)))
        {
            Console.Error.WriteLine("MeasureAction <输出目录> <动作.json> [子程序.json ...] [--min-version 1.39.0]");
            return 2;
        }

        var host = Path.TrimEndingDirectorySeparator(typeof(Program).Assembly
            .GetCustomAttributes<AssemblyMetadataAttribute>().Single(a => a.Key == "ShareHost").Value!);
        AssemblyLoadContext.Default.Resolving += (context, name) =>
        {
            var path = Path.Combine(host, name.Name + ".dll");
            return Path.GetDirectoryName(path) == host && File.Exists(path)
                ? context.LoadFromAssemblyPath(LocalFile(path)) : null;
        };
        try
        {
            Measure(args[0], args[1], args.Skip(2), minVersion);
            return 0;
        }
        catch (Exception ex)
        {
            Console.Error.WriteLine(ex.GetBaseException().Message);
            return 1;
        }
    }

    private static string LocalFile(string path)
    {
        // Skip reparse points, offline files, RecallOnOpen and RecallOnDataAccess.
        if (((int)File.GetAttributes(path) & 0x441400) != 0)
            throw new IOException($"需要可直接读取的本地文件 {path}");
        return path;
    }

    private static T ReadCatalog<T>(string file, string type) where T : class
    {
        using var doc = JsonDocument.Parse(File.ReadAllText(LocalFile(file)), new() { MaxDepth = SharedArtifactProtocol.MaxJsonDepth });
        var record = doc.RootElement;
        var body = record.GetProperty("itemData");
        if (record.GetProperty("itemType").GetString() != type ||
            record.GetProperty("itemId").GetGuid() != body.GetProperty("id").GetGuid())
            throw new InvalidDataException($"导出类型或 ID 不匹配 {file}");
        return SyncV5JsonSerializer.Deserialize<T>(body.GetRawText())
            ?? throw new InvalidDataException($"无法读取正文 {file}");
    }

    private delegate bool LegacyConverter(ActionItem2 action, out ReleaseArtifactSubmission? result,
        out IReadOnlyList<string> errors, out IReadOnlyList<string> notices);

    private static T Bind<T>(Type type, string name) where T : Delegate
    {
        var parameters = typeof(T).GetMethod("Invoke")!.GetParameters().Select(p => p.ParameterType).ToArray();
        const BindingFlags flags = BindingFlags.Static | BindingFlags.Public | BindingFlags.NonPublic;
        return type.GetMethod(name, flags, parameters)?.CreateDelegate<T>()
            ?? throw new MissingMethodException(type.FullName, name);
    }

    private static void Measure(string output, string file, IEnumerable<string> dependencies, string? minVersion)
    {
        var helper = typeof(ShareActionHelper);
        var factory = helper.Assembly.GetType("Quicker.View.Share.SharedActionReleaseArtifactFactory", true)!;
        var embed = Bind<Func<string, Func<string, SubProgram>, string>>(helper, "EmbedGlobalSubPrograms");
        var native = Bind<Func<ActionItem2, Func<string, string>, ReleaseArtifactSubmission>>(factory, "CreateNativeV2");
        var legacy = Bind<LegacyConverter>(factory, "TryCreateLegacyV1");
        var action = ReadCatalog<ActionItem2>(file, "action");
        if (action.OperationPayload is not XActionDto program)
            throw new InvalidDataException("需要 Quicker 组合动作。");
        if (minVersion != null)
            (action.Options ??= new()).MinQuickerVersion = minVersion;

        var globals = dependencies.Select(path => ReadCatalog<SubProgram>(path, "subprogram"))
            .ToDictionary(sub => sub.Id ?? throw new InvalidDataException("公共子程序缺少 ID。"),
                StringComparer.OrdinalIgnoreCase);
        string Embed(string raw) => embed(raw, id => globals.TryGetValue(id, out var sub)
            ? sub : throw new InvalidDataException($"缺少公共子程序 {id} 的账号导出。"));

        var v2 = native(action, Embed);
        // V1 has no resolver overload. Resolve globals before it consults the
        // desktop client's live catalog, using the same exports as for V2.
        if (globals.Count > 0)
            action.OperationPayload = JsonConvert.DeserializeObject<XActionDto>(Embed(JsonConvert.SerializeObject(program)));
        if (!legacy(action, out var v1, out var errors, out var notices) || v1 == null)
            throw new InvalidDataException("无法生成 V1 制品 " + string.Join(Environment.NewLine, errors));
        foreach (var notice in notices)
            Console.Error.WriteLine(notice);

        var decoded = SharedArtifactPayloadCodec.ParseActionPayload(v2.Payload);
        var compat = JsonConvert.DeserializeObject<LegacyV1ArtifactPayload>(v1.Payload);
        var v1Program = JsonConvert.DeserializeObject<XAction>(compat?.Data ?? "");
        if (decoded.Id != action.Id || decoded.OperationPayload is not XActionDto v2Program || v1Program == null ||
            (v1Program.SubPrograms?.Count ?? 0) != (v2Program.SubPrograms?.Count() ?? 0))
            throw new InvalidDataException("制品回读失败或内嵌子程序数不一致。");

        Directory.CreateDirectory(output);
        Console.WriteLine($"Quicker {helper.Assembly.GetName().Version}  MinQuickerVersion={action.Options?.MinQuickerVersion}");
        int largest = 0;
        foreach (var artifact in new[] { v1, v2 })
        {
            var bytes = Encoding.UTF8.GetBytes(artifact.Payload);
            File.WriteAllBytes(Path.Combine(output, $"v{(int)artifact.Format}.json"), bytes);
            largest = Math.Max(largest, bytes.Length);
            Console.WriteLine($"{artifact.Format} schema={artifact.SchemaVersion} bytes={bytes.Length}");
        }
        Console.WriteLine($"max={largest} regular={SharedArtifactProtocol.RegularPayloadUtf8Bytes} readOnly={SharedArtifactProtocol.ReadOnlyPayloadUtf8Bytes}");
    }
}
