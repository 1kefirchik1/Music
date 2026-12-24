; Nota installer (Inno Setup 6), built in GitHub Actions: installer\Output\Nota-Setup.exe
; Installs per-user, no admin rights needed.
; ASCII only on purpose: Russian wizard texts come from Russian.isl.

#ifndef AppVersion
  #define AppVersion "1.0.0"
#endif
#define AppName "Nota"
#define AppExe "nota.exe"

#ifndef AppRepo
  #define AppRepo "1kefirchik1/Music"
#endif

[Setup]
AppId={{7B1E5C1A-3D52-4F0B-9A4E-6C0D2A8B9E11}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher={#AppName}
AppPublisherURL=https://github.com/{#AppRepo}
AppSupportURL=https://github.com/{#AppRepo}/issues
SetupIconFile=..\app\nota.ico
VersionInfoVersion={#AppVersion}
VersionInfoProductName={#AppName}
VersionInfoDescription=Nota installer (unofficial Yandex Music client)
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=Output
OutputBaseFilename=Nota-Setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
UninstallDisplayIcon={app}\{#AppExe}
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\target\release\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
; После тихого обновления из самой Ноты запускаем её снова.
Filename: "{app}\{#AppExe}"; Flags: nowait; Check: WizardSilent
