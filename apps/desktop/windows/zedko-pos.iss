; Inno Setup script for Zedko POS (Windows)
; Compile with: iscc zedko-pos.iss

#define MyAppName "Zedko POS"
#ifndef MyAppVersion
  #define MyAppVersion "0.1.0"
#endif
#define MyAppPublisher "Zedko POS"
#define MyAppExeName "zedko-pos.exe"

[Setup]
AppId={{C4F1A2D3-5E6B-4C7D-8E9F-0A1B2C3D4E5F}}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
AllowNoIcons=yes
; Paths below are relative to the repo root, where the release step runs iscc.
SourceDir=..\..\..
OutputDir=dist
OutputBaseFilename=zedko-pos-{#MyAppVersion}-windows-setup
Compression=lzma
SolidCompression=yes
PrivilegesRequired=lowest

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "dist\windows\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
; Paths are relative to SourceDir (the repo root). The icon is compiled into
; the installer, so the shortcuts match the logo on every machine.
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "apps\desktop\assets\zedko-pos.ico"
Name: "{group}\{cm:UninstallProgram,#MyAppName}"; Filename: "{uninstallexe}"; IconFilename: "apps\desktop\assets\zedko-pos.ico"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon; IconFilename: "apps\desktop\assets\zedko-pos.ico"

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent
