#requires -Version 7
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Session,
    [Parameter(Mandatory)][string]$Artifact,
    [Parameter(Mandatory)][string]$Output,
    [Parameter(Mandatory)][long]$Window,
    [Parameter(Mandatory)][int]$ProcessId
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
if ($env:QKRPC_HOST_BINDING -and ($env:QKRPC_HOST_BINDING | ConvertFrom-Json).hostSessionId -ne $Session) {
    throw 'QKRPC_HOST_BINDING 与指定的 V1 会话不一致。'
}
$file = Get-Item -LiteralPath $Artifact
if ($file.Attributes -band 0x541400) { throw 'V1 制品不是本地普通文件。' }
$data = (Get-Content -LiteralPath $file.FullName -Raw -Encoding utf8 | ConvertFrom-Json).data
$program = $data | ConvertFrom-Json -Depth 100
$minimum = [version]$program.Steps[0].IfSteps[0].InputParams.packageVersion.Value
[void][IO.Directory]::CreateDirectory($Output)

function Invoke-V1Expression([string]$Code, [string]$Name, [switch]$UiThread) {
    $options = @('--file', '-', '--json', '--no-bootstrap', '--host-session', $Session)
    if ($UiThread) { $options += '--on-ui-thread' }
    $raw = ($Code | qkrpc expr run @options) -join [Environment]::NewLine
    $exit = $LASTEXITCODE
    $raw | Set-Content -LiteralPath (Join-Path $Output "$Name-result.json") -Encoding utf8
    $reply = $raw | ConvertFrom-Json
    if ($exit -or !$reply.ok -or !$reply.success -or !$reply.resultJson) {
        throw "V1 $Name 失败，详见 $Name-result.json。$($reply.message)"
    }
    $reply.resultJson | ConvertFrom-Json
}

