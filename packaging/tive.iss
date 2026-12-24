; Makes the installer for Windows, for one user and without asking for rights.
#define Version GetEnv("TIVE_VERSION")
[Setup]
AppId={{7C1B6B2A-5E0E-4B0B-9E57-2B1D6A0F6C31}
AppName=Tive
AppVersion={#Version}
AppPublisher=Tive
DefaultDirName={localappdata}\Programs\Tive
DisableProgramGroupPage=yes
DisableDirPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=Tive-{#Version}-windows-x64-setup
SetupIconFile=..\crates\tive-desktop\assets\app-icon.ico
UninstallDisplayIcon={app}\Tive.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes

[Files]
Source: "..\target\release\tivecode.exe"; DestDir: "{app}"; DestName: "Tive.exe"; Flags: ignoreversion
Source: "..\target\release\tive-bridge.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\apps\pi-extension\tivecode-live\*"; DestDir: "{app}\tivecode-live"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{autoprograms}\Tive"; Filename: "{app}\Tive.exe"

[Run]
Filename: "{app}\Tive.exe"; Description: "Open Tive"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{cmd}"; Parameters: "/c taskkill /F /IM tive-bridge.exe"; Flags: runhidden; RunOnceId: "StopBridge"

[UninstallDelete]
Type: files; Name: "{userstartup}\com.tivecode.bridge.vbs"
