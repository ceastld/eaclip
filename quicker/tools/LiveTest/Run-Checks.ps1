# Invoked by Test-ClipboardAction.ps1 after validating both action payloads.
param([string]$Output, [string]$ActionId, [string]$Session, [string]$AgentHome, $Versions)
$ErrorActionPreference = 'Stop'

if (!('EaClipTest.Window' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;
namespace EaClipTest {
    public static class Window {
        delegate bool Visitor(IntPtr w, IntPtr state);
        [DllImport("user32.dll")] static extern bool EnumWindows(Visitor visit, IntPtr state);
        [DllImport("user32.dll")] static extern int GetWindowThreadProcessId(IntPtr w, out int pid);
        [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr w);
        [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr w, StringBuilder text, int max);
        [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr w, StringBuilder text, int max);
        public static IntPtr Find(int pid) {
            IntPtr match = IntPtr.Zero;
            EnumWindows((w, state) => {
                if (GetWindowThreadProcessId(w, out int owner) != 0 && owner == pid) {
                    var text = new StringBuilder(128);
                    GetClassName(w, text, text.Capacity);
                    if (text.ToString() == "Zed::Window") {
                        GetWindowText(w, text, text.Capacity);
                        if (text.ToString() == "EaClip") { match = w; return false; }
                    }
                }
                return true;
            }, IntPtr.Zero);
            return match;
        }
        public static bool Visible(IntPtr w, int pid) {
            if (GetWindowThreadProcessId(w, out int owner) == 0 || owner != pid)
                throw new InvalidOperationException("EaClip 窗口或进程已变化。");
            return IsWindowVisible(w);
        }
    }
}
'@
}

function Get-ClipboardWindow {
    try {
        $health = Invoke-RestMethod 'http://127.0.0.1:28965/api/health' -NoProxy -TimeoutSec 2
    } catch [System.Net.Http.HttpRequestException] { return }
      catch [System.OperationCanceledException] { return }
    if ($health.service -ne 'intellitools-cliphost-tauri') { throw 'EaClip 端口由其他程序占用。' }
    if (!$health.windowRuntimeReady) { return }
    $handle = [EaClipTest.Window]::Find($health.processId)
    if ($handle -ne [IntPtr]::Zero) {
        return @{handle=$handle; processId=$health.processId; debug=$health.isDebugConfiguration}
    }
}

function Invoke-ClipboardV2([string]$Parameter, [bool]$Expected, [switch]$Warmup) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $result = Invoke-V2Rpc 'actions.run' @{
        actionId=$ActionId; surface='editor'; preferCatalog=$true; enableDebugging=$false; param=$Parameter
    }
    if ($result.programSource -ne 'catalog' -or $result.runId -notmatch '^[a-f0-9]{32}$') {
        throw '没有获得 V2 账号动作运行回执。'
    }
    $outcome = Join-Path $AgentHome "artifacts/action-runs/$ActionId/$($result.runId).outcome"
    $timeout = if ($Warmup) { 330000 } else { 4000 }
    $seen = $null
    $terminal = $null
    do {
        if (!$terminal -and (Test-Path -LiteralPath $outcome)) {
            $terminal = (Read-TestText $outcome).Trim()
            if ($terminal -and $terminal -ne 'ok') { throw "V2 执行失败，请检查 $outcome" }
        }
        if ($Warmup) {
            # The Quicker run can finish before the asynchronous install and first frame.
            $script:window = Get-ClipboardWindow
            if ($window) {
                $manifest = Join-Path $env:LOCALAPPDATA 'Programs/EaClip/build-info.json'
                if (!(Test-Path -LiteralPath $manifest)) {
                    $manifest = Join-Path $env:LOCALAPPDATA 'Programs/ClipHostRust/build-info.json'
                }
                if (!(Test-Path -LiteralPath $manifest) -or
                    [version](Read-TestText $manifest | ConvertFrom-Json).version -lt [version]$Versions.host) {
                    $script:window = $null
                }
            }
        }
        if ($window -and [EaClipTest.Window]::Visible($window.handle, $window.processId) -eq $Expected) {
            if ($null -eq $seen) { $seen = $clock.ElapsedMilliseconds }
            if ($terminal -eq 'ok') { break }
        }
        if ($Warmup) { Start-Sleep -Milliseconds 200 } else { Start-Sleep -Milliseconds 5 }
    } while ($clock.ElapsedMilliseconds -lt $timeout)
    if ($null -eq $seen -or $terminal -ne 'ok') { throw "V2 未确认窗口状态或执行结果，检查 $outcome" }
    Start-Sleep -Milliseconds 150
    $after = [EaClipTest.Window]::Visible($window.handle, $window.processId)
    [pscustomobject]@{
        param=$Parameter; expected=$Expected; after=$after; ok=($after -eq $Expected)
        observedMs=$seen; runId=$result.runId; outcome=$terminal
    }
}

$window = Get-ClipboardWindow
$wasVisible = $window -and [EaClipTest.Window]::Visible($window.handle, $window.processId)
$cases = @('clip hide','','','clip show','clip show','clip hide','','')
$states = @($false,$true,$false,$true,$true,$false,$true,$false)
function Confirm-Sequence([string]$Client, [array]$Rows) {
    if ($Rows.Count -ne $cases.Count) { throw "$Client 运行回执不完整。" }
    for ($i=0; $i -lt $cases.Count; $i++) {
        $row = $Rows[$i]
        if (!$row.ok -or $row.param -cne $cases[$i] -or $row.after -ne $states[$i]) {
            throw "$Client 第 $($i+1) 次窗口状态不符。"
        }
    }
    Write-Host "$Client 通过 $($Rows.Count)/$($cases.Count)"
}

$warmup = Invoke-ClipboardV2 'clip show' $true -Warmup
$warmup | ConvertTo-Json | Set-Content -LiteralPath "$Output/warmup.json"
if (!$warmup.ok) { throw '预热后窗口未保持可见。' }
try {
    $v2Rows = foreach ($i in 0..($cases.Count-1)) {
        Invoke-ClipboardV2 $cases[$i] $states[$i]
    }
    $v2Rows | ConvertTo-Json | Set-Content -LiteralPath "$Output/v2-runs.json"
    Confirm-Sequence V2 $v2Rows
    $v1Rows = @(& "$PSScriptRoot/Invoke-V1.ps1" -Session $Session -Artifact "$Output/v1.json" -Output $Output `
        -Window $window.handle.ToInt64() -ProcessId $window.processId)
    Confirm-Sequence V1 $v1Rows
    $end = Invoke-V2Rpc 'actions.getOperation' @{actionId=$ActionId}
    $start = Read-TestText "$Output/catalog.json" | ConvertFrom-Json
    if ($end.data -cne $start.data -or $end.storageIdentity.version -ne $start.storageIdentity.version) {
        throw '实测期间 V2 动作已变化。'
    }
    [ordered]@{ revision=$Versions.revision; host=$Versions.host; launcher=$Versions.launcher
        processId=$window.processId; debugHost=$window.debug; v1=$v1Rows.Count; v2=$v2Rows.Count
        v1Sha256=(Get-FileHash -LiteralPath "$Output/v1.json").Hash
        v2Sha256=(Get-FileHash -LiteralPath "$Output/v2.json").Hash
    } | ConvertTo-Json | Set-Content -LiteralPath "$Output/verified.json"
} finally {
    if ([EaClipTest.Window]::Visible($window.handle, $window.processId) -ne $wasVisible) {
        $restore = if ($wasVisible) { 'clip show' } else { 'clip hide' }
        $null = Invoke-ClipboardV2 $restore $wasVisible
    }
}
