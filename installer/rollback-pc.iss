; The installer of Rollback for the PC (desktop/). Built by .github/workflows/desktop.yml.
; Its own AppId and folder: it installs next to the other Rollback (rollback.iss), not over it.

#ifndef AppVersion
  #define AppVersion "1.0.0"
#endif

[Setup]
AppId={{8E0B236C-7F26-4F62-9E7B-DF1E729A1C50}
AppName=Rollback PC
AppVersion={#AppVersion}
AppPublisher=Rollback
DefaultDirName={localappdata}\Programs\Rollback PC
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir=Output
OutputBaseFilename=RollbackPCSetup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
UninstallDisplayName=Rollback PC
SetupIconFile=..\packaging\app_icon.ico
UninstallDisplayIcon={app}\Rollback.exe
LicenseFile=..\LICENSE

[Tasks]
Name: "desktopicon"; Description: "Add a desktop icon"; GroupDescription: "Shortcuts:"

[Files]
; pc\: Rollback.exe with its video engine and the engine's licences.
Source: "..\pc\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\LICENSE"; DestDir: "{app}\licenses"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\THIRD_PARTY_NOTICES.md"; DestDir: "{app}\licenses"; DestName: "THIRD_PARTY_NOTICES.txt"; Flags: ignoreversion
Source: "..\desktop\assets\Inter-OFL.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "..\packaging\licenses\LGPL-3.0.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "..\packaging\licenses\GPL-3.0.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Rollback PC"; Filename: "{app}\Rollback.exe"
Name: "{autodesktop}\Rollback PC"; Filename: "{app}\Rollback.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\Rollback.exe"; Description: "Open Rollback"; Flags: nowait postinstall skipifsilent
