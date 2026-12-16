; Per-user installer. Built by build.ps1, which passes Version and Stage.
[Setup]
AppId={{6F1B7C2E-5B9A-4E0C-9D59-3C1D2A7E4B11}
AppName=WhatsRustApp
AppVersion={#Version}
AppPublisher=Bartu Civas
DefaultDirName={localappdata}\Programs\WhatsRustApp
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
AppMutex=Local\WhatsRustApp,Local\whatsapp-rs-desktop
SetupIconFile=..\assets\app.ico
UninstallDisplayIcon={app}\WhatsRustApp.exe
LicenseFile=..\LICENSE
OutputDir=..\dist
OutputBaseFilename=WhatsRustApp-{#Version}-setup
Compression=lzma2
SolidCompression=yes

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "tr"; MessagesFile: "compiler:Languages\Turkish.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#Stage}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[InstallDelete]
; Left over from the name used by 0.1.0.
Type: files; Name: "{app}\whatsapp-rs-desktop.exe"
Type: files; Name: "{autoprograms}\whatsapp-rs-desktop.lnk"
Type: files; Name: "{autodesktop}\whatsapp-rs-desktop.lnk"

[Icons]
; The application id lets Windows attribute notifications to this shortcut.
Name: "{autoprograms}\WhatsRustApp"; Filename: "{app}\WhatsRustApp.exe"; AppUserModelID: "WhatsRustApp"
Name: "{autodesktop}\WhatsRustApp"; Filename: "{app}\WhatsRustApp.exe"; Tasks: desktopicon

[Registry]
; Written by the application for notifications; removed with it.
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\WhatsRustApp"; Flags: uninsdeletekey

[Run]
Filename: "{app}\WhatsRustApp.exe"; Description: "{cm:LaunchProgram,WhatsRustApp}"; Flags: nowait postinstall skipifsilent
