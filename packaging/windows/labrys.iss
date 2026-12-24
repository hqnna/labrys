; Inno Setup script for the Windows installer.
; Build: iscc /DAppVersion=0.1.0 /DSourceExe=target\release\labrys.exe /DOutputDir=dist packaging\windows\labrys.iss

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceExe
  #define SourceExe "..\..\target\release\labrys.exe"
#endif
#ifndef OutputDir
  #define OutputDir "..\..\dist"
#endif

[Setup]
AppId={{6F0B6E0A-3C55-4D8B-9B7B-6C1F2E9A4D11}
AppName=Labrys
AppVersion={#AppVersion}
AppPublisher=hanna
AppPublisherURL=https://github.com/hanna/labrys
DefaultDirName={autopf}\Labrys
DefaultGroupName=Labrys
DisableProgramGroupPage=yes
; Installs for the current user without admin rights; the user can choose all users instead.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#OutputDir}
OutputBaseFilename=Labrys-windows-x86_64-setup
SetupIconFile=..\..\assets\brand\labrys.ico
UninstallDisplayIcon={app}\labrys.exe
LicenseFile=..\..\LICENSE
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ChangesAssociations=yes
CloseApplications=yes

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "labrys.exe"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Labrys"; Filename: "{app}\labrys.exe"
Name: "{autodesktop}\Labrys"; Filename: "{app}\labrys.exe"; Tasks: desktopicon

[Registry]
; modrinth:// links.
Root: HKA; Subkey: "Software\Classes\modrinth"; ValueType: string; ValueData: "URL:Modrinth link"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\modrinth"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\modrinth\DefaultIcon"; ValueType: string; ValueData: """{app}\labrys.exe"",0"
Root: HKA; Subkey: "Software\Classes\modrinth\shell\open\command"; ValueType: string; ValueData: """{app}\labrys.exe"" ""%1"""
; .mrpack modpacks.
Root: HKA; Subkey: "Software\Classes\.mrpack\OpenWithProgids"; ValueType: string; ValueName: "Labrys.mrpack"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\Labrys.mrpack"; ValueType: string; ValueData: "Modrinth modpack"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Labrys.mrpack\DefaultIcon"; ValueType: string; ValueData: """{app}\labrys.exe"",0"
Root: HKA; Subkey: "Software\Classes\Labrys.mrpack\shell\open\command"; ValueType: string; ValueData: """{app}\labrys.exe"" ""%1"""

[Run]
Filename: "{app}\labrys.exe"; Description: "{cm:LaunchProgram,Labrys}"; Flags: nowait postinstall skipifsilent
