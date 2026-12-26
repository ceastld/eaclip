#requires -Version 7.0
using namespace System.IO
using namespace System.IO.Compression
using namespace System.Text

# 只使用内存生成的文本占位，不构建或执行任何载荷。
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$export = Join-Path $PSScriptRoot 'Export-NextPackage.ps1'
$import = Join-Path $PSScriptRoot 'Import-PreparedPublication.ps1'
$version = '1.2.3.4'
$zipName = "ClipHostRust.$version.zip"

function Get-TestHash([byte[]]$Bytes) {
    $stream = [MemoryStream]::new($Bytes)
    try { (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash.ToLowerInvariant() }
    finally { $stream.Dispose() }
}

function New-TestPackage([string]$Arch, [string]$Case) {
    $arm = $Arch -ceq 'arm64'
    $package = if ($arm) { 'cea.cliphost.rust.arm64' } else { 'cea.cliphost.rust' }
    $target = if ($arm) { 'aarch64-pc-windows-msvc' } else { 'x86_64-pc-windows-msvc' }
    $minimum = if ($arm) { '0.31.14.1' } else { '0.31.7.0' }
    $dir = Join-Path $stage $package
    [void][Directory]::CreateDirectory($dir)
    $payload = [ordered]@{
        'cliphost-app.exe'=[Encoding]::UTF8.GetBytes("synthetic app $Arch")
        'vcruntime140.dll'=[Encoding]::UTF8.GetBytes("synthetic runtime $Arch")
    }
    if (!$arm) {
        $payload['onnxruntime.dll'] = [Encoding]::UTF8.GetBytes('synthetic OCR runtime')
        $payload['onnxruntime_providers_shared.dll'] = [Encoding]::UTF8.GetBytes('synthetic OCR provider')
    }
    $build = @{
        format='cliphost-build-v1'; version='1.2.3'; renderer='gpui'; target=$target; opt_level='3'
        native_acceptance='false'; embedded_frontend='false'; custom_protocol='false'
    }
    $info = @{
        product='ClipHost Rust'; packageName=$package; version=$version; architecture=$Arch; target=$target
        launcherVersion=$minimum; executable='cliphost-app.exe'; sha256=(Get-TestHash $payload['cliphost-app.exe'])
        renderer='gpui'; profile='release'; embeddedFrontend=$false; executableBuild=$build
        files=@(foreach ($name in $payload.Keys) {
            @{name=$name; sizeBytes=$payload[$name].Length; sha256=(Get-TestHash $payload[$name])}
        })
    }
    if (!$arm) {
        # 模拟随正式宿主清单保留的长许可文本，确保冻结校验仍接受该格式。
        $info['thirdPartyNotices'] = @{ 'THIRD-PARTY-ONNXRuntime.txt' = 'x' * 340000 }
    }
    $manifest = [ordered]@{
        packageName=$package; version=$version; release='1.2.3'; build=([version]$version).Revision; ClipHostRust=$version
        zipFileName=$zipName; launcherVersion=$minimum; CeaQuicker=$minimum
    }
    $side = [ordered]@{}
    foreach ($key in $manifest.Keys) { $side[$key] = $manifest[$key] }
    $side.token = 'never-export'
    switch ($Case) {
        'architecture' { $info.architecture = if ($arm) { 'x64' } else { 'arm64' } }
        'target' { $info.target = if ($arm) { 'x86_64-pc-windows-msvc' } else { 'aarch64-pc-windows-msvc' } }
        'binary-target' { $build.target = if ($arm) { 'x86_64-pc-windows-msvc' } else { 'aarch64-pc-windows-msvc' } }
        'host-version' { $side.ClipHostRust = '1.2.3.9' }
        'binary-version' { $build.version = '1.2.4' }
        'payload' { $payload['cliphost-app.exe'][0] = 0 }
        'extra-file' { $payload['other.txt'] = [byte[]]@(1) }
        'launcher' { $side.launcherVersion = $version }
        'zip-name' { $side.zipFileName = 'unrelated.zip' }
        'build-type' { $side.build = '4' }
        'release' { $side.release = '1.2.4' }
    }
    $payload['build-info.json'] = [Encoding]::UTF8.GetBytes(($info | ConvertTo-Json -Depth 5))
    $archive = [MemoryStream]::new()
    try {
        $zip = [ZipArchive]::new($archive, [ZipArchiveMode]::Create, $true)
        try {
            foreach ($name in $payload.Keys) {
                $file = $zip.CreateEntry($name).Open()
                try { $file.Write($payload[$name], 0, $payload[$name].Length) } finally { $file.Dispose() }
            }
        } finally { $zip.Dispose() }
        $bytes = $archive.ToArray()
    } finally { $archive.Dispose() }
    $text = $side | ConvertTo-Json
    if ($Case -eq 'duplicate') { $text = $text.Replace('{','{"Version":"1.2.3.4",') }
    $json = [Encoding]::UTF8.GetBytes($text)
    [File]::WriteAllBytes((Join-Path $dir $zipName), $bytes)
    [File]::WriteAllBytes((Join-Path $dir 'version.json'), $json)
    $uploads = @(
        @{remoteKey="$package/$zipName"; sha256=(Get-TestHash $bytes); localPath='missing-on-this-machine.zip'}
        @{remoteKey="$package/version.json"; sha256=(Get-TestHash $json); localPath='missing-on-this-machine.json'}
    )
    $row = @{packageName=$package;version=$version;uploads=$uploads}
    $receipt = @{publicationKind='host';version=$version;launcherVersion=$version;requiredLauncherVersion=$minimum;packages=@($row)}
    switch ($Case) {
        'receipt' { $receipt.publicationKind = 'launchers' }
        'wrong-version' { $row.version = '1.2.3.0' }
        'two-hosts' { $receipt.packages += $row }
        'floor' { $receipt.requiredLauncherVersion = '0.31.6.0' }
        'wrong-key' { $uploads[0].remoteKey = "$package/other.zip" }
        'zip-hash' { $uploads[0].sha256 = '0' * 64 }
        'json-hash' { $uploads[1].sha256 = '0' * 64 }
    }
    [File]::WriteAllText((Join-Path $stage 'publication.json'), ($receipt | ConvertTo-Json -Depth 6))
    return $manifest
}

function Test-PreparedImport([string]$Arch, [string]$RootDir) {
    # Same layout as actions/download-artifact in the distribution job.
    $version = '1.2.3.0'
    $zipName = "ClipHostRust.$version.zip"
    $other = if ($Arch -ceq 'x64') { 'arm64' } else { 'x64' }
    $invalid = @('misplaced','mixed','extra-launcher','receipt','architecture','target','binary-target',
        'binary-version','host-version','launcher','release','build-type','payload','duplicate','wrong-release')
    foreach ($case in (@('valid') + $invalid)) {
        $stage = Join-Path $RootDir "$case/.tmp/dependencies/rust-windows-dependency-$Arch"
        $receipt = Join-Path $stage 'publication.json'
        $backup = Join-Path $stage 'source-publication.json'
        $actualArch = if ($case -eq 'misplaced') { $other } else { $Arch }
        $manifest = New-TestPackage $actualArch $case
        $data = Get-Content -LiteralPath $receipt -Raw | ConvertFrom-Json -AsHashtable
        if ($case -eq 'mixed') {
            $null = New-TestPackage $other 'valid'
            $data.packages += (Get-Content -LiteralPath $receipt -Raw | ConvertFrom-Json -AsHashtable).packages
        }
        if ($case -eq 'extra-launcher') {
            $name = 'cea.clip.quicker.rust'
            $zip = "IntelliTools.$version.zip"
            $dir = Join-Path $stage $name
            [void][Directory]::CreateDirectory($dir)
            [File]::Copy((Join-Path $stage "$($manifest.packageName)/$zipName"), (Join-Path $dir $zip))
            $side = @{ packageName=$name; version=$version; zipFileName=$zip }
            [File]::WriteAllText((Join-Path $dir 'version.json'), ($side | ConvertTo-Json))
            $entries = @(foreach ($file in $zip,'version.json') {
                $hash = (Get-FileHash -LiteralPath (Join-Path $dir $file)).Hash.ToLowerInvariant()
                @{ remoteKey="$name/$file"; sha256=$hash }
            })
            $data.packages += @{ packageName=$name; version=$version; uploads=$entries }
        }
        foreach ($row in $data.packages) {
            $row.payloadDirectory = 'old-runner/payload'
            foreach ($entry in $row.uploads) { $entry.localPath = "old-runner/$($entry.remoteKey)" }
        }
        [File]::WriteAllText($receipt, ($data | ConvertTo-Json -Depth 6))
        $original = (Get-FileHash -LiteralPath $receipt).Hash
        $options = @{ PublicationDirectory=$stage; ExpectedVersion=$version; ExpectedArchitecture=$Arch }
        if ($case -eq 'wrong-release') { $options.ExpectedVersion = '1.2.4.0' }
        if ($case -in $invalid) {
            $failed = $false
            try { $null = & $import @options } catch { $failed = $true }
            if (!$failed -or (Get-FileHash -LiteralPath $receipt).Hash -cne $original -or
                [File]::Exists($backup) -or [Directory]::GetFiles($stage).Length -ne 1) {
                throw "错误依赖通过导入或写入了回执 $Arch $case"
            }
            if ($case -notin @('misplaced','mixed','extra-launcher')) { continue }
            # Version-only import remains generic. These complete packages were
            # accepted before the CI architecture pin was introduced.
            $options.Remove('ExpectedArchitecture')
        }
        $result = @(& $import @options)
        if ($result.Count -ne 1 -or $result[0] -cne $receipt -or
            (Get-FileHash -LiteralPath $backup).Hash -cne $original) {
            throw "导入返回值或原始回执异常 $Arch $case"
        }
        if ($case -eq 'valid') {
            $first = (Get-FileHash -LiteralPath $receipt).Hash
            $rejected = $false
            try { $null = & $import -PublicationDirectory $stage -ExpectedArchitecture $other }
            catch { $rejected = $true }
            if (!$rejected -or (Get-FileHash -LiteralPath $receipt).Hash -cne $first -or
                (Get-FileHash -LiteralPath $backup).Hash -cne $original) {
                throw "错架构重跑影响了已有回执 $Arch"
            }
            $null = & $import -PublicationDirectory $stage -ExpectedArchitecture $Arch
            $relocated = Get-Content -LiteralPath $receipt -Raw | ConvertFrom-Json -AsHashtable
            if ((Get-FileHash -LiteralPath $receipt).Hash -cne $first -or
                (Get-FileHash -LiteralPath $backup).Hash -cne $original -or
                $relocated.packages[0].uploads[0].localPath -cne (Join-Path $stage "$($manifest.packageName)/$zipName")) {
                throw "重跑改变了已验证的导入结果 $Arch"
            }
        }
    }
    Write-Output "冻结宿主 $Arch 导入、重跑和通用兼容通过，拒绝 $($invalid.Count) 组异常输入。"
}

function Test-PublishedPackage([string]$Arch, [string]$RootDir) {
    # CI 宿主使用 .0 构建号，冻结依赖和官方回执来自不同的 Actions 附件。
    $version = '1.2.3.0'
    $zipName = "ClipHostRust.$version.zip"
    $dir = "dependencies/rust-windows-dependency-$Arch"
    $stage = Join-Path $RootDir $dir
    $published = Join-Path $RootDir "distribution/$dir"
    [void][Directory]::CreateDirectory($published)
    $official = Join-Path $published 'quicker-upload.json'
    $manifest = New-TestPackage $Arch 'valid'
    $local = Join-Path $stage 'local.json'
    & $export -PublicationDirectory $stage -NextPackageOut $local
    $expectedHash = (Get-FileHash -LiteralPath $local -Algorithm SHA256).Hash
    $package = $manifest.packageName
    $hash = (Get-FileHash -LiteralPath (Join-Path $stage "$package/$zipName") -Algorithm SHA256).Hash.ToLowerInvariant()
    $invalid = @('missing','mirror','failed','partial','duplicate','wrong-version','wrong-row','wrong-package',
        'wrong-hash','wrong-build','wrong-arch')
    foreach ($case in (@('uploaded','already-present') + $invalid)) {
        $row = @{ packageName=$package; version=$manifest.release; status='uploaded'; sha256=$hash
            downloadUrl='https://example.invalid/private'; account='never-export' }
        $receipt = @{ version=$manifest.release; packages=@($row) }
        $dest = Join-Path $stage "next-$Arch-$case.json"
        $options = @{ OfficialReceipt=$official; ExpectedVersion=$manifest.version; ExpectedArchitecture=$Arch }
        switch ($case) {
            'already-present' { $row.status = 'already-present' }
            'missing' { $options.OfficialReceipt = Join-Path $stage 'absent.json' }
            'mirror' { $receipt = @{ version=$manifest.release; uploads=@($row) } }
            'failed' { $row.status = 'failed' }
            'partial' { $receipt.packages = @() }
            'duplicate' { $receipt.packages += $row }
            'wrong-version' { $receipt.version = '1.2.4' }
            'wrong-row' { $row.version = '1.2.4' }
            'wrong-package' { $row.packageName = 'cea.clip.quicker.rust' }
            'wrong-hash' { $row.sha256 = '0' * 64 }
            'wrong-build' { $options.ExpectedVersion = '1.2.3.4' }
            'wrong-arch' { $options.ExpectedArchitecture = if ($Arch -ceq 'x64') { 'arm64' } else { 'x64' } }
        }
        [File]::WriteAllText($official, ($receipt | ConvertTo-Json -Depth 4))
        $failed = $false
        try { & $export -PublicationDirectory $stage -NextPackageOut $dest @options }
        catch {
            if ($case -notin $invalid) { throw }
            $failed = $true
        }
        if ($case -in $invalid) {
            if (!$failed -or (Test-Path -LiteralPath $dest)) { throw "错误分发记录仍然导出 $Arch $case" }
        } elseif ($expectedHash -cne (Get-FileHash -LiteralPath $dest -Algorithm SHA256).Hash) {
            throw "官方记录不应改变导出字段 $Arch $case"
        }
    }
    Write-Output "Next $Arch 官方上传与复用通过，拒绝 $($invalid.Count) 组异常分发记录。"
}

$root = [Path]::GetFullPath((Join-Path $PSScriptRoot '../../.tmp'))
if ($root.StartsWith('\\') -or $root -match '[\\/](OneDrive[^\\/]*|Dropbox|iCloud[^\\/]*|Google Drive[^\\/]*)[\\/]') {
    throw '测试需要本地普通目录。'
}
for ($p = [DirectoryInfo]::new($root); $null -ne $p; $p = $p.Parent) {
    if ($p.Exists -and ([int]$p.Attributes -band 0x441400)) { throw '测试目录不能是链接或云端占位。' }
}
$stage = Join-Path $root ('next-package-tests-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $stage | Out-Null
try {
    foreach ($arch in 'x64','arm64') {
        $expected = New-TestPackage $arch 'valid'
        $dest = Join-Path $stage "依赖 $arch.json"
        $receipt = Join-Path $stage 'publication.json'
        $original = (Get-FileHash -LiteralPath $receipt).Hash
        & $export -PublicationDirectory $stage -NextPackageOut $dest
        $bytes = [File]::ReadAllBytes($dest)
        $text = [UTF8Encoding]::new($false, $true).GetString($bytes)
        $actual = ConvertFrom-Json -AsHashtable -InputObject $text
        if ($actual.Count -ne 1 -or $actual.clip -isnot [array] -or $actual.clip.Count -ne 1 -or
            $actual.clip[0].Count -ne $expected.Count -or $actual.clip[0].build -is [string] -or
            (Get-FileHash -LiteralPath $receipt).Hash -ne $original) { throw "导出结果或原回执不符 $arch" }
        foreach ($key in $expected.Keys) {
            if ($actual.clip[0].Keys -cnotcontains $key -or $actual.clip[0][$key] -cne $expected[$key]) {
                throw "导出字段不符 $arch $key"
            }
        }
        Test-PreparedImport $arch $stage
        Test-PublishedPackage $arch $stage
        try { & $export -PublicationDirectory $stage -NextPackageOut $dest; throw '覆盖了已有文件。' }
        catch [IOException] { }
        if ((Get-TestHash $bytes) -cne (Get-FileHash -LiteralPath $dest).Hash.ToLowerInvariant()) { throw '已有文件内容已变。' }
    }
    $invalid = @('receipt','wrong-version','two-hosts','floor','wrong-key','zip-hash','json-hash','architecture',
        'binary-version','payload','extra-file','launcher','zip-name','build-type','release','duplicate')
    foreach ($case in $invalid) {
        $null = New-TestPackage 'x64' $case
        $dest = Join-Path $stage 'invalid.json'
        $failed = $false
        try { & $export -PublicationDirectory $stage -NextPackageOut $dest } catch { $failed = $true }
        if (!$failed -or (Test-Path -LiteralPath $dest)) { throw "错误清单仍然导出 $case" }
    }
    Write-Output "Next 清单 x64 与 ARM64 导出成功，拒绝覆盖及 $($invalid.Count) 组异常数据。"
} finally {
    $dir = Get-Item -LiteralPath $stage -Force
    if ($dir.Parent.FullName -ne $root -or $dir.Name -notmatch '^next-package-tests-[a-f0-9]{32}$' -or
        [int]$dir.Attributes -band 0x441400) { throw '测试目录异常。' }
    Remove-Item -LiteralPath $dir.FullName -Recurse -Force
}
