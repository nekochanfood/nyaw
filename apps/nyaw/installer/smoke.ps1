# インストーラーを導入して nyaw の起動を確認し、アンインストールする（.github/workflows の windows.yml と release.yml）。
# 引数: インストーラーのあるディレクトリー。システムを変更するため、使い捨ての環境で実行する
param([Parameter(Mandatory)][string]$Dist)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$setup = @(Get-ChildItem -Path $Dist -Filter 'nyaw-*-setup.exe')
if ($setup.Count -ne 1) { throw "expected exactly one nyaw-*-setup.exe in $Dist" }

$work = Join-Path ([IO.Path]::GetTempPath()) "nyaw-smoke-$PID"
$app = Join-Path $work 'app'
New-Item -ItemType Directory -Force $work | Out-Null

# 終了を待ち、正常に終了しなければ失敗にする
function Invoke-Checked([string]$Path, [string[]]$Arguments) {
    $process = Start-Process -FilePath $Path -ArgumentList $Arguments -PassThru
    # ハンドルを先に取得しないと、終了後に ExitCode を読めない
    $null = $process.Handle
    if (-not $process.WaitForExit(180000)) {
        $process.Kill()
        throw "$Path did not finish"
    }
    if ($process.ExitCode -ne 0) { throw "$Path exited with $($process.ExitCode)" }
}

# 実行中の起動元を指定する。待機がタイムアウトしても配置に進まないこと。
Write-Host '== reject update while the previous process is alive'
$waitLog = Join-Path $work 'wait.log'
$waiting = Start-Process -FilePath $setup[0].FullName -ArgumentList @(
    '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/SP-',
    "/WAITPID=$PID", "/DIR=`"$app`"", "/LOG=`"$waitLog`""
) -PassThru
$null = $waiting.Handle
if (-not $waiting.WaitForExit(120000)) {
    $waiting.Kill()
    throw 'Setup did not abort after the wait timed out'
}
if ((Test-Path (Join-Path $app 'nyaw.exe')) -or
    ((Get-Content -Raw $waitLog) -notmatch 'Cannot confirm the previous nyaw process exited')) {
    throw 'Setup did not reject the live process before installing'
}

Write-Host '== install'
Invoke-Checked $setup[0].FullName @(
    '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/SP-',
    "/DIR=`"$app`"", "/LOG=`"$(Join-Path $work 'setup.log')`""
)
$files = 'nyaw.exe', 'phonon.dll', 'steamaudio-THIRDPARTY.md',
    'panther-mozc.exe', 'panther-mozc-THIRDPARTY.html',
    'panther-ime\panther-ime.exe', 'panther-ime\THIRDPARTY.txt', 'panther-ime\hanja.txt',
    'panther-ime\rime\build\pinyin_simp.table.bin', 'panther-ime\rime\opencc\t2tw.json',
    'LICENSE-MPL', 'LICENSE-BRAND', 'LICENSE-MIT', 'LICENSE-APACHE'
foreach ($file in $files) {
    if (-not (Test-Path (Join-Path $app $file))) { throw "$file was not installed" }
}

# 変換エンジンは、標準入力が閉じると学習した内容を保存して終了する
Write-Host '== input method engine'
$profileDir = Join-Path $work 'mozc'
$null | & (Join-Path $app 'panther-mozc.exe') $profileDir
if ($LASTEXITCODE -ne 0) { throw "panther-mozc.exe exited with $LASTEXITCODE" }
if (-not (Test-Path (Join-Path $profileDir 'segment.db'))) { throw 'panther-mozc.exe did not save its data' }
$null | & (Join-Path $app 'panther-ime\panther-ime.exe') (Join-Path $work 'panther-ime')
if ($LASTEXITCODE -ne 0) { throw "panther-ime.exe exited with $LASTEXITCODE" }

