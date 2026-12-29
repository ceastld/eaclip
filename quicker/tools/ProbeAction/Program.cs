using System.Collections;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Text.Json;
using Quicker.ExpressionEngine;
using Quicker.Public.Interfaces;

namespace IntelliTools;

// Exercise the actual adapter and the exact expressions in trusted local
// previews. Stop at the method boundary, before any install, HTTP or UI.
public static class Launcher
{
    static IActionContext expected = null!;
    static string floor = "";
    static int calls;

    public static void RunRustWithInstallFromAction(IActionContext context, string command,
        bool useParameter, bool alreadySent, string host)
    {
        if (!ReferenceEquals(context, expected) || command != "clip toggle" || !useParameter || alreadySent || host != floor)
            throw new Exception("Unexpected dispatch arguments");
        calls++;
    }

    public class Context : DispatchProxy
    {
        protected override object? Invoke(MethodInfo? method, object?[]? args) => throw new NotSupportedException();
    }

    static JsonElement Program(string file)
    {
        if (((int)File.GetAttributes(file) & 0x441400) != 0) throw new IOException("Nonlocal preview");
        return JsonSerializer.Deserialize<JsonElement>(File.ReadAllBytes(file)).GetProperty("OperationPayload");
    }

    static string Input(JsonElement step, string key) =>
        step.GetProperty("InputParams").GetProperty(key).GetProperty("Value").GetString()!;

    static void Main(string[] paths)
    {
        if (paths.Length < 2) throw new ArgumentException("ProbeAction <baseline-v2.json> <candidate-v2.json> [...]");
        var old = Program(paths[0]).GetProperty("SubPrograms").EnumerateArray()
            .Single(p => p.GetProperty("Name").GetString() == "CeaCore_Run");
        var vars = old.GetProperty("Variables").EnumerateArray()
            .Where(v => v.TryGetProperty("DefaultValue", out _))
            .ToDictionary(v => v.GetProperty("Key").GetString()!, v => v.GetProperty("DefaultValue").GetString());
        floor = vars["rust_version"]!;
        var values = new Hashtable {
            ["_context"] = expected = DispatchProxy.Create<IActionContext, Context>(),
            ["rust_installer_package_path"] = AppContext.BaseDirectory,
            ["rust_launcher_version"] = vars["rust_launcher_version"], ["rust_version"] = floor,
            ["cmd"] = "clip toggle", ["handleActionParam"] = true, ["connected_toggle_sent"] = false
        };
        var types = values.Keys.Cast<string>().ToDictionary(k => k, k => values[k]!.GetType());
        types["_context"] = typeof(IActionContext);
        types["packagePath"] = typeof(string);
        var engine = new QkEvalContext { UseLocalCache = true };
        engine.RegisterType(typeof(IActionContext), typeof(Path), typeof(Enumerable));
        Func<IDictionary, object?> Compile(string expression)
        {
            if (!expression.StartsWith("$=")) throw new Exception("Expected an expression");
            var code = expression[2..];
            foreach (var key in types.Keys) code = code.Replace("{" + key + "}", key);
            return engine.Compile(code, types, false);
        }

        void Measure(string label, Action run)
        {
            const int warmup = 30, samples = 500;
            var timings = new double[samples];
            int before = calls;
            for (int i = -warmup; i < samples; i++)
            {
                long start = Stopwatch.GetTimestamp();
                run();
                if (i >= 0) timings[i] = Stopwatch.GetElapsedTime(start).TotalMicroseconds;
                if (calls != ++before) throw new Exception("Missing or repeated dispatch");
            }
            Array.Sort(timings);
            Console.WriteLine($"{label}: n={samples} p50={timings[249]:F1} us p95={timings[474]:F1} us");
        }

        var original = Compile(Input(old.GetProperty("Steps")[0].GetProperty("IfSteps")[1], "input"));
        Measure("Original loader (package already resolved)", () => original(values));
        foreach (var path in paths.Skip(1))
        {
            var candidate = Program(path);
            var gate = candidate.GetProperty("Steps")[0];
            var branch = gate.GetProperty("IfSteps");
            var condition = Input(gate, "condition");
            var loader = Input(branch[1], "input");
            var variable = candidate.GetProperty("Variables").EnumerateArray()
                .SingleOrDefault(v => v.GetProperty("Key").GetString() == "rust_version");
            bool usesVariable = variable.ValueKind != JsonValueKind.Undefined;
            if (condition.Contains("{rust_version}") != usesVariable || loader.Contains("{rust_version}") != usesVariable ||
                (usesVariable && variable.GetProperty("Type").GetInt32() != 0))
                throw new InvalidDataException("Both paths must use the declared rust_version text variable");
            floor = usesVariable ? variable.GetProperty("DefaultValue").GetString()! : vars["rust_version"]!;
            if (!Version.TryParse(floor, out var host) || host.Revision < 0)
                throw new InvalidDataException("Expected a four-part rust_version");
            values["rust_version"] = floor;

            // Candidates can share a cache key. Only reset between previews.
            var domain = AppDomain.CurrentDomain;
            var key = condition.Contains("EaClip.Clipboard.v1") ? "EaClip.Clipboard.v1" : "EaClip.Run." + vars["rust_launcher_version"];
            domain.SetData(key, null);
            var hot = Compile(condition);
            var cold = Compile(loader);
            if (Compile(Input(branch[0], "packageName"))(values) as string != "cea.clip.quicker.rust.net10")
                throw new Exception("Wrong package");
            int before = calls;
            if (hot(values) is not true || calls != before) throw new Exception("Expected a cache miss");
            values["packagePath"] = AppContext.BaseDirectory;
            cold(values);
            if (calls != before + 1) throw new Exception("Cold dispatch failed");
            values.Remove("packagePath");
            values["_context"] = expected = DispatchProxy.Create<IActionContext, Context>();
            Measure(Path.GetFileName(Path.GetDirectoryName(path)) + " (cached)", () =>
            {
                if (hot(values) is not false) throw new Exception("Unexpected dependency check");
            });
            // Only legacy previews embed a literal. For variable-backed previews
            // keep both the compiled expression and the cached delegate untouched.
            var cached = domain.GetData(key) ?? throw new Exception("Missing cached entry");
            var updated = new Version(host.Major, host.Minor, host.Build + 2, 0).ToString();
            var next = usesVariable ? hot : Compile(condition.Replace("\"" + floor + "\"", "\"" + updated + "\""));
            values["rust_version"] = floor = updated;
            before = calls;
            if (next(values) is not false || calls != before + 1 || !ReferenceEquals(cached, domain.GetData(key)))
                throw new Exception("Host-only update failed");
            if (usesVariable) Console.WriteLine($"Cached rust_version update passed: {host} -> {updated}");
        }
        Console.WriteLine("Cold, warm, fresh context, host-only update and single dispatch passed.");
    }
}
