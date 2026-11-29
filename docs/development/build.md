# ビルドと起動

[← ドキュメントの目次](../README.md)

アプリ（`apps/nyaw`）をソースコードからビルドして起動する手順です。

## 前提環境

ビルドには以下のツールが必要です。

- **Rust**（stable）
- **CMake**
- **C++ コンパイラ**

> [!NOTE]
> Windows で `cmake` に `PATH` が通っていない場合は、環境変数 `CMAKE` に `cmake.exe` の絶対パスを指定してください。

### Linux の追加要件

Linux では、上記に加えて Vulkan 対応の GPU ドライバと、以下の開発用パッケージが必要です。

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

cargo run --release             # VR ランタイムを自動検出して起動
cargo run --release -- --openvr # SteamVR（OpenVR）を優先して起動
cargo run --release -- --openxr # OpenXR を優先して起動
cargo run --release -- --novr   # VR 機器を使わず、エミュレーターで起動
```

エミュレーター（novr）は、VR 機器のない環境での開発とテストに使います。ランタイムの指定がないデバッグビルドは、VR ランタイムに接続できなければ novr で起動します。リリースビルドで novr を使うには、`--novr` の指定が必要です。

## 開発用の指定

| 指定 | 内容 |
| --- | --- |
| `--console` | ログを端末か新しいコンソールに出力する（Windows のリリースビルドはコンソールを表示しない） |
| `--profile`、`--profile=<パス>` | プロファイラを有効にする。出力先を省略すると、ログの保存先の `profile.csv` に書き出す |
| 環境変数 `NYAW_LOG` | ログレベル（`trace`・`debug`・`info`・`warn`・`error`。既定は `info`） |

## 関連する文書

- [アプリの AGENT.md](../../apps/nyaw/AGENT.md): アーキテクチャ、ログ設計、テスト手法
- [ルートの AGENT.md](../../AGENT.md): `pnpm install` で Cargo の依存を取得する構成と、その場合に必要な Cargo の版