# プラグインのパッケージ（.nyawplugin）を nyaw で開く関連付け
Write-Host '== plugin package association'
$classes = 'HKCU:\Software\Classes'
$type = (Get-ItemProperty "$classes\.nyawplugin").'(default)'
if ($type -ne 'nyaw.plugin') { throw ".nyawplugin is associated with '$type'" }
$open = (Get-ItemProperty "$classes\nyaw.plugin\shell\open\command").'(default)'
if ($open -ne "`"$(Join-Path $app 'nyaw.exe')`" `"%1`"") { throw "unexpected open command: $open" }
$icon = (Get-ItemProperty "$classes\nyaw.plugin\DefaultIcon").'(default)'
if ($icon -ne "$(Join-Path $app 'nyaw.exe'),-3") { throw "unexpected icon: $icon" }

# エミュレーターは自分では終了しないため、30秒間動き続ければ成功とする。
# ランナーには音声の出力デバイスがないが、Steam Audio の読み込みはデバイスを開く前に行う
Write-Host '== emulator'
$env:LOCALAPPDATA = Join-Path $work 'localappdata'
# 音声の初期化が終わった時点のログ（debug）で確認する。起動時の診断情報は初期化の完了を待たずに出力される
$env:NYAW_LOG = 'debug'
# CI の Windows は管理者の権限で動き、そのままでは nyaw がプラグインを凍結する。同梱プラグインの読み込みと、パッケージのインストールを
# 確認したいため、凍結しない引数を付ける。
$plugins = '--enable-plugins-if-you-know-what-youre-doing'
$nyaw = Start-Process -FilePath (Join-Path $app 'nyaw.exe') -ArgumentList $plugins, '--novr' -PassThru
$null = $nyaw.Handle
# 動いている nyaw があるときにパッケージを開くと、インストール先に写して、画面を出さずに終わる
Start-Sleep -Seconds 5
$package = Join-Path $work 'Counter Download.nyawplugin'
Compress-Archive -Path (Join-Path $PSScriptRoot '..\plugins\examples\counter') -DestinationPath (Join-Path $work 'counter.zip')
Move-Item (Join-Path $work 'counter.zip') $package
Invoke-Checked (Join-Path $app 'nyaw.exe') @($plugins, "`"$package`"")
$installedPackage = Join-Path $env:LOCALAPPDATA 'nyaw\plugins\net.chanfoo.nyaw.example.counter.nyawplugin'
if (-not (Test-Path $installedPackage)) { throw 'opening the plugin package did not install it' }
$exited = $nyaw.WaitForExit(25000)
if (-not $exited) {
    $nyaw.Kill()
    $nyaw.WaitForExit()
}
$log = Join-Path $env:LOCALAPPDATA 'nyaw\logs\nyaw.log'
if (-not (Test-Path $log)) { throw 'nyaw did not write a log' }
$text = Get-Content -Raw $log
Write-Host $text
if ($exited) { throw "nyaw exited with $($nyaw.ExitCode)" }
if ($text -match 'panic') { throw 'nyaw panicked' }
if ($text -match 'level=error') { throw 'nyaw logged errors' }
# エミュレーターのウィンドウが開き、GPU での合成を開始したこと（画面の内容は確認しない）
if ($text -notmatch 'emulator compositing on GPU') { throw 'the emulator did not start compositing' }
if ($text -notmatch 'audio output state') { throw 'the audio thread did not start' }
if ($text -match 'steam audio unavailable') { throw 'Steam Audio was not loaded' }
# 同梱するプラグインはビルドの引数で指定する。指定を忘れてもビルドは成功するので、読み込まれたことを確認する
foreach ($id in 'net.chanfoo.nyaw.extras.now-playing', 'net.chanfoo.nyaw.extras.qr-reader', 'net.chanfoo.nyaw.extras.watch', 'net.chanfoo.nyaw.extras.theme', 'net.chanfoo.nyaw.extras.key-sound') {
    if ($text -notmatch "plugin loaded.*plugin=$([regex]::Escape($id)) ") { throw "$id was not bundled" }
}

# ほかのアプリの入力欄で変換するためのテキストサービス（`desktop-ime`）は、Windows のリリースに含めない。管理者でも登録できないことを確認する
Write-Host '== text service'
if (Test-Path (Join-Path $app 'panther-tsf')) { throw 'the release build contains the text service' }
$service = 'HKLM:\Software\Classes\CLSID\{6E1B3C50-0F0C-4B57-9E0A-5C6B0A7B8F21}'
$register = Start-Process -FilePath (Join-Path $app 'nyaw.exe') -ArgumentList '--register-ime', 'on' -PassThru -Wait
if ($register.ExitCode -eq 0 -or (Test-Path $service)) { throw 'the release build registered the text service' }

# 更新の機能（`updater`）はビルドの引数で指定する。指定を忘れてもビルドは成功し、その版のユーザーは以後アプリから更新できなくなるので、
# 更新できるビルドであることを確認する。接続できない取得元を指定し、リリースの一覧を取得しようとして失敗することを見る
Write-Host '== updater'
$env:NYAW_UPDATE_URL = 'http://127.0.0.1:1/releases'
$updating = Start-Process -FilePath (Join-Path $app 'nyaw.exe') -ArgumentList '--update' -PassThru
$null = $updating.Handle
if (-not $updating.WaitForExit(60000)) {
    $updating.Kill()
    throw 'nyaw --update did not finish'
}
$env:NYAW_UPDATE_URL = $null
$text = Get-Content -Raw $log
if ($updating.ExitCode -ne 1 -or $text -notmatch 'cannot reach http://127\.0\.0\.1:1/releases') {
    Write-Host $text
    throw 'the release build cannot update itself (is --features-include="updater" missing?)'
}

Write-Host '== uninstall'
Invoke-Checked (Join-Path $app 'unins000.exe') @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART')
# アンインストーラーは自身の複製に処理を引き継いで終了するため、削除の完了を待つ
$installed = Join-Path $app 'nyaw.exe'
for ($i = 0; $i -lt 60 -and (Test-Path $installed); $i++) { Start-Sleep -Seconds 1 }
if (Test-Path $installed) { throw 'uninstalling did not remove nyaw.exe' }
# 関連付けを消すのはアンインストーラーの第2段階で、`nyaw.exe` が消えた後のこともあるので、期限まで待つ
$association = "$classes\nyaw.plugin", "$classes\.nyawplugin"
for ($i = 0; $i -lt 30 -and ($association | Where-Object { Test-Path $_ }); $i++) { Start-Sleep -Seconds 1 }
if (Test-Path "$classes\nyaw.plugin") { throw 'uninstalling did not remove the plugin package association' }
if (Test-Path "$classes\.nyawplugin") { throw 'uninstalling did not remove the .nyawplugin extension' }
Write-Host 'ok'
