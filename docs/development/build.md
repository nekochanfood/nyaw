# ビルドと起動

[← ドキュメントの目次](../README.md)

アプリ（`apps/nyaw`）をソースコードからビルドして起動する手順です。

## 前提環境

### すべての OS

- **Rust**（stable）
- **CMake**
- **C++ コンパイラ**

### Windows

`cmake` に `PATH` が通っていない場合は、環境変数 `CMAKE` に `cmake.exe` の絶対パスを指定してください。

### Linux

Vulkan 対応の GPU ドライバと、以下の開発用パッケージが必要です。

- **Arch Linux**
  ```sh
  sudo pacman -S --needed pkgconf alsa-lib fontconfig libx11 curl unzip pipewire libxkbcommon clang
  ```
- **Debian / Ubuntu**
  ```sh
  sudo apt install pkg-config libasound2-dev libfontconfig1-dev libx11-dev curl unzip libpipewire-0.3-dev libxkbcommon-dev libclang-dev
  ```

> [!NOTE]
> Debian 12 の `libpipewire-0.3-dev`（0.3.65）ではビルドできません。`bookworm-backports` を追加して、backports 版を導入してください。

## 起動

```sh
cd apps/nyaw
cargo run --release
```

### VR ランタイム

VR ランタイムは、`cargo run --release -- --openvr` のように引数で指定します。

| 引数 | VR ランタイム |
| --- | --- |
| なし | 自動で検出する（SteamVR を優先する） |
| `--openvr` | SteamVR（OpenVR）を優先する |
| `--openxr` | OpenXR を優先する |
| `--novr` | VR 機器を使わないエミュレーター（novr） |

novr は、VR 機器のない環境での開発とテストに使います。デバッグビルドでは、ランタイムを指定せずに起動して VR ランタイムに接続できなかった場合、自動的に novr で起動します。リリースビルドで novr を使うには、`--novr` の指定が必要です。

## ログ

ログは、標準エラー出力とログファイルに出力します。ログレベルは、環境変数 `NYAW_LOG`（`trace`・`debug`・`info`・`warn`・`error`。既定は `info`）で指定します。

### Windows

ログファイルは `%LOCALAPPDATA%\nyaw\logs\nyaw.log` です。リリースビルドではコンソールが表示されないため、標準エラー出力を端末や新しいコンソールで確認するには `--console` を指定します。

### Linux

ログファイルは `$XDG_STATE_HOME/nyaw/logs/nyaw.log`（`XDG_STATE_HOME` の既定は `~/.local/state`）です。

## プロファイラ

`--profile` を指定すると、プロファイラが有効になります。計測結果は、ログファイルと同じ場所の `profile.csv` に書き出します。`--profile=<パス>` で出力先を変更できます。

## 関連する文書

- [アプリの AGENT.md](../../apps/nyaw/AGENT.md): アーキテクチャ、ログ設計、テスト手法
- [ルートの AGENT.md](../../AGENT.md): `pnpm install` で Cargo の依存を取得する構成と、その場合に必要な Cargo の版
