#requires -Version 7.0
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$BuildLog,
    [Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+$')][string]$Version,
    [Parameter(Mandatory)][ValidatePattern('^[a-f0-9]{40}$')][string]$Commit,
    [Parameter(Mandatory)][string]$OutputDirectory
)

# 只消费 Cargo 本次编译的产物。复用宿主的 PE、优化参数及 VC 运行库校验，
# 另建融合版清单和文件名，确保独立版更新器不会选到这些附件。
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
. (Join-Path $PSScriptRoot 'Read-PortableExecutable.ps1')
. (Join-Path $PSScriptRoot 'New-ZipArchive.ps1')

function Assert-PinnedFile([string]$Path, [long]$Bytes, [string]$Sha256) {
    if ((Get-Item -LiteralPath $Path).Length -ne $Bytes -or
        (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash -ine $Sha256) {
        throw "文件大小或摘要不符：$Path"
    }
}

function Add-FusionOcrRuntime([string]$Manifest, [string]$ArchivePath, [string]$Destination) {
    $runtime = (Get-Content -LiteralPath $Manifest -Raw | ConvertFrom-Json).runtime
    $archive = $runtime.archive
    if ($archive.upstream_url -cnotlike 'https://github.com/microsoft/onnxruntime/releases/download/*') {
        throw '需要 ONNX Runtime 官方上游地址。'
    }
    Invoke-WebRequest -Uri $archive.upstream_url -OutFile $ArchivePath -TimeoutSec 180 -MaximumRetryCount 2
    Assert-PinnedFile $ArchivePath $archive.upstream_bytes $archive.upstream_sha256
    $required = @('onnxruntime.dll', 'onnxruntime_providers_shared.dll', 'LICENSE-ONNXRuntime.txt', 'THIRD-PARTY-ONNXRuntime.txt')
    if (Compare-Object -ReferenceObject $required -DifferenceObject @($runtime.files.name) -CaseSensitive) {
        throw 'OCR 运行库与许可证文件集合发生变化，请复核清单。'
    }
    $zip = [IO.Compression.ZipFile]::OpenRead($ArchivePath)
    try {
        foreach ($file in $runtime.files) {
            $entry = $zip.GetEntry($file.member)
            if (!$entry -or $entry.Length -ne $file.bytes) { throw "OCR 文件异常：$($file.member)" }
            $dest = Join-Path $Destination $file.name
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $dest, $false)
            Assert-PinnedFile $dest $file.bytes $file.sha256
        }
    } finally { $zip.Dispose() }
    return $runtime.directory
}

$root = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../..'))
$out = [IO.Path]::GetFullPath($OutputDirectory)
$stage = Join-Path $out 'stage'
$assets = Join-Path $out 'assets'
$stem = "eaclip-fusion-$Version-windows-x64"
if (Test-Path -LiteralPath $out) { throw "输出目录已经存在：$out" }
New-Item -ItemType Directory -Path $assets | Out-Null

# 从实际链接的依赖取清单和许可，避免依赖升级与分发材料脱节。
$artifacts = @(Get-Content -LiteralPath $BuildLog | ForEach-Object { $_ | ConvertFrom-Json } |
    Where-Object { $_.reason -eq 'compiler-artifact' })
$app = @($artifacts | Where-Object { $_.target.name -ceq 'cliphost-gpui' -and $_.executable })
$shot = @($artifacts | Where-Object { $_.target.name -ceq 'rustshot' -and $_.target.kind -contains 'lib' })
if ($app.Count -ne 1 -or $app[0].features -cnotcontains 'fusion' -or $shot.Count -ne 1 -or
    $shot[0].features -cnotcontains 'embedded-host' -or $shot[0].features -ccontains 'smoke-tests' -or
    $shot[0].package_id -cnotmatch '^git\+https://github\.com/ceastld/raishot\?rev=([a-f0-9]{40})#') {
    throw '缺少启用 fusion 的主程序或固定版本的 RaiShot 库。'
}
$revision = $Matches[1]
$shotRoot = Split-Path -LiteralPath $shot[0].manifest_path
& (Join-Path $PSScriptRoot 'Package-Standalone.ps1') -BuildLog $BuildLog -OutputDirectory $stage -Renderer Gpui -Target x86_64-pc-windows-msvc
$exe = Join-Path $stage 'cliphost-app.exe'
& (Join-Path $PSScriptRoot 'Test-GpuiExecutableIdentity.ps1') -ExecutablePath $exe
$infoPath = Join-Path $stage 'build-info.json'
$info = Get-Content -LiteralPath $infoPath -Raw | ConvertFrom-Json -AsHashtable
if ($info.version -cne "$Version.0" -or $info.executableBuild.opt_level -cne 's') {
    throw '融合版 EXE 的版本或编译配置有误。'
}
foreach ($name in @('vcruntime140.dll', 'vcruntime140_1.dll', 'msvcp140.dll', 'msvcp140_1.dll')) {
    $signature = Get-AuthenticodeSignature -LiteralPath (Join-Path $stage $name)
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation(,|$)') {
        throw "VC 运行库签名无效：$name"
    }
}

