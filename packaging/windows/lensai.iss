; Inno Setup script for the Windows installer. packaging/windows/package.ps1 builds it and passes
; AppVersion, Tag, SourceDir and OutDir on the iscc command line.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef Tag
  #define Tag "v" + AppVersion
#endif
#ifndef SourceDir
  #define SourceDir "..\..\dist\stage"
#endif

[Setup]
AppId={{6F2A9C3E-1B84-4D57-9E0A-3C7B5D8E1F42}
AppName=lensAI
AppVersion={#AppVersion}
AppPublisher=lensAI contributors
AppPublisherURL=https://github.com/DevanshChoubey/lensAI
DefaultDirName={autopf}\lensAI
DefaultGroupName=lensAI
DisableProgramGroupPage=yes
OutputBaseFilename=lensai-{#Tag}-x86_64-pc-windows-msvc-setup
Compression=lzma2
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
LicenseFile={#SourceDir}\LICENSING.md
SetupIconFile=lensai.ico
UninstallDisplayName=lensAI
UninstallDisplayIcon={app}\lensai.ico

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
Source: "{#SourceDir}\lensai.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\lensai-mcp-bridge.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\lensai.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\LICENSE-*"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\LICENSING.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\NOTICE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\FONTS-OFL.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\lensAI"; Filename: "{app}\lensai.exe"; IconFilename: "{app}\lensai.ico"
Name: "{autodesktop}\lensAI"; Filename: "{app}\lensai.exe"; IconFilename: "{app}\lensai.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\lensai.exe"; Description: "Start lensAI"; Flags: nowait postinstall skipifsilent
