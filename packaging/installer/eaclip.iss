[Setup]
AppId=eaclip.ClipHostRust
AppName=eaclip
AppVersion={#ReleaseVersion}
AppPublisher=eaclip
AppPublisherURL=https://github.com/ceastld/eaclip
DefaultDirName={localappdata}\Programs\ClipHostRust
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed={#TargetArchitecture}
ArchitecturesInstallIn64BitMode={#TargetArchitecture}
SetupIconFile=..\..\host\resources\icon.ico
UninstallDisplayIcon={app}\cliphost-app.exe
RestartApplications=no
WizardStyle=modern

[Files]
Source: "{#PackageDirectory}\*"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\eaclip"; Filename: "{app}\cliphost-app.exe"; WorkingDir: "{app}"
