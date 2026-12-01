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
; Asks for a language only when Windows uses neither English nor French.
ShowLanguageDialog=auto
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
english.InstalledTitle=ShojiScreens is already installed
french.InstalledTitle=ShojiScreens est déjà installé
english.UpdateSubtitle=Setup will update it.
french.UpdateSubtitle=L’installation va le mettre à jour.
english.UpdateText=Version %1 is installed. Setup will update it to version %2.%n%nYour settings, layouts and presets are kept. ShojiScreens closes during the update.
french.UpdateText=La version %1 est installée. L’installation va la mettre à jour vers la version %2.%n%nVos paramètres, dispositions et préréglages sont conservés. ShojiScreens se ferme pendant la mise à jour.
english.ReinstallSubtitle=Setup will install it again.
french.ReinstallSubtitle=L’installation va le réinstaller.
english.ReinstallText=Version %1 is already installed. Setup will install it again.%n%nYour settings, layouts and presets are kept. ShojiScreens closes during the installation.
french.ReinstallText=La version %1 est déjà installée. L’installation va la réinstaller.%n%nVos paramètres, dispositions et préréglages sont conservés. ShojiScreens se ferme pendant l’installation.
english.OlderTitle=A newer version is installed
french.OlderTitle=Une version plus récente est installée
english.OlderSubtitle=Setup would replace it with an older version.
french.OlderSubtitle=L’installation la remplacerait par une version plus ancienne.
english.OlderText=Version %1 is installed, which is newer than version %2 in this setup. Continue only if you want to go back to version %2.%n%nYour settings, layouts and presets are kept.
french.OlderText=La version %1 est installée, plus récente que la version %2 de cette installation. Ne continuez que si vous voulez revenir à la version %2.%n%nVos paramètres, dispositions et préréglages sont conservés.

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
  UninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{DFEF36EF-4F4D-413B-B735-C677B9A561B4}_is1';

// When ShojiScreens is already installed, the first page says so: an update, a reinstall of the
// same version, or a step back to an older one.
procedure InitializeWizard;
var
  Installed, Title, Subtitle, Text: String;
  InstalledPacked, ThisPacked: Int64;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, UninstallKey, 'DisplayVersion', Installed) then
    exit;
  Title := CustomMessage('InstalledTitle');
  if Installed = '{#AppVersion}' then begin
    Subtitle := CustomMessage('ReinstallSubtitle');
    Text := FmtMessage(CustomMessage('ReinstallText'), [Installed]);
  end else if StrToVersion(Installed, InstalledPacked) and StrToVersion('{#AppVersion}', ThisPacked)
      and (ComparePackedVersion(InstalledPacked, ThisPacked) > 0) then begin
    Title := CustomMessage('OlderTitle');
    Subtitle := CustomMessage('OlderSubtitle');
    Text := FmtMessage(CustomMessage('OlderText'), [Installed, '{#AppVersion}']);
  end else begin
    Subtitle := CustomMessage('UpdateSubtitle');
    Text := FmtMessage(CustomMessage('UpdateText'), [Installed, '{#AppVersion}']);
  end;
  CreateOutputMsgPage(wpWelcome, Title, Subtitle, Text);
end;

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
