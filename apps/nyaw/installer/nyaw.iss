; nyaw のインストーラー。`cargo nyaw build --release --features-exclude="..." --bundle-plugins="..."` の後に `iscc installer\nyaw.iss`（CI は release.yml）
; インストール先が %LOCALAPPDATA%\nyaw のため、管理者権限なしでユーザー単位にインストールする
; アプリの更新（crates/updater）は `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP- /WAITPID=<pid> /RELAUNCH=1 "/ARGS=<引数>" /LOG=<ダウンロード先>\installer.log` で実行する

; バージョンはリリースワークフローがタグから渡す（NYAW_VERSION。`2026.0.1-beta.1` や `2026.0.1-patch.1` など）。未設定であれば Cargo.toml の値。
; pkgid は `path+file:///…#2026.0.1`（ディレクトリ名が違うと `#nyaw@2026.0.1`）
#define AppVersion GetEnv("NYAW_VERSION")
#if AppVersion == ""
  #define PkgId ExecAndGetFirstLine("cmd.exe", "/c cargo pkgid -p nyaw", SourcePath + "..")
  #if PkgId == ""
    #error cargo pkgid -p nyaw が失敗
  #endif
  #define AppVersion Copy(PkgId, RPos("#", PkgId) + 1)
  #if RPos("@", AppVersion) > 0
    #define AppVersion Copy(AppVersion, RPos("@", AppVersion) + 1)
  #endif
#endif

