---
name: nyaw-ui-design-and-motion
description: nyaw や libpanther の UI 部品・パネルの見た目・色・角丸・アイコン・文字サイズ・アニメーション・動きを減らす設定・画像描画・外部リンク・ポップオーバー・テーマ API を実装・変更・レビューするときに必ず使う。「色を変えて」「角丸を付けて」「アイコンを追加」「アニメーションを足して」「reduce_motion 対応」「テーマの色に追従」「テーマごとに見た目を変えたい」「RenderImage のメモリリーク」「パネルの上にメニューやバッジを重ねたい」「URL を開くボタン」などの依頼や、`design`・`ui`・`gestures`・`screens` の描画コードに手を入れる作業で使う。
---

# nyaw-ui-design-and-motion

UI の色・形・動き・資源解放・パネル重ね・テーマ拡張の規約と、テストで検出される書き方の境界を定める。以下のパスはリポジトリルートを基準とする。

## 最初に読む正本

- `apps/nyaw/AGENTS.md` の「プラグインテーマの表現を変更するとき」「コード規約と UI 規則」「ウィンドウ管理の注意点」「パフォーマンス設計原則」
- `apps/nyaw/crates/design/AGENTS.md`（3 層トークン、テーマ、`icons`・`images`・`corner`、`.text_exact()`、動きを減らす設定）
- 動きの時間計算を触るなら `packages/libpanther/foundation/animation/AGENTS.md`、パネルの親子関係・パネル要求を触るなら `packages/libpanther/panels/AGENTS.md` と `packages/libpanther/kernel/overlay/AGENTS.md`

## 1. 色とテーマ

- 組み込みテーマの色の正本は `apps/nyaw/crates/design/tokens.json` 一つ。`build.rs` がコード生成とコントラスト検査（`contrast`・`surface`・`distinct` の 3 種）を行い、下限を割る組み合わせがあるとビルドが失敗する。
- 部品のコードでは生の色値（`rgba(0x...)` や 16 進カラーコードの直書き）をハードコードせず、`Theme` のセマンティック色・役割を参照する（`Theme::current(cx)` や画面から受け取った `&Theme` の役割フィールド）。テーマを切り替えたときは `Scheme::set` が `duration_ms::SLOW` で OKLab 補間をかけるため、部品側でテーマ切り替え用の独自補間を書かなくてよい。
- プラグインのテーマの色は `build.rs` のコントラスト検査対象外である（組み込みの `tokens.json` だけが検査される）。部品が役割の色を参照していれば、プラグインのテーマの配色とパーソナルカラー（`personal_color` 設定）に自然に追従する。
- テーマ依存の色を避けるべき固定の色（文字盤の背景の黒や固定の役割参照）には `Theme::of`（組み込みテーマを返す）や固定値を使う場面があるが、通常の UI 部品には `Theme` の役割を使う。

## 2. 角丸・アイコン・文字の大きさ

- 矩形の角丸はスーパーエリプス（`corner-shape` k=1.2）が UI 全域の既定。真円やカプセル型のボタン・ピルだけ `.circular_corners()` でオプトアウトする。普通のカードや角丸パネルに `.circular_corners()` や素朴な `.rounded_*` で丸め方を上書きしない。
- Phosphor アイコンは `design::icons::<NAME>`（例: `design::icons::CURSOR`）を使う。`build.rs` は `apps/nyaw/crates/design/icons/used.txt` に書かれたアイコンだけをバイナリに埋め込むため、**新しいアイコンを使ったら `used.txt` にも足す**（先頭 6 行のウェイト名の行の後ろに大文字アンダースコア名を 1 行ずつ書く形。`UPDATE_ICONS=1 cargo test -p design --test icons` を `apps/nyaw` で実行するとソースから自動で書き直せる。通常の `cargo test -p design --test icons` は一覧とソースのずれを検出する）。
- 文字サイズと太字（`text_scale`・`bold_text`）は下位の文字レイアウトで一括反映されるため、部品ごとに文字サイズへ倍率を掛けない。`.text_exact()` でスケーリングから外すのは、文字盤の数字やキートップのようにデザイン上寸法が固定されるべきテキストだけに限る。一般的な説明文やボタンラベルに `.text_exact()` を付けない。

## 3. モーションと「動きを減らす設定」（`reduce_motion`）

`animation` クレートの仕組みと `apps/nyaw/tests/motion.rs`・`packages/libpanther/foundation/animation/tests/boundaries.rs` の機械検査に合わせる。

