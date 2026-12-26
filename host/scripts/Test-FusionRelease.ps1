#requires -Version 7.0
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$AssetDirectory,
    [Parameter(Mandatory)][ValidatePattern('^[a-f0-9]{40}$')][string]$Commit
)

# 只在临时 Windows runner 静默安装。先核对下载附件和 Defender 扫描，
# 再用独立目录验证安装器确实部署了 ZIP 中的同一套文件。
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:FUSION_RUNNER -ne 'github-hosted') {
    throw '融合版安装验证只在 GitHub 托管的临时运行器执行。'
}
$assets = [IO.Path]::GetFullPath($AssetDirectory)
$out = Join-Path $env:RUNNER_TEMP "fusion-test-$Commit"
$files = @(Get-ChildItem -LiteralPath $assets -File)
$sums = @($files | Where-Object Name -CLike 'eaclip-fusion-*-windows-x64.SHA256SUMS.txt')
if ($files.Count -ne 4 -or $sums.Count -ne 1 -or
    $sums[0].Name -cnotmatch '^eaclip-fusion-(\d+\.\d+\.\d+)-windows-x64\.SHA256SUMS\.txt$') {
    throw '融合版附件集合不完整。'
}
$version = $Matches[1]
$stem = "eaclip-fusion-$version-windows-x64"
$portable = Join-Path $assets "$stem.zip"
$installer = Join-Path $assets "$stem-setup.exe"
$manifest = Join-Path $assets "$stem.build-info.json"
$expected = @($portable, $manifest, $installer) | ForEach-Object {
    '{0}  {1}' -f (Get-FileHash -LiteralPath $_).Hash.ToLowerInvariant(), [IO.Path]::GetFileName($_)
}
if (Compare-Object $expected (Get-Content -LiteralPath $sums[0].FullName) -CaseSensitive) {
    throw '融合版发行附件校验失败。'
}
$info = Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json
if ($info.sourceCommit -cne $Commit -or $info.version -cne "$version.0" -or
    $info.product -cne 'EaClip Fusion' -or $info.profile -cne 'fusion' -or $info.architecture -cne 'x64') {
    throw '融合版清单与运行目标不匹配。'
}
& (Join-Path $PSScriptRoot 'Test-ReleaseAntivirus.ps1') -Path @($portable, $installer) -OutputDirectory .tmp/ci/antivirus

function Invoke-FusionCheck([string]$Exe, [string[]]$Arguments, [int]$Timeout = 30) {
    $process = Start-Process -FilePath $Exe -ArgumentList $Arguments -WindowStyle Hidden -PassThru
    if (!$process.WaitForExit($Timeout * 1000)) {
        $process.Kill($true)
        throw "进程超时：$Exe $Arguments"
    }
    if ($process.ExitCode -ne 0) { throw "退出码 $($process.ExitCode)：$Exe $Arguments" }
}

function Test-FusionPayload([string]$Directory) {
    foreach ($file in $info.files) {
        $item = Get-Item -LiteralPath (Join-Path $Directory $file.name)
        if ($item.Length -ne $file.sizeBytes -or (Get-FileHash -LiteralPath $item.FullName).Hash -ine $file.sha256) {
            throw "文件与清单不一致：$($file.name)"
        }
    }
    if ((Get-FileHash -LiteralPath (Join-Path $Directory 'build-info.json')).Hash -cne (Get-FileHash -LiteralPath $manifest).Hash) {
        throw '程序目录中的清单与外部清单不符。'
    }
    Invoke-FusionCheck (Join-Path $Directory 'cliphost-app.exe') @('--fusion-check')
}

New-Item -ItemType Directory -Path $out | Out-Null
[IO.Compression.ZipFile]::ExtractToDirectory($portable, $out)
$package = Join-Path $out 'EaClipFusion'
Test-FusionPayload $package
$report = Join-Path $out 'fixture.json'
Invoke-FusionCheck (Join-Path $package 'cliphost-app.exe') @('--fixture', '--inspect', '--report', ('"' + $report + '"'))
$fixture = Get-Content -LiteralPath $report -Raw | ConvertFrom-Json
if ($fixture.mode -cne 'fixture' -or $fixture.productionHostStarted -ne $false -or $fixture.fixtureCount -lt 1) {
    throw '未通过独立的剪贴板样例检查。'
}
$installed = Join-Path $out 'Installed Fusion'
Invoke-FusionCheck $installer @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', ('/DIR="' + $installed + '"')) 120
Test-FusionPayload $installed
Get-Item -LiteralPath (Join-Path $installed 'cliphost-app.exe'), $portable, $installer | Format-Table Name, Length
Write-Host '便携版、安装版的文件摘要与融合入口检查通过。'
