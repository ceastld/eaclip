#requires -Version 7
<#
.SYNOPSIS
检查 Quicker 引用，编译并测试 V1、V2 启动器。
.EXAMPLE
pwsh ./quicker/build.ps1 -Check
.EXAMPLE
pwsh ./quicker/build.ps1 -Package
#>
[CmdletBinding()]
param(
    [ValidatePattern('^\d+\.\d+\.\d+\.\d+$')][string]$Version,
    [switch]$Check,
    [switch]$Package
)

$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'EaClip.Quicker 只在 Windows 上构建。' }
if ($Check -and $Package) { throw '-Check 只检查环境，打包请单独使用 -Package。' }
$dotnetVersion = dotnet --version
if ($LASTEXITCODE -or [int]($dotnetVersion -split '\.')[0] -lt 10) { throw '请安装并选用 .NET 10 SDK。' }
Write-Host ".NET SDK  $dotnetVersion"

$project = Join-Path $PSScriptRoot 'EaClip.Quicker/EaClip.Quicker.csproj'
$tfms = @('net472', 'net10.0-windows10.0.19041.0')
# Ask the SDK for the effective paths, including profile-specific overrides.
foreach ($tfm in $tfms) {
    $result = dotnet msbuild $project -nologo -p:Configuration=Release "-p:TargetFramework=$tfm" `
        -getProperty:Version,QuickerSdkRoot,QuickerDllPathFullPath,_QkHostMainAssembly
    if ($LASTEXITCODE) {
        throw "无法解析 $tfm 项目。请按 quicker/README.md 准备 Quicker.Sdk。`n$result"
    }
    $props = ($result | ConvertFrom-Json).Properties
    if ($tfm -eq $tfms[0]) {
        if (!$Version) { $Version = $props.Version }
        if ($Version -notmatch '^\d+\.\d+\.\d+\.\d+$') { throw '无法读取启动器的四段版本号。' }
        Write-Host "启动器    $Version"
        Write-Host "SDK       $([IO.Path]::GetFullPath($props.QuickerSdkRoot))"
    }
    $hostPath = $props.QuickerDllPathFullPath
    Write-Host "$tfm  $hostPath"
    foreach ($file in @($props._QkHostMainAssembly, 'Quicker.Public.dll', 'Newtonsoft.Json.dll', 'Z.Expressions.Eval.dll')) {
        $path = Join-Path $hostPath $file
        if (!(Test-Path -LiteralPath $path -PathType Leaf)) {
            throw "缺少 $path。请准备对应版本的 Quicker 编译引用，见 quicker/README.md。"
        }
    }
}
if ($Check) { return }

dotnet build $project -c Release "-p:Version=$Version" --nologo
if ($LASTEXITCODE) { throw '启动器构建失败。' }

# Stage only the two DLLs inspected by the actions. Never publish the SDK,
# previous build outputs, developer symbols or any installed host libraries.
$stage = Join-Path $PSScriptRoot "artifacts/$Version/$([guid]::NewGuid().ToString('N'))"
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
    $receipt = & (Join-Path $PSScriptRoot '../host/scripts/Publish-Dependency.ps1') -LauncherOnly -Version $Version `
        -LauncherV1Directory $v1 -LauncherV2Directory $v2 -OutputDirectory (Join-Path $stage 'packages')
    foreach ($zip in Get-ChildItem -LiteralPath (Join-Path $stage 'packages') -File -Recurse -Filter '*.zip') {
        Write-Host "$($zip.FullName)  $($zip.Length) 字节"
    }
    Write-Output $receipt
} else {
    Write-Output $stage
}
