; Inno Setup 6 script for the unsigned Windows installer of Collet (R7-7, the owner 2026-11-15).
; Built by build-local.ps1 -Installer; it packs the folder the zip is made from.
;   ISCC.exe /DAppVersion=<version> /DSourceDir=<folder> /DOutputDir=<folder> collet.iss
; /DNumericVersion=<x.y.z> goes into the setup file's version information, and /DFileName=<name>
; names it collet-setup-<name>.exe (both default from AppVersion).
; /DSign signs the setup program and the uninstaller with the tool named colletsign, given as
; "/Scolletsign=<command with $f for the file>".
;
; Running a newer setup over an older install upgrades it in place. Settings are in
; %APPDATA%\Collet and projects wherever the user put them; neither is touched. The sample
; plate may have been edited, so an upgrade leaves the one that is there.
; Installs for the current user only (no administrator rights, nothing outside the install
; folder, the Start menu and %APPDATA%\Collet\settings.json, which the program writes).

#ifndef AppVersion
  #error AppVersion is needed (build-local.ps1 reads it from Cargo.toml)
#endif
#ifndef NumericVersion
  #define NumericVersion AppVersion
#endif
#ifndef FileName
  #define FileName AppVersion
#endif
#ifndef SourceDir
  #error SourceDir is needed: the folder holding collet.exe and the files next to it
#endif
#ifndef OutputDir
  #define OutputDir "."
#endif

[Setup]
AppId={{6B0F2B5E-3C1A-4C54-9A63-7C0A1E7C0001}
AppName=Collet
AppVersion={#AppVersion}
AppPublisher=Collet contributors
AppPublisherURL=https://github.com/omerk83/Collet
AppSupportURL=https://github.com/omerk83/Collet/issues
AppUpdatesURL=https://github.com/omerk83/Collet/releases
VersionInfoVersion={#NumericVersion}
DefaultDirName={autopf}\Collet
DefaultGroupName=Collet
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
LicenseFile={#SourceDir}\LICENSE
OutputDir={#OutputDir}
OutputBaseFilename=collet-setup-{#FileName}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
UninstallDisplayName=Collet
DisableProgramGroupPage=yes
#ifdef Sign
SignTool=colletsign
#endif
ChangesAssociations=yes
SetupIconFile={#SourceDir}\collet.ico
UninstallDisplayIcon={app}\collet.ico

[InstallDelete]
; What only the program writes, so that pages and libraries a newer version dropped do not stay.
Type: filesandordirs; Name: "{app}\docs"
Type: filesandordirs; Name: "{app}\licenses"
Type: filesandordirs; Name: "{app}\tests"
Type: files; Name: "{app}\TK*.dll"

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Excludes: "\samples\plate"; Flags: recursesubdirs createallsubdirs ignoreversion
Source: "{#SourceDir}\samples\plate\*"; DestDir: "{app}\samples\plate"; Check: FreshSample; Flags: recursesubdirs createallsubdirs ignoreversion

[Icons]
Name: "{autoprograms}\Collet"; Filename: "{app}\collet.exe"; WorkingDir: "{app}"; IconFilename: "{app}\collet.ico"
Name: "{autoprograms}\Collet user manual"; Filename: "{app}\docs\manual\README.md"
Name: "{autoprograms}\Collet sample plate"; Filename: "{app}\collet.exe"; Parameters: """{app}\samples\plate"""; WorkingDir: "{app}"; IconFilename: "{app}\collet.ico"
Name: "{autodesktop}\Collet"; Filename: "{app}\collet.exe"; WorkingDir: "{app}"; IconFilename: "{app}\collet.ico"; Tasks: desktopicon

[Registry]
; File types (the owner 2026-12-14): own icons, as SolidWorks gives parts and assemblies. Per user (HKCU).
; Parts, assemblies and drawings open in Collet.
Root: HKA; Subkey: "Software\Classes\.colletprt"; ValueType: string; ValueData: "Collet.Part"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\Collet.Part"; ValueType: string; ValueData: "Collet part"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Collet.Part\DefaultIcon"; ValueType: string; ValueData: "{app}\collet-part.ico"
Root: HKA; Subkey: "Software\Classes\Collet.Part\shell\open\command"; ValueType: string; ValueData: """{app}\collet.exe"" ""%1"""
Root: HKA; Subkey: "Software\Classes\.colletasm"; ValueType: string; ValueData: "Collet.Assembly"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\Collet.Assembly"; ValueType: string; ValueData: "Collet assembly"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Collet.Assembly\DefaultIcon"; ValueType: string; ValueData: "{app}\collet-assembly.ico"
Root: HKA; Subkey: "Software\Classes\Collet.Assembly\shell\open\command"; ValueType: string; ValueData: """{app}\collet.exe"" ""%1"""
Root: HKA; Subkey: "Software\Classes\.colletdrw"; ValueType: string; ValueData: "Collet.Drawing"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\Collet.Drawing"; ValueType: string; ValueData: "Collet drawing"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Collet.Drawing\DefaultIcon"; ValueType: string; ValueData: "{app}\collet-drawing.ico"
Root: HKA; Subkey: "Software\Classes\Collet.Drawing\shell\open\command"; ValueType: string; ValueData: """{app}\collet.exe"" ""%1"""

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked

[Run]
Filename: "{app}\collet.exe"; Description: "Start Collet"; Flags: nowait postinstall skipifsilent

[Code]
var
  HadSample: Boolean;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  HadSample := DirExists(ExpandConstant('{app}\samples\plate'));
  Result := '';
end;

function FreshSample: Boolean;
begin
  Result := not HadSample;
end;
