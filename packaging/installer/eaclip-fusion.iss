; 融合版与独立版共享用户数据，安装目录、卸载项及开始菜单快捷方式各自独立。
[Setup]
AppId=eaclip.Fusion
AppName=EaClip 融合版
AppVersion={#ReleaseVersion}
AppPublisher=EaClip
AppPublisherURL=https://github.com/ceastld/eaclip
AppSupportURL=https://github.com/ceastld/eaclip/issues
VersionInfoVersion={#ReleaseVersion}.0
VersionInfoProductName=EaClip Fusion
DefaultDirName={localappdata}\Programs\EaClipFusion
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.18362
SetupIconFile=..\..\host\resources\fusion.ico
UninstallDisplayIcon={app}\cliphost-app.exe
CloseApplications=yes
RestartApplications=no
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes

[Languages]
Name: "zh"; MessagesFile: "{#ChineseMessages}"
Name: "en"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
zh.Launch=启动 EaClip 融合版（请先退出正在运行的独立版）
en.Launch=Start EaClip Fusion (quit standalone EaClip first)

[Files]
Source: "{#PackageDirectory}\*"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\EaClip 融合版"; Filename: "{app}\cliphost-app.exe"; Parameters: "--workspace"; WorkingDir: "{app}"

[Run]
Filename: "{app}\cliphost-app.exe"; Description: "{cm:Launch}"; Parameters: "--workspace"; WorkingDir: "{app}"; Flags: nowait postinstall skipifsilent
