#ifndef PayloadDirectory
  #error PayloadDirectory is required.
#endif
#ifndef PackageVersion
  #error PackageVersion is required.
#endif
#ifndef PackageOutput
  #error PackageOutput is required.
#endif
#ifndef WebViewBootstrapper
  #error WebViewBootstrapper is required.
#endif

[Setup]
AppId={{8D254C16-8C42-4AAB-966B-1A73538F458A}
AppName=学习任务中心 Rust
AppVersion={#PackageVersion}
AppVerName=学习任务中心 Rust {#PackageVersion} 开发预览
AppPublisher=Study Task Hub
AppPublisherURL=https://github.com/11suixing11/study-task-hub
AppSupportURL=https://github.com/11suixing11/study-task-hub/issues
DefaultDirName={localappdata}\Programs\StudyTaskHub-Rust\{#PackageVersion}
DefaultGroupName=学习任务中心 Rust
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
DisableProgramGroupPage=yes
DisableWelcomePage=no
UsePreviousAppDir=no
UninstallDisplayIcon={app}\StudyTaskHub-Rust.exe
OutputDir={#PackageOutput}
OutputBaseFilename=StudyTaskHub-Rust-{#PackageVersion}-windows-x64-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=no
RestartApplications=no
SetupMutex=StudyTaskHub.Rust.Setup
Uninstallable=not IsolatedInstall
CreateUninstallRegKey=not IsolatedInstall

[Languages]
Name: "chinesesimp"; MessagesFile: "compiler:Default.isl,../windows/ChineseSimplified.isl"

[Tasks]
Name: "desktopicon"; Description: "创建桌面快捷方式"; GroupDescription: "快捷方式："

[Files]
Source: "{#PayloadDirectory}\*"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#WebViewBootstrapper}"; DestName: "MicrosoftEdgeWebview2Setup.exe"; Flags: dontcopy

[Icons]
Name: "{userprograms}\学习任务中心 Rust"; Filename: "{app}\StudyTaskHub-Rust.exe"; WorkingDir: "{app}"; Check: not IsolatedInstall
Name: "{userdesktop}\学习任务中心"; Filename: "{app}\StudyTaskHub-Rust.exe"; WorkingDir: "{app}"; Tasks: desktopicon; Check: not IsolatedInstall
Name: "{group}\卸载学习任务中心 Rust"; Filename: "{uninstallexe}"; Check: not IsolatedInstall

[Run]
Filename: "{app}\StudyTaskHub-Rust.exe"; Description: "启动学习任务中心"; Flags: nowait postinstall skipifsilent

[Code]
function IsolatedInstall: Boolean;
begin
  Result := ExpandConstant('{param:ISOLATEDINSTALL|0}') = '1';
end;

function InitializeSetup: Boolean;
begin
  Result := not IsolatedInstall or (ExpandConstant('{param:DIR|}') <> '');
end;

function WebViewPresent: Boolean;
var
  Version: String;
  ClientKey: String;
begin
  ClientKey := 'Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';
  Result := (RegQueryStringValue(HKCU, ClientKey, 'pv', Version) and (Version <> '') and (Version <> '0.0.0.0'))
    or (RegQueryStringValue(HKLM32, ClientKey, 'pv', Version) and (Version <> '') and (Version <> '0.0.0.0'))
    or (RegQueryStringValue(HKLM64, ClientKey, 'pv', Version) and (Version <> '') and (Version <> '0.0.0.0'));
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ExitCode: Integer;
begin
  Result := '';
  if WebViewPresent then Exit;
  if IsolatedInstall then
  begin
    Result := '隔离安装验证需要已安装的 WebView2，不会修改系统运行环境。';
    Exit;
  end;
  ExtractTemporaryFile('MicrosoftEdgeWebview2Setup.exe');
  if not Exec(ExpandConstant('{tmp}\MicrosoftEdgeWebview2Setup.exe'), '/silent /install', '', SW_HIDE, ewWaitUntilTerminated, ExitCode) then
  begin
    Result := '无法启动 Microsoft WebView2 安装。请联网后重试。';
    Exit;
  end;
  if (ExitCode <> 0) and (ExitCode <> 3010) then
  begin
    Result := 'Microsoft WebView2 安装未完成，错误码：' + IntToStr(ExitCode);
    Exit;
  end;
  if ExitCode = 3010 then NeedsRestart := True;
  if not WebViewPresent then
    Result := '尚未检测到 Microsoft WebView2。请完成运行环境安装后重试。';
end;
