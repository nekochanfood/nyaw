# libpanther/foundation/animation

層: 0 基盤

アニメーションの進行計算およびイージング補間を担当する純粋な計算基盤クレート。

GPUI や UI 部品、デザインシステムのコード実装に依存しない。時刻の取得、再描画の要求、および補間値の適用対象の決定は呼び出し側（`design` や `overlay`）が担い、本クレートはイージング関数の計算と進行率の管理のみに特化する。

継続時間の定義（`durations.json`）は本クレートが持ち、`design` は `duration_ms` を再エクスポートする。ウェブサイトのトークンの生成（`apps/web/scripts/tokens.mjs`）もこのファイルを読む。MIT のクレートが MPL のクレートのファイルを読まないようにするためである。

## 主な機能と役割

- **イージングと継続時間 (`Motion`)**: `durations.json` の `duration-ms` に基づく所要時間と、各種イージング曲線（Ease-in, Ease-out, Ease-in-out, Morph 等）の数学的定義。
- **フレーム更新型アニメーション (`Animation`)**: 毎フレームの経過時間を加算して状態を進め、現在値（0.0〜1.0）および完了判定を提供する。
- **時刻参照型アニメーション (`Transition`)**: 開始時刻と現在時刻から直接補間値を算出するステートレスな遷移モデル。
- **動きを止める設定 (`set_reduced` / `reduced`)**: スレッド単位の値。真の間、`Motion::duration_ms` と `scaled` が 0 を返し、`Animation`・`Transition`・`Pair` は始めた時点で終わった状態になる。動きの長さは必ずこのクレートから受け取る（`Motion::duration_ms`、`Motion::progress`、`progress`、`scaled`、`lag`）。長さを定数で持って自分で割ると、設定を無視する（`tests/boundaries.rs` と、nyaw のクレートに対しては `apps/nyaw/tests/motion.rs` が、長さを自分で割る書き方、`Transition::go` への `true` の直書き、部品での `Motion` の直接判定を検出する）。値の設定はフレームループのスレッドで、設定に合わせて行う（`design::drive::set_reduced`、`Overlay::set_reduced_motion`）。
- **スライド遷移 (`Pair` / `Slide`)**: ボタンやパネル要素の入退出に伴う相対スライドアニメーションの計算。

## 主な公開 API

```rust
Motion::{
    duration_ms,  // アニメーション所要時間
    ease,         // 進行率 t に対するイージング補間値の計算
};
Animation::{
    new,          // アニメーションの初期化
    advance,      // 経過時間の加算
    value,        // 現在の補間値（0.0〜1.0）
    is_done,      // アニメーション完了フラグ
};
Transition::{
    rest,         // 静止状態の生成
    go,           // 新規遷移の開始
    at,           // 指定時刻における補間値の取得
};
Pair;             // 2要素間のスライド補間
set_reduced; reduced; // 動きを止める設定（スレッド単位）
scaled; progress; lag; // 設定を反映した長さ・進行度・遅れ
Slide;            // スライド方向および移動量の定義
```
