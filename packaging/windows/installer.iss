; Inno Setup script: builds PixelCommander-<version>-windows-setup.exe
; iscc /DAppVersion=1.10.0 /DSrcDir=..\..\build\PixelCommander /DOutDir=..\..\dist installer.iss
#define AppName "PixelCommander"

[Setup]
AppId={{E2230062-A061-4D1C-8C0B-EBC37A641BB2}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher=Random Pixel Studios
AppPublisherURL=https://github.com/RandomPixelStudios/PixelCommander
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
LicenseFile=..\..\LICENSE
OutputDir={#OutDir}
OutputBaseFilename=PixelCommander-{#AppVersion}-windows-setup
SetupIconFile=pixelcommander.ico
UninstallDisplayIcon={app}\PixelCommander.exe
UninstallDisplayName={#AppName}
AppCopyright=Copyright (c) 2026 Random Pixel Studios
VersionInfoVersion={#AppVersion}
VersionInfoProductName={#AppName}
VersionInfoProductVersion={#AppVersion}
VersionInfoCompany=Random Pixel Studios
VersionInfoDescription={#AppName} Setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequiredOverridesAllowed=dialog

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SrcDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\PixelCommander.exe"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\PixelCommander.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\PixelCommander.exe"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
