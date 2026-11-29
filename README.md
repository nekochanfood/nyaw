<div align="center">
  <img src="assets/animations/logo-full/logo-full-light.webp" alt="nyaw" width="540">
</div>

<p align="center"><b>シンプルな VR オーバーレイアプリ</b>🐈</p>

<p align="center">
  <a href="https://github.com/nekochanfood/nyaw/releases/latest"><img src="https://img.shields.io/github/v/release/nekochanfood/nyaw?labelColor=414559&color=babbf1" alt="最新のリリースのバージョン"></a>
  <a href="https://github.com/nekochanfood/nyaw/releases"><img src="https://img.shields.io/github/downloads/nekochanfood/nyaw/total?labelColor=414559&color=babbf1" alt="ダウンロード数の合計"></a>
  <a href="#ライセンス"><img src="https://img.shields.io/badge/license-GPL--3.0--or--later-babbf1?labelColor=414559" alt="アプリのライセンス: GPL-3.0-or-later"></a>
  <a href="https://github.com/nekochanfood/nyaw/actions/workflows/ci.yml?query=branch%3Amain"><img src="https://img.shields.io/github/actions/workflow/status/nekochanfood/nyaw/ci.yml?branch=main&label=CI&labelColor=414559" alt="アプリの CI の状態"></a>
</p>

<p align="center"><a href="https://nyaw.chanfoo.net">くわしくはこちら</a></p>

## ビルドと起動

### 前提環境

ビルドには以下のツールが必要です。

- **Rust** (stable)
- **CMake**
- **C++ コンパイラ**

> [!NOTE]
> Windows 環境で `cmake` に `PATH` が通っていない場合は、環境変数 `CMAKE` に `cmake.exe` の絶対パスを指定してください。

Linux 環境では、上記に加えて **Vulkan 対応 GPU ドライバ** と以下の開発用パッケージが必要です。

- **Arch Linux**
  ```sh
  sudo pacman -S --needed pkgconf alsa-lib fontconfig libx11 curl unzip pipewire libxkbcommon clang
  ```
- **Debian / Ubuntu**
  ```sh
  sudo apt install pkg-config libasound2-dev libfontconfig1-dev libx11-dev curl unzip libpipewire-0.3-dev libxkbcommon-dev libclang-dev
  ```

### 起動コマンド

```sh
cd apps/nyaw

cargo run --release             # VR ランタイムを自動検出して起動
cargo run --release -- --openvr # SteamVR (OpenVR) を指定して起動
cargo run --release -- --openxr # OpenXR を指定して起動
cargo run --release -- --novr   # VR 機器を使わずエミュレーターで起動
```

## Linux の配布物

Linux（x86_64）向けに以下の配布形式を提供しています。いずれの形式も **Vulkan 対応 GPU ドライバ** が必要です。

| ファイル | 対象環境 | 動作要件 | 導入・起動方法 |
| --- | --- | --- | --- |
| `nyaw-<版>-x86_64.AppImage` | 各ディストリビューション | glibc 2.36 以降（Debian 12 相当以降） | `chmod +x` で実行権限を付与して起動 |
| `nyaw-<版>-x86_64.tar.gz` | 各ディストリビューション | glibc 2.36 以降（Debian 12 相当以降） | 展開して `nyaw/nyaw` を起動 |
| `nyaw-<版>-amd64.deb` | Debian / Ubuntu | Debian 12 以降 | `sudo apt install ./nyaw-<版>-amd64.deb` |
| `nyaw-<版>-x86_64.rpm` | Fedora など | Fedora 44 以降 | `sudo dnf install ./nyaw-<版>-x86_64.rpm` |
| `nyaw-<版>-x86_64.pkg.tar.zst` | Arch Linux | 更新済みの Arch Linux | `sudo pacman -U nyaw-<版>-x86_64.pkg.tar.zst` |

