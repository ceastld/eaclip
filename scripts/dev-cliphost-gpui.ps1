#!/usr/bin/env pwsh
# Native GPUI ClipHost. Fixture mode retains the isolated design preview.
param(
    [Parameter(Position = 0)]
    [ValidateSet('start', 'restart', 'check', 'test', 'inspect')]
    [string] $Action = 'start',

    [ValidateSet('dark', 'light')]
    [string] $Theme = 'dark',

    [ValidateScript({ $_ -gt 0 -and [double]::IsFinite($_) })]
    [double] $Width,

    [ValidateScript({ $_ -gt 0 -and [double]::IsFinite($_) })]
    [double] $Height,

    [switch] $Stress,
    [switch] $NoFocus,
    [switch] $Release,
    [switch] $Fixture,
    [string] $DataRoot,
    [int] $Port = 28965,
    [switch] $TestInstance
)

$ErrorActionPreference = 'Stop'
# Capture native failures explicitly, including when the caller enabled this
# PowerShell preference. Assignment remains local to this script's scope.
$PSNativeCommandUseErrorActionPreference = $false
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$HostRoot = Join-Path $RepoRoot 'host'
# Some machines put a standalone 1.90 installation before rustup in PATH.
# Select the compiler as well as Cargo so artifacts cannot mix toolchains.
$taskPinnedRustc = & rustup which --toolchain 1.91.0 rustc
if ($LASTEXITCODE -ne 0) { throw 'Install the project toolchain: rustup toolchain install 1.91.0 --profile minimal' }
$env:RUSTC = $taskPinnedRustc.Trim()
. (Join-Path $PSScriptRoot 'GpuiDevRegistration.ps1')

