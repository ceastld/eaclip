#requires -Version 7.0
using namespace System.IO
using namespace System.IO.Compression
using namespace System.Text.Json

[CmdletBinding(DefaultParameterSetName='Local')]
param(
    [Parameter(Mandatory)][string]$PublicationDirectory,
    [Parameter(Mandatory,ParameterSetName='Local')]
    [Parameter(Mandatory,ParameterSetName='Published')][string]$NextPackageOut,
    [Parameter(Mandatory,ParameterSetName='Validate')][switch]$ValidateOnly,
    [Parameter(Mandatory,ParameterSetName='Published')][string]$OfficialReceipt,
    [Parameter(ParameterSetName='Validate')]
    [Parameter(Mandatory,ParameterSetName='Published')][ValidateNotNullOrEmpty()][string]$ExpectedVersion,
    [Parameter(Mandatory,ParameterSetName='Validate')]
    [Parameter(Mandatory,ParameterSetName='Published')][ValidateSet('x64','arm64')][string]$ExpectedArchitecture
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Get-NextLocalPath([string]$Path, [switch]$NewFile) {
    $full = [Path]::GetFullPath($Path, (Get-Location).ProviderPath)
    $part = [Path]::GetPathRoot($full)
    if ($part.StartsWith('\\') -or ($IsWindows -and ([DriveInfo]::new($part).DriveType -ne 'Fixed' -or
        $full.Substring($part.Length).Contains(':')))) { throw '请指定本机磁盘路径。' }
    foreach ($name in $full.Substring($part.Length).Split([Path]::DirectorySeparatorChar)) {
        if (!$name) { continue }
        if ($name -match '^(OneDrive.*|Dropbox|iCloud.*|Google Drive.*)$' -or
            $name -match '^(CON|PRN|AUX|NUL|COM\d|LPT\d)(\.|$)|[. ]$') { throw '请避开云盘和特殊文件名。' }
        $part = [Path]::Combine($part, $name)
        if ($NewFile -and $part -ceq $full) { break }
        if ([int][File]::GetAttributes($part) -band 0x441400) { throw '不能使用链接或云端占位文件。' }
    }
    return $full
}

# 只读选定的字段，拒绝重复键、大小写歧义和字符串形式的数字。
function Get-NextFields([JsonElement]$Object) {
    $fields = [hashtable]::new([StringComparer]::Ordinal)
    $seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    foreach ($pair in $Object.EnumerateObject()) {
        if (!$seen.Add($pair.Name)) { throw '清单字段重复。' }
        $fields[$pair.Name] = $pair.Value
    }
    return $fields
}

function Read-NextFields([Stream]$Stream, [long]$Length) {
    if ($Length -lt 1 -or $Length -gt 1MB) { throw '清单大小无效。' }
    $reader = [BinaryReader]::new($Stream, [Text.Encoding]::UTF8, $true)
    try { $bytes = $reader.ReadBytes($Length + 1) } finally { $reader.Dispose() }
    if ($bytes.Length -ne $Length) { throw '清单长度不匹配。' }
    $text = [Text.UTF8Encoding]::new($false, $true).GetString($bytes).TrimStart([char]0xfeff)
    $json = [JsonDocument]::Parse($text)
    try { return Get-NextFields ($json.RootElement.Clone()) } finally { $json.Dispose() }
}

function Get-NextVersion([string]$Value) {
    if ($Value -cnotmatch '^(0|[1-9][0-9]*)(\.(0|[1-9][0-9]*)){3}\z' -or ([version]$Value).ToString() -cne $Value) {
        throw '需要规范的四段版本号。'
    }
    return [version]$Value
}

function Assert-NextHash([Stream]$Stream, [string]$Expected) {
    if ($Expected -cnotmatch '^[0-9a-f]{64}\z' -or
        (Get-FileHash -InputStream $Stream -Algorithm SHA256).Hash -ine $Expected) {
        throw '依赖内容与 SHA-256 不一致。'
    }
}

# 发布工作流每个架构只分发一个宿主。官方回执记录三段发行号，
# 用 ZIP 摘要将其绑定到四段构建号和本次冻结的实际内容。
function Assert-NextOfficial([string]$Path, [hashtable]$Manifest, [string]$Hash) {
    $stream = [File]::OpenRead((Get-NextLocalPath $Path))
    try { $official = Read-NextFields $stream $stream.Length } finally { $stream.Dispose() }
    if ($official.version.GetString() -cne $Manifest.release -or $official.packages.GetArrayLength() -ne 1) {
        throw '需要当前发行版的单架构官方宿主回执。'
    }
    $row = Get-NextFields ($official.packages[0])
    if ($row.packageName.GetString() -cne $Manifest.packageName -or $row.version.GetString() -cne $Manifest.release -or
        $row.status.GetString() -cnotin @('uploaded','already-present') -or $row.sha256.GetString() -cne $Hash) {
        throw '官方回执与已验证的宿主包不符。'
    }
}

function Assert-NextArchive([Stream]$Stream, [hashtable]$Manifest, [string]$Arch, [string]$Target) {
    $zip = [ZipArchive]::new($Stream, [ZipArchiveMode]::Read, $true)
    try {
        $entry = $zip.GetEntry('build-info.json')
        if (!$entry -or $zip.Entries.Count -gt 65) { throw '缺少宿主清单或 ZIP 条目过多。' }
        foreach ($member in $zip.Entries) {
            if (($member.ExternalAttributes -band 0x410) -or
                (($member.ExternalAttributes -shr 16) -band 0xf000) -notin @(0,0x8000)) {
                throw '依赖 ZIP 只能包含普通文件。'
            }
        }
        $file = $entry.Open()
        try { $info = Read-NextFields $file $entry.Length } finally { $file.Dispose() }
        $identity = @{
            product='ClipHost Rust'; profile='release'; renderer='gpui'; executable='cliphost-app.exe'
            architecture=$Arch; target=$Target; packageName=$Manifest.packageName
            version=$Manifest.version; launcherVersion=$Manifest.launcherVersion
        }
        foreach ($key in $identity.Keys) {
            if ($info[$key].GetString() -cne $identity[$key]) { throw "ZIP 宿主信息不匹配 $key" }
        }
        if ($info.embeddedFrontend.GetBoolean() -or ($info.ContainsKey('localDeployment') -and
            $info.localDeployment.GetBoolean())) { throw '需要正式的 GPUI 宿主依赖。' }
        $build = Get-NextFields $info.executableBuild
        $values = @{}
        foreach ($key in 'format','native_acceptance','opt_level','renderer','embedded_frontend','custom_protocol') {
            $values[$key] = $build[$key].GetString()
        }
        Assert-ClipHostStandaloneBuildInfo -BuildInfo $values -Renderer Gpui
        if ($build.version.GetString() -cne $Manifest.release -or $build.target.GetString() -cne $Target) {
            throw '宿主构建版本或架构不匹配。'
        }
        $seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
        $total = 0L
        foreach ($record in $info.files.EnumerateArray()) {
            $row = Get-NextFields $record
            $name = $row.name.GetString()
            $item = $zip.GetEntry($name)
            if (!$seen.Add($name) -or !$item -or ($name -cnotin @('cliphost-app.exe','eaclip-cli.exe') -and
                $name -notmatch '^[a-z0-9_][a-z0-9._-]*\.dll\z') -or $item.Length -lt 1 -or
                $item.Length -ne $row.sizeBytes.GetInt64()) { throw 'ZIP 文件名或大小与宿主清单不匹配。' }
            $total += $item.Length
            if ($total -gt 1GB) { throw 'ZIP 展开后过大。' }
            $hash = $row.sha256.GetString()
            if ($name -ceq 'cliphost-app.exe' -and $hash -cne $info.sha256.GetString()) { throw '主程序摘要不匹配。' }
            $file = $item.Open()
            try { Assert-NextHash $file $hash } finally { $file.Dispose() }
        }
        if (!$seen.Contains('cliphost-app.exe') -or !$seen.Contains('vcruntime140.dll') -or
            $seen.Count + 1 -ne $zip.Entries.Count) { throw 'ZIP 缺少必要文件或含未登记文件。' }
    } finally { $zip.Dispose() }
}

. (Get-NextLocalPath (Join-Path $PSScriptRoot 'Assert-StandaloneBuildInfo.ps1'))
$base = Get-NextLocalPath $PublicationDirectory
if ($PSCmdlet.ParameterSetName -ne 'Validate') { $out = Get-NextLocalPath $NextPackageOut -NewFile }
$receiptFile = [File]::OpenRead((Get-NextLocalPath (Join-Path $base 'publication.json')))
$versionFile = $zipFile = $null
try {
    $receipt = Read-NextFields $receiptFile $receiptFile.Length
    if ($receipt.publicationKind.GetString() -cne 'host') { throw '需要宿主依赖的发布记录。' }
    $version = Get-NextVersion $receipt.version.GetString()
    $launcher = Get-NextVersion $receipt.launcherVersion.GetString()
    $required = if ($receipt.ContainsKey('requiredLauncherVersion')) {
        Get-NextVersion $receipt.requiredLauncherVersion.GetString()
    } else { $launcher }
    $seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    $hosts = @(foreach ($record in $receipt.packages.EnumerateArray()) {
        $row = Get-NextFields $record
        $name = $row.packageName.GetString()
        if (!$seen.Add($name) -or $row.version.GetString() -cne $version.ToString()) { throw '依赖包重复或版本不一致。' }
        if ($name -cin @('cea.cliphost.rust','cea.cliphost.rust.arm64')) { $row }
        elseif ($name -cnotin @('cea.clip.quicker.rust','cea.clip.quicker.rust.net10')) { throw '发布记录中含未知依赖。' }
    })
    if ($hosts.Count -ne 1) {
        throw '请为每个架构单独指定一个同版本宿主依赖目录。'
    }
    $package = $hosts[0].packageName.GetString()
    $arm = $package -ceq 'cea.cliphost.rust.arm64'
    $arch = if ($arm) { 'arm64' } else { 'x64' }
    $target = if ($arm) { 'aarch64-pc-windows-msvc' } else { 'x86_64-pc-windows-msvc' }
    if ($PSCmdlet.ParameterSetName -ne 'Local' -and
        ($seen.Count -ne 1 -or $arch -cne $ExpectedArchitecture -or
         ($ExpectedVersion -and $version.ToString() -cne $ExpectedVersion))) {
        throw '冻结宿主与本次分发的版本或架构不符。'
    }
    $compat = Get-Content -LiteralPath (Get-NextLocalPath (Join-Path $PSScriptRoot '../launcher-compatibility.json')) -Raw | ConvertFrom-Json
    $floor = if ($arm) { $compat.arm64RequiredLauncherVersion } else { $compat.requiredLauncherVersion }
    if ($required -lt (Get-NextVersion $floor) -or $required -gt $launcher) { throw '启动器版本不符合兼容要求。' }

    # 只根据已核对的包名和版本拼接本机路径，不使用发布机记录的 localPath。
    $zipName = "ClipHostRust.$version.zip"
    $hashes = [hashtable]::new([StringComparer]::Ordinal)
    foreach ($upload in $hosts[0].uploads.EnumerateArray()) {
        $fields = Get-NextFields $upload
        $key = $fields.remoteKey.GetString()
        if ($key -cnotin @("$package/$zipName","$package/version.json") -or $hashes.ContainsKey($key)) {
            throw '宿主依赖的远端对象键无效或重复。'
        }
        $hashes[$key] = $fields.sha256.GetString()
    }
    if ($hashes.Count -ne 2) { throw '发布记录必须同时包含 ZIP 和版本清单的摘要。' }
    $dir = Join-Path $base $package
    $versionFile = [File]::OpenRead((Get-NextLocalPath (Join-Path $dir 'version.json')))
    Assert-NextHash $versionFile $hashes["$package/version.json"]
    $versionFile.Position = 0
    $declared = Read-NextFields $versionFile $versionFile.Length
    $manifest = [ordered]@{
        packageName=$package; version=$version.ToString(); release=$version.ToString(3); build=$version.Revision
        ClipHostRust=$version.ToString(); zipFileName=$zipName; launcherVersion=$required.ToString(); CeaQuicker=$required.ToString()
    }
    foreach ($key in $manifest.Keys) {
        $value = if ($key -ceq 'build') { $declared[$key].GetInt32() } else { $declared[$key].GetString() }
        if ($value -cne $manifest[$key]) { throw "version.json 与发布记录不匹配 $key" }
    }
    $zipFile = [File]::OpenRead((Get-NextLocalPath (Join-Path $dir $zipName)))
    Assert-NextHash $zipFile $hashes["$package/$zipName"]
    $zipFile.Position = 0
    Assert-NextArchive $zipFile $manifest $arch $target
    # Pre-distribution checks share the local verifier, without writing a file or contacting a service.
    if ($PSCmdlet.ParameterSetName -eq 'Validate') { return }
    if ($PSCmdlet.ParameterSetName -eq 'Published') {
        Assert-NextOfficial $OfficialReceipt $manifest $hashes["$package/$zipName"]
    }

    $json = ConvertTo-Json -InputObject @{ clip=@($manifest) } -Depth 4
    $bytes = [Text.Encoding]::UTF8.GetBytes($json + [Environment]::NewLine)
    $file = [File]::Open($out, [FileMode]::CreateNew, [FileAccess]::Write, [FileShare]::None)
    try { $file.Write($bytes, 0, $bytes.Length) } finally { $file.Dispose() }
} finally {
    if ($zipFile) { $zipFile.Dispose() }
    if ($versionFile) { $versionFile.Dispose() }
    $receiptFile.Dispose()
}
