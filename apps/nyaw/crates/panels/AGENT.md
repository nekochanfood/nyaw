# crates/panels

層: 4 UI

## 責務

GPUI の非表示（オフスクリーン）ウィンドウを用いてパネルを描画し、VR コントローラのレーザーポインタイベントを GPUI のマウス・タッチ入力へ変換して配送する。フレームループ、パネルの起動仕様、画面とカーネルの受け渡し、ドック、プロファイラパネルを担う。

アプリの見た目、素材、設定、画面は持たず、`Shell` トレイトを通して受け取る。別のアプリがこのクレートを利用できるように、ライセンスは `MIT OR Apache-2.0` とする。依存するのは GPUI と、同じライセンスのクレート（`kernel`、`requests`、`profiler`、`logger`）である。nyaw の実装は [`ui`](../ui/AGENT.md) の `Nyaw` である。

## アプリが差し込む動作（Shell）

どのメソッドにも、何もしない既定の実装がある。アプリは必要なものだけを実装し、`run_shell` に渡す。基盤に機能を加える場合にアプリ固有の処理が必要になれば、このトレイトにメソッドを追加する。

| メソッド | 呼ぶ時点と用途 |
|---|---|
| <!-- coderabbit-ai-generated:v1 --> <!-- coderabbit-ai-generated-section:v1:c5942dc041ea0b9f10c7da2711fc43afef97f2fd65f2b841d9e3fbceb4c205a3 -->  `termination_requested` | アプリ側の終了要求を毎フレーム確認する。既定は `false`。 |
| `start` | フレームループの開始時に一度。書体の登録など。 <!-- /coderabbit-ai-generated:v1 --> |

| `sync_settings` | 毎フレーム、パネルごと。`kernel` が解釈しない設定の反映。`true` を返すと全パネルを描き直す。 |
| `tooltips_shown` | ツールチップを手に振り分けるとき。 |
| `redraws_all` | パネルの描画を判断するとき。`true` の間は表示中の全パネルを毎フレーム描き直す。 |
| `root` | パネルの描画。中身を包む要素（共通の書体、覆いなど）を返す。 |
| `nav_bar` | ナビゲーションバーを持つパネルを開くとき。バーの起動仕様を返す。 |
| `profiler_title` | プロファイラパネルを開くとき。 |
| `dims`、`keeps_awake` | パネルの同期。値が変わると、カーネルに暗転とバーの表示の維持を送る。 |
| `panel_changed` | パネルの状態か全体設定が変わったとき。 |
| `dock_snapped` | 掴んでいる画面がドックに吸い付いた、または抜けたとき。 |
| `before_input`、`after_input` | 入力を配送する前後。部品の依頼（[`requests`](../requests/AGENT.md)）はここで取り出す。 |

フレームループを使わずに `sync_panel`、`dispatch_input`、`PanelRoot` などを呼ぶ場合は、先に `set_shell` で差し込む。差し込まなければ、すべて既定の動作になる。

## 主な公開 API

### アプリケーション実行とイベントループ

```rust
// メインループの起動
panels::run_shell(shell, kernel, panels, profiler, hooks);

// フレーム更新と同期
panels::pump(kernel, bridges);
panels::sync_panel(kernel, panel, cx);
panels::sync_settings(kernel, cx);
panels::sync_tooltips(kernel, bridges, windows, cx);
panels::capture(window, cx);
```

### パネル仕様の定義（PanelSpec）

パネルの属性や振る舞いを宣言的に定義するビルダー。

- `new`, `spawn`, `child`, `popover`: パネルの種類および親子関係の指定。
- `titled`, `titled_text`, `with_title`, `without_nav_bar`: ナビゲーションバーのタイトルおよび表示制御。バーはアプリが作成する（`Shell::nav_bar`）。
- `dockable`, `docked_to`: ドックへの着脱の可否および初期ドッキング先。
- `with_os_keyboard`, `typing`: 仮想キーボード連携の指定。
- `title_menu`: ナビゲーションバーのタイトルを、押すと渡した処理を呼ぶ Ghost ボタン（右に `caret-up-down`）にする。既定では押せない（オプトイン）。処理は、ポップオーバーを `ui::bar_popover` で開く（[`../ui/AGENT.md`](../ui/AGENT.md) の「タイトルのポップオーバー」）。
- `minimizable`, `source_minimizable`, `closes_source`: ナビゲーションバーの最小化ボタンと閉じるボタンの動作。`closes_source` の閉じるボタンは `PanelCommand::CloseSource` を送り、配信しているウィンドウを閉じるようアプリに頼む（[`../kernel/AGENT.md`](../kernel/AGENT.md)）。
- `with_veil`: 開いている間の空間暗転演出の付与。
- `full_detail`: 距離によらず最高の精細さ（LOD0）で描く（いつも読ませたいパネル）。
- `fit_height`, `without_resize`, `reach`: パネル寸法およびリサイズ制約の設定。
- `corner_resize`, `keep_aspect`: 角を掴んで解像度（画面の表示領域）を範囲内で変えられるようにする（オプトイン）。`keep_aspect` で縦横比を固定する。

### 画面側からの要求インターフェース

