#requires -Version 7.0
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Installer,
    [Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+$')][string]$Version,
    [Parameter(Mandatory)][string]$PackageDirectory,
    [Parameter(Mandatory)][string]$CliDirectory
)

# 只在一次性托管 Windows runner 试装。已有注册项、目录、快捷方式或进程均停止测试。
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (!$IsWindows -or $env:GITHUB_ACTIONS -cne 'true' -or $env:RUNNER_ENVIRONMENT -cne 'github-hosted' -or
    $env:RUNNER_ARCH -cne 'X64' -or !$env:RUNNER_TEMP) { throw 'Requires a disposable GitHub-hosted Windows x64 runner.' }

$official = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\eaclip.ClipHostRust_is1'
$former = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\eaclip.Fusion_is1'
$startupKey = 'Software\Microsoft\Windows\CurrentVersion\Run'
$startupName = 'IntelliTools.ClipHost'
function Get-TestStartup {
    [Microsoft.Win32.Registry]::GetValue("HKEY_CURRENT_USER\$startupKey", $startupName, $null)
}
if ($null -ne (Get-TestStartup)) { throw 'Existing EaClip startup registration.' }
$menu = [Environment]::GetFolderPath('Programs')
$link = Join-Path $menu 'EaClip.lnk'
$oldLink = Join-Path $menu 'EaClip 融合版.lnk'
$default = Join-Path $env:LOCALAPPDATA 'Programs\EaClip'
$legacy = Join-Path $env:LOCALAPPDATA 'Programs\ClipHostRust'
foreach ($path in @($official, $former, $default, $legacy, $link, $oldLink)) {
    if (Test-Path -LiteralPath $path) { throw "Existing installation or shortcut at $path" }
}
if (Get-Process -Name cliphost-app -ErrorAction SilentlyContinue) { throw 'EaClip already running.' }

