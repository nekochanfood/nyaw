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

## インストール

[Releases](https://github.com/nekochanfood/nyaw/releases) で配布しています。

```sh
# Windows
nyaw-<版>-setup.exe

# Linux（deb の場合）
sudo apt install ./nyaw-<版>-amd64.deb
```

ほかの配布形式と手順は、[インストール](docs/installation.md)を参照してください。

### 依存関係

-   **OS**: Windows（x64）または Linux（x86_64、Vulkan 対応の GPU ドライバ）
-   **VR ランタイム**: SteamVR か、対応する OpenXR ランタイム

## 使い方

インストールした nyaw を起動すると、初回はセットアップウィザードが表示されます。

### コマンドライン

```sh
nyaw
```

起動方法とオプションは、[使い方](docs/usage.md)を参照してください。

## 関連ドキュメント

-   [インストール](docs/installation.md)
-   [使い方](docs/usage.md)
-   [VR ランタイム](docs/vr-runtimes.md)
-   [アップデート](docs/update.md)
-   [対応状況](docs/compatibility.md)
-   [ビルドと起動](docs/development/build.md)
-   [配布物の作成](docs/development/packaging.md)

## コントリビューション

質問、不具合の報告、機能の要望は、[Issues](https://github.com/nekochanfood/nyaw/issues) で受け付けています。
変更を提案する場合は、Pull Request を作成する前に Issue で相談してください。

Pull Request の条件と、不具合の報告に添付するログは、[コントリビューション](docs/contributing.md)を参照してください。

### コントリビューター

[![コントリビューター一覧](https://contrib.rocks/image?repo=nekochanfood/nyaw)](https://github.com/nekochanfood/nyaw/graphs/contributors)

## Star History

<a href="https://www.star-history.com/?repos=nekochanfood%2Fnyaw&type=date&legend=top-left">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=nekochanfood/nyaw&type=date&theme=dark&legend=top-left">
    <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=nekochanfood/nyaw&type=date&legend=top-left">
    <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=nekochanfood/nyaw&type=date&legend=top-left">
  </picture>
</a>

## ライセンス

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/license-diagram/images/license-ja-dark.svg">
    <img src="assets/license-diagram/images/license-ja-light.svg" alt="ライセンスの構成図。nyaw アプリとウェブサイトは GPL-3.0-or-later、再利用できる基盤は MIT OR Apache-2.0 で配布しています。名前とロゴには、ブランド資産の利用条件が適用されます。" width="840">
  </picture>
</div>

対象ごとに適用されるライセンスが異なります:

-   **nyaw アプリ本体・ウェブサイト**: [GPL-3.0-or-later](LICENSE-GPL)（[例外](LICENSE-EXCEPTION)あり）
-   **再利用可能な基盤クレート**: [MIT](LICENSE-MIT) OR [Apache-2.0](LICENSE-APACHE)
-   **名前・ロゴなどのブランド資産**: [ブランドの利用規約](LICENSE-BRAND)

サードパーティの素材・ソースコードと、コントローラ画像（`assets/renders`）には、それぞれの利用条件が適用されます。
詳しくは[ライセンス](docs/licensing.md)を参照してください。
