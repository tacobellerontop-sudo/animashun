; Inno Setup script for Animashun. Built by CI and the release workflow:
;   iscc /DAppVersion=0.1.0 /DDist=..\dist installer\animashun.iss
; Installs per user by default (no admin prompt), like the app itself,
; which only ever writes to the user's own folders.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef Dist
  #define Dist "..\dist"
#endif

[Setup]
AppId={{6B1E7C1A-3F0E-4E8B-9B5E-2B7C0E4A9D41}
AppName=Animashun
AppVersion={#AppVersion}
AppVerName=Animashun {#AppVersion}
AppPublisher=Animashun contributors
AppPublisherURL=https://github.com/tacobellerontop-sudo/animashun
AppSupportURL=https://github.com/tacobellerontop-sudo/animashun/issues
DefaultDirName={autopf}\Animashun
DefaultGroupName=Animashun
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Windows 10 1903 or later.
MinVersion=10.0.18362
OutputDir=Output
OutputBaseFilename=animashun-{#AppVersion}-setup
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
; Close a running core before replacing its files.
CloseApplications=force
RestartApplications=no
UninstallDisplayIcon={app}\animashund.exe
UninstallDisplayName=Animashun
LicenseFile={#Dist}\LICENSE-MIT

[Tasks]
Name: "startup"; Description: "Start Animashun when I sign in"; GroupDescription: "Startup:"
Name: "desktopicon"; Description: "Create a desktop shortcut to the settings"; GroupDescription: "Shortcuts:"; Flags: unchecked

[Files]
Source: "{#Dist}\animashund.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Dist}\animashun.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Dist}\animashun-ui.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Dist}\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Dist}\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Dist}\README.md"; DestDir: "{app}"; Flags: ignoreversion isreadme
Source: "{#Dist}\wallpapers\*"; DestDir: "{app}\wallpapers"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\Animashun"; Filename: "{app}\animashund.exe"; Comment: "Start the animated wallpaper"
Name: "{group}\Animashun settings"; Filename: "{app}\animashun-ui.exe"
Name: "{group}\Uninstall Animashun"; Filename: "{uninstallexe}"
Name: "{autodesktop}\Animashun settings"; Filename: "{app}\animashun-ui.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Animashun"; ValueData: """{app}\animashund.exe"""; Flags: uninsdeletevalue; Tasks: startup

[Run]
Filename: "{app}\animashund.exe"; Description: "Start Animashun now"; Flags: postinstall nowait skipifsilent
Filename: "{app}\animashun-ui.exe"; Description: "Open the settings to pick a wallpaper"; Flags: postinstall nowait skipifsilent unchecked

[UninstallRun]
; Ask the core to quit so its files can be removed.
Filename: "{app}\animashun.exe"; Parameters: "quit"; Flags: runhidden waituntilterminated; RunOnceId: "QuitCore"

[UninstallDelete]
; The shader bytecode cache is rebuilt on demand. Config is kept.
Type: filesandordirs; Name: "{localappdata}\animashun\cache"
