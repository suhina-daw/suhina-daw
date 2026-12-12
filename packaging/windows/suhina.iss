; Copyright (C) 2026 The Suhina contributors
; SPDX-License-Identifier: GPL-3.0-or-later
;
; Suhina's Windows installer, built with Inno Setup 7 by the release workflow from the Windows
; package folder (docs/releasing.md › Installers, docs/decisions/0042-installers.md):
;
;   ISCC.exe /DAppVersion=0.1.0-rc.1 /DNumericVersion=0.1.0.0 /DPackageDir=<package folder>
;            /DOutputDir=<folder> /DOutputBaseName=suhina-0.1.0-rc.1-windows-x86_64-setup
;            packaging\windows\suhina.iss
;
; It asks who to install for. For the current user (the default) it installs into
; %LOCALAPPDATA%\Programs\Suhina with no administrator rights, where the in-app updater puts a
; new build in place (docs/spec/updates.md › Installing in place). For all users it installs into
; Program Files after Windows asks for an administrator; Suhina cannot write there, so its
; updater downloads the next setup and runs it (crates/update/src/setup.rs), with /RELAUNCH=1 so
; the setup starts Suhina again. Either way the folder can be changed. The uninstall entry
; carries no version: an update from inside Suhina would leave it naming the old one.

#ifndef AppVersion
  #error Pass the version: /DAppVersion=0.1.0
#endif
#ifndef NumericVersion
  #error Pass the version as four numbers: /DNumericVersion=0.1.0.0
#endif
#ifndef PackageDir
  #error Pass the package folder: /DPackageDir=dist\suhina-0.1.0-windows-x86_64
#endif
#ifndef OutputDir
  #define OutputDir "."
#endif
#ifndef OutputBaseName
  #define OutputBaseName "suhina-" + AppVersion + "-windows-x86_64-setup"
#endif

[Setup]
; The id of every Suhina install; never change it, or a new installer installs beside the old one.
AppId={{9096DA9F-2196-4D8D-B360-3E6369D5EA92}
AppName=Suhina
AppVerName=Suhina
AppPublisher=The Suhina contributors
AppPublisherURL=https://github.com/suhina-daw/suhina-daw
AppSupportURL=https://github.com/suhina-daw/suhina-daw/issues
AppUpdatesURL=https://github.com/suhina-daw/suhina-daw/releases
AppCopyright=Copyright (C) 2026 The Suhina contributors, GPL-3.0-or-later
DefaultDirName={autopf}\Suhina
DefaultGroupName=Suhina
DisableProgramGroupPage=yes
; Asked on the first page: "Install for me only" (the default) or "Install for all users".
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir={#OutputDir}
OutputBaseFilename={#OutputBaseName}
SetupIconFile=..\..\assets\brand\suhina.ico
UninstallDisplayIcon={app}\suhina.exe
UninstallDisplayName=Suhina
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
; Explorer is told when the .suhina file type changes.
ChangesAssociations=yes
; A running Suhina is closed (after asking) before its files are replaced.
CloseApplications=yes
RestartApplications=no
VersionInfoVersion={#NumericVersion}
VersionInfoProductName=Suhina
VersionInfoProductTextVersion={#AppVersion}
VersionInfoTextVersion={#AppVersion}
VersionInfoDescription=Suhina setup
VersionInfoCompany=The Suhina contributors
VersionInfoCopyright=Copyright (C) 2026 The Suhina contributors, GPL-3.0-or-later

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "finnish"; MessagesFile: "compiler:Languages\Finnish.isl"

[CustomMessages]
english.FileTypes=File types:
finnish.FileTypes=Tiedostotyypit:
english.OpenSuhinaFiles=Open .suhina projects with Suhina
finnish.OpenSuhinaFiles=Avaa .suhina-projektit Suhinalla
english.SuhinaProject=Suhina Project
finnish.SuhinaProject=Suhina-projekti

[Tasks]
Name: "fileassoc"; Description: "{cm:OpenSuhinaFiles}"; GroupDescription: "{cm:FileTypes}"
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
; The whole package: the four programs, the 32-bit plug-in host and the licenses.
Source: "{#PackageDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\Suhina"; Filename: "{app}\suhina.exe"
Name: "{autodesktop}\Suhina"; Filename: "{app}\suhina.exe"; Tasks: desktopicon

[Registry]
; HKA is HKEY_CURRENT_USER for the current user and HKEY_LOCAL_MACHINE for all users. The .suhina
; file type: Suhina's icon
; and Suhina to open it; a second start hands the project to a Suhina already running.
Root: HKA; Subkey: "Software\Classes\.suhina"; ValueType: string; ValueName: ""; ValueData: "Suhina.Project"; Flags: uninsdeletevalue; Tasks: fileassoc
Root: HKA; Subkey: "Software\Classes\.suhina\OpenWithProgids"; ValueType: string; ValueName: "Suhina.Project"; ValueData: ""; Flags: uninsdeletevalue; Tasks: fileassoc
Root: HKA; Subkey: "Software\Classes\Suhina.Project"; ValueType: string; ValueName: ""; ValueData: "{cm:SuhinaProject}"; Flags: uninsdeletekey; Tasks: fileassoc
Root: HKA; Subkey: "Software\Classes\Suhina.Project\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\suhina.exe"",0"; Tasks: fileassoc
Root: HKA; Subkey: "Software\Classes\Suhina.Project\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\suhina.exe"" ""%1"""; Tasks: fileassoc
; Open with › Suhina lists only the types Suhina opens.
Root: HKA; Subkey: "Software\Classes\Applications\suhina.exe\SupportedTypes"; ValueType: string; ValueName: ".suhina"; ValueData: ""; Flags: uninsdeletekey
; Run (Win+R) finds `suhina`.
Root: HKA; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\suhina.exe"; ValueType: string; ValueName: ""; ValueData: "{app}\suhina.exe"; Flags: uninsdeletekey

[Run]
Filename: "{app}\suhina.exe"; Description: "{cm:LaunchProgram,Suhina}"; Flags: nowait postinstall skipifsilent
; An update Suhina started (crates/update/src/setup.rs): Suhina starts again, as the person who
; ran it and not as the administrator the setup runs as.
Filename: "{app}\suhina.exe"; Flags: nowait runasoriginaluser; Check: RelaunchAsked

[Code]
function RelaunchAsked: Boolean;
begin
  Result := ExpandConstant('{param:RELAUNCH|0}') = '1';
end;

[UninstallDelete]
; What the in-app updater leaves or adds after the install: the files it moved aside
; (suhina.exe.old, .old2 …), an unfinished download, and programs a newer build brought that this
; installer did not install. Only the names a Suhina package holds, each with its moved-aside
; copies, so a file of the person's own in the folder stays, and the folder with it.
Type: files; Name: "{app}\suhina*.exe*"
Type: files; Name: "{app}\README.md*"
Type: files; Name: "{app}\ATTRIBUTION.md*"
Type: files; Name: "{app}\LICENSE*"
Type: files; Name: "{app}\NOTICE*"
Type: filesandordirs; Name: "{app}\faust"
Type: filesandordirs; Name: "{app}\.suhina-update"
Type: dirifempty; Name: "{app}"
