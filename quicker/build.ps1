#requires -Version 7
[CmdletBinding()]
param(
    [ValidatePattern('^\d+\.\d+\.\d+\.\d+$')][string]$Version,
    [switch]$Package
)

$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'EaClip.Quicker 只在 Windows 上构建。' }
$project = Join-Path $PSScriptRoot 'EaClip.Quicker/EaClip.Quicker.csproj'
if (!$Version) {
    $Version = dotnet msbuild $project -nologo -getProperty:Version -p:Configuration=Release
    if ($LASTEXITCODE -or $Version -notmatch '^\d+\.\d+\.\d+\.\d+$') { throw '无法读取启动器的四段版本号。' }
}
dotnet build $project -c Release "-p:Version=$Version" --nologo
if ($LASTEXITCODE) { throw '启动器构建失败。' }

# Stage only the two DLLs inspected by the actions. Never publish the SDK,
# previous build outputs, developer symbols or any installed host libraries.
$stage = Join-Path $PSScriptRoot "artifacts/$Version/$([guid]::NewGuid().ToString('N'))"
$tfms = @('net472', 'net10.0-windows10.0.19041.0')
foreach ($tfm in $tfms) {
    $output = Join-Path $PSScriptRoot "EaClip.Quicker/bin/Release/$tfm"
    $payload = New-Item -ItemType Directory -Path (Join-Path $stage $tfm)
    foreach ($name in @('IntelliTools','IntelliTools.Quicker')) {
        Copy-Item -LiteralPath (Join-Path $output "$name.$Version.dll") -Destination $payload.FullName
    }
}
$v1 = Join-Path $stage $tfms[0]
$v2 = Join-Path $stage $tfms[1]
dotnet run --project (Join-Path $PSScriptRoot 'tests') -c Release -- $v1 $v2
if ($LASTEXITCODE) { throw '启动器测试失败。' }
if ($Package) {
    & (Join-Path $PSScriptRoot '../host/scripts/Publish-Dependency.ps1') -LauncherOnly -Version $Version `
        -LauncherV1Directory $v1 -LauncherV2Directory $v2 -OutputDirectory (Join-Path $stage 'packages')
} else {
    Write-Output $stage
}
