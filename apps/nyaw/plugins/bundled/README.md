# 同梱プラグイン

nyaw に埋め込むプラグインを置くフォルダー（`crates/plugins` の `BUNDLED`）。

| フォルダー | ID | 内容 |
|---|---|---|
| `watch-faces` | `net.chanfoo.nyaw.extras.watch` | 腕時計の文字盤 10 個（既定のクロノメーターを含む）。デザインの規則は `crates/screens/wrist` の `AGENT.md` |
| `theme-pack` | `net.chanfoo.nyaw.extras.theme` | 色のテーマ 30 個（Catppuccin、Rosé Pine、Kanagawa、Nord、Pink Glaze、Ayu） |

再生中の画面は nyaw の機能（`crates/screens/dashboard` の `now_playing.rs`）に戻した。`nyaw.media` で同じものを作る例は
[`../examples/now-playing`](../examples/now-playing) にある。

同梱するものを足すときは、ここにフォルダーを置き、ファイルを `BUNDLED` に `include_bytes!` で並べる。ID は、予約した名前空間の
`net.chanfoo.nyaw.extras.<種類>` とする。CI の `luau` ジョブは、このフォルダーの `.luau` も型を検査する。