if ($Action -eq 'restart') {
    if (!$IsWindows) { throw 'The native host restart requires Windows and PowerShell 7.' }
    if ($Release -or $Fixture -or $TestInstance -or $Stress -or $Port -ne 28965 -or
        $PSBoundParameters.ContainsKey('Theme')) {
        throw 'restart uses the normal main host on port 28965 and an incremental Debug build. Use start for Release, fixtures or isolated hosts.'
    }

    # Keep the working EXE outside target so subsequent builds can relink it.
    $taskTarget = Join-Path $HostRoot 'target'
    $taskBuiltExe = Join-Path $taskTarget 'debug/cliphost-gpui.exe'
    $taskBuiltCli = Join-Path $taskTarget 'debug/eaclip-cli.exe'
    $taskRuntimeRoot = Join-Path $RepoRoot '.dev/cliphost-gpui'
    $taskRuntimeExe = Join-Path $taskRuntimeRoot 'cliphost-gpui.exe'
    $taskInstalledExe = Join-Path $env:LOCALAPPDATA 'Programs/EaClip/cliphost-app.exe'
    $taskLegacyExe = Join-Path $env:LOCALAPPDATA 'Programs/ClipHostRust/cliphost-app.exe'
    if (!(Test-Path -LiteralPath $taskInstalledExe) -and (Test-Path -LiteralPath $taskLegacyExe)) {
        $taskInstalledExe = $taskLegacyExe
    }
    $taskKnownImages = @($taskInstalledExe, $taskRuntimeExe, $taskBuiltExe,
        (Join-Path $taskTarget 'release/cliphost-gpui.exe'))
    $taskApi = 'http://127.0.0.1:28965'

    if (!('GpuiDevProcessIdentity' -as [type])) {
        Add-Type @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Text;
public static class GpuiDevProcessIdentity {
    [DllImport("kernel32.dll", SetLastError=true)] static extern IntPtr OpenProcess(uint access, bool inherit, uint pid);
    [DllImport("kernel32.dll", SetLastError=true)] static extern bool CloseHandle(IntPtr handle);
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)] static extern bool QueryFullProcessImageName(IntPtr handle, uint flags, StringBuilder path, ref uint size);
    public static string ImagePath(uint pid) {
        var handle=OpenProcess(0x1000, false, pid);
        if(handle==IntPtr.Zero) throw new Win32Exception(Marshal.GetLastWin32Error());
        try {
            uint size=32768; var path=new StringBuilder((int)size);
            if(!QueryFullProcessImageName(handle, 0, path, ref size)) throw new Win32Exception(Marshal.GetLastWin32Error());
            return path.ToString();
        } finally { CloseHandle(handle); }
    }
}
'@
    }

    function Get-GpuiDevOwner {
        $taskOwners = @(Get-NetTCPConnection -LocalPort 28965 -State Listen -ErrorAction SilentlyContinue |
            Select-Object -ExpandProperty OwningProcess -Unique)
        if (!$taskOwners.Count) { return $null }
        if ($taskOwners.Count -ne 1) { throw 'Port 28965 has more than one owner; no host was stopped.' }
        $taskOwnerPid = [uint32]$taskOwners[0]
        $taskImage = [GpuiDevProcessIdentity]::ImagePath($taskOwnerPid)
        if ($taskKnownImages -inotcontains $taskImage) {
            throw "Port 28965 belongs to a different executable: $taskImage"
        }
        $taskHealth = Invoke-RestMethod "$taskApi/api/health" -NoProxy -TimeoutSec 5
        $taskInfo = Invoke-RestMethod "$taskApi/api/health/app-info" -NoProxy -TimeoutSec 5
        if ($taskHealth.service -cne 'intellitools-cliphost-tauri' -or
            $taskInfo.clipHost.runtime -cne 'gpui+rust') {
            throw 'The API owner is not the same-product GPUI host; no host was stopped.'
        }
        [pscustomobject]@{ processId=$taskOwnerPid; image=$taskImage; health=$taskHealth }
    }

    function ConvertTo-GpuiDevArgument([string] $taskValue) {
        # Windows command-line quoting, including embedded/trailing backslashes.
        '"' + [regex]::Replace([regex]::Replace($taskValue, '(\\*)"', '$1$1\"'), '(\\+)$', '$1$1') + '"'
    }

    Push-Location $HostRoot
    try {
        & rustup run 1.91.0 cargo build --locked -p cliphost-gpui --bin cliphost-gpui -p cliphost-cli --bin eaclip-cli --features webdav-sync-dev --target-dir $taskTarget
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    } finally { Pop-Location }
    if (!(Test-Path -LiteralPath $taskBuiltExe)) { throw 'Cargo did not produce the Debug host executable.' }
    if (!(Test-Path -LiteralPath $taskBuiltCli)) { throw 'Cargo did not produce eaclip-cli.exe.' }

    $taskStartupMutex = [Threading.Mutex]::new($false, 'Local\ClipHostRust_Startup_28965')
    $taskMutexAcquired = $false
    try {
        try { $taskMutexAcquired = $taskStartupMutex.WaitOne([timespan]::FromSeconds(30)) }
        catch [Threading.AbandonedMutexException] { $taskMutexAcquired = $true }
        if (!$taskMutexAcquired) { throw 'Another host update is pending; the running host was left alone.' }

        $taskOldOwner = Get-GpuiDevOwner
        $taskEffectiveRoot = if ($DataRoot) { [IO.Path]::GetFullPath($DataRoot) } else { $null }
        if ($null -ne $taskOldOwner) {
            $taskOldPaths = Invoke-RestMethod "$taskApi/api/health/data-paths" -NoProxy -TimeoutSec 5
            if (!$taskOldPaths.dataRoot) { throw 'The current host did not report its effective data root.' }
            if ($taskEffectiveRoot -and $taskEffectiveRoot -ine [IO.Path]::GetFullPath($taskOldPaths.dataRoot)) {
                throw 'restart must keep the running host data root. Use an isolated start to test another root.'
            }
            $taskEffectiveRoot = $taskOldPaths.dataRoot
        }

        foreach ($taskDirectory in @((Join-Path $RepoRoot '.dev'), $taskRuntimeRoot)) {
            if ((Test-Path -LiteralPath $taskDirectory) -and
                ([int](Get-Item -LiteralPath $taskDirectory).Attributes -band 0x441400)) {
                throw 'The development runtime directory cannot be a link or cloud placeholder.'
            }
        }
        $null = New-Item -ItemType Directory -Path $taskRuntimeRoot -Force
        if (Test-Path -LiteralPath $taskRuntimeExe) {
            if ([int](Get-Item -LiteralPath $taskRuntimeExe).Attributes -band 0x441400) {
                throw 'The development executable cannot be a link or cloud placeholder.'
            }
        }
        if ($null -ne $taskOldOwner) {
            $null = Invoke-RestMethod "$taskApi/api/clip/chrome" -NoProxy -Method Post -ContentType 'application/json' `
                -Body '{"kind":"mainHostCommand","command":"exit"}' -TimeoutSec 10
            $taskExitDeadline = [datetime]::UtcNow.AddSeconds(20)
            while (Get-Process -Id $taskOldOwner.processId -ErrorAction SilentlyContinue) {
                if ([datetime]::UtcNow -ge $taskExitDeadline) {
                    throw 'The current host did not complete normal shutdown; no executable was replaced.'
                }
                Start-Sleep -Milliseconds 200
            }
        }
        if ($null -ne (Get-GpuiDevOwner)) { throw 'Another GPUI host appeared; the development host was not started.' }

        # Wait for the old development image mapping to be released, without
        # terminating any process or replacing a live executable.
        if (Test-Path -LiteralPath $taskRuntimeExe) {
            $taskReleaseDeadline = [datetime]::UtcNow.AddSeconds(20)
            while ($true) {
                try {
                    $taskProbe = [IO.File]::Open($taskRuntimeExe, [IO.FileMode]::Open, [IO.FileAccess]::ReadWrite, [IO.FileShare]::Read)
                    $taskProbe.Dispose()
                    break
                } catch [IO.IOException] {
                    if (($_.Exception.HResult -band 0xffff) -notin @(32, 33) -or
                        [datetime]::UtcNow -ge $taskReleaseDeadline) { throw }
                    Start-Sleep -Milliseconds 200
                }
            }
        }
        Copy-Item -LiteralPath $taskBuiltExe -Destination $taskRuntimeExe -Force
        Copy-Item -LiteralPath $taskBuiltCli -Destination (Join-Path $taskRuntimeRoot 'eaclip-cli.exe') -Force
        # Existing app-local CRT files may be absent from the system search
        # path. Reuse their installed copies without changing the installation.
        $taskInstallRoot = Split-Path $taskInstalledExe
        if (Test-Path -LiteralPath $taskInstallRoot) {
            Get-ChildItem -LiteralPath $taskInstallRoot -File -Filter '*.dll' | ForEach-Object {
                Copy-Item -LiteralPath $_.FullName -Destination (Join-Path $taskRuntimeRoot $_.Name) -Force
            }
        }
        $taskRuntimeHash = (Get-FileHash -LiteralPath $taskRuntimeExe -Algorithm SHA256).Hash
        $taskArguments = @('--background', '--api-port', '28965')
        if ($taskEffectiveRoot) { $taskArguments += @('--data-root', (ConvertTo-GpuiDevArgument $taskEffectiveRoot)) }
        if ($NoFocus) { $taskArguments += '--no-focus' }
        foreach ($taskDimension in @('Width', 'Height')) {
            if ($PSBoundParameters.ContainsKey($taskDimension)) {
                $taskArguments += @('--' + $taskDimension.ToLowerInvariant(),
                    (Get-Variable $taskDimension -ValueOnly).ToString('R', [Globalization.CultureInfo]::InvariantCulture))
            }
        }
        $null = Start-Process -FilePath $taskRuntimeExe -WorkingDirectory $taskRuntimeRoot -WindowStyle Hidden `
            -ArgumentList $taskArguments -Environment @{
                CLIPHOST_TAURI_HEADLESS='0'; CLIPHOST_GPUI_ISOLATED='0'; CEA_CLIPHOST_ALLOW_DEBUG_ELEVATION='0'
            } -RedirectStandardOutput (Join-Path $taskRuntimeRoot 'stdout.log') `
            -RedirectStandardError (Join-Path $taskRuntimeRoot 'stderr.log') -PassThru

        $taskReadyDeadline = [datetime]::UtcNow.AddSeconds(45)
        $taskReadyOwner = $null
        do {
            try {
                $taskOwner = Get-GpuiDevOwner
                if ($null -ne $taskOwner -and $taskOwner.image -ieq $taskRuntimeExe -and
                    $taskOwner.health.windowRuntimeReady -and $taskOwner.health.isDebugConfiguration) {
                    $taskReadyOwner = $taskOwner
                    break
                }
            } catch { }
            Start-Sleep -Milliseconds 300
        } while ([datetime]::UtcNow -lt $taskReadyDeadline)
        if ($null -eq $taskReadyOwner) {
            throw "The Debug host did not become ready. See $taskRuntimeRoot/stderr.log; the installed program remains available."
        }
        $taskNewPaths = Invoke-RestMethod "$taskApi/api/health/data-paths" -NoProxy -TimeoutSec 5
        if ($taskEffectiveRoot -and $taskNewPaths.dataRoot -ine $taskEffectiveRoot) { throw 'The Debug host selected a different data root.' }
        # Publish only the healthy, verified Debug host. Startup failures leave
        # the previous complete registration intact for the launcher.
        Set-GpuiDevHostRegistration -RegistrationPath (Join-Path $taskInstallRoot 'dev-host.json') `
            -Executable $taskRuntimeExe -DataRoot $taskNewPaths.dataRoot
        [ordered]@{
            profile='debug'; executable=$taskRuntimeExe; sha256=$taskRuntimeHash; processId=$taskReadyOwner.processId
            runtime='gpui+rust'; windowRuntimeReady=$true; dataRoot=$taskNewPaths.dataRoot
        } | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $taskRuntimeRoot 'runtime.json') -Encoding utf8NoBOM
        Write-Output "GPUI Debug is ready (PID $($taskReadyOwner.processId)): $taskRuntimeExe"
        exit 0
    } finally {
        if ($taskMutexAcquired) { $taskStartupMutex.ReleaseMutex() }
        $taskStartupMutex.Dispose()
    }
}

