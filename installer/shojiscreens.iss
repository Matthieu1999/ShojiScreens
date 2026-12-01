; Per-user installer for ShojiScreens: no administrator rights, a Start menu entry (which is how
; Windows search finds the app), an uninstaller in Settings > Apps, and an optional startup entry.
;
; Build the executable first, then the installer:
;   cargo build --release
;   iscc installer\shojiscreens.iss
; The installer is written to target\installer.

#define AppExe "..\target\release\shojiscreens.exe"
; The version is read from the executable, so it is set in one place: Cargo.toml.
#define AppVersion GetStringFileInfo(AppExe, "ProductVersion")

[Setup]
; Never change the AppId: it is how an update finds the installed version.
AppId={{DFEF36EF-4F4D-413B-B735-C677B9A561B4}
AppName=ShojiScreens
AppVersion={#AppVersion}
AppPublisher=Matthieu1999
AppPublisherURL=https://github.com/Matthieu1999/ShojiScreens
AppSupportURL=https://github.com/Matthieu1999/ShojiScreens/issues
DefaultDirName={autopf}\ShojiScreens
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Windows 11
MinVersion=10.0.22000
OutputDir=..\target\installer
OutputBaseFilename=ShojiScreens-Setup-{#AppVersion}
SetupIconFile=..\assets\shojiscreens.ico
UninstallDisplayIcon={app}\shojiscreens.exe
UninstallDisplayName=ShojiScreens
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
; ShojiScreens is closed with its own `quit` command instead, which asks it to exit cleanly.
CloseApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "french"; MessagesFile: "compiler:Languages\French.isl"

[CustomMessages]
english.StartWithWindows=Start ShojiScreens with Windows
french.StartWithWindows=Démarrer ShojiScreens avec Windows
english.Options=Options:
french.Options=Options :

[Tasks]
Name: "startup"; Description: "{cm:StartWithWindows}"; GroupDescription: "{cm:Options}"

[Files]
Source: "{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\ShojiScreens"; Filename: "{app}\shojiscreens.exe"

[Registry]
; The same value as the "Start ShojiScreens with Windows" switch in the settings window.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "ShojiScreens"; ValueData: """{app}\shojiscreens.exe"""; Tasks: startup

[Run]
Filename: "{app}\shojiscreens.exe"; Description: "{cm:LaunchProgram,ShojiScreens}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\shojiscreens.exe"; Parameters: "quit"; Flags: runhidden waituntilterminated; RunOnceId: "Quit"

[Code]
const
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';

// An update replaces the executable: close the running one first.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ResultCode: Integer;
begin
  if FileExists(ExpandConstant('{app}\shojiscreens.exe')) then
    Exec(ExpandConstant('{app}\shojiscreens.exe'), 'quit', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Result := '';
end;

// Unticking the startup option also removes an entry that the settings window added.
procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and not WizardIsTaskSelected('startup') then
    RegDeleteValue(HKEY_CURRENT_USER, RunKey, 'ShojiScreens');
end;

// The settings file in %APPDATA%\ShojiScreens is the user's: it stays.
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    RegDeleteValue(HKEY_CURRENT_USER, RunKey, 'ShojiScreens');
end;