- **動きの長さを自分で定数で持って割らない**。長さは `design` の `duration_ms` モジュールの定数（正本は `durations.json`）や `design::animation::{Motion, Transition}`・`Curve` のメソッド（`Curve::duration_ms`、`Curve::progress`、`scaled`、`scaled_duration`、`animation::progress`）から受け取る。フェードや遷移の時間を `Duration` で受ける API には `durations.json` 由来の定数値を使う（使える定数名は `design` の `duration_ms` 定義か `durations.json` を確認する）。`Duration::from_millis(N) / 2` や秒数の直書きでアニメーションを作ると `reduce_motion` のときに 0 にならずテストにも引っかかる。
- `Animation`、`Transition`、`Pair`、`Motion::progress` など `animation` クレート経由の長さを使うものは、設定 `reduce_motion` が有効なとき（`drive::set_reduced`）自動的に長さ 0・終端状態になる。
- **`Transition::go` に `true` を直書きしない**（即時完了フラグを固定値で渡す書き方は境界テストで検出される）。アニメーションの可否判定に `cx.has_global::<Motion>()` を直接使わず、設定と `Motion` の存在を合わせて見る **`drive::animated(cx)`** を使う（戻り値は `Motion` グローバルがあり、かつ動きを減らす設定が無効のときだけ真。`animated` 引数を持つ API へ渡す。再描画要求の窓口としての `requests::Motion` の参照は別）。
- 独自に時間を進める演出（波紋や常時装飾）も設定時に出さない・止める。`keep_drawing_decor` は設定時に描き直しを頼まない。波紋（ボタン・タップ・案内の光の輪）は設定が有効なら出さない。
- **Lottie（ロゴやイントロ）**: 設定が有効なら再生せず、**完成した状態**を表示する。再生の途中で設定が有効になった場合も、その場で完成状態へ移し、押したときの反応も始めない。
- パネル内の時刻・アニメーションの時計を読むときは `requests::drive::now`（`design` 側も `drive` 経由）を使い、テストでは `drive::advance` / `drive::hold` で時間を進める。アニメーション用に `Instant::now()` を部品内で直接読まない。

## 4. 画像の解放と外部リンク・システム起動

- **`RenderImage` の追跡登録**: GPUI は表示した `RenderImage` をウィンドウごとのアトラスに保持し、`drop_image` を呼ぶまで解放しない。`RenderImage` を作る処理は必ず `images::track`（`requests::images::track`）で登録する（`ui::render_image` は登録済み）。登録しないと画像を差し替えるたびに GPU メモリーがリークし続ける。フレームループの `images::sweep` が他から参照されなくなった登録画像を解放する。
- **外部リンクの起動**: ブラウザで URL を開くには必ず `design::link::open(url, window, cx)`（`requests::link::open`）に依頼する。直接 `cx.open_url(...)` / `App::open_url` を呼ばない（ルート `clippy.toml` の `disallowed-methods` で `gpui::App::open_url` が禁止されている）。開く方法と開く前の確認はフレームループとアプリ側が決めるので、部品が独自に確認ダイアログや OS 起動を実装しない。
- 同様に `gpui::App::reveal_path` と `gpui::App::open_with_system` も clippy 禁止対象なので、OS 側へのファイル表示・アプリ起動の要求はサブシステムの関数や共通 API を使う。

## 5. パネル上の重ね表示・ナビゲーション・パネル操作

パネルへの操作コマンド・全体設定・システム要求の発行は `ui::command(panel, cmd, cx)`・`ui::set(setting, cx)`・`ui::request(req, cx)`・`preferences::set(...)` などの共通ヘルパーを使い、`PanelControl` の `commands`・`setting_changes`・`requests` キューへ手で push しない。**子パネルの起動（`PanelSpec` を渡す `PanelControl.spawns.push(spec)`）は既存の画面コード（`dashboard` の `bar.rs`・`menu.rs` 等）でも使われる標準的な起動経路**なので、開く処理に `spawns.push` を使うこと自体は避けなくてよい（公開の `ui::` ラッパーがある場合はそちらを使い、開いたパネルへの `Close` 等の操作は `ui::command` を使う）。注: `ui::command` 等は `panels::command` の再エクスポートだが、`PanelCommand` や `Setting` の型名を書くときは `kernel::PanelCommand`・`kernel::Setting` を使う（`panels` ルートはこれらの型を再エクスポートしない）。

- **特定パネルの面の一部に重ねるメニュー・バッジ・子 UI**: ランタイムの裸の `Surface`（`Surface::new` に `GESTURE_SORT` を付けて描く手）で作らない。`GESTURE_SORT` は全パネルより手前（レーザーより奥）に固定されるため、親の面に留まらず無関係なパネルの上にも浮き、GPUI の当たり判定や親とのライフサイクル管理から外れる。
  - 代わりに `PanelSpec::over(from, area, build)`（`from` の正規化矩形 `area = [x, y, 幅, 高さ]` に重なる子パネル）を使う。内部で `kernel::Parent { panel: from, carry: true, over: Some(area), .. }` が付き、`nav_bar: false`、親を暗転させず入力もブロックせず、位置は親に追従しグラブすると親ごと動く。親パネルに紐づくため、GPUI の描画・レーザー入力・親の管理に乗る。
  - パネルの外側に付けるメニューやポップオーバーなら `PanelSpec::popover(from, build)`（`.offset(Pose)` で位置指定。外側クリックで閉じる `dismiss`、親を暗転させない、`nav_bar: false`）か、UI 内の共通部品 `ui::popover_button` / `ui::dialog` を使う。
  - 両手の枠やドラッグの操作マーカー等の**空間内のジェスチャー演出**として裸の `Surface` を使うのは `gestures` の責務に合う場合のみで、その場合も両手フレーム等の既存の仕組みを再利用する。
  - パネルより**奥**に表示する操作の見本・ゴースト（吸い付き位置のプレビューなど）なら、`Surface` を自作せず `Pointer::Mark` と `overlay.marks()` / `set_mark_resolution` / `mark_drawn` / `show_mark` の公開 API を使う（`MARK_SORT = 1` で通常パネルより奥に配置される）。