> [!NOTE]
> `deb`・`rpm`・`pkg.tar.zst` は依存ライブラリを自動で導入します。`AppImage` と `tar.gz` を利用する場合は、以下のライブラリと FUSE（`AppImage` のみ）がシステムに導入されている必要があります。
>
> - **必要ライブラリ**: ALSA、PipeWire、libxkbcommon、Vulkan ローダー、libX11、libXcursor、libwayland-client、libwayland-cursor
> - **FUSE が使えない環境**: `--appimage-extract-and-run` オプションを付けて起動してください。

### アップデート

アプリ内の設定画面、または `nyaw --update` コマンドで更新できます。コマンドで更新した場合は、`--update` を除いた引数で再起動してください。

- **AppImage / tar.gz**: 実行ファイルを直接置き換えます（配置先への書き込み権限が必要です）。
- **deb / rpm / pkg.tar.zst**: パッケージマネージャー経由で更新します（polkit 認証エージェントが必要です）。

> [!TIP]
> 外部の `appimageupdatetool` を使用する場合は、`--overwrite` を指定して同一ファイルを上書きしてください。別名で保存すると、SteamVR の自動起動に古いファイルパスが残ります。

### SteamVR の自動起動

設定画面のほか、SteamVR の実行中に以下のコマンドで切り替えられます。

```sh
nyaw --steamvr-autostart=on   # 有効化
nyaw --steamvr-autostart=off  # 無効化
```

有効化した時点のファイルパスが登録されるため、実行ファイルを移動・リネームした場合は再度有効化し直してください。

### 配布物の作成

`apps/nyaw` でリリースビルドを行ったあと、`installer/linux.sh` を実行します。引数（`appimage` / `tar` / `deb` / `rpm` / `pacman`）を省略するとすべての形式を作成します。

```sh
cd apps/nyaw
cargo build --release
../../installer/linux.sh
```

- `AppImage` の作成には `mksquashfs` と `zsyncmake` が必要です。
- 作成した配布物が要求する glibc のバージョンは、ビルド環境に依存します。

## 対応状況

OS・VR ランタイムごとの機能対応表および検証状況は [docs/compatibility.md](docs/compatibility.md) を参照してください。

## ライセンス

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/license-diagram/images/license-ja-dark.svg">
    <img src="docs/license-diagram/images/license-ja-light.svg" alt="ライセンスの構成図。nyaw アプリとウェブサイトは GPL-3.0-or-later、再利用できる基盤は MIT OR Apache-2.0 で配布しています。名前とロゴには、ブランド資産の利用条件が適用されます。" width="840">
  </picture>
</div>

対象ごとに適用されるライセンスが異なります。

- **nyaw アプリ本体・ウェブサイト**: [GPL-3.0-or-later](LICENSE-GPL)（[追加許可](LICENSE-EXCEPTION)あり）
- **再利用可能な基盤クレート**: [MIT ライセンス](LICENSE-MIT) OR [Apache-2.0 ライセンス](LICENSE-APACHE)（各クレートの `Cargo.toml` に記載）
- **名前・ロゴなどのブランド資産**: [ブランド資産の利用条件](LICENSE-BRAND)

### 第三者の素材・ソースコード

同梱している第三者の素材・ソースコード（`apps/nyaw/vendor`、フォント、アイコンなど）には、各配置先のライセンスが適用されます。

- **絵文字グラフィック**: [Twemoji](https://github.com/jdecked/twemoji) v17.0.3 の SVG（Graphics: Twitter, Inc. and contributors / [CC BY 4.0](apps/nyaw/crates/design/twemoji/LICENSE-GRAPHICS)）
- **キーボード配列・Compose データ**: [xkeyboard-config](https://gitlab.freedesktop.org/xkeyboard-config/xkeyboard-config) 2.48（[COPYING](apps/nyaw/crates/subsystems/keyboard/data/COPYING)）および libX11 Compose データ（[COPYING-libX11](apps/nyaw/crates/subsystems/keyboard/data/COPYING-libX11)）
- **コントローラ画像（`assets/renders`）**: 上記ライセンスの対象外です。利用条件は [acknowledgements.md](assets/renders/acknowledgements.md) を参照してください。
