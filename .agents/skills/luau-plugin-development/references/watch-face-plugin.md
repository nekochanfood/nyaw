# 文字盤プラグイン（`nyaw.watch.face`）の要点

正本は `apps/nyaw/crates/plugins/AGENTS.md` の「文字盤」節と `apps/nyaw/crates/screens/wrist/AGENTS.md`。

- プラグインで登録できる文字盤を `nyaw.watch.face({...})` で追加する。nyaw 本体にデザインを足すのは、プラグイン停止時にも存在させる必要がある文字盤だけ。同梱の文字盤を増やすときは `apps/nyaw/plugins/extras/watch` の Luau 側を優先して検討する。
- 登録は `init.luau` を実行している間だけできる（後から動的に増やしても選択画面や腕時計が知らないため）。文字盤 ID は英小文字・数字・ハイフンで、設定の `wrist.design` には `<プラグインの ID>/<文字盤の ID>` の形で保存される（`preferences::WristChoice::Plugin`）。
- 1 プラグインの文字盤数は `MAX_FACES` 個まで。
- 表示名は `name` の直接文字列ではなく **`name_key`（翻訳キー）** で渡す（`name = nyaw.t("name")` で作ると、読み込んだときの言語のまま固定されて言語切り替えに追従しない）。文言は `locales/<言語>.toml` に置く。
- `kind` は `analog` か `digital` で、選択画面の絞り込みに使う。
- `render` 関数は時刻情報テーブル `time`（年月日・曜日・週番号・時差・`time.clock_hour`・`minute`・`second`・`date`・`turns` 等）と `time.awake`（AOD から通常表示へ移行する度合い 0〜1）・`time.leaving`（AOD へ戻る動きか）を受け取り、ページと同じ描画木を返す。
  - 時の数字は 12 時間／24 時間設定に合わせた `time.clock_hour` を使う（`time.hour` をそのまま出さない）。実例 `big-clock` は `string.format("%02d:%02d", time.clock_hour, time.minute)` を使っている。
- 文字盤は `FACE_SIZE`（400px）四方の座標系で描き、本体が実際の大きさへ縮める。`ui.hand`・`ui.arc`・`ui.path`・`ui.label` 等の図形（`tree.rs` の `SHAPES`）は文字盤でのみ使える（`Ink` 図形ではテーマ役割に加えて `#rrggbb` や 2 色混色も許可される）。図形と文字を組み合わせるときは 1 つのサーフェスにまとめられ、要素数が膨れない作りにする。
- 文字盤は操作を受け付けない（`Inert`）ので、`on_press` 等のハンドラは呼ばれない（フォーカスも持たない）。AOD でアクセント色や秒など頻繁に更新する要素を出さないルールや、通常表示との遷移は `wrist` のガイドラインと `apps/nyaw/AGENTS.md`・`wrist/AGENTS.md` の現物に合わせる。`render` がエラーになるとプラグインが停止し、描けないときは `wrist` 側が既定のデザインを代わりに出す。
