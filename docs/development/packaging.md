# 配布物の作成

[← ドキュメントの目次](../README.md)

配布物は、[ビルドできる環境](build.md)で `apps/nyaw` のリリースビルドを行ってから作成します。出力先は `apps/nyaw/target/installer/` です。ファイル名のバージョンには環境変数 `NYAW_VERSION` の値を使い、未設定の場合は `Cargo.toml` の値を使います。

## Windows のインストーラー

インストーラーの作成には [Inno Setup](https://jrsoftware.org/isinfo.php) 6 が必要です。

```sh
cd apps/nyaw
cargo build --release
iscc installer\nyaw.iss
```

## Linux のパッケージ

```sh
cd apps/nyaw
cargo build --release
installer/linux.sh
```

`installer/linux.sh` の引数（`appimage`・`tar`・`deb`・`rpm`・`pacman`）で、作成する形式を選べます。引数を省略すると、すべての形式を作成します。

- **必要なコマンド**: `curl`、`tar`、`objdump`（binutils）。`AppImage` の作成には、`mksquashfs`、`zsyncmake`、`readelf` も必要です。
- **ネットワーク**: AppImage のランタイムと nfpm は、スクリプトが GitHub から取得します。
- **glibc**: 作成した配布物が要求する glibc の版は、ビルドした環境で決まります。CI は、`AppImage`・`tar.gz`・`deb` を Debian 12、`rpm` を Fedora 44、`pkg.tar.zst` を Arch Linux のコンテナでビルドします。

同梱するファイルの方針と更新情報の仕様は、[アプリの AGENT.md](../../apps/nyaw/AGENT.md) の「Linux の配布」を参照してください。