- **ナビゲーションバーの付け外し**: 新規パネルでは次のどちらかを明示的に設計する。ナビゲーションバーを付けるなら `.titled("...")` でタイトルを渡し、パネル内部に独自の閉じるボタンや重複した見出しを置かない。付けないなら `PanelSpec::without_nav_bar()` で除外する（`PanelSpec::over` や `popover` は元から `nav_bar: false`）。
- **描画・入力と I/O**: ルートビューを借用中にウィンドウ操作をすると GPUI の多重借用パニックになるため、`WindowHandle::update` ではなく `cx.update_window(handle.into(), ...)` を使う。ファイル I/O・画像デコード・フォント読み込み・重い計算をメインスレッドのフレームループで直接実行しない（バックグラウンドスレッドで計算し、結果をチャネルで受け取って前フレームの状態を保つ）。
- 操作できる部品には `.debug_selector(...)` を付け、シナリオテストやスキーム検査から特定できるようにする。

## 6. プラグインのテーマの表現を変えるとき（本体ハードコード禁止）

`apps/nyaw/AGENTS.md`「プラグインテーマの表現を変更するとき」の方針を守る。テーマの色・形状・陰影・模様・動き・GLSL はプラグイン側の資産であり、本体は受け取り口だけを提供する。

- まず既存のテーマ API（`themes/<ID>.toml` の指定項目や `Surfaces` の部品スロット）とプラグインの GLSL で実現できるか確認し、見た目の調整自体はプラグインの `.toml` や `shaders/*.glsl` に書く。テーマカラーの役割名は `tokens.json` の名前を使う。
- **本体（Rust）や描画基盤に特定のテーマ名・ID（例: `"neon"` のような文字列リテラル）による分岐を書かない**。特定テーマのために角丸・色・影・質感を固定値で上書きしない。特定の質感専用のプロパティを追加しない（`shiny` 専用ではなく `surface_pattern` など意味のある汎用 API にする）。
- 既存 API で足りない場合は、他のテーマや組み込みテーマでも使える**汎用 API・汎用スロット**を追加し、値はプラグイン側の `.toml` や GLSL から読み込む。
- **省略時の互換性**: 新しく足す指定・API・スロットの省略時の既定値は必ず `None`（従来の面・色・形状を使う状態）とする。`Some` や具体色を既定値にすると、新しい指定を書いていない既存の全テーマの見た目が変わる。**省略した既存テーマの表示が変わらないことをテストで確かめる**（`#[test]` を追加し、`#[derive(Default)]` や `None` 初期化の値が従来のパスを通ることを検査する）。
- テーマ API を追加・変更したら、説明と使用例の正本 **`apps/nyaw/plugins/extras/theme/README.md`** と関連テストも同じ変更で更新し、プラグイン側の `.toml` ファイルに新しいキーを書いた例もそろえる（`README.md` 内のコードブロックだけで済ませない）。ただし `extras/theme` の本番の同梱テーマは全役割（61 役割）の網羅や読みやすさをテストで検査するため、API 確認用の部分的な指定だけのテーマを本番の同梱テーマファイルに混ぜて欠損を作らない（指定例はプラグイン側の専用のテーマファイルやテスト用ファイルに置く）。ローダー側の入力検査と `.toml` のキー名が一致していることを確認する。

## 7. 検証コマンド

```bash
# apps/nyaw/ で実行
cargo test -p design
UPDATE_ICONS=1 cargo test -p design --test icons   # アイコン追加時に used.txt を更新（通常のテストは差分検査）
cargo test --test motion                           # apps/nyaw/tests/motion.rs（動きの長さや reduced motion 回避の検査）
cargo test -p scenarios --test scenarios           # UI シナリオ

# 実 GPU 描画の目視確認（apps/nyaw/ で。GPU 環境が必要）
cargo test -p scenarios --test gpu -- --ignored look

# プラグインテーマ API を変えたとき（apps/nyaw/ で）
cargo test -p plugins -p design
```

テストを実行できない環境では、上記の静的検査対象（時間の自前計算・`Transition::go` の `true`・`cx.has_global::<Motion>()`・テーマ ID 文字列分岐・生色値・`cx.open_url`）が変更差分に入っていないことを自分で grep してから報告し、未実行のテストを明記する。
