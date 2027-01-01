---
name: adding-nyaw-screen-panel
description: nyaw に新しいパネル・画面・子ダイアログ・ポップオーバー・HUD を追加したり、既存パネルの PanelSpec・開閉・配置・親子関係・ナビゲーションバー・ロックダウン・呼び出し（Summon）制御を変更・レビューするときに必ず使う。「パネルを追加して」「新しい画面を作って」「ダイアログを開いて」「PanelSpec の child / spawn / popover / over / root の違い」「ナビゲーションバーを付けない」「閉じるボタンが反応しない」「ロックダウン中に Close できない」「ダッシュボードを隠したら配信が止まった」「ピン留めしたパネルが消える」「app_shell の開閉処理」「 PanelCommand を送る」「画面クレートの依存が境界テストに落ちた」などの依頼で使う。
---

# adding-nyaw-screen-panel

nyaw のパネルと画面の起動仕様、配置、開閉、パネル間通信、層の境界を定める。パスは `apps/nyaw/` またはリポジトリルート基準で書く。

## 最初に読む正本

- `apps/nyaw/AGENTS.md`（「画面の分離と制御」「パフォーマンス設計原則」「フレームサイクル」「コード規約と UI 規則」「テスト手法」）
- `packages/libpanther/panels/AGENTS.md` と `packages/libpanther/panels/src/spec.rs`（`PanelSpec` のビルダーが内部でどの `Parent`・`PanelCommand` を設定するか）
- `apps/nyaw/crates/ui/AGENTS.md`（ナビゲーションバー、ポップオーバー、子ダイアログ、`ui` の公開関数）と `apps/nyaw/crates/app_shell/AGENTS.md`（常駐パネル・開閉・フォーカスモードの調停）
- 配置計算やキーカーネルの状態を触るときは `packages/libpanther/kernel/AGENTS.md`

## 1. どこに置くか（層・ライセンス・依存の方向）

- 個別の機能画面は `apps/nyaw/crates/screens/<名前>` の独立クレートに置く（**層 5**、ライセンス MPL-2.0）。ワークスペースの `[workspace.members]` は `"crates/screens/*"` の glob だが、`[workspace.dependencies]` には `<名前> = { path = "crates/screens/<名前>" }` を足し、使う側（`app_shell` や `nyaw` 本体）の `Cargo.toml` に `<名前>.workspace = true` を足す。
- **画面どうしは原則依存しない**（同じ層 5 の依存は `testing -> settings` だけを `apps/nyaw/tests/boundaries.rs` の `allowed` が許可している）。複数の画面から使う部品やモデルは層 4 の `ui`（`crates/ui`）などに置く。単体テストから `testkit`・`scenarios`・`studio` を参照せず、複数画面をまたぐ操作のテストは層 7 の `scenarios` に置く。
- **新規画面クレートの登録漏れ**: ワークスペース glob で拾われるだけでは境界検査に載らない。`apps/nyaw/tests/boundaries.rs` の `layer()` の層 5 の腕に `"<名前>"` を追加する（追加しないと `dependencies_follow_layers` が「クレートの層を定義する」で落ちる）。層 5 の同層許可リストには勝手に `(from, to)` を足さない。`rejects_reverse_and_unlisted_screen_dependencies` に新画面から他画面への依存を拒否する負例 `assert!(!allowed(...))` を足すと意図を固定できる。
- `apps/nyaw/AGENTS.md` の「クレート一覧」表に `| 5 | [\`crates/screens/<名前>\`](crates/screens/<名前>/AGENTS.md) | 概要 |` の行を足し、クレート自身の `AGENTS.md` も既存クレートと同じ書式で作る。先頭の書き方は次のとおり（`層: 5` の行は `## 層` 見出しにせず `層: 5` と 1 行で書く）。既存の自動生成マーカー区間の外側に書く。

```markdown
# crates/screens/<名前>

層: 5 画面

## 責務

…

## 主な公開 API

…
```
- パネルの組み立て・常駐パネルのライフサイクル・ショートカット開閉・ロックダウン／フォーカスモードによる調停は **`app_shell`（層 6）** が担う。画面側は自分の状態と描画に閉じ、ダッシュボードの開閉状態を画面クレートが勝手に書き換えない。
- `libpanther` の `panels`・`kernel/overlay`（`MIT OR Apache-2.0`）に nyaw 固有の見た目・色・文言・特定画面の知識を持ち込まない。基盤への差し込みが必要なら `Shell` トレイトのメソッドを追加し、nyaw 側は `ui` の `Nyaw` で実装する。

## 2. `PanelSpec` の選び方（配置・親子関係・ナビゲーションバー）

