# 配布物の作成

[← ドキュメントの目次](../README.md)

配布物は、`apps/nyaw` のリリースビルドから作成します。ビルドに必要な環境は、[ビルドと起動](build.md)を参照してください。

## リリースビルド

```sh
cd apps/nyaw
cargo build --release
```

## パッケージの作成

リリースビルドの後に、`apps/nyaw` で OS ごとのコマンドを実行します。生成された配布物は `target/installer/` に出力されます。

ファイル名のバージョンには環境変数 `NYAW_VERSION` の値を使い、未設定の場合は `Cargo.toml` の値を使います。

### Windows

インストーラーの作成には [Inno Setup](https://jrsoftware.org/isinfo.php) 6 が必要です。

```sh
iscc installer\nyaw.iss
```

### Linux

```sh
installer/linux.sh
```

引数（`appimage`・`tar`・`deb`・`rpm`・`pacman`）で、作成する形式を選べます。引数を省略した場合は、すべての形式が作成されます。

- **必要なコマンド**: `curl`、`tar`、`objdump`（binutils）。`AppImage` の作成には、`mksquashfs`、`zsyncmake`、`readelf` も必要です。
- **ネットワーク**: AppImage のランタイムと nfpm は、スクリプトが GitHub から取得します。
- **glibc**: 作成した配布物が要求する glibc の版は、ビルドした環境で決まります。CI は、`AppImage`・`tar.gz`・`deb` を Debian 12、`rpm` を Fedora 44、`pkg.tar.zst` を Arch Linux のコンテナでビルドします。

同梱するファイルの方針と更新情報の仕様は、[アプリの AGENT.md](../../apps/nyaw/AGENT.md) の「Linux の配布」を参照してください。