$CargoAction = switch ($Action) {
    'check' { 'check' }
    'test' { 'test' }
    default { 'run' }
}
$CargoArguments = @($CargoAction, '-p', 'cliphost-gpui')
if (!$Release) { $CargoArguments += @('--features', 'webdav-sync-dev') }
if ($Release) {
    $CargoArguments += '--release'
}
if ($CargoAction -eq 'run') {
    $CargoArguments += '--'
    if ($PSBoundParameters.ContainsKey('Theme')) { $CargoArguments += @('--theme', $Theme) }
    if ($PSBoundParameters.ContainsKey('Width')) {
        $CargoArguments += @('--width', $Width.ToString('R', [Globalization.CultureInfo]::InvariantCulture))
    }
    if ($PSBoundParameters.ContainsKey('Height')) {
        $CargoArguments += @('--height', $Height.ToString('R', [Globalization.CultureInfo]::InvariantCulture))
    }
    if ($Stress) { $CargoArguments += '--stress' }
    if ($Fixture) { $CargoArguments += '--fixture' }
    if ($DataRoot) { $CargoArguments += @('--data-root', $DataRoot) }
    if ($PSBoundParameters.ContainsKey('Port')) { $CargoArguments += @('--api-port', "$Port") }
    if ($TestInstance) { $CargoArguments += '--test-instance' }
    if ($NoFocus) { $CargoArguments += '--no-focus' }
    if ($Action -eq 'inspect') { $CargoArguments += '--inspect' }
}