`PanelSpec` は `ui`（`pub use panels::*`）経由で使う。型や `PanelCommand`・`PanelId`・`Vec2` は `kernel` から取る。

| 用途 | 作り方 | 既定の性質と注意 |
|---|---|---|
| 起動時に開く常駐パネル・独立したルート | `PanelSpec::root(pose, build)` | 親なし。トラッキング空間の座標に置く |
| 別のパネルから開く独立パネル | `PanelSpec::spawn(from, build)` | 既定で `from` の手前 `0.1m` に重なる。ナビゲーションバーあり |
| モーダルな子ダイアログ | `PanelSpec::child(from, carry, build).without_nav_bar()` | `Parent.dismiss = true`（外側クリックで閉じる）。親を暗転して入力を止める。`carry = false` なら子だけ掴んで動かせる |
| ボタンやバー上のメニュー | `PanelSpec::popover(from, build)` または `ui::popover_button`・`ui::bar_popover` | `nav_bar: false`、`dismiss: true`、`docked: true`。開いた親は暗転・入力ブロックされない。開閉状態を画面側に持たない |
| パネル面の一部に重ねる表示 | `PanelSpec::over(from, area, build)` や `.attached_to(parent)` | `nav_bar: false`。`area` は `[x, y, 幅, 高さ]`（面を 1 とした比）。`over` でも `Surface::new` などで独自サーフェスを作らない |
| 表示専用の HUD・レーザー | `.hud()` / `PanelSpec::pointer` / `PanelCommand::PassThrough(true)` | レーザーを素通りさせる表示専用パネルに `PassThrough` を使う |

- **他のパネルから開くものに `PanelSpec::root` を使わない**。`root` は `from` を持たないため親の手前に重ならず、閉鎖・暗転・追従の親子関係もできない。トラッキング原点とユーザーの頭の位置は一致しないので、`in_view(offset)` で頭の前に出すのは独立して正面へ召喚する意図がある場合だけにし、理由をコメントか `AGENTS.md` に残す。
- **寸法と解像度**: `.sized(Vec2::new(w_m, h_m), (px_w, px_h))` を使う。`ui` の子ダイアログ共通処理（`crates/ui/src/dialog.rs` の `child_spec`）はピクセル寸法 `(w, h)` に対して `w_m = w / 1000.0`・`h_m = h / 1000.0` にしている。常に読ませる小さな高精細パネルは `.full_detail()`（LOD の影響を受けない）、`fit_height` は解像度のアスペクト比を保って高さを合わせる。
- **ナビゲーションバー**: 通常の独立パネルには既定で付く。付けるパネルでは `.titled("i18n.key")` で翻訳キーを渡し、パネル内部に独自の閉じるボタンや同じ見出しを重複して置かない。実行時に決まる翻訳しない文字列（ウィンドウ名など）だけ `.titled_text(...)` を使う。固定の日本語ラベルを `titled_text` に直書きしない。
- `without_nav_bar()` が向くのは、常駐パネル・親にアタッチするパネル・子ダイアログ・ポップオーバー・レーザー描画面。`PanelSpec::child` は `spawn` 経由で作られるため **明示しないとナビゲーションバーが付く**。外さない選択をしたときだけ付ける。
- バー上に開くポップオーバーは `ui::bar_popover(owner, side, rows, build)` を使い、`side` に合わせてバーの左端・右端を揃える。メニュー行は `components::menu_item` を使い、最大高さは 8 行相当で頭打ちになるため、それを超える分は行を縮めず中身をスクロールさせる。開いているメニューからさらに開く子メニューはそのメニューの子パネルにする（持ち主パネル直下に開くと、子メニューを押す外側クリックで親メニューが閉じて押下が消える）。タイトルを後から差し替えるときは `ui::retitle(owner, text)` を使う。

## 3. 画面からカーネル・パネルへの操作の出し方

- パネル操作・設定変更・システム要求は共通の入口関数で発行する: `ui::command(panel, PanelCommand::..., cx)`・`ui::commands(panel, [...], cx)`・`ui::set(setting, cx)`・`preferences::set(...)`・`ui::request(request, cx)`（`panels` の同名関数でもよい）。ビューの中で `PanelControl` の `.commands.push(...)`・`.setting_changes.push(...)`・`.requests.push(...)` に直接積むコードを新たに書かない。
  - 例外として、新しいパネルの起動仕様の生成は `cx.default_global::<PanelControl>().spawns.push(spec)` で `spawns` に積む（`ui` 内の共通処理は `dialog.rs` の `spawn` のような内部ヘルパー経由）。起動直後に適用したい操作は `spec.setup`／`.with(PanelCommand::...)`（`open_panel` と testkit が順に適用する）でもよい。
