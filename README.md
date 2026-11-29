<h1 align="center">
  <img src="assets/animations/logo-full/logo-full-light.webp" alt="nyaw" width="364">
</h1>

<p align="center">nyaw は、VR 空間にパネルを表示して操作するオーバーレイアプリです。</p>

主な機能は次のとおりです。

-   手首の時計とダッシュボード
-   画面の配信と、配信中の画面の操作
-   再生中のメディアの表示と操作
-   OS の通知の表示
-   仮想キーボードによる文字入力

使える機能は OS と VR ランタイムによって異なります。詳しくは[対応状況](docs/compatibility.md)を参照してください。

## インストール

[Releases](https://github.com/nekochanfood/nyaw/releases) で配布しています。Linux 向けのファイルは、2026.0.5-beta.3 以降のリリースにあります。`<版>` はバージョン番号です。

```sh
# Windows
nyaw-<版>-setup.exe

# Linux（deb の場合）
sudo apt install ./nyaw-<版>-amd64.deb
```

ほかの配布形式と手順は、[インストールの文書](docs/installation.md)を参照してください。

### 依存関係

-   **OS**: Windows（x64）または Linux（x86_64、Vulkan 対応の GPU ドライバ）
-   **VR ランタイム**: SteamVR か、対応する OpenXR ランタイム

## 使い方

インストールした nyaw を起動すると、初回はセットアップウィザードが表示されます。

### コマンドライン

```sh
nyaw
```

起動方法とオプションは、[使い方の文書](docs/usage.md)を参照してください。

## ドキュメント

-   [インストール](docs/installation.md): 動作要件と、配布形式ごとの手順
-   [使い方](docs/usage.md): OS ごとの起動方法と、コマンドライン
-   [VR ランタイム](docs/vr-runtimes.md): SteamVR の自動起動と、OpenXR の条件
-   [アップデート](docs/update.md): 更新の方法と、チャンネル
-   [対応状況](docs/compatibility.md): OS と VR ランタイムごとの機能対応表
-   [ビルドと起動](docs/development/build.md): ビルドに必要な環境と、開発中の起動方法
-   [配布物の作成](docs/development/packaging.md): Windows のインストーラーと Linux のパッケージの作成

## Star History

<a href="https://www.star-history.com/?repos=nekochanfood%2Fnyaw&type=date&legend=top-left">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=nekochanfood/nyaw&type=date&theme=dark&legend=top-left">
    <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=nekochanfood/nyaw&type=date&legend=top-left">
    <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=nekochanfood/nyaw&type=date&legend=top-left">
  </picture>
</a>

## コントリビューション

質問、不具合の報告、機能の要望は、[Issues](https://github.com/nekochanfood/nyaw/issues) で受け付けています。変更を提案する場合は、Pull Request を作成する前に Issue で相談してください。

Pull Request の条件と、不具合の報告に添付するログは、[コントリビューションの文書](docs/contributing.md)を参照してください。

### コントリビューター

[![nyaw のコントリビューターの一覧](https://contrib.rocks/image?repo=nekochanfood/nyaw)](https://github.com/nekochanfood/nyaw/graphs/contributors)

## ライセンス

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/license-diagram/images/license-ja-dark.svg">
    <img src="assets/license-diagram/images/license-ja-light.svg" alt="ライセンスの構成図。nyaw アプリとウェブサイトは GPL-3.0-or-later、再利用できる基盤は MIT OR Apache-2.0 で配布しています。名前とロゴには、ブランド資産の利用条件が適用されます。" width="840">
  </picture>
</div>

対象ごとに適用されるライセンスが異なります。著作権表示は Copyright (c) 2026 nekochanfood です。

-   **nyaw アプリ本体・ウェブサイト**: [GPL-3.0-or-later](LICENSE-GPL)（[追加許可](LICENSE-EXCEPTION)あり）
-   **再利用可能な基盤クレート**: [MIT](LICENSE-MIT) OR [Apache-2.0](LICENSE-APACHE)（各クレートの `Cargo.toml` に記載）
-   **名前・ロゴなどのブランド資産**: [ブランド資産の利用条件](LICENSE-BRAND)

第三者の素材・ソースコードと、コントローラ画像（`assets/renders`）には、それぞれの利用条件が適用されます。詳しくは[ライセンスの文書](docs/licensing.md)を参照してください。
