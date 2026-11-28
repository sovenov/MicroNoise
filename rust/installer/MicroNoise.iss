#define AppName "MicroNoise"
#define RustAppId "{290037FA-1C2D-4C09-98C7-D9840577C48F}"
#define AppVersion "1.3.0"
#define AppExeName "MicroNoise.exe"
#define AppPublisher "sovenov"
#define AppURL "https://github.com/sovenov/MicroNoise"
#ifndef SourceDir
  #define SourceDir "..\target\x86_64-pc-windows-msvc\release"
#endif
#ifndef CableDir
  #define CableDir "..\..\VB-Cables"
#endif

#define AppExecutable AddBackslash(SourceDir) + AppExeName
#define VBCableSource AddBackslash(CableDir) + "VB-CABLE_45"
#define VACSource AddBackslash(CableDir) + "Virtual_Audio_Cable_VAC_4.71_Lite"
#if !FileExists(AppExecutable)
  #error Build the Rust release first. MicroNoise.exe was not found in SourceDir.
#endif
#if GetVersionNumbersString(AppExecutable) != (AppVersion + ".0")
  #error Expected the Rust MicroNoise.exe file version to be 1.3.0.0.
#endif
#if !FileExists(VBCableSource + "\VBCABLE_Setup_x64.exe") || !FileExists(VBCableSource + "\vbMmeCable64_win7.inf") || !FileExists(VBCableSource + "\readme.txt")
  #error The complete VB-CABLE_45 package is required in CableDir.
#endif
#if !FileExists(VACSource + "\setup64.exe") || !FileExists(VACSource + "\x64\vrtaucbl.sys") || !FileExists(VACSource + "\license.txt")
  #error The complete Virtual_Audio_Cable_VAC_4.71_Lite package is required in CableDir.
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
SetupMutex=Local\MicroNoise.Rust.Setup.6F31B482
CloseApplications=no
RestartApplications=no

[Languages]
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
ru.OtherInstallDir=В этой папке уже есть другая копия MicroNoise. Выберите другой каталог установки.
en.OtherInstallDir=This folder already contains another copy of MicroNoise. Choose a different installation folder.
ru.CloseRunning=MicroNoise сейчас запущен. Завершить работу программы и продолжить установку?
en.CloseRunning=MicroNoise is running. Close it and continue?
ru.RemovePrevious=Установлена предыдущая версия MicroNoise. Удалить её и продолжить установку?
en.RemovePrevious=A previous version of MicroNoise is installed. Uninstall it and continue?
ru.CannotClose=Завершите работу MicroNoise через значок в трее и запустите установщик снова.
en.CannotClose=Quit MicroNoise from the notification area and run Setup again.
ru.CannotUninstallRunning=Завершите работу MicroNoise через значок в трее и повторите удаление.
en.CannotUninstallRunning=Quit MicroNoise from the notification area and run the uninstaller again.
ru.InvalidPrevious=Не удалось найти установщик удаления предыдущей версии MicroNoise. Удалите её через «Программы и компоненты» и запустите установщик снова.
en.InvalidPrevious=The previous MicroNoise uninstaller could not be verified. Remove the previous version from Programs and Features and run Setup again.
ru.PreviousChanged=Предыдущая установка MicroNoise изменилась. Запустите установщик снова.
en.PreviousChanged=The previous MicroNoise installation changed. Run Setup again.
ru.RemoveFailed=Не удалось завершить удаление предыдущей версии MicroNoise. Проверьте её состояние в «Программах и компонентах».
en.RemoveFailed=The previous MicroNoise version could not finish uninstalling. Check it in Programs and Features.
ru.VirtualCables=Виртуальные аудиокабели
en.VirtualCables=Virtual audio cables
ru.InstallVBCable=Установить VB-CABLE от VB-Audio (Рекомендуется)
en.InstallVBCable=Install VB-CABLE by VB-Audio (Recommended)
ru.InstallVAC=Установить Virtual Audio Cable Lite
en.InstallVAC=Install Virtual Audio Cable Lite
ru.InstallingVBCable=Запуск установщика VB-CABLE…
en.InstallingVBCable=Starting the VB-CABLE installer…
ru.InstallingVAC=Запуск установщика Virtual Audio Cable Lite…
en.InstallingVAC=Starting the Virtual Audio Cable Lite installer…

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked
Name: "installvbcable"; Description: "{cm:InstallVBCable}"; GroupDescription: "{cm:VirtualCables}"; Flags: unchecked checkedonce
Name: "installvac"; Description: "{cm:InstallVAC}"; GroupDescription: "{cm:VirtualCables}"; Flags: unchecked checkedonce

