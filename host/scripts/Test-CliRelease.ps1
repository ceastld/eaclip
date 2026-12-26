#requires -Version 7.0
[CmdletBinding()]
param([switch]$CompileInstaller)

# 只使用带 PE 架构标记的合成字节。不会运行宿主、CLI、安装器或访问发布渠道。
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
. (Join-Path $PSScriptRoot 'CliRelease.ps1')

function New-TestImage([string]$Path, [int]$Machine) {
    $data = [byte[]]::new(224)
    $data[0] = 77; $data[1] = 90; $data[60] = 64; $data[64] = 80; $data[65] = 69
    [BitConverter]::GetBytes([uint16]$Machine).CopyTo($data, 68)
    $data[84] = 112; $data[88] = 11; $data[89] = 2
    [IO.File]::WriteAllBytes($Path, $data)
}
function Assert-Rejected([scriptblock]$Check, [string]$Message) {
    try { $null = & $Check }
    catch { if ($_.Exception.Message -notlike "*$Message*") { throw }; return }
    throw "Expected rejection: $Message"
}
function Get-TestDigest([string]$Path) {
    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

$root = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../../.tmp'))
$name = 'cli-release-tests-' + [guid]::NewGuid().ToString('N')
$stage = Join-Path $root $name
$assets = Join-Path $stage 'assets'
New-Item -ItemType Directory -Path $assets | Out-Null
try {
    $version = '1.2.3'
    $architectures = @('x64','arm64')
    foreach ($arch in $architectures) {
        $machine = if ($arch -eq 'x64') { 0x8664 } else { 0xaa64 }
        $target = if ($arch -eq 'x64') { 'x86_64-pc-windows-msvc' } else { 'aarch64-pc-windows-msvc' }
        $cli = Join-Path $stage "cli-$arch"
        $app = Join-Path $stage "host-$arch"
        New-Item -ItemType Directory -Path $app,$cli | Out-Null
        $exe = Join-Path $cli 'eaclip-cli.exe'
        $dll = Join-Path $cli 'vcruntime140.dll'
        New-TestImage $exe $machine
        New-TestImage $dll $machine
        Copy-Item -LiteralPath $dll -Destination $app
        $main = Join-Path $app 'cliphost-app.exe'
        New-TestImage $main $machine
        if ($arch -ceq 'x64') {
            New-TestImage (Join-Path $app 'onnxruntime.dll') $machine
            New-TestImage (Join-Path $app 'onnxruntime_providers_shared.dll') $machine
        }
        $info = [ordered]@{
            product='ClipHost Rust'; version="$version.0"; architecture=$arch; target=$target
            profile='release'; renderer='gpui'; embeddedFrontend=$false; executable='cliphost-app.exe'
            files=@(foreach ($f in Get-ChildItem -LiteralPath $app -File) {
                [ordered]@{name=$f.Name; sha256=(Get-TestDigest $f.FullName); sizeBytes=$f.Length}
            })
        }
        $stem = Join-Path $assets "eaclip-$version-windows-$arch"
        $info | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath "$stem.build-info.json" -Encoding utf8NoBOM
        Copy-Item -LiteralPath "$stem.build-info.json" -Destination (Join-Path $app 'build-info.json')
        New-ClipHostZipArchive -SourceDirectory $app -ArchivePath "$stem.zip" -RootDirectory 'ClipHost-Rust'
        @("$stem.zip","$stem.build-info.json") | ForEach-Object {
            "$(Get-TestDigest $_)  $([IO.Path]::GetFileName($_))"
        } | Set-Content -LiteralPath "$stem.SHA256SUMS.txt" -Encoding utf8NoBOM
        $original = Get-TestDigest "$stem.zip"
        $check = { Get-ClipHostCliReleaseInfo -Directory $cli -HostInfo $info }
        $other = if ($arch -eq 'x64') { 0xaa64 } else { 0x8664 }
        New-TestImage $exe $other
        Assert-Rejected $check 'architecture mismatch'
        New-TestImage $exe $machine
        [IO.File]::AppendAllText($dll, 'mismatch')
        Assert-Rejected $check 'runtime differs'
        New-TestImage $dll $machine
        $extra = Join-Path $cli 'unused.pdb'
        [IO.File]::WriteAllText($extra, 'test')
        Assert-Rejected $check 'file count'
        Remove-Item -LiteralPath $extra
        $archive = New-ClipHostCliRelease -Directory $cli -HostInfo $info -AssetDirectory $assets
        if ($archive -cne "$stem-cli.zip" -or (Get-TestDigest "$stem.zip") -cne $original) {
            throw 'CLI packaging changed the host archive or returned an unexpected name.'
        }
        $null = Get-ClipHostCliReleaseInfo -Directory $cli -HostInfo $info -WithManifest
        [IO.File]::AppendAllText($exe, 'modified')
        Assert-Rejected { Get-ClipHostCliReleaseInfo -Directory $cli -HostInfo $info -WithManifest } 'changed after packaging'
        New-TestImage $exe $machine
        if ($CompileInstaller) {
            $installer = Join-Path $PSScriptRoot 'Build-GitHubInstaller.ps1'
            $output = Join-Path $stage "installer-$arch"
            $null = & $installer -PackageDirectory $app -CliDirectory $cli -OutputDirectory $output -Version $version -Architecture $arch
            Get-ChildItem -LiteralPath $output -File | Copy-Item -Destination $assets
        }
    }
    $options = @(if ($CompileInstaller) { '--require-installers' })
    $validator = Join-Path $PSScriptRoot 'rust_release_assets.py'
    $result = python -B $validator local --version $version --asset-directory $assets --architectures @architectures --require-cli @options --output-directory (Join-Path $stage 'report')
    if ($LASTEXITCODE) { throw 'Python rejected the prepared archives.' }
    $expected = if ($CompileInstaller) { 14 } else { 10 }
    if (($result | ConvertFrom-Json).files -ne $expected) { throw 'Unexpected attachment count.' }
    Write-Output "CLI x64 + ARM64 OK, $expected verified attachments."
} finally {
    $resolved = (Get-Item -LiteralPath $stage -Force).FullName
    if ($resolved -ne [IO.Path]::Combine($root,$name) -or $name -notmatch '^cli-release-tests-[a-f0-9]{32}$' -or
        ([int](Get-Item -LiteralPath $stage -Force).Attributes -band 0x441400)) { throw 'Unexpected test path.' }
    Remove-Item -LiteralPath $stage -Recurse -Force
}
