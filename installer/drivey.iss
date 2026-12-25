; Inno Setup script for the Drivey screen saver on Windows.
;
; Build:  iscc /DAppVersion=0.1.0 installer\drivey.iss
; Expects dist\Drivey.scr to exist (scripts\build-windows-scr.ps1).

#ifndef AppVersion
  #define AppVersion "0.0.0-dev"
#endif

#define AppName "Drivey"
#define AppScr "Drivey.scr"
#define AppPublisher "kay-dutch"

[Setup]
; Never change this GUID: it is how Windows recognises an upgrade as the
; same product rather than a second copy beside the first.
AppId={{D61312B2-B724-41B1-B6BD-3DE303CC87FD}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} screen saver {#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL=https://github.com/kay-dutch/drivey-scr
AppSupportURL=https://github.com/kay-dutch/drivey-scr/issues
VersionInfoVersion={#AppVersion}

; Per user by default, into %LocalAppData%\Programs: no administrator
; rights and no UAC prompt. Windows runs whatever SCRNSAVE.EXE points at,
; but its screen saver list shows only the savers in System32 and the one
; selected now, so a per-user Drivey drops out of the list once another
; saver is picked; the Start menu's "Use Drivey as screen saver" brings it
; back. Installed for all users (the dialog's choice, with a UAC prompt),
; Drivey.scr also goes into System32 and stays in the list.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog

DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
UsePreviousAppDir=yes
DisableProgramGroupPage=yes
; No licence page: the GPL places conditions on redistributing the code,
; none on installing the program. The LICENSE file goes in beside it.
OutputDir=..\dist
OutputBaseFilename=Drivey-Setup-{#AppVersion}
UninstallDisplayName={#AppName} screen saver
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern

ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "activate"; Description: "Make {#AppName} the active screen saver"

[Files]
Source: "..\dist\{#AppScr}"; DestDir: "{app}"; Flags: ignoreversion
; 64-bit install mode, so {sys} is the real System32, not SysWOW64 (which
; the screen saver list does not read).
Source: "..\dist\{#AppScr}"; DestDir: "{sys}"; Flags: ignoreversion; Check: IsAdminInstallMode
Source: "..\README.md";      DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE";        DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#AppName} settings";            Filename: "{app}\{#AppScr}"; Parameters: "/c"
Name: "{group}\Run {#AppName} now";             Filename: "{app}\{#AppScr}"; Parameters: "/s"
; What the file's right-click Install does (HKCR\scrfile\shell\install,
; the path unquoted as there): select it and open the settings.
Name: "{group}\Use {#AppName} as screen saver";  Filename: "{sys}\rundll32.exe"; Parameters: "desk.cpl,InstallScreenSaver {code:ScrPath}"
Name: "{group}\Screen saver settings (Windows)"; Filename: "{sys}\control.exe"; Parameters: "desk.cpl,,1"

[Registry]
; The screen saver Windows runs, when the task is ticked. The time-out
; is only set when there is none yet (Windows defaults it to 15 minutes
; with the value absent, but some systems have it at 0 = never).
Root: HKCU; Subkey: "Control Panel\Desktop"; ValueType: string; ValueName: "SCRNSAVE.EXE";      ValueData: "{code:ScrPath}";  Tasks: activate
Root: HKCU; Subkey: "Control Panel\Desktop"; ValueType: string; ValueName: "ScreenSaveActive";  ValueData: "1";                Tasks: activate
Root: HKCU; Subkey: "Control Panel\Desktop"; ValueType: string; ValueName: "ScreenSaveTimeOut"; ValueData: "600";              Tasks: activate; Flags: createvalueifdoesntexist

[Run]
; No shellexec: Setup is a 32-bit program, and only without shellexec
; does Inno turn {sys} into the 64-bit System32. With it, Windows hands
; a 32-bit process SysWOW64\control.exe, whose screen saver dialog lists
; only SysWOW64's savers and cannot see Drivey: an empty dialog.
; postinstall runs it as the user who started Setup.
Filename: "{sys}\control.exe"; Parameters: "desk.cpl,,1"; \
  Description: "Open the screen saver settings"; \
  Flags: nowait postinstall skipifsilent

[UninstallDelete]
; The settings file in %AppData%\Drivey is the user's and stays. The log
; is ours.
Type: files;     Name: "{userappdata}\Drivey\drivey-scr.log"
Type: dirifempty; Name: "{userappdata}\Drivey"
Type: dirifempty; Name: "{app}"

[Code]
// The Drivey.scr Windows is pointed at: the System32 copy when installed
// for all users, so the list shows it once, else the one in {app}.
function ScrPath(Param: String): String;
begin
  if IsAdminInstallMode then
    Result := ExpandConstant('{sys}\{#AppScr}')
  else
    Result := ExpandConstant('{app}\{#AppScr}');
end;

// Point Windows at some other screen saver only if it still points at
// this one; a saver the user picked since is theirs.
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  current: String;
begin
  if CurUninstallStep = usUninstall then
  begin
    if RegQueryStringValue(HKCU, 'Control Panel\Desktop', 'SCRNSAVE.EXE', current) then
    begin
      if (CompareText(current, ScrPath('')) = 0) or
         (CompareText(current, ExpandConstant('{app}\{#AppScr}')) = 0) then
        RegDeleteValue(HKCU, 'Control Panel\Desktop', 'SCRNSAVE.EXE');
    end;
  end;
end;
