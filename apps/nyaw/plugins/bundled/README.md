# 同梱プラグイン

nyaw に埋め込むプラグインを置くフォルダー（`crates/plugins` の `BUNDLED`）。今は同梱するものが無い。

再生中の画面は nyaw の機能（`crates/screens/dashboard` の `now_playing.rs`）に戻した。`nyaw.media` で同じものを作る例は
[`../examples/now-playing`](../examples/now-playing) にある。

同梱するものを足すときは、ここにフォルダーを置き、ファイルを `BUNDLED` に `include_bytes!` で並べる。ID には予約した名前空間
（`net.chanfoo.nyaw`）を使う。CI の `luau` ジョブは、このフォルダーの `.luau` も型を検査する。