Push-Location $HostRoot
try {
    $taskRegisterForeground = $IsWindows -and $Action -eq 'start' -and !$Release -and
        !$Fixture -and !$TestInstance -and !$Stress -and $Port -eq 28965
    if ($taskRegisterForeground) {
        # cargo run does not expose its executable path before blocking. Obtain
        # the exact Debug artifact first, respecting Cargo's target directory,
        # then run that same image in this terminal.
        $taskForegroundExe = $null
        $taskForegroundCli = $null
        & rustup run 1.91.0 cargo build --locked -p cliphost-gpui --bin cliphost-gpui -p cliphost-cli --bin eaclip-cli --features webdav-sync-dev --message-format=json-render-diagnostics |
            ForEach-Object {
                $taskArtifact = $_ | ConvertFrom-Json
                if ($taskArtifact.reason -eq 'compiler-artifact' -and $taskArtifact.target.name -eq 'cliphost-gpui' -and
                    $taskArtifact.target.kind -contains 'bin' -and $taskArtifact.executable) {
                    $taskForegroundExe = [IO.Path]::GetFullPath($taskArtifact.executable)
                }
                if ($taskArtifact.reason -eq 'compiler-artifact' -and $taskArtifact.target.name -eq 'eaclip-cli' -and
                    $taskArtifact.target.kind -contains 'bin' -and $taskArtifact.executable) {
                    $taskForegroundCli = [IO.Path]::GetFullPath($taskArtifact.executable)
                }
            }
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        if (!$taskForegroundExe) { throw 'Cargo did not report the Debug host executable.' }
        if (!$taskForegroundCli -or (Split-Path $taskForegroundCli) -ine (Split-Path $taskForegroundExe)) { throw 'Cargo did not report the matching eaclip-cli.exe.' }
        # A plain start may only activate an already-running single instance.
        # Do not replace its working registration with a different build path.
        $taskForegroundGate = [Threading.Mutex]::new($false, 'Local\ClipHostRust_Startup_28965')
        $taskForegroundAcquired = $false
        try {
            try { $taskForegroundAcquired = $taskForegroundGate.WaitOne([timespan]::FromSeconds(30)) }
            catch [Threading.AbandonedMutexException] { $taskForegroundAcquired = $true }
            if (!$taskForegroundAcquired) { throw 'Another host update is pending; no development registration was changed.' }
            $taskExistingOwners = @(Get-NetTCPConnection -LocalPort 28965 -State Listen -ErrorAction SilentlyContinue |
                Select-Object -ExpandProperty OwningProcess -Unique)
            $taskMayRegister = !$taskExistingOwners.Count
            $taskForegroundRoot = if ($DataRoot) { [IO.Path]::GetFullPath($DataRoot) } else { $null }
            if ($taskExistingOwners.Count -eq 1) {
                try {
                    $taskMayRegister = (Get-Process -Id $taskExistingOwners[0] -ErrorAction Stop).Path -ieq $taskForegroundExe
                    if ($taskMayRegister) {
                        $taskCurrentHealth = Invoke-RestMethod 'http://127.0.0.1:28965/api/health' -NoProxy -TimeoutSec 5
                        $taskCurrentPaths = Invoke-RestMethod 'http://127.0.0.1:28965/api/health/data-paths' -NoProxy -TimeoutSec 5
                        $taskMayRegister = $taskCurrentHealth.service -ceq 'intellitools-cliphost-tauri' -and
                            $taskCurrentHealth.isDebugConfiguration -and !!$taskCurrentPaths.dataRoot
                        $taskForegroundRoot = $taskCurrentPaths.dataRoot
                    }
                } catch { $taskMayRegister = $false }
            }
            if ($taskMayRegister) {
                Set-GpuiDevHostRegistration -RegistrationPath (Join-Path (Split-Path -Parent $taskInstalledExe) 'dev-host.json') `
                    -Executable $taskForegroundExe -DataRoot $taskForegroundRoot
            }
        } finally {
            if ($taskForegroundAcquired) { $taskForegroundGate.ReleaseMutex() }
            $taskForegroundGate.Dispose()
        }
        $taskSeparator = [Array]::IndexOf($CargoArguments, '--')
        $taskForegroundArguments = if ($taskSeparator -ge 0 -and $taskSeparator + 1 -lt $CargoArguments.Count) {
            @($CargoArguments[($taskSeparator + 1)..($CargoArguments.Count - 1)])
        } else { @() }
        if (!$PSBoundParameters.ContainsKey('Port')) { $taskForegroundArguments += @('--api-port', '28965') }
        & $taskForegroundExe @taskForegroundArguments
        $CargoExitCode = $LASTEXITCODE
        if ($null -eq $CargoExitCode) { throw 'The Debug host did not return an exit code.' }
        exit $CargoExitCode
    }
    # 非默认端口 Debug 和普通 Release 启动也要准备脚本入口；不改变隔离/fixture/check/test 路由。
    if ($Action -eq 'start' -and !$Fixture -and !$TestInstance -and !$Stress) {
        $taskCliBuildArguments = @('build', '--locked', '-p', 'cliphost-cli', '--bin', 'eaclip-cli')
        if ($Release) { $taskCliBuildArguments += '--release' }
        & rustup run 1.91.0 cargo @taskCliBuildArguments
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }
    & rustup run 1.91.0 cargo @CargoArguments
    $CargoExitCode = $LASTEXITCODE
    if ($null -eq $CargoExitCode) {
        throw 'Cargo did not return an exit code.'
    }
}
finally {
    Pop-Location
}
exit $CargoExitCode
