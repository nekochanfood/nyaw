# libpanther/subsystems/diagnostics

層: 1 Subsystems

起動時の診断情報（版、ビルド番号、配布形式、OS、カーネル、ウィンドウマネージャ、CPU、GPU、グラフィックス API、VR ランタイム、デバイス、コントローラ、音声出力デバイス、空間音響の方式）を集めて、利用者がバグ報告に貼れる形でログに出力する。版と配布形式・ランタイム・デバイス名はこのクレートでは決めず、呼び出し側が渡す（版は表示形の文字列とビルド番号、ランタイムとデバイス名は接続済みの `vr` バックエンドから、音声は起動した `audio` エンジンから）。

## 主な公開 API

```rust
Info::collect(version, build, runtime, devices, audio);  // version は "v2026.0.5-beta.1" のような表示形
info.format();                             // タブで揃えた塊（1 行 1 項目）
info.log();                                // 塊として logger::info_block! で出す
log(version, build, runtime, devices, audio);              // 集めて出す近道
```

## 書式

項目の順は `Version`、`Build`、`Distribution`、`OS`、`Kernel`、`WM`、`CPU`、`GPU`、`API`、`Runtime`、`Device`、`Controller`、`Audio`、`Spatializer`。ラベルと値の間はタブで、値の開始列を 16 に揃える。コントローラは 1 台につき 1 行（ラベルを繰り返す）。値の分からない項目は行ごと省く。出力は 1 件の塊（`logger` のブロック記録）として出す。先頭はタイムスタンプ・レベル・ターゲットと見出し（`device and environment information`）を持つ通常の logfmt 行で、本体が改行の後に続くため、ログファイルでもそのままの形で残る。

```
Version:        v2026.0.5-beta.1
Build:          466
Distribution:   pacman
OS:             Arch Linux x86_64
Kernel:         Linux 6.6.114.1-microsoft-standard-WSL2
WM:             hyprland
CPU:            13th Gen Intel(R) Core(TM) i5-1334U (12) @ 2.50 GHz
GPU:            NVIDIA RTX 4070 Ti Super
API:            Vulkan 1.4.363
Runtime:        openvr
Device:         Meta Quest 3
Controller:     Oculus Quest3 (Left Controller)
Audio:          USB Audio Device (48000 Hz, 2ch)
Spatializer:    SteamAudio
```

## 配布形式

`Distribution` は実行中のビルドの出所を表す。判別は `update::Package::current` を使い、値の表記は次の通り。

| 実行中のビルド | `Distribution` |
|---|---|
| 配布物から起動していない（`cargo run` / `cargo build` の成果物） | `source` |
| Windows のインストーラーから導入した実行ファイル | `Windows installer` |
| AppImage | `AppImage` |
| tar.gz | `tar.gz` |
| deb | `deb` |
| rpm | `rpm` |
| pkg.tar.zst（pacman） | `pacman` |

Windows は `Package::current` が常にインストーラーになるため、ビルド出力（実行ファイルのパスに `target` を含む）か開発ビルドであれば `source` とする。

## 情報の取得元

- **OS、カーネル、WM、CPU**: Linux は `/etc/os-release`、`/proc/sys/kernel/osrelease`、環境変数、`/proc/cpuinfo`。Windows はレジストリ（`HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion`、`...\CentralProcessor\0`）を `reg.exe` で読み、WM は `DWM` とする。
- **GPU、API**: Linux は Vulkan の物理デバイス（単体 GPU を優先し、版はデバイスの申告）。Windows は DXGI のアダプタで実際に D3D11 デバイスを作り、得られた feature level とアダプタ名を使う（作れなければ表示アダプタの `DriverDesc` に戻る。ソフトウェアレンダラは除く）。
- **Runtime、Device、Controller**: `vr::Runtime` と `VrBackend::device_names`。コントローラの名前はランタイムの申告を入力層の機種名に写す（レンダーモデル名→プロファイルの順）。
- **Audio、Spatializer**: 起動した `audio` エンジンの出力デバイス（名前・サンプルレート・チャンネル数）と空間音響の方式。方式が確定するまで短く待ってから読む（読み込みは別スレッド）。音声側の起動時の出力・方式の info ログは、この塊に寄せて debug にしている（デバイス変更時の再オープンは info のまま）。

## テスト手法

`cargo test -p diagnostics` を実行する。書式、`/etc/os-release`・`cpuinfo`・環境変数・`reg query` 出力の解析、コントローラ名の整形を検証し、このマシンで実際に集められることも確かめる（値は環境によるため形だけ見る）。Linux 側は WSL 上でも同じテストを実行する。
