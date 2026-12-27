#requires -Version 7.0
[CmdletBinding()]
param([string]$FixtureDirectory)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
. (Join-Path $PSScriptRoot 'StandaloneCapturePayload.ps1')
. (Join-Path $PSScriptRoot 'New-ZipArchive.ps1')

# Packaging verification, not execution: synthetic PE headers and a signature
# fixture let this run without SDK/runtime downloads or launching the host.
function Get-AuthenticodeSignature([string]$LiteralPath) {
    if (!(Test-Path -LiteralPath $LiteralPath -PathType Leaf)) { throw 'Missing synthetic VC runtime.' }
    [pscustomobject]@{Status='Valid'; SignerCertificate=[pscustomobject]@{Subject='CN=Test Fixture, O=Microsoft Corporation'}}
}
function Invoke-WebRequest { throw 'Capture packaging must not download OCR.' }
function New-TestPe([string]$Path) {
    $bytes = [byte[]]::new(128)
    $bytes[0]=0x4d; $bytes[1]=0x5a; $bytes[60]=64
    $bytes[64]=0x50; $bytes[65]=0x45; $bytes[68]=0x64; $bytes[69]=0x86
    $bytes[88]=0x0b; $bytes[89]=0x02
    [IO.File]::WriteAllBytes($Path, $bytes)
}
function Assert-Reject([scriptblock]$Action) {
    $rejected = $false
    try { & $Action } catch { $rejected = $true }
    if (!$rejected) { throw 'Invalid capture payload was accepted.' }
}

$cleanup = !$FixtureDirectory
if ($cleanup) { $FixtureDirectory = Join-Path ([IO.Path]::GetTempPath()) ('eaclip-payload-' + [guid]::NewGuid()) }
$root = [IO.Path]::GetFullPath($FixtureDirectory)
if (Test-Path -LiteralPath $root) { throw 'Fixture directory must not exist.' }
$package = Join-Path $root 'ClipHost-Rust'
New-Item -ItemType Directory -Path $package | Out-Null
try {
    foreach ($name in @('cliphost-app.exe','vcruntime140.dll','vcruntime140_1.dll','msvcp140.dll','msvcp140_1.dll')) {
        New-TestPe (Join-Path $package $name)
    }
    $capture = Add-ClipHostCapturePayload -Directory $package
    if ($capture.ocrRuntimeDistribution -cne 'on-demand') { throw 'Expected on-demand OCR.' }
    $info = @{
        product='ClipHost Rust'; version='0.34.9.0'; architecture='x64'; target='x86_64-pc-windows-msvc'
        executable='cliphost-app.exe'; renderer='gpui'; profile='release'; embeddedFrontend=$false
        sha256=(Get-FileHash -LiteralPath (Join-Path $package 'cliphost-app.exe')).Hash.ToLowerInvariant()
        files=@(Get-ChildItem -LiteralPath $package -File | ForEach-Object {
            @{name=$_.Name; sizeBytes=$_.Length; sha256=(Get-FileHash -LiteralPath $_.FullName).Hash.ToLowerInvariant()}
        })
    }
    foreach ($entry in $capture.GetEnumerator()) { $info[$entry.Key] = $entry.Value }
    $readme = Join-Path $package 'README.txt'
    $noticeText = Get-ClipHostCaptureNoticeText $capture.thirdPartyNotices
    [IO.File]::WriteAllText($readme, $noticeText)
    Assert-ClipHostCapturePayload -Directory $package -Info $info
    # A temporary new DLL or omitted license must be rejected, even without a
    # network request. The manifest and README must both retain full notices.
    $bad = $info.Clone()
    $bad.ocrRuntimeDistribution = 'unknown'
    Assert-Reject { Assert-ClipHostCapturePayload -Directory $package -Info $bad }
    $bad = $info.Clone()
    $bad.thirdPartyNotices = @{}
    Assert-Reject { Assert-ClipHostCapturePayload -Directory $package -Info $bad }
    [IO.File]::WriteAllText($readme, 'missing notices')
    Assert-Reject { Assert-ClipHostCapturePayload -Directory $package -Info $info }
    [IO.File]::WriteAllText($readme, $noticeText)
    $stray = Join-Path $package 'onnxruntime.dll'
    New-TestPe $stray
    Assert-Reject { Assert-ClipHostCapturePayload -Directory $package -Info $info }
    Remove-Item -LiteralPath $stray

    $info | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $package 'build-info.json') -Encoding utf8NoBOM
    $info.files | ForEach-Object { "$($_.sha256)  $($_.name)" } |
        Set-Content -LiteralPath (Join-Path $package 'SHA256SUMS.txt') -Encoding utf8NoBOM
    $zip = Join-Path $root 'candidate.zip'
    New-ClipHostZipArchive -SourceDirectory $package -ArchivePath $zip -RootDirectory 'ClipHost-Rust'
    $archive = [IO.Compression.ZipFile]::OpenRead($zip)
    try {
        $expected = @('ClipHost-Rust/') + @($info.files.name + @('README.txt','build-info.json','SHA256SUMS.txt') | ForEach-Object { "ClipHost-Rust/$_" })
        if (Compare-Object $expected @($archive.Entries.FullName) -CaseSensitive) {
            throw 'Unexpected file in legacy-compatible ZIP layout.'
        }
        foreach ($entry in $archive.Entries) {
            if ($entry.Length -gt $entry.CompressedLength * 200 -and $entry.Length) { throw 'Legacy updater compression ratio exceeded.' }
        }
    } finally { $archive.Dispose() }
    Write-Output "Capture package checks passed: $zip"
} finally {
    if ($cleanup) {
        $temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\','/') + [IO.Path]::DirectorySeparatorChar
        if (!$root.StartsWith($temp,[StringComparison]::OrdinalIgnoreCase) -or [IO.Path]::GetFileName($root) -notlike 'eaclip-payload-*') {
            throw 'Refusing to clean outside fixture directory.'
        }
        Remove-Item -LiteralPath $root -Recurse -Force
    }
}