$Installer = (Get-Item -LiteralPath $Installer).FullName
$sum = [IO.Path]::ChangeExtension($Installer, 'sha256')
$digest = (Get-FileHash -LiteralPath $Installer).Hash.ToLowerInvariant()
if ((Get-Content -LiteralPath $sum -Raw).Trim() -cne "$digest  $([IO.Path]::GetFileName($Installer))") {
    throw 'Installer digest mismatch.'
}
$stage = Join-Path $env:RUNNER_TEMP ('eaclip-upgrade-' + [guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $stage
$currentDir = Join-Path $stage 'Custom EaClip'
$formerDir = Join-Path $stage 'Older EaClip'
$shell = New-Object -ComObject WScript.Shell
$shellApp = New-Object -ComObject Shell.Application

function Get-FormerShortcutTarget {
    $item = $shellApp.NameSpace($menu).ParseName([IO.Path]::GetFileName($oldLink))
    if (!$item -or !$item.IsLink) { throw 'The previous shortcut is missing or invalid.' }
    $item.GetLink.Path
}

function Set-FormerShortcutFixture([string]$Target, [bool]$Overwrite) {
    # WScript.Shell 在英文系统中会把中文名转换成问号。用 ASCII 临时名生成，
    # 再由 Unicode 文件 API 写入测试目录中的旧名称，并从最终名称核对目标。
    $source = Join-Path $stage 'shortcut-fixture.lnk'
    $fixture = $shell.CreateShortcut($source)
    $fixture.TargetPath = $Target
    $fixture.Save()
    [IO.File]::Copy($source, $oldLink, $Overwrite)
    if ((Get-FormerShortcutTarget) -ine $Target) { throw 'Unexpected target in shortcut fixture.' }
}

$compiler = Get-Command ISCC.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty Source
if (!$compiler) { $compiler = Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe' }

function Invoke-SetupProcess([string]$File) {
    $process = Start-Process -FilePath $File -ArgumentList '/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART' -WindowStyle Hidden -PassThru
    if (!$process.WaitForExit(120000) -or $process.ExitCode -ne 0) { throw "Installer failed or timed out at $File" }
}

function Install-PreviousVersion([string]$Id, [string]$Name, [string]$Directory, [string]$StartupArgs = '') {
    # 用真实 Inno 卸载日志构造历史安装，避免手写注册值掩盖 AppId 或位数不匹配。
    $script = Join-Path $stage "$Id.iss"
    Set-Content -LiteralPath (Join-Path $stage 'marker.txt') -Value $Id
    @"
[Setup]
AppId=$Id
AppName=$Name
AppVersion=0.1.0
DefaultDirName=$Directory
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
[Files]
Source: "marker.txt"; DestDir: "{app}"; DestName: "cliphost-app.exe"; Flags: ignoreversion
[Icons]
Name: "{userprograms}\$Name"; Filename: "{app}\cliphost-app.exe"; WorkingDir: "{app}"
"@ | Set-Content -LiteralPath $script -Encoding utf8BOM
    if ($StartupArgs) {
        @"
[Registry]
Root: HKCU; Subkey: "$startupKey"; ValueType: string; ValueName: "$startupName"; ValueData: """{app}\cliphost-app.exe"" $StartupArgs"; Flags: uninsdeletevalue
"@ | Add-Content -LiteralPath $script -Encoding utf8BOM
    }
    $stem = 'previous-' + $Id.Replace('.', '-')
    & $compiler /Qp "/O$stage" "/F$stem" $script
    if ($LASTEXITCODE) { throw "Fixture compilation failed for $Id" }
    Invoke-SetupProcess (Join-Path $stage "$stem.exe")
}

function Assert-Installation([string]$Key, [string]$Directory) {
    Invoke-SetupProcess $Installer
    $info = Get-ItemProperty -LiteralPath $Key
    if ($info.DisplayName -cne 'EaClip' -or $info.DisplayVersion -cne $Version -or
        $info.'Inno Setup: App Path' -ine $Directory) { throw "Unexpected installation at $Key" }
    $shortcut = $shell.CreateShortcut($link)
    if ($shortcut.TargetPath -ine (Join-Path $Directory 'cliphost-app.exe') -or $shortcut.Arguments -cne '--workspace') {
        throw 'Wrong EaClip shortcut target or arguments.'
    }
    foreach ($file in @('cliphost-app.exe', 'build-info.json', 'cli\eaclip-cli.exe', 'cli\build-info.json')) {
        $source = if ($file.StartsWith('cli\')) { Join-Path $CliDirectory (Split-Path $file -Leaf) } else { Join-Path $PackageDirectory $file }
        if ((Get-FileHash -LiteralPath $source).Hash -cne (Get-FileHash -LiteralPath (Join-Path $Directory $file)).Hash) {
            throw "Installed payload mismatch for $file"
        }
    }
    if (@(Get-ChildItem -LiteralPath $Directory -File -Force -Filter 'unins*.dat').Count -ne 1) { throw 'Expected a single uninstall log.' }
    if (Get-Process -Name cliphost-app -ErrorAction SilentlyContinue) { throw 'Silent installation launched the app.' }
}

function Uninstall-TestCopy([string]$Directory, [string]$Key) {
    if ($Directory -notin @($default, $legacy, $currentDir, $formerDir) -or
        (Get-ItemProperty -LiteralPath $Key).'Inno Setup: App Path' -ine $Directory) { throw 'Unexpected uninstall target.' }
    Invoke-SetupProcess (Join-Path $Directory 'unins000.exe')
    if ((Test-Path -LiteralPath $Key) -or (Test-Path -LiteralPath (Join-Path $Directory 'cliphost-app.exe'))) {
        throw 'Uninstall left the application or its registration behind.'
    }
}

Assert-Installation $official $default
if ($null -ne (Get-TestStartup)) { throw 'New install enabled startup.' }
Uninstall-TestCopy $default $official
Install-PreviousVersion 'eaclip.ClipHostRust' 'EaClip' $legacy
Assert-Installation $official $legacy
if (Test-Path -LiteralPath (Join-Path $default 'cliphost-app.exe')) { throw 'Upgrade created a second installation.' }
Uninstall-TestCopy $legacy $official
Install-PreviousVersion 'eaclip.ClipHostRust' 'EaClip' $currentDir
Assert-Installation $official $currentDir

$oldExe = Join-Path $formerDir 'cliphost-app.exe'
$oldCommand = '"' + $oldExe + '" --background'
$newCommand = '"' + (Join-Path $currentDir 'cliphost-app.exe') + '" --background'

Install-PreviousVersion 'eaclip.Fusion' 'EaClip 融合版' $formerDir
Assert-Installation $official $currentDir
if ($null -ne (Get-TestStartup)) { throw 'Upgrade enabled startup without an existing command.' }

Install-PreviousVersion 'eaclip.Fusion' 'EaClip 融合版' $formerDir '--background --custom'
if ((Get-TestStartup) -cne "$oldCommand --custom") { throw 'Custom command fixture missing.' }
Assert-Installation $official $currentDir
if ((Get-TestStartup) -cne "$oldCommand --custom") { throw 'Custom startup command changed.' }

Install-PreviousVersion 'eaclip.Fusion' 'EaClip 融合版' $formerDir '--background'
if ((Get-TestStartup) -cne $oldCommand) { throw 'Original startup command fixture missing.' }
$oldDigest = (Get-FileHash -LiteralPath $oldExe).Hash
if (!(Test-Path -LiteralPath $oldLink)) { throw 'Previous shortcut fixture missing.' }
if ((Get-FormerShortcutTarget) -ine $oldExe) { throw 'Previous shortcut fixture points to the wrong executable.' }
Assert-Installation $official $currentDir
if ((Get-TestStartup) -cne $newCommand) { throw 'Existing startup did not follow the upgraded installation.' }
if ((Get-FileHash -LiteralPath $oldExe).Hash -cne $oldDigest) { throw 'The previous executable changed during the official upgrade.' }
if ((Get-ItemProperty -LiteralPath $former).DisplayVersion -cne '0.1.0') { throw 'The previous installation registration changed.' }
if (Test-Path -LiteralPath $oldLink) { throw "Stale shortcut after the official upgrade. Target $(Get-FormerShortcutTarget)" }
Uninstall-TestCopy $currentDir $official

# 同名链接指向其他文件时必须保留。再次升级时验证本软件自己的旧入口会被清理。
$unrelated = Join-Path $stage 'marker.txt'
Set-FormerShortcutFixture $unrelated $false
Assert-Installation $former $formerDir
if ((Get-FormerShortcutTarget) -ine $unrelated) { throw 'Unrelated shortcut changed.' }
Set-FormerShortcutFixture $oldExe $true
Assert-Installation $former $formerDir
if ((Test-Path -LiteralPath $oldLink) -or (Test-Path -LiteralPath $official) -or (Test-Path -LiteralPath (Join-Path $default 'cliphost-app.exe'))) {
    throw 'Upgrade created a duplicate installation or left a stale shortcut.'
}
Uninstall-TestCopy $formerDir $former
if ($null -ne (Get-TestStartup)) { throw 'Fixture startup command was not removed on uninstall.' }
Write-Output 'EaClip x64 clean install, both upgrade paths, coexistence, startup settings, shortcut ownership and silent uninstall passed.'
