; DuskTavern Windows x64 installer script (Inno Setup 6).
;
; Compiled ONLY inside GitHub Actions (see .github/workflows/ci.yml and release.yml):
;   ISCC.exe /DAppVersion=0.3.0 ^
;          /DSourceDir=<flutter windows release bundle dir> ^
;          /DOutputDir=<dist dir> ^
;          /DOutputBaseFilename=DuskTavern-v0.3.0-windows-x64-setup ^
;          /DIconFile=<abs path to app_icon.ico> ^
;          /DChineseLanguageFile=compiler:Languages\ChineseSimplified.isl ^
;          scripts\packaging\windows\dusktavern.iss
;
; Every parameter is optional; the defaults below match a local repository checkout.
; `ChineseLanguageFile` is intentionally NOT defaulted: CI verifies that the language file
; really exists in the runner's Inno Setup installation and only then passes the define, so a
; runner without `ChineseSimplified.isl` still compiles an English-only installer instead of
; failing the build.

#ifndef AppVersion
  #define AppVersion "0.3.0"
#endif

#ifndef SourceDir
  #define SourceDir "..\..\..\app\build\windows\x64\runner\Release"
#endif

#ifndef OutputDir
  #define OutputDir "..\..\..\dist"
#endif

#ifndef OutputBaseFilename
  #define OutputBaseFilename "DuskTavern-windows-x64-setup"
#endif

#ifndef IconFile
  #define IconFile "..\..\..\app\windows\runner\resources\app_icon.ico"
#endif

[Setup]
; Stable AppId so upgrades replace the previous installation instead of creating a second one.
AppId={{9F2C41A7-5D3E-4B18-8C6A-71E0D4B25F93}
AppName=DuskTavern
AppVersion={#AppVersion}
AppVerName=DuskTavern {#AppVersion}
AppPublisher=DuskTavern
AppPublisherURL=https://github.com/mcxiaochenn/DuskTavern
AppSupportURL=https://github.com/mcxiaochenn/DuskTavern/issues
DefaultDirName={autopf}\DuskTavern
DefaultGroupName=DuskTavern
DisableProgramGroupPage=yes
; Per-user install without administrator rights: with PrivilegesRequired=lowest Inno resolves
; {autopf} to the per-user programs folder (%LOCALAPPDATA%\Programs\DuskTavern).
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#OutputDir}
OutputBaseFilename={#OutputBaseFilename}
SetupIconFile={#IconFile}
UninstallDisplayIcon={app}\dusk_tavern.exe
UninstallDisplayName=DuskTavern {#AppVersion}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ChangesAssociations=no

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
#ifdef ChineseLanguageFile
Name: "zh"; MessagesFile: "{#ChineseLanguageFile}"
#endif

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
; Complete Flutter Windows release bundle (executable, dusk_core.dll, data/, plugins).
; Debug symbol files are excluded because they are never needed at runtime.
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs; Excludes: "*.pdb"

[Icons]
Name: "{group}\DuskTavern"; Filename: "{app}\dusk_tavern.exe"
Name: "{group}\{cm:UninstallProgram,DuskTavern}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\DuskTavern"; Filename: "{app}\dusk_tavern.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\dusk_tavern.exe"; Description: "{cm:LaunchProgram,DuskTavern}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; Clean uninstall removes ONLY files inside the application directory.
; User data is NEVER touched: the vault/ and local/ directories live under the per-user
; application support directory (%APPDATA%\... on Windows) and must survive uninstalling,
; reinstalling, and upgrading the application.
Type: filesandordirs; Name: "{app}\data"
Type: dirifempty; Name: "{app}"
