#ifndef AppVersion
  #error AppVersion must be defined (/DAppVersion=x.y.z)
#endif
#ifndef Arch
  #error Arch must be defined (/DArch=x86_64 or /DArch=aarch64)
#endif
#ifndef PackageDir
  #error PackageDir must be defined (/DPackageDir=<staged package directory>)
#endif
#ifndef OutputDir
  #define OutputDir "."
#endif
#ifndef FileVersion
  #define FileVersion AppVersion
#endif

#if Arch == "aarch64"
  #define ArchAllowed "arm64"
#else
  #define ArchAllowed "x64compatible"
#endif

[Setup]
AppId={{42D40DA0-832C-4E90-9AA4-FE1FB6682BDF}
AppName=Wavex
AppVersion={#AppVersion}
AppVerName=Wavex {#AppVersion}
AppPublisher=Wavex
AppPublisherURL=https://wavex.codes
AppSupportURL=https://github.com/lucabmn/wavex/issues
AppUpdatesURL=https://github.com/lucabmn/wavex/releases
VersionInfoVersion={#FileVersion}
PrivilegesRequired=lowest
DefaultDirName={autopf}\Wavex
DisableProgramGroupPage=yes
DisableDirPage=auto
DisableReadyPage=yes
ArchitecturesAllowed={#ArchAllowed}
ArchitecturesInstallIn64BitMode={#ArchAllowed}
MinVersion=10.0
OutputDir={#OutputDir}
OutputBaseFilename=wavex-{#AppVersion}-windows-{#Arch}-setup
SetupIconFile=wavex.ico
UninstallDisplayIcon={app}\wavex.exe
UninstallDisplayName=Wavex
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
CloseApplications=yes
RestartApplications=no

; The desktop app's own: the command-line package has no window, no dock and no toasts, and nothing to start at sign-in.
; The identifier is the one the app gives its process and its toasts (apps/zgx/src/main.rs, crates/notify).
#ifdef Zgx
  #define AppUserModelId "codes.wavex.app"
  #define RunKey "Software\Microsoft\Windows\CurrentVersion\Run"
  #define RunApprovedKey "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
#endif

[Tasks]
#ifdef Zgx
; Checked on a first install only: an upgrade leaves the start at sign-in as the person has it, in Wavex's settings or
; in Windows' own list.
Name: "autostart"; Description: "Start Wavex when I sign in"; Flags: checkedonce; Check: OfferAutostart
#endif
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#PackageDir}\wavex.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PackageDir}\wavex-update.json"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PackageDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PackageDir}\THIRD_PARTY_NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PackageDir}\licenses\*"; DestDir: "{app}\licenses"; Flags: ignoreversion recursesubdirs createallsubdirs
#ifdef Zgx
Source: "{#PackageDir}\beta\*"; DestDir: "{app}\beta"; Flags: ignoreversion recursesubdirs createallsubdirs
; The picture Windows puts on Wavex's toasts.
Source: "..\wavex.png"; DestDir: "{app}"; Flags: ignoreversion
#endif

[Icons]
#ifdef Zgx
; The identifier on the Start menu shortcut is what makes Windows show Wavex's toasts under its name and keep them in
; the notification center.
Name: "{autoprograms}\Wavex"; Filename: "{app}\wavex.exe"; AppUserModelID: "{#AppUserModelId}"
Name: "{autodesktop}\Wavex"; Filename: "{app}\wavex.exe"; AppUserModelID: "{#AppUserModelId}"; Tasks: desktopicon
#else
Name: "{autoprograms}\Wavex"; Filename: "{app}\wavex.exe"
Name: "{autodesktop}\Wavex"; Filename: "{app}\wavex.exe"; Tasks: desktopicon
#endif

[Registry]
Root: HKCU; Subkey: "Software\Classes\wavex"; ValueType: string; ValueName: ""; ValueData: "URL:Wavex"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\wavex"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\wavex\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\wavex.exe"",0"
Root: HKCU; Subkey: "Software\Classes\wavex\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\wavex.exe"" ""%1"""
#ifdef Zgx
; Who the toasts are from. A build that was never installed writes the name alone, and leaves this key be when it is
; there (crates/notify).
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\{#AppUserModelId}"; ValueType: string; ValueName: "DisplayName"; ValueData: "Wavex"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\{#AppUserModelId}"; ValueType: string; ValueName: "IconUri"; ValueData: "{app}\wavex.png"
; The start at sign-in, for this person only. The entry is the whole truth: the switch in Wavex's settings reads and
; writes this same value (apps/zgx/src/autostart.rs). Never replace an entry or reset Task Manager's approval here.
Root: HKCU; Subkey: "{#RunKey}"; ValueType: string; ValueName: "Wavex"; ValueData: """{app}\wavex.exe"" --background"; Flags: createvalueifdoesntexist; Tasks: autostart
#endif

[Run]
Filename: "{app}\wavex.exe"; Description: "{cm:LaunchProgram,Wavex}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: files; Name: "{app}\wavex.exe.old*"
Type: files; Name: "{app}\.wavex-update-incoming.exe"
Type: filesandordirs; Name: "{app}\.wavex-update-*"
Type: files; Name: "{app}\.wavex-completing.lock"
Type: files; Name: "{app}\wavex-version"
Type: filesandordirs; Name: "{app}\beta"

#ifdef Zgx
[Code]
// An absent Run value on upgrade may be an explicit opt-out. A value with
// the same name on a fresh install may belong to a different application.
function OfferAutostart: Boolean;
begin
  Result :=
    not RegKeyExists(HKEY_CURRENT_USER, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{42D40DA0-832C-4E90-9AA4-FE1FB6682BDF}_is1') and
    not RegKeyExists(HKEY_CURRENT_USER, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{AD5DEC34-E254-467B-8F24-8127EBAF4DA6}_is1') and
    not RegValueExists(HKEY_CURRENT_USER, '{#RunKey}', 'Wavex') and
    not RegValueExists(HKEY_CURRENT_USER, '{#RunApprovedKey}', 'Wavex');
end;

// Settings may have created the entry later, or another program may have replaced it.
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Command: String;
begin
  if (CurUninstallStep = usUninstall) and
     RegQueryStringValue(HKEY_CURRENT_USER, '{#RunKey}', 'Wavex', Command) and
     (CompareText(Command, ExpandConstant('"{app}\wavex.exe" --background')) = 0) then
  begin
    RegDeleteValue(HKEY_CURRENT_USER, '{#RunKey}', 'Wavex');
    RegDeleteValue(HKEY_CURRENT_USER, '{#RunApprovedKey}', 'Wavex');
  end;
end;
#endif
