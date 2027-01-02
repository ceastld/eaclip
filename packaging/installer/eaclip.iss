[Setup]
AppId={code:EaClipAppId}
AppName=EaClip
AppVersion={#ReleaseVersion}
VersionInfoVersion={#ReleaseVersion}.0
VersionInfoProductName=EaClip
UninstallDisplayName=EaClip
AppPublisher=EaClip
AppPublisherURL=https://github.com/ceastld/eaclip
DefaultDirName={code:DefaultProgramDirectory}
UsePreviousAppDir=yes
UsePreviousLanguage=no
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed={#TargetArchitecture}
ArchitecturesInstallIn64BitMode={#TargetArchitecture}
SetupIconFile=..\..\host\resources\fusion.ico
UninstallDisplayIcon={app}\cliphost-app.exe
RestartApplications=no
WizardStyle=modern

[Files]
Source: "{#PackageDirectory}\*"; DestDir: "{app}"; Flags: ignoreversion
#ifdef CliDirectory
Source: "{#CliDirectory}\eaclip-cli.exe"; DestDir: "{app}\cli"; Flags: ignoreversion
Source: "{#CliDirectory}\*.dll"; DestDir: "{app}\cli"; Flags: ignoreversion
Source: "{#CliDirectory}\build-info.json"; DestDir: "{app}\cli"; Flags: ignoreversion
#endif

[Icons]
#ifdef WorkspaceShortcut
Name: "{userprograms}\EaClip"; Filename: "{app}\cliphost-app.exe"; Parameters: "--workspace"; WorkingDir: "{app}"
#else
Name: "{userprograms}\EaClip"; Filename: "{app}\cliphost-app.exe"; WorkingDir: "{app}"
#endif

[Code]
const
  DefaultId = 'eaclip.ClipHostRust';
  FormerId = 'eaclip.Fusion';
  UninstallRoot = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\';

  StartupKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  StartupName = 'IntelliTools.ClipHost';

var
  FormerExe: String;
  BothInstalled: Boolean;

function DefaultProgramDirectory(Param: String): String;
var
  Previous: String;
begin
  Result := ExpandConstant('{localappdata}\Programs\EaClip');
  Previous := ExpandConstant('{localappdata}\Programs\ClipHostRust');
  if not FileExists(Result + '\cliphost-app.exe') and FileExists(Previous + '\cliphost-app.exe') then
    Result := Previous;
end;

function EaClipAppId(Param: String): String;
begin
  { 复用同一用户的卸载日志和安装位置。同时装过两版时只更新正式版。 }
  Result := DefaultId;
  if not RegKeyExists(HKCU, UninstallRoot + DefaultId + '_is1') and
      RegKeyExists(HKCU, UninstallRoot + FormerId + '_is1') then
    Result := FormerId;
end;

procedure UpdateExistingStartup;
var
  Existing, Updated: String;
begin
  if not BothInstalled then Exit;
  if not RegQueryStringValue(HKCU, StartupKey, StartupName, Existing) then Exit;
  { 只转移原程序写入的完整命令，禁用状态和自定义启动参数保持原样。 }
  if Existing <> '"' + FormerExe + '" --background' then Exit;
  Updated := '"' + ExpandConstant('{app}\cliphost-app.exe') + '" --background';
  if Existing <> Updated then
    if not RegWriteStringValue(HKCU, StartupKey, StartupName, Updated) then
      Log('Could not update the existing EaClip startup path.');
end;

function ShortcutTarget(LinkFile: String): String;
var
  Shell, Folder, Item, Link: Variant;
begin
  { WScript.Shell 会把当前 ANSI 代码页之外的快捷方式名转成问号。
    Shell.Application 以 Unicode 文件名读取实际的 .lnk，且无需保存或执行它。 }
  Result := '';
  Shell := CreateOleObject('Shell.Application');
  Folder := Shell.NameSpace(ExtractFileDir(LinkFile));
  Item := Folder.ParseName(ExtractFileName(LinkFile));
  if not Item.IsLink then Exit;
  Link := Item.GetLink;
  Result := Link.Path;
end;

procedure RemoveFormerShortcut;
var
  LinkFile, Target: String;
begin
  LinkFile := ExpandConstant('{userprograms}\EaClip 融合版.lnk');
  if not FileExists(LinkFile) then Exit;
  { 只清理指向旧安装记录的同名快捷方式。保留其他目标和无法验证的快捷方式。 }
  try
    Target := ShortcutTarget(LinkFile);
    if CompareText(Target, FormerExe) = 0 then
      if not DeleteFile(LinkFile) then Log('Could not remove the previous EaClip shortcut.');
  except
    Log('Could not verify the previous EaClip shortcut. ' + GetExceptionMessage);
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  FormerDir: String;
begin
  if CurStep = ssInstall then begin
    { 在写入新卸载记录前，保留本次升级所涉及的原安装路径。 }
    if not RegQueryStringValue(HKCU, UninstallRoot + FormerId + '_is1',
      'Inno Setup: App Path', FormerDir) then Exit;
    if FormerDir = '' then Exit;
    FormerExe := AddBackslash(FormerDir) + 'cliphost-app.exe';
    BothInstalled := RegKeyExists(HKCU, UninstallRoot + DefaultId + '_is1');
  end else if (CurStep = ssPostInstall) and (FormerExe <> '') then begin
    UpdateExistingStartup;
    RemoveFormerShortcut;
  end;
end;