$info.product = 'EaClip Fusion'
$info.profile = 'fusion'
$info.sourceCommit = $Commit
$info.raiShotCommit = $revision
$info.Remove('packageName')
$info.Remove('launcherVersion')
$info.ocrRuntime = Add-FusionOcrRuntime (Join-Path $shotRoot 'dependencies/ppocr-cpu.json') (Join-Path $out 'ort.zip') $stage
Copy-Item -LiteralPath (Join-Path $root 'THIRD_PARTY_NOTICES.md') -Destination $stage
Copy-Item -LiteralPath (Join-Path $shotRoot 'LICENSE') -Destination (Join-Path $stage 'LICENSE-RaiShot.txt')
Copy-Item -LiteralPath (Join-Path $shotRoot 'THIRD_PARTY_NOTICES.md') -Destination (Join-Path $stage 'THIRD_PARTY_NOTICES-RaiShot.md')
Copy-Item -LiteralPath (Join-Path $shotRoot 'vendor/omnitrigger/LICENSE') -Destination (Join-Path $stage 'LICENSE-OmniTrigger.txt')
Copy-Item -LiteralPath (Join-Path $root 'host/vendor/gpui/LICENSE-APACHE') -Destination (Join-Path $stage 'LICENSE-GPUI-APACHE.txt')
@"
EaClip 融合版 $Version · Windows x64

请先退出独立版 EaClip，再启动 cliphost-app.exe。两个版本共用剪贴板数据和单实例。
点剪贴板底部齿轮或运行 cliphost-app.exe --workspace 打开工作台。
从左侧打开图库、贴图管理、图片工具和快捷动作，在「快捷键与唤起 → 截图与录屏」中配置触发方式。
沿用 RaiShot 图库和偏好，独立版热键不会自动启用。建议先退出独立版 RaiShot。
请保留整个文件夹。已包含 VC++ 和 ONNX Runtime，OCR 模型首次使用时按需下载。

版本与问题反馈 https://github.com/ceastld/eaclip
源码 $Commit
"@ | Set-Content -LiteralPath (Join-Path $stage 'README.txt') -Encoding utf8BOM

$info.files = @(Get-ChildItem -LiteralPath $stage -File | Sort-Object Name | ForEach-Object {
    if ($_.Name -in @('build-info.json', 'SHA256SUMS.txt')) { return }
    if ($_.Extension -in @('.dll', '.exe') -and (Read-ClipHostPortableExecutable -Path $_.FullName).architecture -cne 'x64') {
        throw "PE 架构错误：$($_.Name)"
    }
    [ordered]@{ name=$_.Name; sha256=(Get-FileHash -LiteralPath $_.FullName).Hash.ToLowerInvariant(); sizeBytes=$_.Length }
})
$info.files | ForEach-Object { "$($_.sha256)  $($_.name)" } |
    Set-Content -LiteralPath (Join-Path $stage 'SHA256SUMS.txt') -Encoding utf8NoBOM
$info | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $infoPath -Encoding utf8NoBOM
$manifest = Join-Path $assets "$stem.build-info.json"
Copy-Item -LiteralPath $infoPath -Destination $manifest
$portable = Join-Path $assets "$stem.zip"
New-ClipHostZipArchive -SourceDirectory $stage -ArchivePath $portable -RootDirectory 'EaClipFusion'

# 安装器只读回已经封存的便携包。
$extract = Join-Path $out 'extracted'
[IO.Compression.ZipFile]::ExtractToDirectory($portable, $extract)
$package = Join-Path $extract 'EaClipFusion'
foreach ($item in Get-ChildItem -LiteralPath $stage -File) {
    Assert-PinnedFile (Join-Path $package $item.Name) $item.Length (Get-FileHash -LiteralPath $item.FullName).Hash
}
$compiler = Get-Command ISCC.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty Source
if (!$compiler) { $compiler = Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6/ISCC.exe' }
$messages = Join-Path $shotRoot 'installer/ChineseSimplified.isl'
& $compiler /Qp "/O$assets" "/F$stem-setup" "/DReleaseVersion=$Version" "/DPackageDirectory=$package" "/DChineseMessages=$messages" (Join-Path $root 'packaging/installer/eaclip-fusion.iss')
if ($LASTEXITCODE -ne 0) { throw '融合版安装包编译失败。' }
$installer = Join-Path $assets "$stem-setup.exe"
@($portable, $manifest, $installer) | ForEach-Object {
    '{0}  {1}' -f (Get-FileHash -LiteralPath $_).Hash.ToLowerInvariant(), [IO.Path]::GetFileName($_)
} | Set-Content -LiteralPath (Join-Path $assets "$stem.SHA256SUMS.txt") -Encoding utf8NoBOM

Get-Item -LiteralPath $exe, $portable, $installer | Select-Object Name, Length
