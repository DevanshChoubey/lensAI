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
AppName=KubeCortex AI
AppVersion={#AppVersion}
AppPublisher=KubeCortex AI contributors
AppPublisherURL=https://github.com/DevanshChoubey/lensAI
DefaultDirName={autopf}\KubeCortex AI
DefaultGroupName=KubeCortex AI
DisableProgramGroupPage=yes
OutputBaseFilename=kubecortex-{#Tag}-x86_64-pc-windows-msvc-setup
Compression=lzma2
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
LicenseFile={#SourceDir}\LICENSING.md
SetupIconFile=kubecortex.ico
UninstallDisplayName=KubeCortex AI
UninstallDisplayIcon={app}\kubecortex.ico

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
Source: "{#SourceDir}\kubecortex.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\kubecortex-mcp-bridge.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\kubecortex.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\LICENSE-*"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\LICENSING.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\NOTICE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\FONTS-OFL.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\KubeCortex AI"; Filename: "{app}\kubecortex.exe"; IconFilename: "{app}\kubecortex.ico"
Name: "{autodesktop}\KubeCortex AI"; Filename: "{app}\kubecortex.exe"; IconFilename: "{app}\kubecortex.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\kubecortex.exe"; Description: "Start KubeCortex AI"; Flags: nowait postinstall skipifsilent