[Files]
Source: "{#AppExecutable}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\runtime\licenses\*.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "{#VBCableSource}\*"; DestDir: "{tmp}\VB-CABLE_45"; Flags: ignoreversion recursesubdirs createallsubdirs deleteafterinstall; Tasks: installvbcable
Source: "{#VACSource}\*"; DestDir: "{tmp}\Virtual_Audio_Cable_VAC_4.71_Lite"; Flags: ignoreversion recursesubdirs createallsubdirs deleteafterinstall; Tasks: installvac

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExeName}"; WorkingDir: "{app}"; Comment: "{#AppName}"; Check: CanCreateStartShortcut
Name: "{autoprograms}\{#AppName}\{#AppName}"; Filename: "{app}\{#AppExeName}"; WorkingDir: "{app}"; Comment: "{#AppName}"; Check: CanCreateGroupedStartShortcut
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeName}"; WorkingDir: "{app}"; Comment: "{#AppName}"; Tasks: desktopicon; Check: CanCreateDesktopShortcut

[Run]
Filename: "{tmp}\VB-CABLE_45\VBCABLE_Setup_x64.exe"; WorkingDir: "{tmp}\VB-CABLE_45"; StatusMsg: "{cm:InstallingVBCable}"; Verb: "runas"; Flags: shellexec waituntilterminated skipifsilent; Tasks: installvbcable
Filename: "{tmp}\Virtual_Audio_Cable_VAC_4.71_Lite\setup64.exe"; WorkingDir: "{tmp}\Virtual_Audio_Cable_VAC_4.71_Lite"; StatusMsg: "{cm:InstallingVAC}"; Verb: "runas"; Flags: shellexec waituntilterminated; Tasks: installvac
Filename: "{app}\{#AppExeName}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent

[Code]
const
  AppInstanceMutex = 'Local\MicroNoise.Rust.6F31B482';
  DashboardClass = 'MicroNoise.Rust.Dashboard';
  UninstallKeyBase = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\';
  RustUninstallKey = UninstallKeyBase + '{#RustAppId}_is1';
  AutorunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  AutorunValue = 'MicroNoise.Rust';
  WaitSignaled = 0;
  WaitTimeout = $102;
  QueryAndSynchronize = $00101000;
  QuitMessage = $0012;

var
  PreviousRustDir, PreviousUninstaller: String;
  RunningProcess: THandle;
  RunningThreadId, RunningProcessId: Cardinal;
  TaskDefaultsApplied, RestoreAutorun: Boolean;

function GetWindowThreadId(Window: HWND; var ProcessId: Cardinal): Cardinal;
  external 'GetWindowThreadProcessId@user32.dll stdcall';
function OpenProcessForSetup(Access: Cardinal; InheritHandle: Boolean; ProcessId: Cardinal): THandle;
  external 'OpenProcess@kernel32.dll stdcall';
function ProcessImage(Process: THandle; Flags: Cardinal; Buffer: String; var Size: Cardinal): Boolean;
  external 'QueryFullProcessImageNameW@kernel32.dll stdcall';
function CloseProcess(Process: THandle): Boolean;
  external 'CloseHandle@kernel32.dll stdcall';
function WaitForProcess(Process: THandle; Milliseconds: Cardinal): Cardinal;
  external 'WaitForSingleObject@kernel32.dll stdcall';
function PostToThread(ThreadId, MessageId: Cardinal; WParam: NativeUInt; LParam: NativeInt): Boolean;
  external 'PostThreadMessageW@user32.dll stdcall';
function VersionInfoSize(Filename: String; var Unused: Cardinal): Cardinal;
  external 'GetFileVersionInfoSizeW@version.dll stdcall';
function LoadVersionInfo(Filename: String; Unused, Size: Cardinal; Data: String): Boolean;
  external 'GetFileVersionInfoW@version.dll stdcall';
function QueryVersionInfo(Data, Key: String; var Address: NativeUInt; var Size: Cardinal): Boolean;
  external 'VerQueryValueW@version.dll stdcall';
function CopyVersionText(Destination: String; Source: NativeUInt; Capacity: Integer): NativeUInt;
  external 'lstrcpynW@kernel32.dll stdcall';

function HasExplicitTaskSelection(const TaskName: String): Boolean;
var
  I, J: Integer;
  Argument, Switch, Name: String;
  Tasks: TStringList;
begin
  Result := True;
  Tasks := TStringList.Create;
  try
    for I := 1 to ParamCount do
    begin
      Argument := ParamStr(I);
      Switch := Lowercase(Argument);
      if Pos('/tasks=', Switch) = 1 then
        Exit;
      if (Pos('/loadinf=', Switch) = 1) and
        (GetIniString('Setup', 'Tasks', '$', ExpandFileName(Copy(Argument, Length('/loadinf=') + 1, Length(Argument)))) <> '$') then
        Exit;
      if Pos('/mergetasks=', Switch) = 1 then
      begin
        Tasks.CommaText := Copy(Switch, Length('/mergetasks=') + 1, Length(Switch));
        for J := 0 to Tasks.Count - 1 do
        begin
          Name := Tasks[J];
          if (Name = TaskName) or (Name = '!' + TaskName) or (Name = '*' + TaskName) then
            Exit;
        end;
      end;
    end;
    Result := False;
  finally
    Tasks.Free;
  end;
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if (CurPageID <> wpSelectTasks) or TaskDefaultsApplied or WizardSilent then
    Exit;

  { Setup has restored the saved tasks. Back/Next must preserve any manual changes. }
  TaskDefaultsApplied := True;
  if not HasExplicitTaskSelection('desktopicon') then
    WizardSelectTasks('desktopicon');
  if not HasExplicitTaskSelection('installvbcable') then
    WizardSelectTasks('installvbcable');
end;

function ReadInstallLocation(const Key: String): String;
begin
  Result := '';
  if not RegQueryStringValue(HKCU, Key, 'InstallLocation', Result) then
    Exit;
  if Result <> '' then
    Result := RemoveBackslashUnlessRoot(ExpandFileName(Result));
end;

function ReadPreviousUninstaller(const Directory: String): String;
var
  Command, Filename, Basename: String;
  I: Integer;
begin
  Result := '';
  if (Directory = '') or not RegQueryStringValue(HKCU, RustUninstallKey, 'UninstallString', Command) then
    Exit;
  if (Length(Command) < 2) or (Command[1] <> '"') or (Command[Length(Command)] <> '"') then
    Exit;
  Filename := Copy(Command, 2, Length(Command) - 2);
  Basename := Lowercase(ExtractFileName(Filename));
  if (Length(Basename) <> Length('unins000.exe')) or
    (Copy(Basename, 1, 5) <> 'unins') or (ExtractFileExt(Basename) <> '.exe') then
    Exit;
  for I := 6 to 8 do
    if (Basename[I] < '0') or (Basename[I] > '9') then
      Exit;
  if PathSame(Filename, AddBackslash(Directory) + Basename) and
    FileExists(Filename) and FileExists(ChangeFileExt(Filename, '.dat')) then
    Result := Filename;
end;

function IsRustAppImage(const Filename: String): Boolean;
var
  Unused, BufferSize, TextSize: Cardinal;
  Address: NativeUInt;
  Buffer, ProductName: String;
begin
  Result := False;
  BufferSize := VersionInfoSize(Filename, Unused);
  if BufferSize = 0 then
    Exit;
  SetLength(Buffer, (BufferSize + 1) div 2);
  if not LoadVersionInfo(Filename, 0, BufferSize, Buffer) then
    Exit;
  if not QueryVersionInfo(Buffer, '\StringFileInfo\040904b0\ProductName', Address, TextSize) or
    (Address = 0) or (TextSize < 2) or (TextSize > 128) then
    Exit;
  SetLength(ProductName, TextSize);
  if CopyVersionText(ProductName, Address, TextSize) = 0 then
    Exit;
  SetLength(ProductName, TextSize - 1);
  Result := (ProductName = '{#AppName}') or (ProductName = 'MicroNoise (Rust)');
end;

function CaptureRunningMicroNoise: Boolean;
var
  Window: HWND;
  ImagePath: String;
  Size: Cardinal;
begin
  Result := False;
  Window := FindWindowByClassName(DashboardClass);
  if Window = 0 then
  begin
    Result := not CheckForMutexes(AppInstanceMutex);
    Exit;
  end;
  RunningThreadId := GetWindowThreadId(Window, RunningProcessId);
  if (RunningThreadId = 0) or (RunningProcessId = 0) then
    Exit;
  RunningProcess := OpenProcessForSetup(QueryAndSynchronize, False, RunningProcessId);
  if RunningProcess = 0 then
    Exit;
  Size := 32768;
  SetLength(ImagePath, Size);
  if not ProcessImage(RunningProcess, 0, ImagePath, Size) then
    Exit;
  SetLength(ImagePath, Size);
  { A portable copy has no registered directory. Require the Rust class and its product resource. }
  Result := IsRustAppImage(ImagePath) and
    ((PreviousRustDir = '') or not PathSame(ExtractFileDir(ImagePath), PreviousRustDir) or
      PathSame(ImagePath, AddBackslash(PreviousRustDir) + '{#AppExeName}'));
end;

procedure ReportSetupError(const MessageName: String);
begin
  Log(CustomMessage(MessageName));
  if not WizardSilent then
    MsgBox(CustomMessage(MessageName), mbError, MB_OK);
end;

function InitializeSetup: Boolean;
begin
  Result := False;
  if RegKeyExists(HKCU, RustUninstallKey) then
  begin
    PreviousRustDir := ReadInstallLocation(RustUninstallKey);
    PreviousUninstaller := ReadPreviousUninstaller(PreviousRustDir);
    if PreviousUninstaller = '' then
    begin
      ReportSetupError('InvalidPrevious');
      Exit;
    end;
  end;
  if not CaptureRunningMicroNoise then
  begin
    ReportSetupError('CannotClose');
    Exit;
  end;
  if WizardSilent and ((RunningProcess <> 0) or (PreviousUninstaller <> '')) then
  begin
    Log('Interactive confirmation is required to close or uninstall MicroNoise.');
    Exit;
  end;
  if (RunningProcess <> 0) and
    (MsgBox(CustomMessage('CloseRunning'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) <> IDYES) then
    Exit;
  if (PreviousUninstaller <> '') and
    (MsgBox(CustomMessage('RemovePrevious'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) <> IDYES) then
    Exit;
  Result := True;
end;

procedure DeinitializeSetup;
begin
  if RunningProcess <> 0 then
    CloseProcess(RunningProcess);
end;

function CloseConfirmedMicroNoise: Boolean;
var
  Window: HWND;
  ProcessId: Cardinal;
begin
  Result := False;
  if (RunningProcess <> 0) and (WaitForProcess(RunningProcess, 0) <> WaitSignaled) then
  begin
    Window := FindWindowByClassName(DashboardClass);
    if (Window = 0) or (GetWindowThreadId(Window, ProcessId) <> RunningThreadId) or
      (ProcessId <> RunningProcessId) or (WaitForProcess(RunningProcess, 0) <> WaitTimeout) then
      Exit;
    { WM_CLOSE hides shipped builds. Their main message loop handles WM_QUIT and drops the audio engine. }
    if not PostToThread(RunningThreadId, QuitMessage, 0, 0) or
      (WaitForProcess(RunningProcess, 12000) <> WaitSignaled) then
      Exit;
  end;
  Result := (FindWindowByClassName(DashboardClass) = 0) and not CheckForMutexes(AppInstanceMutex);
end;

function AutorunCommand(const Directory: String): String;
begin
  Result := '"' + AddBackslash(Directory) + '{#AppExeName}" --autostart';
end;

function RemovePreviousInstallation: Boolean;
var
  ActualCommand, DataFile: String;
  I, ResultCode: Integer;
begin
  Result := False;
  RestoreAutorun := RegQueryStringValue(HKCU, AutorunKey, AutorunValue, ActualCommand) and
    (CompareText(ActualCommand, AutorunCommand(PreviousRustDir)) = 0);
  if not Exec(PreviousUninstaller, '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART', PreviousRustDir,
    SW_HIDE, ewWaitUntilTerminated, ResultCode) or (ResultCode <> 0) then
  begin
    Log('Previous MicroNoise uninstaller returned ' + IntToStr(ResultCode));
    Exit;
  end;
  { Inno's first uninstaller process exits before the second process removes the old executable. }
  DataFile := ChangeFileExt(PreviousUninstaller, '.dat');
  for I := 1 to 60 do
  begin
    if not RegKeyExists(HKCU, RustUninstallKey) and not FileExists(DataFile) and
      not FileExists(PreviousUninstaller) and not FileOrDirExists(AddBackslash(PreviousRustDir) + '{#AppExeName}') then
    begin
      Result := True;
      Exit;
    end;
    Sleep(250);
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Destination, OtherDir, CurrentRustDir: String;
begin
  Result := '';
  Destination := RemoveBackslashUnlessRoot(ExpandFileName(ExpandConstant('{app}')));
  { Earlier MicroNoise installers own their own directory and uninstall log. }
  OtherDir := ReadInstallLocation(UninstallKeyBase + '{6F2B1E7A-3C4D-4A9E-B1F2-8D6C0A5E9B34}_is1');
  if ((OtherDir <> '') and PathSame(Destination, OtherDir)) or
    (FileOrDirExists(AddBackslash(Destination) + '{#AppExeName}') and
      ((PreviousRustDir = '') or not PathSame(Destination, PreviousRustDir))) then
  begin
    Result := CustomMessage('OtherInstallDir');
    Exit;
  end;

  if PreviousUninstaller <> '' then
  begin
    CurrentRustDir := ReadInstallLocation(RustUninstallKey);
    if (CurrentRustDir = '') or not PathSame(CurrentRustDir, PreviousRustDir) or
      (CompareText(ReadPreviousUninstaller(CurrentRustDir), PreviousUninstaller) <> 0) then
    begin
      Result := CustomMessage('PreviousChanged');
      Exit;
    end;
  end else if RegKeyExists(HKCU, RustUninstallKey) then
  begin
    Result := CustomMessage('PreviousChanged');
    Exit;
  end;

  if not CloseConfirmedMicroNoise then
    Result := CustomMessage('CannotClose')
  else if (PreviousUninstaller <> '') and not RemovePreviousInstallation then
    Result := CustomMessage('RemoveFailed');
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
  if RestoreAutorun and not RegValueExists(HKCU, AutorunKey, AutorunValue) then
    if not RegWriteStringValue(HKCU, AutorunKey, AutorunValue, AutorunCommand(ExpandConstant('{app}'))) then
      Log('Could not restore the previous MicroNoise startup registration.');
  OldTarget := AddBackslash(PreviousRustDir) + '{#AppExeName}';
  OldLink := ExpandConstant('{autoprograms}\MicroNoise (Rust).lnk');
  if ShortcutTargets(OldLink, OldTarget) then DeleteFile(OldLink);
  OldLink := ExpandConstant('{autodesktop}\MicroNoise (Rust).lnk');
  if ShortcutTargets(OldLink, OldTarget) then DeleteFile(OldLink);
end;

function InitializeUninstall: Boolean;
begin
  Result := not CheckForMutexes(AppInstanceMutex);
  if not Result then
  begin
    Log(CustomMessage('CannotUninstallRunning'));
    if not UninstallSilent then
      MsgBox(CustomMessage('CannotUninstallRunning'), mbError, MB_OK);
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  ActualCommand: String;
begin
  if CurUninstallStep <> usUninstall then
    Exit;
  if RegQueryStringValue(HKCU, AutorunKey, AutorunValue, ActualCommand) and
    (CompareText(AutorunCommand(ExpandConstant('{app}')), ActualCommand) = 0) then
    RegDeleteValue(HKCU, AutorunKey, AutorunValue);
end;
