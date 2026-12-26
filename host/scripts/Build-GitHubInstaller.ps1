[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$PackageDirectory,
    [Parameter(Mandatory)][string]$OutputDirectory,
    [Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+$')][string]$Version,
    [Parameter(Mandatory)][ValidateSet('x64', 'arm64')][string]$Architecture,
    [string]$CliDirectory
)

# Package the payload already verified by Test-StandaloneRuntime.ps1.
$ErrorActionPreference = 'Stop'
$PackageDirectory = [IO.Path]::GetFullPath($PackageDirectory)
$OutputDirectory = [IO.Path]::GetFullPath($OutputDirectory)
$info = Get-Content -LiteralPath (Join-Path $PackageDirectory 'build-info.json') -Raw | ConvertFrom-Json -AsHashtable
if ($info.version -cne "$Version.0" -or $info.architecture -cne $Architecture -or $info.renderer -cne 'gpui') {
    throw 'Expected the verified GPUI payload for the release version and architecture.'
}

$installerOptions = @()
# 只有 x64 宿主提供工作台，ARM64 保留原有的默认入口。
if ($Architecture -eq 'x64') { $installerOptions += '/DWorkspaceShortcut=1' }
if ($CliDirectory) {
    . (Join-Path $PSScriptRoot 'CliRelease.ps1')
    $CliDirectory = [IO.Path]::GetFullPath($CliDirectory)
    $null = Get-ClipHostCliReleaseInfo -Directory $CliDirectory -HostInfo $info -WithManifest
    $installerOptions += "/DCliDirectory=$CliDirectory"
}
$compiler = Get-Command ISCC.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty Source
if (!$compiler) {
    $compiler = @(${env:ProgramFiles(x86)}, $env:ProgramFiles) |
        Where-Object { $_ } |
        ForEach-Object { Join-Path $_ 'Inno Setup 6/ISCC.exe' } |
        Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } |
        Select-Object -First 1
}
if (!$compiler) { throw 'Inno Setup 6 (ISCC.exe) is required to compile the installer.' }

New-Item -ItemType Directory -Path $OutputDirectory | Out-Null
$stem = "eaclip-$Version-windows-$Architecture-setup"
$installer = Join-Path $OutputDirectory "$stem.exe"
$targetArchitecture = if ($Architecture -eq 'arm64') { 'arm64' } else { 'x64compatible' }
$script = Join-Path $PSScriptRoot '../../packaging/installer/eaclip.iss'
& $compiler /Qp "/O$OutputDirectory" "/F$stem" "/DReleaseVersion=$Version" `
    "/DTargetArchitecture=$targetArchitecture" "/DPackageDirectory=$PackageDirectory" @installerOptions $script
if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath $installer -PathType Leaf)) {
    throw 'Inno Setup did not produce the expected installer.'
}
$digest = (Get-FileHash -LiteralPath $installer -Algorithm SHA256).Hash.ToLowerInvariant()
"$digest  $stem.exe" | Set-Content -LiteralPath (Join-Path $OutputDirectory "$stem.sha256") -Encoding utf8NoBOM
