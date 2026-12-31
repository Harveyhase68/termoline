#define MyAppName "TermOLine"
#define MyAppVersion "0.2.0"
#define MyAppPublisher "Harveyhase68"

[Setup]
AppId={{34BCAEA6-4491-49E4-8475-5E028646C0C9}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
DefaultDirName={autopf}\TermOLine
DefaultGroupName=TermOLine
OutputDir=..\dist
OutputBaseFilename=TermOLine-Setup-v{#MyAppVersion}-x64
ArchitecturesInstallIn64BitMode=x64compatible
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
UninstallDisplayIcon={app}\termoline.exe
SetupIconFile=C:\My Projects\Rust_Temp\TermOLine\images\icon.ico

[Files]
Source: "..\target\release\termoline.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\TermOLine"; Filename: "{app}\termoline.exe"
Name: "{autodesktop}\TermOLine"; Filename: "{app}\termoline.exe"

[Run]
Filename: "{app}\termoline.exe"; Description: "Start TermOLine"; Flags: postinstall nowait skipifsilent
