; The installer of a release (story Q-01). packaging/package.ps1 calls it with:
;   Version      as in Cargo.toml
;   FileVersion  the same without a suffix such as -rc.1
;   Source       the folder that also becomes the portable zip
;
; It installs for one user, without administrator rights: the app must be able to
; replace itself (docs/UPDATES.md).

[Setup]
; Never change it: Windows recognises the installed app by it.
AppId={{8E0B6C0B-5D0B-4C39-9F0C-6B1B7E9A52D4}
AppName=Scanner
AppVersion={#Version}
AppVerName=Scanner {#Version}
AppPublisher=ucero0
AppPublisherURL=https://github.com/ucero0/scanner-app
VersionInfoVersion={#FileVersion}
PrivilegesRequired=lowest
DefaultDirName={userpf}\Scanner
DisableDirPage=no
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.22000
WizardStyle=modern
Compression=lzma2
SolidCompression=yes
; Windows must not end the app during a scan. IsRunning below asks the user instead.
CloseApplications=no

[Files]
Source: "{#Source}\scanner-app.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\README.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\THIRD-PARTY-LICENSES.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\licences\*"; DestDir: "{app}\licences"; Flags: ignoreversion recursesubdirs

[Dirs]
Name: "{code:WorkFolder}\scans"; Flags: uninsneveruninstall

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Icons]
Name: "{userprograms}\Scanner"; Filename: "{app}\scanner-app.exe"
Name: "{userdesktop}\Scanner"; Filename: "{app}\scanner-app.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\scanner-app.exe"; Description: "{cm:LaunchProgram,Scanner}"; Flags: nowait postinstall skipifsilent

; What the app's own updates leave behind. Never the work folder.
[UninstallDelete]
Type: files; Name: "{app}\work-folder.txt"
Type: files; Name: "{app}\scanner-app.exe.old"
Type: filesandordirs; Name: "{app}\.scanner-update"
Type: filesandordirs; Name: "{app}\licences"

[Code]
const
  InUse = 'Scanner is running. Close it first, then try again.';

var
  WorkPage: TInputDirWizardPage;

{ Recordings are far too large for OneDrive, which often holds the documents. }
function DefaultWorkFolder: String;
begin
  Result := ExpandConstant('{userdocs}');
  if Pos('onedrive', Lowercase(Result)) > 0 then
    Result := GetEnv('USERPROFILE');
  Result := AddBackslash(Result) + 'Scanner';
end;

procedure InitializeWizard;
begin
  WorkPage := CreateInputDirPage(wpSelectDir, 'Work Folder',
    'Where should your scans be saved?',
    'Scans, projects, recordings and logs are saved here. They stay if you uninstall the app. ' +
    'Recordings can be very large, so avoid folders that are synchronised, such as OneDrive.',
    False, 'Scanner');
  WorkPage.Add('');
  { /WORKFOLDER=... chooses it without a window. Otherwise the last choice is kept. }
  WorkPage.Values[0] := ExpandConstant('{param:WORKFOLDER}');
  if WorkPage.Values[0] = '' then
    WorkPage.Values[0] := GetPreviousData('WorkFolder', DefaultWorkFolder);
end;

function WorkFolder(Param: String): String;
begin
  Result := RemoveBackslashUnlessRoot(WorkPage.Values[0]);
end;

procedure RegisterPreviousData(PreviousDataKey: Integer);
begin
  SetPreviousData(PreviousDataKey, 'WorkFolder', WorkFolder(''));
end;

{ Windows doesn't let anybody write to a running program. }
function IsRunning: Boolean;
var
  Stream: TFileStream;
begin
  Result := False;
  if FileExists(ExpandConstant('{app}\scanner-app.exe')) then
  try
    Stream := TFileStream.Create(ExpandConstant('{app}\scanner-app.exe'), fmOpenReadWrite or fmShareDenyNone);
    Stream.Free;
  except
    Result := True;
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  if IsRunning then
    Result := InUse;
end;

{ The app reads this file, see crates/engine/src/library.rs. }
procedure CurStepChanged(CurStep: TSetupStep);
var
  Lines: TArrayOfString;
begin
  if CurStep = ssPostInstall then
  begin
    SetArrayLength(Lines, 1);
    Lines[0] := WorkFolder('');
    if not SaveStringsToUTF8FileWithoutBOM(ExpandConstant('{app}\work-folder.txt'), Lines, False) then
      RaiseException('The work folder could not be stored. Install the app again.');
  end;
end;

function InitializeUninstall: Boolean;
begin
  Result := not IsRunning;
  if not Result then
    SuppressibleMsgBox(InUse, mbError, MB_OK, IDOK);
end;
