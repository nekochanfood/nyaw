# プラグイン

| 場所 | 内容 | ライセンス |
|---|---|---|
| `nyaw.d.luau` | プラグインの API の型定義 | [MIT](LICENSE-MIT) |
| `examples/` | プラグインの例 | [MIT](LICENSE-MIT) |
| `extras/now-playing/` | 同梱の再生中の画面 | [MIT](LICENSE-MIT) |
| `extras/qr-reader/` | 同梱の QR コードリーダー | [MPL-2.0](../LICENSE)（音は ruido の [MIT](extras/qr-reader/LICENSE-ruido)） |
| `extras/watch/` | 同梱の腕時計の文字盤 | [MPL-2.0](../LICENSE) |
| `extras/key-sound/` | 同梱の打鍵音 | [MPL-2.0](../LICENSE) |
| `extras/theme/` | 同梱の色のテーマ | 配色の元のプロジェクトの [MIT](extras/theme/LICENSE) |

どれも、それぞれのライセンスに従って、複製や改変をして自分のプラグインに使える。プラグインを読み込んで実行する側の `crates/plugins` は MPL-2.0 で、ここには含まない。
nyaw の名前とロゴは MIT の対象外で、[`LICENSE-BRAND`](../../../LICENSE-BRAND) に従う。
