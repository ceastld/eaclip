#requires -Version 7.4
<#
.SYNOPSIS
Exercise the same clipboard program in Quicker V1 and V2. No publication or account edits.
.DESCRIPTION
Reuse running clients, starting the installed V1 and a Debug V2 shell only if missing.
Leave both open for the next test. The real clipboard action can install/update EaClip
and briefly show or hide its main window. Logs and private exports stay under .tmp.
#>
[CmdletBinding()]
param(
    [string]$ActionId = '剪贴板',
    [string]$CatalogFile,
    [string]$V1Exe = "$env:ProgramFiles\Quicker\Quicker.exe",
    [string]$V2Exe,
    [ValidateRange(0,65535)][int]$V2Port = 0,
    [switch]$ReuseOnly
)
$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw '需要 Windows 和 Quicker 客户端。' }
$tools = Join-Path $PSScriptRoot 'tools/LiveTest'
$run = Join-Path $PSScriptRoot "../.tmp/quicker/live-$([guid]::NewGuid().ToString('N'))"
$run = (New-Item -ItemType Directory -Path $run).FullName
Write-Host "实测目录 $run"

function Get-LocalTestFile([string]$Path) {
    $file = Get-Item -LiteralPath $Path
    if ($file.PSIsContainer -or ($file.Attributes -band 0x541400) -or
        $file.FullName -match '\\(OneDrive[^\\]*|Dropbox|iCloud[^\\]*)\\') { throw "需要本地文件 $Path" }
    $file
}

function Read-TestText([string]$Path) {
    [IO.File]::ReadAllText((Get-LocalTestFile $Path).FullName)
}

function Get-V1Session {
    $list = qkrpc host list --json | ConvertFrom-Json
    if ($LASTEXITCODE) { throw '无法枚举 qkrpc 会话。' }
    $matchesV1 = @($list.candidates | Where-Object { $_.hostKind -eq 'v1' -and $_.quickerVersion -like '1.*' })
    if ($matchesV1.Count -gt 1) { throw '有多个 V1 会话，无法确定目标。' }
    if ($matchesV1.Count) { return $matchesV1[0] }
}

function Connect-V1Client {
    $session = Get-V1Session
    if (!$session) {
        if ($ReuseOnly) { throw '没有可复用的 Quicker V1 qkrpc 会话。' }
        $exe = Get-LocalTestFile $V1Exe
        if ($exe.VersionInfo.FileMajorPart -ne 1) { throw 'V1Exe 须指向 Quicker V1。' }
        # An elevated V1 may have no readable Path. Give its RPC plugin time to load.
        $running = Get-Process -Name Quicker -ErrorAction SilentlyContinue |
            Where-Object { !$_.Path -or $_.Path -eq $exe.FullName }
        if (!$running) {
            Start-Process -FilePath $exe.FullName -WorkingDirectory $exe.DirectoryName -WindowStyle Hidden
        }
        qkrpc wait --no-bootstrap --timeout 30 --json | Out-Null
        $session = Get-V1Session
    }
    if (!$session.hostSessionId) { throw 'V1 未就绪，请检查 qkrpc 插件。' }
    $ping = qkrpc ping --host-session $session.hostSessionId --no-bootstrap --json | ConvertFrom-Json
    if ($LASTEXITCODE -or !$ping.ok -or $ping.hostSession.hostSessionId -ne $session.hostSessionId) {
        throw 'V1 会话已变化。'
    }
    return $session
}

function Get-V2Health([int]$Port) {
    try {
        $health = Invoke-RestMethod -NoProxy -Uri "http://127.0.0.1:$Port/api/agent/health" -TimeoutSec 2
        if ($health.ok -and !$health.evalProfile.active -and $health.home) { return $health }
    } catch [System.Net.Http.HttpRequestException] { return $null }
      catch [System.OperationCanceledException] { return $null }
}

