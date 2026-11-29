# ライセンス

[← ドキュメントの目次](README.md)

対象ごとに適用されるライセンスが異なります。著作権表示は Copyright (c) 2026 nekochanfood です。

-   **nyaw アプリ本体・ウェブサイト**: [GPL-3.0-or-later](../LICENSE-GPL)（[追加許可](../LICENSE-EXCEPTION)あり）
-   **再利用可能な基盤クレート**: [MIT](../LICENSE-MIT) OR [Apache-2.0](../LICENSE-APACHE)（各クレートの `Cargo.toml` に記載）
-   **名前・ロゴなどのブランド資産**: [ブランド資産の利用条件](../LICENSE-BRAND)

## 第三者の素材・ソースコード

同梱している第三者の素材・ソースコード（`apps/nyaw/vendor`、フォント、アイコンなど）には、各配置先のライセンスが適用されます。

-   **絵文字グラフィック**: [Twemoji](https://github.com/jdecked/twemoji) v17.0.3 の SVG（Graphics: Twitter, Inc. and contributors / [CC BY 4.0](../apps/nyaw/crates/design/twemoji/LICENSE-GRAPHICS)）
-   **キーボード配列・Compose データ**: [xkeyboard-config](https://gitlab.freedesktop.org/xkeyboard-config/xkeyboard-config) 2.48（[COPYING](../apps/nyaw/crates/subsystems/keyboard/data/COPYING)）および libX11 Compose データ（[COPYING-libX11](../apps/nyaw/crates/subsystems/keyboard/data/COPYING-libX11)）
-   **コントローラ画像（`assets/renders`）**: 上記ライセンスの対象外です。利用条件は [acknowledgements.md](../assets/renders/acknowledgements.md) を参照してください。