- **`Close`・`Hide`・`CloseSource` の使い分け**:
  - `PanelCommand::Hide(true)` は閉じずに不可視化する。ビュー・ミラーリング・音声を維持するので、ダッシュボードや配信パネルの「しまう」にはこちらを使う（`dashboard::hide` など既存の関数を使う）。再表示は `Hide(false)` や既存の `show` 経路を使う。
  - `PanelCommand::Close` はパネルを閉じる。`PanelCommand::CloseSource` は OS 側のウィンドウに閉じるよう頼み、閉じたらパネルも閉じる（未保存確認でキャンセルされることがあり、OS が閉じる要求に対応しない場合はパネルだけを閉じる）。配信元アプリのウィンドウを閉じたいのか、パネルだけをしまいたいのかを取り違えない。
- **ロックダウン（`PanelCommand::Lockdown`）**:
  - `Lockdown(true)` を取得している間、そのパネルは自ら解放するまで `Close` が無視される。取得したパネルが閉じるときは **同じパネルに対して `Lockdown(false)` を `Close` より先に** キューへ積む（`ui::command` を続けて 2 回呼ぶか、`ui::commands(panel, [PanelCommand::Lockdown(false), PanelCommand::Close], cx)`）。別パネルがロックダウンを持つ場合は、持っている全パネルが解放・閉鎖するまでカーネルの `settings.lockdown` は解けない。
  - ロックダウンは設定ファイルに永続化しない。ロックダウンに入ったらダッシュボードやコンポーズモードは隠す・終えるようにし、**ロックダウンが解けたときに勝手に出し直さない**。
- **外部リンク**: `cx.open_url` は `clippy.toml` の禁止対象（確認ダイアログを飛ばすため）。`design::link::open(url, window, cx)`（`requests::link::open`）で要求を積む。`ui` の検問所（`link::flush`）が子ダイアログ `link-dialog` を出し、`http://` と `https://` 以外のスキームを遮断する。`file:` や `ms-settings:` をブラウザ用リンクとして開こうとしない。

## 4. 呼び出し（Summon）・ピン留め・フォーカスモード・ツアー

- `ui::summon(from, on, cx)`（内部は `PanelCommand::Summon(on)`）は呼び出し状態を通知し、呼び出しに従うパネルの表示・非表示を制御する。**`observe_global` から毎フレーム呼ぶ場所で無条件に送らない**。前回送った値と比べて変わったときだけ送る（`app_shell` の `sync_dashboard` も、値が変わっていなければ状態を書き戻さず早期 return する）。ループで再帰的に自分の observe を呼ばないよう注意する。
- イマーシブでは「ダッシュボードが出ている間」、コンパクトでは「コンポーズモードの間」が呼び出し中になる。スタイルを切り替えてバーとコンポーズモードを入れ替えても呼び出しは終えず継続する（間で `summon(false)` を挟まない）。はめていた画面を外す処理はダッシュボード側が行う。
- 独立したパネルの追随（`FollowSummon`）とピン留め（`Lock(true)`）は別の操作:
  - ピン留めしていない独立パネルは呼び出しが終わると隠れ、次に呼び出すと今の頭の前に同じ並びで出る。
  - ピン留めは中身の操作は許したまま掴み・リサイズだけを止める（`Lock(true)`）。ピン留めしたパネルを呼び出し終了で勝手に隠さない。ピン留めと入力ブロック（`BlockInput`、レーザーは指せるが中身の操作は止まる）を混同しない。これらの状態は設定ファイルに保存しない。
- フォーカスモードの切り替え（ショートカット 2 秒長押し）は **`app_shell` だけ**が行い、他の画面は `ui::focus_mode(cx)` / `ui::FocusMode` を読むだけにする。フォーカスモードの間は手首の時計（とフォーカス HUD）以外を隠してレーザー・パネル操作を止め、ダッシュボードの二回押し開閉も受け付けない。フォーカスモードの HUD などの表示専用パネルはレーザーを素通りさせる。
- ダッシュボードの開閉を決める前に `ctl.settings.lockdown` と `ui::tour::may_toggle(cx)` を確認する。開閉を許さない状態で押された二回押し（`PanelStatus::double_press` の増分）は **回数の記録（`self.toggles` 等）は更新して消費し**、後から状態が解除されたときにまとめて開閉しない。

## 5. 描画・入力・スレッドの安全

