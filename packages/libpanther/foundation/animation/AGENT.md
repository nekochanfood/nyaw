# libpanther/foundation/animation

層: 0 基盤

時間で動く値を計算するクレート。長さと緩急の組（`Curve`）を受け取り、途中の値を返す。

GPUI、UI 部品、デザインシステムには依存しない。時刻の取得、再描画の要求、補間した値の使い道は、呼び出し側が決める。

どの動きにどの長さと緩急を使うかも、このクレートでは決めない。動きの値はアプリの見た目を決めるため、アプリが持つ。nyaw の値は `apps/nyaw/crates/design` の `animation` モジュール（`Motion`）にある。オーバーレイ層が使う値は、アプリが `overlay::Style` で渡す。

## 主な機能と役割

- **長さと緩急 (`Curve` / `Ease`)**: 1 つの動きの長さ（ms）と緩急の組。`Curve` に変換できる型（`Into<Curve>`）なら、そのまま `Animation::new` と `Transition::go` に渡せるため、アプリは用途に名前を付けた独自の型を使える。
- **フレーム更新型アニメーション (`Animation`)**: 毎フレームの経過時間を加算して状態を進め、現在の値と完了の判定を返す。
- **時刻参照型アニメーション (`Transition`)**: 開始時刻と現在時刻から、現在の値を計算する。
- **動きを止める設定 (`set_reduced` / `reduced`)**: スレッド単位の値。真の間、`Curve::duration_ms` と `scaled` が 0 を返し、`Animation` と `Transition` は始めた時点で終わった状態になる。動きの長さは、必ずこのクレートを通して使う（`Curve::duration_ms`、`Curve::progress`、`progress`、`scaled`、`scaled_duration`）。長さを定数で持って自分で割ると、設定が反映されない。`tests/boundaries.rs` と、nyaw のクレートに対しては `apps/nyaw/tests/motion.rs` が、長さを自分で割る書き方、`Transition::go` への `true` の直書き、部品での再描画の窓口（`requests::Motion`）の直接の判定を検出する。値の設定は、フレームループのスレッドで、アプリの設定に合わせて行う（`requests::drive::set_reduced`、`Overlay::set_reduced_motion`）。
