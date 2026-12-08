#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif

[Setup]
AppId={{FE6697FC-3CF1-4562-8865-3D596D8E20C0}
AppName=Maestro
AppVersion={#AppVersion}
AppPublisher=Cheter
DefaultDirName={autopf}\Showtime Suite\Maestro
DefaultGroupName=Maestro
DisableProgramGroupPage=yes
OutputDir=..\..\dist
OutputBaseFilename=Maestro-Setup-{#AppVersion}
SetupIconFile=..\..\assets\icon.ico
UninstallDisplayIcon={app}\maestro.exe
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "german"; MessagesFile: "compiler:Languages\German.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "..\..\stage\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{autoprograms}\Maestro"; Filename: "{app}\maestro.exe"
Name: "{autodesktop}\Maestro"; Filename: "{app}\maestro.exe"; Tasks: desktopicon

[Registry]
Root: HKA; Subkey: "Software\Classes\.maestro"; ValueType: string; ValueData: "Maestro.Show"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\Maestro.Show"; ValueType: string; ValueData: "Maestro show"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Maestro.Show\DefaultIcon"; ValueType: string; ValueData: "{app}\maestro.exe,0"
Root: HKA; Subkey: "Software\Classes\Maestro.Show\shell\open\command"; ValueType: string; ValueData: """{app}\maestro.exe"" ""%1"""

[Run]
Filename: "{app}\maestro.exe"; Description: "{cm:LaunchProgram,Maestro}"; Flags: nowait postinstall
