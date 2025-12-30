[Setup]
AppName=Sy-Lang
AppVersion=2.0.0
DefaultDirName={pf}\Sy-Lang
DefaultGroupName=Sy-Lang
UninstallDisplayIcon={app}\sy.exe
ChangesEnvironment=yes
Compression=lzma2
SolidCompression=yes
ArchitecturesInstallIn64BitMode=x64
PrivilegesRequired=admin
OutputBaseFilename=SyLangSetup
OutputDir=.

[Files]
Source: "..\target\release\sy.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\syc.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\syrt.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\stdlib\lib\*"; DestDir: "{app}\lib"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\runtime\*"; DestDir: "{app}\runtime"; Flags: ignoreversion recursesubdirs createallsubdirs skipifsourcedoesntexist

[Registry]
Root: HKLM; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\sy.exe"; ValueType: string; ValueName: ""; ValueData: "{app}\sy.exe"; Flags: uninsdeletekey
Root: HKLM; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\sy.exe"; ValueType: string; ValueName: "Path"; ValueData: "{app}"; Flags: uninsdeletevalue

Root: HKLM; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\syc.exe"; ValueType: string; ValueName: ""; ValueData: "{app}\syc.exe"; Flags: uninsdeletekey
Root: HKLM; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\syc.exe"; ValueType: string; ValueName: "Path"; ValueData: "{app}"; Flags: uninsdeletevalue

Root: HKLM; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\syrt.exe"; ValueType: string; ValueName: ""; ValueData: "{app}\syrt.exe"; Flags: uninsdeletekey
Root: HKLM; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\syrt.exe"; ValueType: string; ValueName: "Path"; ValueData: "{app}"; Flags: uninsdeletevalue

Root: HKCR; Subkey: ".sy"; ValueType: string; ValueName: ""; ValueData: "SyLang.Source"; Flags: uninsdeletevalue
Root: HKCR; Subkey: ".syv"; ValueType: string; ValueName: ""; ValueData: "SyLang.Source"; Flags: uninsdeletevalue
Root: HKCR; Subkey: ".sya"; ValueType: string; ValueName: ""; ValueData: "SyLang.Source"; Flags: uninsdeletevalue
Root: HKCR; Subkey: ".sys"; ValueType: string; ValueName: ""; ValueData: "SyLang.Source"; Flags: uninsdeletevalue

Root: HKCR; Subkey: "SyLang.Source"; ValueType: string; ValueName: ""; ValueData: "Sy Source File"; Flags: uninsdeletekey
Root: HKCR; Subkey: "SyLang.Source\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\sy.exe,0"; Flags: uninsdeletekey
Root: HKCR; Subkey: "SyLang.Source\shell\open\command"; ValueType: string; ValueName: ""; ValueData: '"{app}\sy.exe" open "%1"'; Flags: uninsdeletekey

Root: HKLM; Subkey: "SYSTEM\CurrentControlSet\Control\Session Manager\Environment"; ValueType: string; ValueName: "SY_LANG_HOME"; ValueData: "{app}"; Flags: uninsdeletevalue

[Code]
const
  EnvKey = 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment';
  HWND_BROADCAST = $FFFF;
  WM_SETTINGCHANGE = $001A;
  SMTO_ABORTIFHUNG = $0002;

function SendMessageTimeout(hWnd: Integer; Msg: Integer; wParam: Longint; lParam: string; fuFlags: Integer; uTimeout: Integer; var lpdwResult: Longint): Longint;
  external 'SendMessageTimeoutW@user32.dll stdcall';

procedure BroadcastEnvironmentChange();
var
  res: Longint;
begin
  SendMessageTimeout(HWND_BROADCAST, WM_SETTINGCHANGE, 0, 'Environment', SMTO_ABORTIFHUNG, 5000, res);
end;

function NormalizePathItem(const S: string): string;
begin
  Result := Uppercase(Trim(S));
  while (Length(Result) > 0) and ((Result[Length(Result)] = '\\') or (Result[Length(Result)] = '/')) do
    Delete(Result, Length(Result), 1);
end;

function PathContains(const PathValue: string; const Dir: string): Boolean;
var
  parts: TArrayOfString;
  i: Integer;
  want: string;
begin
  Result := False;
  want := NormalizePathItem(Dir);
  ExtractStrings([';'], [], PathValue, parts);
  for i := 0 to GetArrayLength(parts) - 1 do begin
    if NormalizePathItem(parts[i]) = want then begin
      Result := True;
      Exit;
    end;
  end;
end;

procedure AddAppDirToSystemPath();
var
  pathValue: string;
  appDir: string;
begin
  appDir := ExpandConstant('{app}');
  if not RegQueryStringValue(HKLM, EnvKey, 'Path', pathValue) then
    pathValue := '';
  if not PathContains(pathValue, appDir) then begin
    if (pathValue <> '') and (pathValue[Length(pathValue)] <> ';') then
      pathValue := pathValue + ';';
    pathValue := pathValue + appDir;
    RegWriteStringValue(HKLM, EnvKey, 'Path', pathValue);
    BroadcastEnvironmentChange();
  end;
end;

procedure RemoveAppDirFromSystemPath();
var
  pathValue: string;
  parts: TArrayOfString;
  i: Integer;
  appDir: string;
  outValue: string;
begin
  appDir := ExpandConstant('{app}');
  if not RegQueryStringValue(HKLM, EnvKey, 'Path', pathValue) then
    Exit;

  ExtractStrings([';'], [], pathValue, parts);
  outValue := '';
  for i := 0 to GetArrayLength(parts) - 1 do begin
    if NormalizePathItem(parts[i]) = NormalizePathItem(appDir) then
      Continue;
    if Trim(parts[i]) = '' then
      Continue;
    if outValue <> '' then
      outValue := outValue + ';';
    outValue := outValue + Trim(parts[i]);
  end;

  if outValue <> pathValue then begin
    RegWriteStringValue(HKLM, EnvKey, 'Path', outValue);
    BroadcastEnvironmentChange();
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then begin
    AddAppDirToSystemPath();
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then begin
    RemoveAppDirFromSystemPath();
  end;
end;