# The action dispatches asynchronously. Observe the window independently while qkrpc waits.
if (!('EaClip.LiveTest.V1Window' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Threading;
using System.Threading.Tasks;

namespace EaClip.LiveTest {
    public sealed class V1Window {
        [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
        [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
        public long Ticks { get; private set; }
        public uint ProcessId { get; private set; }
        public bool Visible { get; private set; }

        public static uint Owner(IntPtr hwnd) {
            GetWindowThreadProcessId(hwnd, out var pid);
            return pid;
        }
        public static Task<List<V1Window>> Watch(IntPtr hwnd, CancellationToken stop) {
            return Task.Run(() => {
                var samples = new List<V1Window>();
                do {
                    samples.Add(new V1Window {
                        Ticks = DateTime.UtcNow.Ticks, ProcessId = Owner(hwnd), Visible = IsWindowVisible(hwnd)
                    });
                } while (!stop.WaitHandle.WaitOne(10));
                return samples;
            });
        }
    }
}
'@
}
if ($ProcessId -le 0 -or [EaClip.LiveTest.V1Window]::Owner($Window) -ne $ProcessId) {
    throw 'EaClip 窗口已失效或所属进程发生变化。'
}

# Creating an ActionItem touches WPF objects. Only do this part on the dispatcher.
# Hand off a temporary object via a unique key, without saving it to the catalog.
$key = 'EaClipTest.' + [guid]::NewGuid().ToString('N')
$prepare = @"
try {
    var a = AppDomain.CurrentDomain.GetAssemblies().Single(x=>x.GetName().Name=="Quicker");
    var maker = a.GetType("Quicker.Domain.Actions.ActionTypeManager").GetMethod("CreateActionItem");
    var item = maker.Invoke(null, new object[]{Enum.Parse(maker.GetParameters()[0].ParameterType, "XAction")});
    var t = item.GetType();
    var data = (string)Newtonsoft.Json.Linq.JObject.Parse(File.ReadAllText(@"$($file.FullName)"))["data"];
    t.GetProperty("Id").SetValue(item, Guid.NewGuid().ToString("D"));
    t.GetProperty("Title").SetValue(item, "EaClip clipboard temporary test");
    t.GetProperty("Data").SetValue(item, data);
    AppDomain.CurrentDomain.SetData("$key", item);
    return "created " + data.Length;
} catch (Exception ex) { return ex.ToString(); }
"@
$created = Invoke-V1Expression $prepare 'v1-sequence-prep' -UiThread
if ($created -ne "created $($data.Length)") { throw "V1 临时动作创建失败。$created" }

$sequence = @"
try {
    var domain = AppDomain.CurrentDomain;
    var item = domain.GetData("$key");
    domain.SetData("$key", null);
    if (item == null) return "Missing temporary action";
    var a = domain.GetAssemblies().Single(x=>x.GetName().Name=="Quicker");
    var server = a.GetType("Quicker.Domain.AppState").GetProperty("AppServer").GetValue(null);
    var c = a.GetType("Quicker.Domain.Actions.ActionExecuteContext");
    var ctor = c.GetConstructors().First(x=>x.GetParameters().Length==7);
    var runner = a.GetType("Quicker.Domain.Actions.Runner.XActionRunner");
    var records = new System.Collections.Generic.List<object[]>();
    foreach (var input in new string[]{"clip hide","","","clip show","clip show","clip hide","",""}) {
        var extra = Activator.CreateInstance(ctor.GetParameters()[5].ParameterType);
        var ctx = ctor.Invoke(new object[]{item,null,server,false,0,extra,null});
        try {
            c.GetProperty("InputParam").SetValue(ctx,input);
            var tp = c.GetProperty("ActionTrigger");
            tp.SetValue(ctx,Enum.Parse(tp.PropertyType,"Extern"));
            var start = DateTime.UtcNow.Ticks;
            var sw = System.Diagnostics.Stopwatch.StartNew();
            runner.GetMethod("ExecuteAction").Invoke(Activator.CreateInstance(runner),new object[]{item,0,server,ctx});
            var ms = sw.Elapsed.TotalMilliseconds;
            var end = DateTime.UtcNow.Ticks;
            var entry = domain.GetData("EaClip.Clipboard.v1") as Tuple<Version,Action<object,string>>;
            records.Add(new object[]{input,start,end,ms,c.GetProperty("ReturnError").GetValue(ctx),
                c.GetProperty("StopFlag").GetValue(ctx).ToString(),c.GetProperty("ErrorMessage").GetValue(ctx),
                entry == null ? "" : entry.Item1.ToString()});
        } finally { if (ctx is IDisposable) ((IDisposable)ctx).Dispose(); }
        System.Threading.Thread.Sleep(250);
    }
    return Newtonsoft.Json.JsonConvert.SerializeObject(records);
} catch (Exception ex) { return ex.ToString(); }
"@
$stop = [Threading.CancellationTokenSource]::new()
$watch = [EaClip.LiveTest.V1Window]::Watch($Window, $stop.Token)
try {
    $raw = Invoke-V1Expression $sequence 'v1-sequence'
} finally {
    $stop.Cancel()
    $samples = $watch.GetAwaiter().GetResult()
    $stop.Dispose()
    $samples | Export-Csv -LiteralPath (Join-Path $Output 'v1-window-samples.csv')
}
if (!$raw.StartsWith('[')) { throw "V1 临时动作运行失败。$raw" }
$records = $raw | ConvertFrom-Json -NoEnumerate
if ($records.Count -ne 8) { throw 'V1 没有返回完整的八次执行记录。' }

# Check the last 100 ms of each pause. Missing samples or a different window
# owner must never be treated as a successful hide.
$expected = @($false, $true, $false, $true, $true, $false, $true, $false)
$results = for ($i = 0; $i -lt $records.Count; $i++) {
    $inputParam, $start, $end, $ms, $failed, $flag, $detail, $cache = $records[$i]
    $until = $end + 250 * [TimeSpan]::TicksPerMillisecond
    if ($i + 1 -lt $records.Count) { $until = [Math]::Min($until, $records[$i + 1][1]) }
    $during = @($samples | Where-Object { $_.Ticks -ge $start -and $_.Ticks -lt $until })
    $settled = @($during | Where-Object { $_.Ticks -ge $end + 150 * [TimeSpan]::TicksPerMillisecond })
    $ok = $failed -eq $false -and $flag -eq 'NoStop' -and !$detail -and
        $cache -and ([version]$cache -ge $minimum) -and $settled.Count -ge 2 -and
        !($during | Where-Object ProcessId -ne $ProcessId) -and
        !($settled | Where-Object Visible -ne $expected[$i])
    [pscustomobject]@{
        param = $inputParam
        after = [bool]($settled.Count -and $settled[-1].Visible)
        expected = $expected[$i]
        ok = $ok
        startTicks = $start
        executionMs = $ms
        cache = $cache
        samples = $settled.Count
    }
}
$results | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Output 'v1-verified-runs.json') -Encoding utf8
$results
