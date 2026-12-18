#define MyAppName "ChargeScope — Wireless Battery Monitor"
#define MyAppVersion "2.0.0"
#define MyAppPublisher "90Mridul"
#define MyAppExeName "wireless-battery.exe"

[Setup]
AppId={{9A52A90A-5E5D-4B6C-86CE-8BEE4F64E5A4}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL=https://github.com/90Mridul/wireless-device-battery-monitor
DefaultDirName={localappdata}\Programs\WirelessBattery
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
UninstallDisplayIcon={app}\{#MyAppExeName}
OutputDir=target\installer
OutputBaseFilename=wireless-battery-setup
SetupIconFile=res\app.ico
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Files]
Source: "target\exit-fix-build\release\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; WorkingDir: "{app}"

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "WirelessBattery"; ValueData: """{app}\{#MyAppExeName}"""; Flags: uninsdeletevalue
