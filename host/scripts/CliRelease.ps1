# 便携更新和启动器依赖沿用原目录布局。CLI 使用独立目录和独立的发布附件。
. (Join-Path $PSScriptRoot 'Read-PortableExecutable.ps1')
. (Join-Path $PSScriptRoot 'New-ZipArchive.ps1')

function Get-ClipHostCliReleaseInfo {
    param(
        [Parameter(Mandatory)][string]$Directory,
        [Parameter(Mandatory)]$HostInfo,
        [switch]$WithManifest
    )
    $root = Get-Item -LiteralPath $Directory -Force -ErrorAction Stop
    if (!$root.PSIsContainer -or ([int]$root.Attributes -band 0x441400)) { throw 'Expected a local CLI directory.' }
    $cli = 'eaclip-cli.exe'
    if ($HostInfo.product -cne 'ClipHost Rust' -or $HostInfo.version -cnotmatch '^(\d+\.\d+\.\d+)\.0$' -or
        $HostInfo.files.name -icontains $cli) { throw 'Expected a separate CLI and a matching standalone manifest.' }
    $release = $Matches[1]
    $expected = @{}
    foreach ($file in $HostInfo.files) {
        # 命令行客户端只与宿主共享 VC 运行库，OCR 由桌面宿主处理。
        if ($file.name -notlike '*.dll' -or
            $file.name -in @('onnxruntime.dll', 'onnxruntime_providers_shared.dll')) { continue }
        if ($file.name -notmatch '^[a-z0-9_.-]+\.dll$' -or $expected.ContainsKey($file.name)) {
            throw 'Invalid or duplicate runtime in the standalone manifest.'
        }
        $expected[$file.name] = $file
    }
    if (!$expected.ContainsKey('vcruntime140.dll')) { throw 'Missing CLI runtime.' }
    $names = @($cli) + @($expected.Keys)
    $infoFile = Join-Path $root.FullName 'build-info.json'
    if ($WithManifest) { $names += 'build-info.json' }
    $actual = @(Get-ChildItem -LiteralPath $root.FullName -Force)
    if ($actual.Count -ne $names.Count) { throw 'Unexpected CLI file count.' }
    foreach ($item in $actual) {
        if ($item.PSIsContainer -or ([int]$item.Attributes -band 0x441400) -or $names -cnotcontains $item.Name) {
            throw 'Unexpected CLI package entry.'
        }
    }
    $files = @(foreach ($item in ($actual | Sort-Object Name)) {
        if ($item.Name -ceq 'build-info.json') { continue }
        $image = Read-ClipHostPortableExecutable -Path $item.FullName
        if ($image.architecture -cne $HostInfo.architecture -or $image.target -cne $HostInfo.target) {
            throw "CLI architecture mismatch: $($item.Name)"
        }
        $hash = (Get-FileHash -LiteralPath $item.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
        $dll = $expected[$item.Name]
        if ($dll -and ($item.Length -ne $dll.sizeBytes -or $hash -cne $dll.sha256)) {
            throw "CLI runtime differs from the host: $($item.Name)"
        }
        [ordered]@{name=$item.Name; sizeBytes=$item.Length; sha256=$hash}
    })
    $json = [ordered]@{
        product='eaclip-cli'; version=$release; architecture=$HostInfo.architecture; target=$HostInfo.target
        executable=$cli; files=$files
    } | ConvertTo-Json -Depth 5
    if ($WithManifest -and [IO.File]::ReadAllText($infoFile) -cne $json) {
        throw 'The CLI payload changed after packaging.'
    }
    return $json
}

function New-ClipHostCliRelease {
    param(
        [Parameter(Mandatory)][string]$Directory,
        [Parameter(Mandatory)]$HostInfo,
        [Parameter(Mandatory)][string]$AssetDirectory
    )
    $json = Get-ClipHostCliReleaseInfo -Directory $Directory -HostInfo $HostInfo
    $info = $json | ConvertFrom-Json
    $stem = "eaclip-$($info.version)-windows-$($info.architecture)-cli"
    $archive = Join-Path $AssetDirectory "$stem.zip"
    $checksum = Join-Path $AssetDirectory "$stem.sha256"
    if ((Test-Path -LiteralPath $archive) -or (Test-Path -LiteralPath $checksum)) { throw 'CLI asset already exists.' }
    $json | Out-File -LiteralPath (Join-Path $Directory 'build-info.json') -NoNewline -Encoding utf8NoBOM -NoClobber
    New-ClipHostZipArchive -SourceDirectory $Directory -ArchivePath $archive -RootDirectory 'eaclip-cli'
    $digest = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant()
    "$digest  $stem.zip" | Out-File -LiteralPath $checksum -Encoding utf8NoBOM -NoClobber
    return $archive
}