function Connect-V2Client {
    $portFile = Join-Path $env:LOCALAPPDATA 'Quicker/headless-dev-rpc.port'
    $port = $V2Port
    if (!$port -and (Test-Path -LiteralPath $portFile)) {
        $port = (Read-TestText $portFile).Trim() -as [int]
    }
    $health = if ($port -gt 0 -and $port -le 65535) { Get-V2Health $port }
    if (!$health) {
        if ($V2Port -or $ReuseOnly) { throw '指定或现有的 V2 Debug RPC 不可用。' }
        $file = $V2Exe
        if (!$file) {
            $last = Join-Path $PSScriptRoot '../../quickerorg/Quicker/Tools/temp/headless-shell.exe.path'
            $file = (Read-TestText $last).Trim()
        }
        $exe = Get-LocalTestFile $file
        if ($exe.Name -ne 'Quicker.exe' -or $exe.VersionInfo.FileMajorPart -ne 2) { throw '请指定 V2 Debug Quicker.exe。' }
        if (Get-Process -Name Quicker -ErrorAction SilentlyContinue | Where-Object Path -eq $exe.FullName) {
            throw '已有 V2 进程但未找到可用 RPC。可用 -V2Port 指定端口。'
        }
        $listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
        try { $listener.Start(); $port = $listener.LocalEndpoint.Port } finally { $listener.Stop() }
        $home = Join-Path $run 'agent-home'
        $child = Start-Process -FilePath $exe.FullName -WorkingDirectory $exe.DirectoryName -WindowStyle Hidden `
            -ArgumentList '-headless' -PassThru -Environment @{
                QUICKER_HOME=$home; QUICKER_HEADLESS_RPC_PORT="$port"; QUICKER_EVAL_HEADLESS_UI='none'
                QUICKER_EVAL_PROFILE=$null; QUICKER_EVAL_DATA_ROOT=$null; QUICKER_EVAL_SYNC=$null
            }
        $clock = [Diagnostics.Stopwatch]::StartNew()
        do {
            Start-Sleep -Milliseconds 300
            if ($child.HasExited) { throw 'V2 Debug 客户端已退出。' }
            $health = Get-V2Health $port
        } while (!$health -and $clock.Elapsed.TotalSeconds -lt 45)
        if (!$health -or $health.home -ne $home) { throw '未连接到本次启动的 V2 客户端。' }
    }
    return @{uri="http://127.0.0.1:$port/api/rpc"; home=$health.home; port=$port}
}

function Invoke-V2Rpc([string]$Method, [hashtable]$Parameters) {
    $json = @{id=[guid]::NewGuid().ToString('N'); method=$Method; params=$Parameters} | ConvertTo-Json -Compress
    $response = Invoke-RestMethod -Uri $v2.uri -NoProxy -Method Post -ContentType 'application/json;charset=utf-8' `
        -Body ([Text.Encoding]::UTF8.GetBytes($json)) -TimeoutSec 60
    if (!$response.ok -or !$response.result.ok) { throw "V2 $Method 失败 $($response.error.message)" }
    return $response.result
}

$source = Join-Path $run 'source.json'
if ($CatalogFile) {
    Copy-Item -LiteralPath (Get-LocalTestFile $CatalogFile).FullName -Destination $source
} else {
    quicker action catalog-export --id $ActionId --out $source
    if ($LASTEXITCODE) { throw '无法导出动作，可用 -CatalogFile 指定最新账号导出。' }
}
$id = [guid](Read-TestText $source | ConvertFrom-Json -Depth 100).itemId
dotnet run --project "$PSScriptRoot/tools/MeasureAction" -c Release -- $run $source --min-version 1.39.0
if ($LASTEXITCODE) { throw '原生制品生成失败。' }
$v1 = Connect-V1Client
$v2 = Connect-V2Client
Write-Host "V1 $($v1.quickerVersion) / V2 RPC $($v2.port)"
$live = Invoke-V2Rpc 'actions.getOperation' @{actionId="$id"}
$live | ConvertTo-Json -Depth 100 | Set-Content -LiteralPath "$run/catalog.json" -Encoding utf8NoBOM
$versions = python -X utf8 "$tools/check_program.py" $run | ConvertFrom-Json
if ($LASTEXITCODE -or !$versions.host) { throw '请核对 V2 账号和两份制品的动作内容。' }

& "$tools/Run-Checks.ps1" -Output $run -ActionId $id -Session $v1.hostSessionId -AgentHome $v2.home `
    -Versions $versions
Write-Host "V1 和 V2 实测通过。保留两个客户端以便复测，证据位于 $run"
