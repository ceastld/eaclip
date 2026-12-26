# 由正式便携包、验包和 Quicker 依赖共用。所有资料均来自同一次构建的本地库。
function Get-ClipHostCaptureNoticeSources {
    $repo = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../..'))
    $engine = Join-Path $repo 'host/crates/rustshot'
    return [ordered]@{
        'THIRD_PARTY_NOTICES.md' = Join-Path $repo 'THIRD_PARTY_NOTICES.md'
        'LICENSE-RaiShot.txt' = Join-Path $engine 'LICENSE'
        'THIRD_PARTY_NOTICES-RaiShot.md' = Join-Path $engine 'THIRD_PARTY_NOTICES.md'
        'LICENSE-OmniTrigger.txt' = Join-Path $engine 'vendor/omnitrigger/LICENSE'
        'LICENSE-GPUI-APACHE.txt' = Join-Path $repo 'host/vendor/gpui/LICENSE-APACHE'
    }
}

function Get-ClipHostCaptureNoticeNames {
    (Get-ClipHostCaptureNoticeSources).Keys
    'LICENSE-ONNXRuntime.txt'
    'THIRD-PARTY-ONNXRuntime.txt'
}

function Assert-ClipHostCaptureArtifact([object[]]$Records) {
    $library = @($Records | Where-Object {
        $_.reason -ceq 'compiler-artifact' -and $_.target.name -ceq 'rustshot' -and $_.target.kind -ccontains 'lib'
    })
    $engine = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../crates/rustshot'))
    $manifest = Join-Path $engine 'Cargo.toml'
    $uri = [uri]::new($engine).AbsoluteUri
    $version = [regex]::Match([IO.File]::ReadAllText($manifest), '(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"').Groups[1].Value
    if (!$version -or $library.Count -ne 1 -or
        $library[0].features -cnotcontains 'embedded-host' -or $library[0].features -ccontains 'smoke-tests' -or
        $library[0].package_id -notin @("path+$uri#$version", "path+$uri#rustshot@$version") -or
        [IO.Path]::GetFullPath($library[0].manifest_path) -ine $manifest) {
        throw '必须链接当前工作区的截图引擎并关闭验收入口。'
    }
}

function Get-ClipHostCaptureRuntime {
    $source = Join-Path $PSScriptRoot '../crates/rustshot/dependencies/ppocr-cpu.json'
    $spec = Get-Content -LiteralPath $source -Raw | ConvertFrom-Json
    $required = @('onnxruntime.dll', 'onnxruntime_providers_shared.dll', 'LICENSE-ONNXRuntime.txt', 'THIRD-PARTY-ONNXRuntime.txt')
    if ($spec.platform -cne 'windows-x86_64' -or
        $spec.runtime.archive.upstream_url -cnotlike 'https://github.com/microsoft/onnxruntime/releases/download/*' -or
        (Compare-Object -ReferenceObject $required -DifferenceObject @($spec.runtime.files.name) -CaseSensitive)) {
        throw 'OCR 运行库来源、架构或许可证文件集合发生变化，请复核清单。'
    }
    return $spec.runtime
}

function Assert-ClipHostCaptureFile([string]$Path, [long]$Bytes, [string]$Sha256) {
    if ((Get-Item -LiteralPath $Path).Length -ne $Bytes -or
        (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash -ine $Sha256) {
        throw "文件大小或摘要不符：$Path"
    }
}

function Add-ClipHostCapturePayload([string]$Directory) {
    $repo = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../..'))
    $commit = & git -C $repo rev-parse --verify HEAD
    if ($LASTEXITCODE -ne 0 -or $commit -cnotmatch '^[0-9a-f]{40}$' -or
        ($env:GITHUB_ACTIONS -eq 'true' -and $env:GITHUB_SHA -cne $commit)) {
        throw '无法核实截图引擎与宿主使用同一份源码。'
    }
    foreach ($name in @('vcruntime140.dll', 'vcruntime140_1.dll', 'msvcp140.dll', 'msvcp140_1.dll')) {
        $signature = Get-AuthenticodeSignature -LiteralPath (Join-Path $Directory $name)
        if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation(,|$)') {
            throw "VC 运行库签名无效：$name"
        }
    }
    $runtime = Get-ClipHostCaptureRuntime
    $archive = $runtime.archive
    $download = Join-Path $Directory ("onnxruntime-$([guid]::NewGuid().ToString('N')).zip")
    try {
        Invoke-WebRequest -Uri $archive.upstream_url -OutFile $download -TimeoutSec 180 -MaximumRetryCount 2
        Assert-ClipHostCaptureFile $download $archive.upstream_bytes $archive.upstream_sha256
        $zip = [IO.Compression.ZipFile]::OpenRead($download)
        try {
            foreach ($file in $runtime.files) {
                $entry = $zip.GetEntry($file.member)
                if (!$entry -or $entry.Length -ne $file.bytes) { throw "OCR 文件异常：$($file.member)" }
                $destination = Join-Path $Directory $file.name
                [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $destination, $false)
                Assert-ClipHostCaptureFile $destination $file.bytes $file.sha256
                if ($file.name -like '*.dll' -and (Read-ClipHostPortableExecutable -Path $destination).architecture -cne 'x64') {
                    throw "OCR 运行库架构错误：$($file.name)"
                }
            }
        } finally { $zip.Dispose() }
    } finally {
        if (Test-Path -LiteralPath $download) { Remove-Item -LiteralPath $download -Force }
    }
    foreach ($notice in (Get-ClipHostCaptureNoticeSources).GetEnumerator()) {
        Copy-Item -LiteralPath $notice.Value -Destination (Join-Path $Directory $notice.Key)
    }
    return [ordered]@{ sourceCommit=$commit; raiShotCommit=$commit; ocrRuntime=$runtime.directory }
}

function Assert-ClipHostCapturePayload([string]$Directory, $Info) {
    $runtime = Get-ClipHostCaptureRuntime
    if ($Info.architecture -cne 'x64' -or $Info.ocrRuntime -cne $runtime.directory -or
        $Info.sourceCommit -cnotmatch '^[0-9a-f]{40}$' -or $Info.raiShotCommit -cne $Info.sourceCommit) {
        throw '截图引擎版本或 OCR 运行库不匹配。'
    }
    foreach ($name in @('onnxruntime.dll', 'onnxruntime_providers_shared.dll') + @(Get-ClipHostCaptureNoticeNames)) {
        if ($Info.files.name -cnotcontains $name) { throw "缺少截图组件或许可：$name" }
    }
    foreach ($file in $runtime.files) {
        Assert-ClipHostCaptureFile (Join-Path $Directory $file.name) $file.bytes $file.sha256
    }
}
