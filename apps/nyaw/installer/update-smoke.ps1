# ビルド済みの依存ファイルと、終了を制御できるテスト用の実行ファイルを使う。
param([string]$Artifacts = "$PSScriptRoot\..\target\release")
$ErrorActionPreference = 'Stop'
$work = Join-Path ([IO.Path]::GetTempPath()) ("nyaw update " + [guid]::NewGuid())
$repo = (Resolve-Path "$PSScriptRoot\..\..\..").Path
$client = "$work\apps\nyaw"
$release = "$client\target\release"
New-Item -ItemType Directory -Path $release,"$client\installer","$work\assets\icons","$work\packages\libpanther" | Out-Null
$shared = "$work\packages\libpanther\subsystems\update"
New-Item -ItemType Directory -Path $shared | Out-Null
Copy-Item "$repo\packages\libpanther\subsystems\update\side-by-side.iss" $shared
Copy-Item "$PSScriptRoot\nyaw.iss" "$client\installer"
Copy-Item "$repo\assets\icons\nyaw-light.ico" "$work\assets\icons"
Copy-Item "$repo\LICENSE-BRAND" $work
Copy-Item "$repo\packages\libpanther\LICENSE-*" "$work\packages\libpanther"
Copy-Item "$PSScriptRoot\..\LICENSE" $client
foreach ($item in 'phonon.dll','steamaudio-THIRDPARTY.md','panther-mozc.exe','panther-mozc-THIRDPARTY.html','panther-ime') {
    Copy-Item "$Artifacts\$item" $release -Recurse
}
rustc --edition 2024 "$PSScriptRoot\update-smoke.rs" -o "$work\nyaw.exe"
if ($LASTEXITCODE) { throw 'rustc failed' }
Copy-Item "$work\nyaw.exe" $release
$env:NYAW_VERSION = '2026.0.2'
iscc /Q "$client\installer\nyaw.iss"
if ($LASTEXITCODE) { throw 'iscc failed' }
& "$work\nyaw.exe" "$client\target\installer\nyaw-2026.0.2-setup.exe"
if ($LASTEXITCODE) { throw 'live update failed' }
for ($i = 0; $i -lt 100 -and !(Test-Path "$work\started"); $i++) { Start-Sleep -Milliseconds 100 }
if (!(Test-Path "$work\started")) { throw 'relaunch failed' }
# 再起動を選ばずに終了し、通常の起動先から新版を開く。
$deferred = "$work\deferred"
New-Item -ItemType Directory -Path $deferred | Out-Null
Copy-Item "$work\nyaw.exe" $deferred
& "$deferred\nyaw.exe" "$client\target\installer\nyaw-2026.0.2-setup.exe" --defer
if ($LASTEXITCODE -or (Test-Path "$deferred\started")) { throw 'deferred update failed' }
& "$deferred\nyaw.exe" --novr 'argument with spaces' "$deferred\started"
if ($LASTEXITCODE) { throw 'normal launch failed' }
for ($i = 0; $i -lt 100 -and !(Test-Path "$deferred\started"); $i++) { Start-Sleep -Milliseconds 100 }
if (!(Test-Path "$deferred\started")) { throw 'next launch failed' }
Write-Host "Live update, restart and next launch passed in $work"
