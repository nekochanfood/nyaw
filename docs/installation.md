# インストール

[← ドキュメントの目次](README.md)

[Releases](https://github.com/nekochanfood/nyaw/releases) から、環境に合うファイルをダウンロードしてください。ファイル名の `<版>` にはバージョン番号が入ります。

## 動作要件

SteamVR か、対応する OpenXR ランタイムが必要です。条件と使える機能の違いは [VR ランタイム](vr-runtimes.md)を参照してください。OS ごとの要件は次のとおりです。

### Windows の動作要件

x64 版の Windows が必要です。

### Linux の動作要件

x86_64 の環境と、Vulkan 対応の GPU ドライバが必要です。配布形式ごとの glibc などの要件は、[Linux へのインストール](#linux-へのインストール)の表を参照してください。

`deb`・`rpm`・`pkg.tar.zst` を使う場合は、パッケージマネージャーが依存ライブラリも自動で導入します。`AppImage` と `tar.gz` を使う場合は、次のライブラリを事前に導入してください。

-   **必要なライブラリ**: ALSA、PipeWire、libxkbcommon、Vulkan ローダー、libX11、libXcursor、libwayland-client、libwayland-cursor
-   **FUSE（`AppImage` のみ）**: 実行に FUSE が必要です。FUSE が使えない環境では、`--appimage-extract-and-run` オプションを付けて起動してください。

## Windows へのインストール

`nyaw-<版>-setup.exe` を実行してください。現在のユーザーのフォルダ（`%LOCALAPPDATA%\Programs\nyaw`）にインストールされるため、管理者権限は不要です。インストール後はスタートメニューから起動できます。

## Linux へのインストール

Linux 向けのファイルは、2026.0.5-beta.3 以降のリリースに添付されています。

| ファイル | 対象環境 | 動作要件 |
| --- | --- | --- |
| `nyaw-<版>-x86_64.AppImage` | 各ディストリビューション | glibc 2.36 以降（Debian 12 相当以降） |
| `nyaw-<版>-x86_64.tar.gz` | 各ディストリビューション | glibc 2.36 以降（Debian 12 相当以降） |
| `nyaw-<版>-amd64.deb` | Debian / Ubuntu | Debian 12 以降 |
| `nyaw-<版>-x86_64.rpm` | Fedora など | Fedora 44 以降 |
| `nyaw-<版>-x86_64.pkg.tar.zst` | Arch Linux | 更新済みの Arch Linux |

配布形式に合わせて、次のいずれかを実行してください。

```sh
# AppImage: 実行権限を付与します
chmod +x nyaw-<版>-x86_64.AppImage

# tar.gz: 展開します
tar -xzf nyaw-<版>-x86_64.tar.gz

# Debian / Ubuntu
sudo apt install ./nyaw-<版>-amd64.deb

# Fedora など
sudo dnf install ./nyaw-<版>-x86_64.rpm

# Arch Linux
sudo pacman -U nyaw-<版>-x86_64.pkg.tar.zst
```
