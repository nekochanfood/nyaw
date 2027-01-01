# nyaw の追加プラグイン

nyaw の配布物に同梱するプラグインを置くフォルダー。ビルドするときに `cargo nyaw build --bundle-plugins="plugins/extras"` のように指定すると、
この下のプラグインをすべて同梱する。

| フォルダー | ID | 内容 |
|---|---|---|
| `watch` | `net.chanfoo.nyaw.extras.watch` | 腕時計の文字盤 10 個（既定のクロノメーターを含む）。デザインの規則は `crates/screens/wrist` の `AGENTS.md` |
| `now-playing` | `net.chanfoo.nyaw.extras.now-playing` | 再生中の画面。ダッシュボードのページと、手首の時計の画面 |
| `qr-reader` | `net.chanfoo.nyaw.extras.qr-reader` | QR コードリーダー。両手の枠で囲んだ画面から読む |
| `theme` | `net.chanfoo.nyaw.extras.theme` | テーマ 31 個（Prism Glass、Catppuccin、Rosé Pine、Kanagawa、Nord、Pink Glaze、Ayu） |
| `key-sound` | `net.chanfoo.nyaw.extras.key-sound` | キーボードの打鍵音 1 個（メンブレン。以前の標準の音） |

同梱するものを足すときは、ここにフォルダーを置き、`installer/smoke.ps1` と `installer/smoke.sh` の確認に ID を足す。ID は、予約した名前空間の
`net.chanfoo.nyaw.extras.<種類>` とする。CI の `luau` ジョブは、このフォルダーの `.luau` も型を検査する。
