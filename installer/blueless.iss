; Instalador de Windows (Inno Setup). Lo compila .github/workflows/release.yml.
#ifndef Version
  #define Version "0.0.0"
#endif

[Setup]
AppId={{8E0C1B8E-7C5A-4C3B-9E57-2B1B5F0D4C11}
AppName=Blueless
AppVersion={#Version}
AppPublisher=Proyecto Blueless
DefaultDirName={autopf}\Blueless
DefaultGroupName=Blueless
OutputDir=..\dist
OutputBaseFilename=blueless-{#Version}-instalador
SetupIconFile=..\assets\logo\blueless.ico
UninstallDisplayIcon={app}\blueless-gui.exe
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "..\target\release\blueless-gui.exe"; DestDir: "{app}"
Source: "..\target\release\blueless.exe"; DestDir: "{app}"
Source: "..\target\release\blueless-disk.exe"; DestDir: "{app}"
Source: "..\README.md"; DestDir: "{app}"
Source: "..\LICENSE-MIT"; DestDir: "{app}"
Source: "..\LICENSE-APACHE"; DestDir: "{app}"

[Icons]
Name: "{group}\Blueless"; Filename: "{app}\blueless-gui.exe"
Name: "{autodesktop}\Blueless"; Filename: "{app}\blueless-gui.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\blueless-gui.exe"; Description: "{cm:LaunchProgram,Blueless}"; Flags: nowait postinstall skipifsilent