画面は `PanelControl` を直接操作せず、以下の関数を通じて要求を発行する。

- `command(panel, command, cx)` / `commands(panel, commands, cx)`: 指定パネルに対する操作コマンドの発行。
- `set(setting, cx)` / `settings(cx)`: カーネルが解釈する全体設定の変更および現在値の取得。
- `request(request, cx)`: どのパネルにも属さないシステムへの要求（メディア・OS の通知の操作）の発行。
- `notify(panel, cx)`: タイマーや非同期処理によって自律的に変化したビューの再描画要求。
- `redraw(panel, cx)`: ビューの外部（`&mut App`）からの強制再描画要求。

フレームループは、パネルごとに描き始めた絵の数（`PanelState` の `drawn`）と、読み戻して受け取った大きさの合う絵のうち最も新しいものが何枚目に描き始めた絵か（`received`）を数える。描き直しを頼んだときの `drawn` を `received` が超えれば、その描画の絵が届いている（絵が変わらず送出を省いたときも分かる）。読み戻しに失敗した絵や大きさの合わない絵は数えないが、後の絵が届けば数えが進む。描画の読み戻しが失敗したときは、積まれたまま残った読み戻しがあれば受け取って捨て、後に届く絵と描画の番号をずらさない。捨てるのは失敗した反復ではなく、次に描く前か描かない反復で（失敗した反復で GPU の完了を待って後のパネルを止めない）。捨てた絵の代わりに、次のフレームで描き直す。発行した読み戻しを後で受け取れなかったときも同じく失敗として描き直す。失敗は絵を受け取るまで続いているとみなし、その間は（静止したパネルでも）毎フレームではなくふだんの描き直しの間隔（少なくとも `IDLE_REDRAW`）に任せ、1 つのパネルの障害がほかのパネルの描画を遅らせないようにする。描画を待つテストが使う。
- `dock(panel, cx)` / `undock(panel, cx)` / `offer_dock(owner, tilt, cx)`: ドックの登録と着脱。

## ファイル構成と責務

| ファイル | 責務と実装内容 |
|---|---|
| `shell.rs` | アプリがフレームループに差し込む動作（`Shell`、`Bar`）。 |
| `control.rs` | ビューとフレームループ間の通信仲介（`PanelControl` / `PanelState`）、各種コマンド発行 API、ドッキング状態の同期。 |
| `spec.rs` | パネル起動仕様（`PanelSpec`）の定義、および仕様に基づくウィンドウ生成処理（`open_panel`）。 |
| `root.rs` | パネルの中身を包むルートビュー（`PanelRoot`）。包み方は `Shell::root` が決める。 |
| `pointer.rs` | レーザー光線の交差イベントを GPUI の入力イベントへ変換する `PointerBridge` の実装。 |
| `drag.rs` | パネルや要素のドラッグ移動時における視覚的プレビュー（`DragPreview`）。 |
| `run.rs` | フレームループの進行制御（`run_shell` / `pump`）およびツールチップの表示調停。 |
| `panel_window.rs` | パネル用の非表示ウィンドウと画像の作成。 |
| `profiler_panel.rs` | パフォーマンス計測用プロファイラパネルの表示と更新。 |

## ポインタ入力変換方式（PointerMode）

レーザーの衝突情報から GPUI への入力イベントを生成する方式には、タッチとマウスの 2 系統が存在する。

- **タッチ方式（既定）**:
  - レーザーを押したまま一定角度（`SWIPE_SLOP_DEG`、約 1 度）以上動かした場合はスワイプ（スクロールホイールイベント）として扱う。
  - 動かさずに短時間で離した場合はタップ（クリック）となる。
  - 動かさずに 400ms（`LONG_PRESS`）押し続けた段階でマウス押下と判定され、その後の移動でドラッグ＆ドロップへ移行する。
  - 長押しを待たない要素（スライダー、`press::immediate`）を指して押した場合は、押下の次の移動でマウス押下になる（押下と同じ tick に移ってきた場合も判定が合う）。
- **マウス方式**:
  - トリガー押下と同時にマウスボタン押下を発行し、移動時は即座にドラッグとして扱う。仮想キーボードなど即応性が求められる場面で使用される。
- **ポインタキャプチャ**: どちらの方式であっても、トリガーを押下している間は最初に衝突したパネルに対する操作権が維持され、パネル外へレーザーが外れてもドラッグや解放イベントは対象パネルへ配送される。

右クリックと中クリック（親指をボタンに触れたままのトリガー）は、`PanelSpec::with_mouse_buttons` を指定したパネルにだけそのまま届ける。ほかのパネルでは通常のクリックに置き換える。置き換えないと、Touch コントローラで親指を A・X に載せたままトリガーを引いたとき、ボタンが反応しない。映した画面はこの変換を通らない。

## テストと検証手法

- **単体テスト (`cargo test -p panels`)**: 入力の変換、パネルの配置の計算、ウィンドウの作成、`Shell` の呼び出しを検査する。呼び出しの検査には、呼び出しを記録する `Shell` を使う。
- **実描画の検証**: 本番のフレームループと GPU を使う検証は、nyaw の画面を使うため [`ui`](../ui/AGENT.md) の `tests/gpu` に置く。
