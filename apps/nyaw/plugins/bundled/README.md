# 同梱プラグイン

nyaw の配布物に同梱するプラグインを置くフォルダー。ビルドするときに `cargo nyaw build --bundle-plugins="plugins/bundled"` のように指定すると、
この下のプラグインをすべて同梱する。

| フォルダー | ID | 内容 |
|---|---|---|
| `watch-faces` | `net.chanfoo.nyaw.extras.watch` | 腕時計の文字盤 10 個（既定のクロノメーターを含む）。デザインの規則は `crates/screens/wrist` の `AGENT.md` |
| `theme-pack` | `net.chanfoo.nyaw.extras.theme` | 色のテーマ 30 個（Catppuccin、Rosé Pine、Kanagawa、Nord、Pink Glaze、Ayu） |

再生中の画面は nyaw の機能（`crates/screens/dashboard` の `now_playing.rs`）に戻した。`nyaw.media` で同じものを作る例は
[`../examples/now-playing`](../examples/now-playing) にある。

同梱するものを足すときは、ここにフォルダーを置き、`installer/smoke.ps1` と `installer/smoke.sh` の確認に ID を足す。ID は、予約した名前空間の
`net.chanfoo.nyaw.extras.<種類>` とする。CI の `luau` ジョブは、このフォルダーの `.luau` も型を検査する。