- **GPUI のウィンドウ更新**: ルートビューを借用したまま描画や入力配送を呼ばない（多重借用パニックの原因）。`WindowHandle::update` ではなく `cx.update_window(handle.into(), ...)` を使う。別のパネルのビューをフレーム更新の途中で直接更新せず、カーネルへ渡す順序を守る（`dashboard` の新規ウィンドウ処理など）。
- **メインスレッドでブロックしない**: ファイル読み書き、画像・アイコンのデコード、プロセス起動、通信待機、長い処理を render やメインスレッドのコールバックで直接行わない。バックグラウンドスレッドで実行し、結果はチャンネルで受け取ってビューに反映して `ui::notify(panel, cx)`（または `redraw`）で描き直す。間に合わないときは前の状態のまま描く。古い要求の結果を新しい状態に上書きしないよう世代番号や要求 ID を付ける。
- **読み戻しと描き直しの間引き**: ピクセル読み戻しは内容が変わったときか最低 250ms 間隔に限る。常に動く表示でも `DrawBudget` があるので、変化していない静止パネルを無駄に描き直さない（`PanelStatus` のうち自分のパネルだけに関わる状態で `cx.refresh_windows` しない）。
- **座標系と語彙**: トラッキング空間はメートル単位の右手系（前 -Z、上 +Y、右 +X）、パネル表面は +Z が正面・2D ピクセルは左上原点。OpenXR のプロファイル名や `trigger/value` などの入力語彙に合わせ、上位層でコントローラ機種名を直接判定しない。

## 6. テストの置き方と確認

- 状態遷移・配置計算・並び順などの純粋なロジックはクレート内に分けて `#[cfg(test)]` の単体テストで検査する（画面クレートの `cargo test -p <名前>`）。
- UI の操作可能な部品には GPUI の `.debug_selector(|| "識別名".into())` を付ける（`debug_selector` の引数は**クロージャ**で、文字列をそのまま渡す形とは異なる点に注意。実装の正確なシグネチャは `packages/libpanther/testkit` や既存画面のコードで確認できる）。シナリオテストは `apps/nyaw/crates/dev/scenarios/tests/` に置き、**UI に定義した `debug_selector` の識別子の文字列**で要素を探索・操作する。生の座標計算や機種プロファイル文字列をテストに直書きしない。
- シナリオテストで使う `testkit` の `Driver` とマクロの実シグネチャ（存在しないメソッド名を作らないこと）:
  - トレイトは `testkit::Driver`（`scenarios` クレートは `Driver` を再エクスポートしていないので `scenarios::Driver` とは書かない）。マクロは `testkit` 側の `on_every_runtime!(test_mod_name, |_, cx| ビューを作るクロージャ, ui::install)`（第 2 引数はシナリオ関数ではなく**ビュー生成クロージャ**）。既存の実例は `apps/nyaw/crates/dev/scenarios/tests/scenarios/` の各ファイル（例: `emoji.rs`）で確認できる。
  - `Driver` の操作は `kit.click("id")`・`kit.hover("id")`・`kit.down("id")`・`kit.up()`・`kit.drag("from", "to")`・`kit.scroll("id", 行数)` で、引数はすべて `&'static str` のセレクタ ID（パネル ID を第 1 引数に取らない）。別パネルを対象にするときは `kit.select_panel(panel_id)` または `kit.find("id") -> Option<PanelId>` を使う。
  - 状態の確認は `kit.try_bounds("id") -> Option<...>`（要素が描かれているかの確認）や `kit.read(|view| ...)`・`kit.app(|app| ...)`・`kit.kernel.panel(id)` を使い、`driver.open(...)` や `driver.has(...)` のような未定義のメソッドを呼ばない。アニメーションや非同期再描画の完了を待つには `kit.settle()`（複数フレーム進める）を使う。
  - 全ランタイム共通の基本操作は `Driver` に対して書いて `on_every_runtime!`（第 3 引数に `ui::install` を指定）で novr と VR の両方で回す。レイアウト・表示だけなら `NoVrKit`（`scenarios::novr`）、レーザーや把持など VR 固有の操作は `VrKit`（`scenarios::vr`）。テスト側で `ui::install` を忘れると nyaw の `Shell` 動作（テーマ・言語・ナビバー・リンク確認）が差し込まれない。
  - **頭の前に出す新しいパネルを足したら**、`scenarios/tests/scenarios/lying.rs` の `every_panel_is_usable` にもそのパネルの開閉・操作性チェックを追加する（仰向け・横向きでも使えるかを確かめる既存の仕組み）。
- 実 GPU を使う見た目の確認や実時間タイマーのテストは重くて不安定になりやすいので CI の通常ジョブに入れず、ローカルで `cargo test -p scenarios --test gpu -- --ignored <名前>` のように実行する。変更に関係する単体テストと `scenarios` の該当テストを実行して確認し、重い環境依存テストを実行していなければその旨を報告に書く。
