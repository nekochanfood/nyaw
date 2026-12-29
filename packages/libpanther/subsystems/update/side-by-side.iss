; PantherApp は拡張子を除いた実行ファイル名。関連付けやショートカットは Check: not Staging で通常のインストールに限る。
[Setup]
Uninstallable=not Staging

[InstallDelete]
Type: files; Name: "{app}\{#PantherApp}-versions\current"; Check: not Staging

[UninstallDelete]
Type: filesandordirs; Name: "{app}\{#PantherApp}-versions"

[Code]
function Staging: Boolean;
begin
  Result := ExpandConstant('{param:STAGE|0}') = '1';
end;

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
  if not Result then Log('Cannot confirm the previous {#PantherApp} process exited; aborting update.');
end;

function Relaunch: Boolean;
begin
  Result := not Staging and (ExpandConstant('{param:RELAUNCH|0}') = '1');
end;
