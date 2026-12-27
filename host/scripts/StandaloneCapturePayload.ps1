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

# The standalone and Quicker distributions both retain complete license text
# without introducing new root filenames that older updaters reject.
function Get-ClipHostCaptureNotices {
    $notices = [ordered]@{}
    foreach ($notice in (Get-ClipHostCaptureNoticeSources).GetEnumerator()) {
        $text = [IO.File]::ReadAllText($notice.Value, [Text.UTF8Encoding]::new($false, $true))
        if ([string]::IsNullOrWhiteSpace($text)) { throw "Empty capture notice: $($notice.Key)" }
        $notices.Add($notice.Key, $text)
    }
    return $notices
}

function Get-ClipHostCaptureNoticeText($Notices) {
    $sections = foreach ($notice in $Notices.GetEnumerator()) {
        "===== $($notice.Key) =====" + [Environment]::NewLine + $notice.Value
    }
    return ($sections -join ([Environment]::NewLine + [Environment]::NewLine))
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
    # ONNX Runtime and models are obtained by the existing verified OCR cache
    # when recognition first needs them. Keep only source identity and licenses
    # for the statically linked capture components in the application package.
    return [ordered]@{
        sourceCommit=$commit; raiShotCommit=$commit
        ocrRuntime=$runtime.directory; ocrRuntimeDistribution='on-demand'
        thirdPartyNotices=(Get-ClipHostCaptureNotices)
    }
}

function Assert-ClipHostCapturePayload([string]$Directory, $Info) {
    $runtime = Get-ClipHostCaptureRuntime
    if ($Info.architecture -cne 'x64' -or $Info.ocrRuntime -cne $runtime.directory -or
        $Info.sourceCommit -cnotmatch '^[0-9a-f]{40}$' -or $Info.raiShotCommit -cne $Info.sourceCommit) {
        throw '截图引擎版本或 OCR 运行库不匹配。'
    }
    if ($Info.ContainsKey('ocrRuntimeDistribution')) {
        if ($Info.ocrRuntimeDistribution -cne 'on-demand') { throw 'Unknown OCR runtime distribution.' }
        # Do not accidentally warm the runtime cache by putting these files
        # beside the host; licenses for ONNX accompany its verified download.
        foreach ($name in @('onnxruntime.dll', 'onnxruntime_providers_shared.dll') + @(Get-ClipHostCaptureNoticeNames)) {
            if ($Info.files.name -icontains $name -or (Test-Path -LiteralPath (Join-Path $Directory $name))) {
                throw "Unexpected bundled OCR runtime or separate notice: $name"
            }
        }
        $expected = Get-ClipHostCaptureNotices
        $actual = $Info.thirdPartyNotices
        if (!$actual -or $actual.Count -ne $expected.Count) { throw 'Incomplete capture notices.' }
        foreach ($notice in $expected.GetEnumerator()) {
            if (!$actual.Contains($notice.Key) -or $actual[$notice.Key] -cne $notice.Value) {
                throw "Capture notice differs from source: $($notice.Key)"
            }
        }
        $readme = [IO.File]::ReadAllText((Join-Path $Directory 'README.txt'), [Text.UTF8Encoding]::new($false, $true))
        if (!$readme.Contains((Get-ClipHostCaptureNoticeText $expected), [StringComparison]::Ordinal)) {
            throw 'README must contain the complete capture notices.'
        }
        return
    }

    # Previously published bundled packages retain their original validation.
    foreach ($name in @('onnxruntime.dll', 'onnxruntime_providers_shared.dll') + @(Get-ClipHostCaptureNoticeNames)) {
        if ($Info.files.name -cnotcontains $name) { throw "缺少截图组件或许可：$name" }
    }
    foreach ($file in $runtime.files) {
        Assert-ClipHostCaptureFile (Join-Path $Directory $file.name) $file.bytes $file.sha256
    }
}
