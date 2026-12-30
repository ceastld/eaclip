[CmdletBinding(DefaultParameterSetName = 'Prepare')]
param(
    [Parameter(Mandatory, ParameterSetName = 'Prepare')][string]$PackageDirectory,
    [Parameter(Mandatory, ParameterSetName = 'Prepare')]
    [Parameter(Mandatory, ParameterSetName = 'PrepareLaunchers')]
    [ValidatePattern('^\d+\.\d+\.\d+\.\d+$')][string]$Version,
    [Parameter(ParameterSetName = 'Prepare')]
    [Parameter(ParameterSetName = 'PrepareLaunchers')]
    [ValidatePattern('^\d+\.\d+\.\d+\.\d+$')][string]$LauncherVersion,
    [Parameter(ParameterSetName = 'Prepare')]
    [Parameter(ParameterSetName = 'PrepareLaunchers')]
    [ValidatePattern('^\d+\.\d+\.\d+\.\d+$')][string]$RequiredLauncherVersion,
    [Parameter(ParameterSetName = 'Prepare')]
    [Parameter(Mandatory, ParameterSetName = 'PrepareLaunchers')][string]$LauncherV1Directory,
    [Parameter(ParameterSetName = 'Prepare')]
    [Parameter(Mandatory, ParameterSetName = 'PrepareLaunchers')][string]$LauncherV2Directory,
    [Parameter(Mandatory, ParameterSetName = 'PrepareLaunchers')][switch]$LauncherOnly,
    [Parameter(ParameterSetName = 'Prepare')][ValidateSet('x64', 'arm64')][string]$Architecture = 'x64',
    [Parameter(ParameterSetName = 'Prepare')]
    [ValidateSet('Gpui', 'Tauri')][string]$Renderer = 'Gpui',
    [Parameter(Mandatory, ParameterSetName = 'UploadPrepared')]
    [Parameter(ParameterSetName = 'Prepare')]
    [Parameter(ParameterSetName = 'PrepareLaunchers')][string]$OutputDirectory,
    [Parameter(ParameterSetName = 'Prepare')]
    [Parameter(ParameterSetName = 'PrepareLaunchers')][switch]$Upload,
    [Parameter(Mandatory, ParameterSetName = 'UploadPrepared')][switch]$UploadPrepared,
    [Parameter(ParameterSetName = 'Prepare')]
    [Parameter(ParameterSetName = 'PrepareLaunchers')]
    [Parameter(ParameterSetName = 'UploadPrepared')][switch]$QuickerOnly
)

# Prepare independent Rust dependencies; explicit uploads include the official library.
# Neither mode publishes actions/subprograms or touches C# version.json/packages.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (!$IsWindows) { throw 'Run with PowerShell 7 on Windows.' }
$rustRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$clipRoot = [IO.Path]::GetFullPath((Join-Path $rustRoot '..'))
$ClipRepoRoot = $clipRoot
if (!$OutputDirectory) {
    $OutputDirectory = Join-Path $ClipRepoRoot ('.tmp/cliphost-rust-dependencies-' + [guid]::NewGuid().ToString('N'))
}
# Retain -QuickerOnly for existing callers. It is now the only upload mode.
if ($QuickerOnly -and !$Upload -and !$UploadPrepared) {
    throw '-QuickerOnly requires -Upload or -UploadPrepared.'
}
$OutputDirectory = [IO.Path]::GetFullPath($OutputDirectory)
$receiptPath = Join-Path $OutputDirectory 'publication.json'

function Write-PackageJson($Value, [string]$Path) {
    $Value | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $Path -Encoding utf8NoBOM
}