[Setup]
; 変更するとアップデートが別アプリとして扱われる
AppId={{53D987D4-058F-43C8-89EF-DCAC399771A0}
AppName=nyaw
AppVersion={#AppVersion}
AppPublisher=nekochanfood
AppPublisherURL=https://github.com/nekochanfood/nyaw
DefaultDirName={localappdata}\Programs\nyaw
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
UninstallDisplayIcon={app}\nyaw.exe
SetupIconFile=..\..\..\assets\icons\nyaw-light.ico
OutputDir=..\target\installer
; アプリの更新はリリースに添付されたこの名前のファイルをインストールする（crates/updater の is_installer）
OutputBaseFilename=nyaw-{#AppVersion}-setup
Compression=lzma2
SolidCompression=yes
; 終了確認で更新を中止した場合の理由を記録する（実際の更新では /LOG の指定が優先される）
SetupLogging=yes
; プラグインのパッケージ（.nyawplugin）の関連付けを登録したことを、エクスプローラーに知らせる
ChangesAssociations=yes

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "ja"; MessagesFile: "compiler:Languages\Japanese.isl"

[CustomMessages]
en.TextServiceRemains=The nyaw input method is still registered on this PC. Removing it needs administrator permission.%n%nChoose Retry to try again, or Cancel to uninstall nyaw and leave it registered.
ja.TextServiceRemains=nyaw の入力メソッドの登録が、この PC に残っています。登録を解くには管理者の許可が必要です。%n%nもう一度試すには「再試行」を、登録を残したまま nyaw を削除するには「キャンセル」を選んでください。

[Files]
Source: "..\target\release\nyaw.exe"; DestDir: "{app}"; Flags: ignoreversion
; Steam Audio。`cargo build` で packages/libpanther/subsystems/audio/build.rs が配置する。存在しなければ（ダウンロード失敗時）ここでエラーになる
Source: "..\target\release\phonon.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\steamaudio-THIRDPARTY.md"; DestDir: "{app}"; Flags: ignoreversion
; 日本語の変換エンジン。.github/workflows/mozc.yml（手元では packages/libpanther/subsystems/ime/mozc/build.sh）が配置する。存在しなければここでエラーになる
Source: "..\target\release\panther-mozc.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\panther-mozc-THIRDPARTY.html"; DestDir: "{app}"; Flags: ignoreversion
; 中国語と韓国語の変換エンジン。`cargo build` で packages/libpanther/subsystems/ime/build.rs が配置する。存在しなければここでエラーになる
Source: "..\target\release\panther-ime\*"; DestDir: "{app}\panther-ime"; Flags: ignoreversion recursesubdirs
; ほかのアプリの入力欄で変換するためのテキスト サービス。設定で有効にすると、nyaw が管理者の許可を得て Program Files に写し、登録する。
; desktop-ime を外したビルドでは作らないので、無ければ入れない
Source: "..\target\release\panther-tsf\*"; DestDir: "{app}\panther-tsf"; Flags: ignoreversion skipifsourcedoesntexist
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE-MPL"
Source: "..\..\..\LICENSE-BRAND"; DestDir: "{app}"
Source: "..\..\..\packages\libpanther\LICENSE-MIT"; DestDir: "{app}"
Source: "..\..\..\packages\libpanther\LICENSE-APACHE"; DestDir: "{app}"

; 以前の版が配置した GPL のライセンス文と、テキスト サービスの DLL（含める版では、この後に入れ直す）。更新先に残さない
[InstallDelete]
Type: filesandordirs; Name: "{app}\panther-tsf"
Type: files; Name: "{app}\LICENSE-GPL"
Type: files; Name: "{app}\LICENSE-EXCEPTION"

; SteamVR に登録した vrmanifest（packages/libpanther/subsystems/vr/AGENT.md の「SteamVR のアプリ登録」）。削除された nyaw を SteamVR が自動起動しないように
[UninstallDelete]
Type: files; Name: "{localappdata}\nyaw\openvr\nekochanfood.nyaw.vrmanifest"

; プラグインのパッケージ（.nyawplugin）を開くと、nyaw がインストール先に写す（crates/plugins/AGENT.md の「インストールと許可」）。
; 利用者ごとのインストールなので HKCU（HKA）に書く
[Registry]
; 拡張子の既定値は、アンインストールのときに、まだ nyaw の値なら消す（CurUninstallStepChanged。ほかのアプリが後から登録した値は残す）
Root: HKA; Subkey: "Software\Classes\.nyawplugin"; ValueType: string; ValueName: ""; ValueData: "nyaw.plugin"
Root: HKA; Subkey: "Software\Classes\nyaw.plugin"; ValueType: string; ValueName: ""; ValueData: "nyaw plugin"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\nyaw.plugin\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\nyaw.exe,-3"
Root: HKA; Subkey: "Software\Classes\nyaw.plugin\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\nyaw.exe"" ""%1"""

[Icons]
Name: "{autoprograms}\nyaw"; Filename: "{app}\nyaw.exe"

[Run]
Filename: "{app}\nyaw.exe"; Description: "{cm:LaunchProgram,nyaw}"; Flags: nowait postinstall skipifsilent
; アプリの更新は、インストール完了後にアプリを元の引数（`--novr` など）で再起動する
Filename: "{app}\nyaw.exe"; Parameters: "{param:ARGS|}"; Flags: nowait; Check: Relaunch

[Code]
const
  SYNCHRONIZE = $00100000;

// ponytail: ハンドルを Integer で受けるのは Setup が 32 ビット（Inno Setup 6）だから。64 ビットの Setup にするなら NativeInt に

function OpenProcess(Access: Integer; Inherit: Integer; Pid: Integer): Integer;
  external 'OpenProcess@kernel32.dll stdcall';
function WaitForSingleObject(Handle: Integer; Milliseconds: Integer): Integer;
  external 'WaitForSingleObject@kernel32.dll stdcall';
function CloseHandle(Handle: Integer): Integer;
  external 'CloseHandle@kernel32.dll stdcall';

// 起動元が設定を保存中のままなら、ファイルを置き換えない。
function InitializeSetup: Boolean;
var
  Param: String;
  Pid, Process: Integer;
begin
  Param := ExpandConstant('{param:WAITPID|}');
  Result := Param = '';
  if Result then Exit;
  Pid := StrToIntDef(Param, 0);
  if Pid <= 0 then Exit;
  Process := OpenProcess(SYNCHRONIZE, 0, Pid);
  if Process = 0 then
    // 有効な PID が既に終了していれば ERROR_INVALID_PARAMETER。
    Result := DLLGetLastError = 87
  else
  begin
    Result := WaitForSingleObject(Process, 60000) = 0;
    CloseHandle(Process);
  end;
  if not Result then Log('Cannot confirm the previous nyaw process exited; aborting update.');
end;

function Relaunch: Boolean;
begin
  Result := ExpandConstant('{param:RELAUNCH|0}') = '1';
end;

// 設定で登録したテキスト サービスは PC 全体のものなので、ファイルを消す前に、管理者の許可を求めて登録を解く。
// 解けなければ、もう一度試すかを尋ねる（nyaw.exe を消した後では解けない）。残っても、nyaw が動いていない間は選択されない。CLSID は packages/libpanther/subsystems/ime/src/desktop/windows.rs と同じ
procedure UnregisterTextService;
var
  Code: Integer;
begin
  // 64 ビットと 32 ビットのどちらかに残っていれば解く（解除が途中で失敗すると、片方だけ残る）。
  if not RegKeyExists(HKLM64, 'Software\Classes\CLSID\{6E1B3C50-0F0C-4B57-9E0A-5C6B0A7B8F21}') and
     not RegKeyExists(HKLM32, 'Software\Classes\CLSID\{6E1B3C50-0F0C-4B57-9E0A-5C6B0A7B8F21}') then
    Exit;
  while not ShellExec('runas', ExpandConstant('{app}\nyaw.exe'), '--register-ime off', '', SW_HIDE, ewWaitUntilTerminated, Code) or (Code <> 0) do
  begin
    Log('The text service is still registered.');
    if UninstallSilent then
      Exit;
    if SuppressibleMsgBox(CustomMessage('TextServiceRemains'), mbError, MB_RETRYCANCEL, IDCANCEL) <> IDRETRY then
      Exit;
  end;
end;

// プラグインのパッケージ（.nyawplugin）の関連付けの既定値は、nyaw の値のままのときだけ消す
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Value: String;
begin
  if CurUninstallStep = usUninstall then
    UnregisterTextService;
  if CurUninstallStep <> usPostUninstall then
    Exit;
  if RegQueryStringValue(HKA, 'Software\Classes\.nyawplugin', '', Value) and (Value = 'nyaw.plugin') then
  begin
    RegDeleteValue(HKA, 'Software\Classes\.nyawplugin', '');
    RegDeleteKeyIfEmpty(HKA, 'Software\Classes\.nyawplugin');
  end;
end;
