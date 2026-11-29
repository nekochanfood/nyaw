<p align="center">
  <img src="assets/animations/logo-full/logo-full-light.webp" alt="nyaw" width="364">
</p>
<p align="center">VR オーバーレイアプリ</p>

## ビルドと起動

### 前提環境

ビルドには以下の環境が必要です。

- Rust (stable)
- cmake（OpenXR ローダーおよび OpenVR バインディングのビルドに使用）
- C++ コンパイラ

> [!NOTE]
> Windows 環境で cmake が `PATH` に通っていない場合は、環境変数 `CMAKE` に実行ファイルの絶対パス（例: Visual Studio 同梱の `cmake.exe`）を指定してください。

### 起動コマンド

```sh
cd apps/nyaw

# VR ランタイムを自動検出して起動
cargo run --release

# SteamVR (OpenVR) を指定して起動
cargo run --release -- --openvr

# OpenXR を指定して起動
cargo run --release -- --openxr

# VR 機器を使わずエミュレーター（novr）で起動
cargo run --release -- --novr
```

## ライセンス

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/license-diagram/images/license-ja-dark.svg">
    <img src="docs/license-diagram/images/license-ja-light.svg" alt="ライセンスの構成図。nyaw アプリとウェブサイトは GPL-3.0-or-later、再利用できる基盤は MIT OR Apache-2.0 で配布しています。名前とロゴには、ブランド資産の利用条件が適用されます。" width="840">
  </picture>
</p>

対象ごとに適用されるライセンスが異なります。各ライセンスの全文はリンク先を参照してください。

- **nyaw アプリ本体・ウェブサイト**: [GPL-3.0-or-later](LICENSE-GPL)（[追加許可](LICENSE-EXCEPTION)あり）
- **再利用可能な基盤クレート**: [MIT ライセンス](LICENSE-MIT) OR [Apache-2.0 ライセンス](LICENSE-APACHE)
  - 各クレートのライセンスは、それぞれの `Cargo.toml` の `license` フィールドに記載しています。
- **名前・ロゴなどのブランド資産**: [ブランド資産の利用条件](LICENSE-BRAND)

過去に MIT または Apache-2.0 で公開した版は、引き続きその条件で利用できます。

### 第三者の素材・ソースコード

同梱している第三者の素材やソースコード（`apps/nyaw/vendor`、フォント、アイコンなど）には、それぞれの配置先に記載したライセンスが適用されます。

- **絵文字グラフィック**: [Twemoji](https://github.com/jdecked/twemoji) v17.0.3 の SVG を同梱しています（Graphics: Twitter, Inc. and contributors / [CC BY 4.0](apps/nyaw/crates/design/twemoji/LICENSE-GRAPHICS)）。
- **キーボードの配列データ**: [xkeyboard-config](https://gitlab.freedesktop.org/xkeyboard-config/xkeyboard-config) 2.48 の配列データと、libX11 の Compose データを同梱しています。利用条件は、それぞれ [COPYING](apps/nyaw/crates/subsystems/keyboard/data/COPYING) と各ファイルの表記、[COPYING-libX11](apps/nyaw/crates/subsystems/keyboard/data/COPYING-libX11) を参照してください。
- **コントローラ画像（`assets/renders`）**: 上記のライセンス（GPL-3.0-or-later / MIT / Apache-2.0 / ブランド資産の利用条件）の対象外です。利用条件は [acknowledgements.md](assets/renders/acknowledgements.md) を参照してください。