function Get-PackageHash([string]$Path) {
    (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function New-PackageManifest([string]$Name, [string]$ZipName) {
    $parts = $Version.Split('.')
    $manifestLauncher = if ($Name -in @('cea.cliphost.rust', 'cea.cliphost.rust.arm64')) { $RequiredLauncherVersion } else { $LauncherVersion }
    $manifest = [ordered]@{
        release = ($parts[0..2] -join '.'); build = [int]$parts[3]
        packageName = $Name; version = $Version; launcherVersion = $manifestLauncher
        CeaQuicker = $manifestLauncher
        zipFileName = $ZipName
    }
    # A launcher-only release does not imply a backend with the same version exists.
    if (!$LauncherOnly) { $manifest.ClipHostRust = $Version }
    $manifest
}

function New-DependencyArchive([string]$Name, [string]$Payload, [string]$BaseName) {
    $folder = Split-Path -Parent $Payload
    $zipName = "$BaseName.$Version.zip"
    $zipPath = Join-Path $folder $zipName
    # No wrapper folder: dependency extraction finds the executable/DLLs at its root.
    . (Join-Path $PSScriptRoot 'New-ZipArchive.ps1')
    New-ClipHostZipArchive -SourceDirectory $Payload -ArchivePath $zipPath
    $manifest = Join-Path $folder 'version.json'
    Write-PackageJson (New-PackageManifest $Name $zipName) $manifest
    [ordered]@{
        packageName = $Name; version = $Version; payloadDirectory = $Payload
        uploads = @(
            [ordered]@{ localPath=$zipPath; remoteKey="$Name/$zipName"; sha256=(Get-PackageHash $zipPath) },
            [ordered]@{ localPath=$manifest; remoteKey="$Name/version.json"; sha256=(Get-PackageHash $manifest) }
        )
    }
}

function Prepare-RustDependency {
    $sourceRoot = [IO.Path]::GetFullPath($PackageDirectory)
    $sourceInfo = Join-Path $sourceRoot 'build-info.json'
    $info = Get-Content -LiteralPath $sourceInfo -Raw | ConvertFrom-Json -AsHashtable
    if ($info.product -cne 'ClipHost Rust' -or $info.profile -cne 'release' -or
        $info.embeddedFrontend -ne ($Renderer -eq 'Tauri') -or $info.executable -cne 'cliphost-app.exe' -or
        ($Renderer -eq 'Gpui' -and $info.renderer -cne 'gpui') -or
        ($info.ContainsKey('renderer') -and $info.renderer -cne $Renderer.ToLowerInvariant())) {
        throw 'PackageDirectory must be a validated standalone Release package.'
    }
    . (Join-Path $PSScriptRoot 'Read-ExecutableBuildInfo.ps1')
    . (Join-Path $PSScriptRoot 'Assert-StandaloneBuildInfo.ps1')
    . (Join-Path $PSScriptRoot 'Read-NativeSymbols.ps1')
    $exe = Join-Path $sourceRoot 'cliphost-app.exe'
    $executableBuild = Read-ClipHostExecutableBuildInfo -Path $exe
    Assert-ClipHostStandaloneBuildInfo -BuildInfo $executableBuild -Renderer $Renderer
    $expectedTarget = if ($Architecture -eq 'arm64') { 'aarch64-pc-windows-msvc' } else { 'x86_64-pc-windows-msvc' }
    $packageName = if ($Architecture -eq 'arm64') { 'cea.cliphost.rust.arm64' } else { 'cea.cliphost.rust' }
    if (($info.ContainsKey('architecture') -and $info.architecture -cne $Architecture) -or
        ($info.ContainsKey('target') -and $info.target -cne $expectedTarget) -or
        ($executableBuild.Contains('target') -and $executableBuild.target -cne $expectedTarget) -or
        ($Architecture -eq 'arm64' -and (!$info.ContainsKey('architecture') -or !$executableBuild.Contains('target')))) {
        throw "The Quicker host dependency requires $Architecture. Select the matching -Architecture and a validated executable."
    }
    $releaseVersion = ($Version.Split('.')[0..2] -join '.')
    $executableVersion = [string]$executableBuild['version']
    if ($executableVersion -cne $releaseVersion) {
        throw "Executable version '$executableVersion' does not match package release '$releaseVersion'."
    }
    if ((Get-PackageHash $exe) -cne $info.sha256) { throw 'Standalone executable checksum changed.' }
    $payload = Join-Path $OutputDirectory "$packageName/payload"
    New-Item -ItemType Directory -Path $payload -Force | Out-Null
    $noticeNames = @()
    $notices = [ordered]@{}
    if ($info.ContainsKey('ocrRuntime')) {
        . (Join-Path $PSScriptRoot 'StandaloneCapturePayload.ps1')
        Assert-ClipHostCapturePayload -Directory $sourceRoot -Info $info
        # New host packages already carry the same verified complete license
        # text in their manifest. Frozen bundled packages use the legacy path.
        if (!$info.ContainsKey('ocrRuntimeDistribution')) {
            $noticeNames = @(Get-ClipHostCaptureNoticeNames)
        }
    }
    $copied = @(foreach ($file in $info.files) {
        $name = [string]$file.name
        if ([IO.Path]::GetFileName($name) -cne $name -or $name.Contains('/') -or
            ($name -cne 'cliphost-app.exe' -and $name -cne 'eaclip-cli.exe' -and [IO.Path]::GetExtension($name) -ine '.dll' -and
             [IO.Path]::GetExtension($name) -ine '.pdb' -and
             $name -cnotin $noticeNames -and $name -cnotin @('Start-ClipHostDiagnostics.ps1', 'Start-ClipHostDiagnostics.cmd'))) {
            throw "Unexpected standalone payload file: $name"
        }
        $inputPath = Join-Path $sourceRoot $name
        $stream = [IO.File]::OpenRead($inputPath)
        try {
            $hash = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash.ToLowerInvariant()
            if ($hash -cne $file.sha256 -or $stream.Length -ne $file.sizeBytes) {
                throw "Standalone payload checksum changed: $name"
            }
            if ($name -cin $noticeNames) {
                # 旧启动器仅允许原生程序和 DLL。校验后的许可全文随已有清单一同分发。
                $stream.Position = 0
                $reader = [IO.StreamReader]::new($stream, [Text.UTF8Encoding]::new($false, $true), $true, 4096, $true)
                try { $notices.Add($name, $reader.ReadToEnd()) } finally { $reader.Dispose() }
                continue
            }
            if ([IO.Path]::GetExtension($name) -ieq '.pdb') {
                $codeView = Read-ClipHostCodeViewIdentity -Path $exe
                Assert-ClipHostNativePdb -CodeView $codeView -Stream $stream -Name $name
                continue
            }
            # Published launchers accept only the existing native dependency
            # format. Verify portable symbols/diagnostics too, but distribute them
            # separately so recovery does not require a launcher upgrade.
            if ($name -cin @('Start-ClipHostDiagnostics.ps1', 'Start-ClipHostDiagnostics.cmd')) { continue }
            $stream.Position = 0
            $target = [IO.File]::Open((Join-Path $payload $name), [IO.FileMode]::CreateNew)
            try { $stream.CopyTo($target) } finally { $target.Dispose() }
            [ordered]@{ name=$name; sha256=$hash; sizeBytes=$stream.Length }
        } finally { $stream.Dispose() }
    })
    if (@($copied | Where-Object name -ceq 'cliphost-app.exe').Count -ne 1 -or
        @($copied | Where-Object name -ceq 'vcruntime140.dll').Count -ne 1) {
        throw 'The standalone manifest must contain the executable and redistributable VC runtime.'
    }
    $info['packageName'] = $packageName
    # The standalone package shares the same package name and install directory.
    $info['distribution'] = 'quicker'
    $info['version'] = $Version
    $info['renderer'] = $Renderer.ToLowerInvariant()
    # Existing launchers read this field as the compatibility floor, not the build version.
    $info['launcherVersion'] = $RequiredLauncherVersion
    if ($noticeNames.Count) {
        if ($notices.Count -ne $noticeNames.Count) { throw '缺少第三方声明。' }
        $info['thirdPartyNotices'] = $notices
    }
    $info['files'] = $copied
    $info['executableBuild'] = $executableBuild
    Write-PackageJson $info (Join-Path $payload 'build-info.json')
    New-DependencyArchive $packageName $payload 'ClipHostRust'
}

function Prepare-LauncherDependency([string]$InputDirectory, [string]$Name) {
    $inputRoot = [IO.Path]::GetFullPath($InputDirectory)
    foreach ($assembly in @('IntelliTools', 'IntelliTools.Quicker')) {
        $assemblyPath = Join-Path $inputRoot "$assembly.$LauncherVersion.dll"
        $identity = [Reflection.AssemblyName]::GetAssemblyName($assemblyPath)
        if ($identity.Name -cne "$assembly.$LauncherVersion" -or $identity.Version.ToString() -cne $LauncherVersion) {
            throw "Launcher assembly identity does not match $LauncherVersion : $assemblyPath"
        }
    }
    $payload = Join-Path $OutputDirectory "$Name/payload"
    New-Item -ItemType Directory -Path $payload -Force | Out-Null
    # These are reviewed qkbuild payload roots, including frontend/native subdirectories.
    foreach ($item in Get-ChildItem -LiteralPath $inputRoot -Force) {
        Copy-Item -LiteralPath $item.FullName -Destination $payload -Recurse
    }
    New-DependencyArchive $Name $payload 'IntelliTools'
}

if (!$UploadPrepared) {
    $compatibility = Get-Content -LiteralPath (Join-Path $rustRoot 'launcher-compatibility.json') -Raw | ConvertFrom-Json -AsHashtable
    $baselineKey = if (!$LauncherOnly -and $Architecture -eq 'arm64') { 'arm64RequiredLauncherVersion' } else { 'requiredLauncherVersion' }
    $baseline = [string]$compatibility[$baselineKey]
    $baselineVersion = $null
    if ($baseline -notmatch '^\d+\.\d+\.\d+\.\d+$' -or ![version]::TryParse($baseline, [ref]$baselineVersion)) {
        throw 'The launcher compatibility baseline must be a valid four-part version.'
    }
    if (!$RequiredLauncherVersion) { $RequiredLauncherVersion = $baseline }
    if (!$LauncherVersion) {
        $LauncherVersion = $Version
        # A separately published launcher may be newer than an existing host.
        # Only supplied DLL payloads claim an actual assembly identity below.
        if (!$LauncherV1Directory -and !$LauncherV2Directory -and
            $baselineVersion -gt [version]$LauncherVersion) {
            $LauncherVersion = $baseline
        }
    }
    if ([version]$RequiredLauncherVersion -lt [version]$baseline) {
        throw 'RequiredLauncherVersion cannot be lower than the reviewed compatibility baseline.'
    }
    if ([version]$RequiredLauncherVersion -gt [version]$LauncherVersion) {
        throw 'The required launcher version cannot exceed the actual launcher version.'
    }
    if ([version]$RequiredLauncherVersion -gt [version]$baseline -and
        (!$LauncherV1Directory -or !$LauncherV2Directory)) {
        throw 'Raising the required launcher version requires both V1 and V2 launcher payloads.'
    }
    if (($LauncherV1Directory -or $LauncherV2Directory) -and $LauncherVersion -cne $Version) {
        throw 'When publishing launcher payloads, their assembly version must match the dependency archive version.'
    }
    if (Test-Path -LiteralPath $OutputDirectory) {
        throw 'Choose a new OutputDirectory; prepared publications are never overwritten.'
    }
    New-Item -ItemType Directory -Path $OutputDirectory | Out-Null
    $packages = @(
        if ($LauncherV1Directory) { Prepare-LauncherDependency $LauncherV1Directory 'cea.clip.quicker.rust' }
        if ($LauncherV2Directory) { Prepare-LauncherDependency $LauncherV2Directory 'cea.clip.quicker.rust.net10' }
        if (!$LauncherOnly) { Prepare-RustDependency }
    )
    Write-PackageJson ([ordered]@{ version=$Version; launcherVersion=$LauncherVersion
        requiredLauncherVersion=$RequiredLauncherVersion
        publicationKind=$(if ($LauncherOnly) { 'launchers' } else { 'host' }); packages=$packages }) $receiptPath
}

if ($Upload -or $UploadPrepared) {
    . (Join-Path $PSScriptRoot 'Publish-QuickerDependency.ps1')
    Publish-ClipHostQuickerDependency -PublicationDirectory $OutputDirectory
}

Write-Output $receiptPath
