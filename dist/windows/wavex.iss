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

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#PackageDir}\wavex.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PackageDir}\wavex-update.json"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PackageDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PackageDir}\THIRD_PARTY_NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PackageDir}\licenses\*"; DestDir: "{app}\licenses"; Flags: ignoreversion recursesubdirs createallsubdirs
#ifdef Zgx
Source: "{#PackageDir}\beta\*"; DestDir: "{app}\beta"; Flags: ignoreversion recursesubdirs createallsubdirs
#endif

[Icons]
Name: "{autoprograms}\Wavex"; Filename: "{app}\wavex.exe"
Name: "{autodesktop}\Wavex"; Filename: "{app}\wavex.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Classes\wavex"; ValueType: string; ValueName: ""; ValueData: "URL:Wavex"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\wavex"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\wavex\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\wavex.exe"",0"
Root: HKCU; Subkey: "Software\Classes\wavex\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\wavex.exe"" ""%1"""

[Run]
Filename: "{app}\wavex.exe"; Description: "{cm:LaunchProgram,Wavex}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: files; Name: "{app}\wavex.exe.old"
Type: files; Name: "{app}\.wavex-update-incoming.exe"
Type: filesandordirs; Name: "{app}\.wavex-update-*"
Type: files; Name: "{app}\.wavex-completing.lock"
Type: files; Name: "{app}\wavex-version"
Type: filesandordirs; Name: "{app}\beta"
