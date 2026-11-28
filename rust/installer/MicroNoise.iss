#define AppName "MicroNoise"
#define RustAppId "{290037FA-1C2D-4C09-98C7-D9840577C48F}"
#define AppVersion "1.3.0"
#define AppExeName "MicroNoise.exe"
#define AppPublisher "sovenov"
#define AppURL "https://github.com/sovenov/MicroNoise"
#ifndef SourceDir
  #define SourceDir "..\target\x86_64-pc-windows-msvc\release"
#endif

#define AppExecutable AddBackslash(SourceDir) + AppExeName
#if !FileExists(AppExecutable)
  #error Build the Rust release first. MicroNoise.exe was not found in SourceDir.
#endif
#if GetVersionNumbersString(AppExecutable) != (AppVersion + ".0")
  #error Expected the Rust MicroNoise.exe file version to be 1.3.0.0.
#endif

[Setup]
AppId={{#RustAppId}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
UninstallDisplayName={#AppName}
AppPublisher={#AppPublisher}
AppPublisherURL={#AppURL}
AppSupportURL={#AppURL}
DefaultDirName={localappdata}\Programs\MicroNoise Rust
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
UsePreviousGroup=no
PrivilegesRequired=lowest
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
MinVersion=6.1sp1
OutputDir=..\..\dist\rust\{#AppVersion}
OutputBaseFilename=MicroNoise Setup
SetupIconFile=..\assets\app.ico
UninstallDisplayIcon={app}\{#AppExeName}
VersionInfoVersion={#AppVersion}
VersionInfoProductVersion={#AppVersion}
VersionInfoCompany={#AppPublisher}
VersionInfoDescription={#AppName} Setup
VersionInfoProductName={#AppName}
WizardStyle=modern
Compression=lzma2
SolidCompression=yes
AppMutex=Local\MicroNoise.Rust.6F31B482
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
ru.OtherInstallDir=В этой папке уже есть другая копия MicroNoise. Выберите другой каталог установки.
en.OtherInstallDir=This folder already contains another copy of MicroNoise. Choose a different installation folder.

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#AppExecutable}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\runtime\licenses\*.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExeName}"; WorkingDir: "{app}"; Comment: "{#AppName}"; Check: CanCreateStartShortcut
Name: "{autoprograms}\{#AppName}\{#AppName}"; Filename: "{app}\{#AppExeName}"; WorkingDir: "{app}"; Comment: "{#AppName}"; Check: CanCreateGroupedStartShortcut
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeName}"; WorkingDir: "{app}"; Comment: "{#AppName}"; Tasks: desktopicon; Check: CanCreateDesktopShortcut

[Run]
Filename: "{app}\{#AppExeName}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent

[Code]
var
  PreviousRustDir: String;

function ReadInstallLocation(const AppId: String): String;
var
  Key: String;
begin
  Result := '';
  Key := 'Software\Microsoft\Windows\CurrentVersion\Uninstall\' + AppId + '_is1';
  if not RegQueryStringValue(HKCU, Key, 'InstallLocation', Result) then
    Exit;
  if Result <> '' then
    Result := RemoveBackslashUnlessRoot(ExpandFileName(Result));
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Destination, OtherDir: String;
begin
  Result := '';
  Destination := RemoveBackslashUnlessRoot(ExpandFileName(ExpandConstant('{app}')));
  PreviousRustDir := ReadInstallLocation('{#RustAppId}');
  { Earlier MicroNoise installers own their own directory and uninstall log. }
  OtherDir := ReadInstallLocation('{6F2B1E7A-3C4D-4A9E-B1F2-8D6C0A5E9B34}');
  if ((OtherDir <> '') and PathSame(Destination, OtherDir)) or
    (FileOrDirExists(AddBackslash(Destination) + '{#AppExeName}') and
      ((PreviousRustDir = '') or not PathSame(Destination, PreviousRustDir))) then
    Result := CustomMessage('OtherInstallDir');
end;

function ShortcutTargets(const Filename, Target: String): Boolean;
var
  Shell, Link: Variant;
  ActualTarget: String;
begin
  Result := False;
  if not FileExists(Filename) then Exit;
  try
    Shell := CreateOleObject('WScript.Shell');
    Link := Shell.CreateShortcut(Filename);
    ActualTarget := Link.TargetPath;
    Result := (ActualTarget <> '') and PathSame(ActualTarget, Target) and (Link.Arguments = '');
  except
    Log('Skipping shortcut with unreadable target: ' + Filename);
  end;
end;

function CanWriteShortcut(const UserLink, CommonLink: String): Boolean;
begin
  Result := (PathSame(UserLink, CommonLink) or not FileOrDirExists(CommonLink)) and
    (not FileOrDirExists(UserLink) or ShortcutTargets(UserLink, ExpandConstant('{app}\{#AppExeName}')));
end;

function CanCreateStartShortcut: Boolean;
begin
  Result := CanWriteShortcut(ExpandConstant('{autoprograms}\{#AppName}.lnk'),
    ExpandConstant('{commonprograms}\{#AppName}.lnk'));
end;

function CanCreateGroupedStartShortcut: Boolean;
begin
  Result := not CanCreateStartShortcut and
    CanWriteShortcut(ExpandConstant('{autoprograms}\{#AppName}\{#AppName}.lnk'),
      ExpandConstant('{commonprograms}\{#AppName}\{#AppName}.lnk'));
end;

function CanCreateDesktopShortcut: Boolean;
begin
  Result := CanWriteShortcut(ExpandConstant('{autodesktop}\{#AppName}.lnk'),
    ExpandConstant('{commondesktop}\{#AppName}.lnk'));
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  OldLink, OldTarget: String;
begin
  if (CurStep <> ssPostInstall) or (PreviousRustDir = '') then Exit;
  OldTarget := AddBackslash(PreviousRustDir) + '{#AppExeName}';
  OldLink := ExpandConstant('{autoprograms}\MicroNoise (Rust).lnk');
  if ShortcutTargets(OldLink, OldTarget) then DeleteFile(OldLink);
  OldLink := ExpandConstant('{autodesktop}\MicroNoise (Rust).lnk');
  if ShortcutTargets(OldLink, OldTarget) then DeleteFile(OldLink);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  RunKey, AppCommand, ActualCommand: String;
begin
  if CurUninstallStep <> usUninstall then
    Exit;
  RunKey := 'Software\Microsoft\Windows\CurrentVersion\Run';
  AppCommand := '"' + ExpandConstant('{app}\{#AppExeName}') + '" --autostart';
  if RegQueryStringValue(HKCU, RunKey, 'MicroNoise.Rust', ActualCommand) and
    (CompareText(AppCommand, ActualCommand) = 0) then
    RegDeleteValue(HKCU, RunKey, 'MicroNoise.Rust');
end;
