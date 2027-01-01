---
name: nyaw-testing-and-verification
description: nyaw と libpanther の Rust テスト（単体テスト・`testkit` の `Driver`・`scenarios` の E2E シナリオテスト・実 GPU の `look`/`a11y`/`stress` テスト・実 VR ランタイムのテスト・`#[ignore]` テストの CI 登録・カバレッジ・`boundaries.rs`・`clippy.toml` の一致検査）を追加・変更・移動・レビューするときに必ず使う。「テストを追加して」「`#[ignore]` のテストを CI で回したい」「E2E シナリオテストを書いて」「`testkit` を依存に足して落ちる」「`boundaries.rs` の依存検査が失敗する」「`clippy.toml` を変えたらテストが落ちる」「カバレッジにテストが入っていない」「scenarios のテストで要素を押す」「`ui::install` が必要？」「Monado / SteamVR のテスト」などの話題や、`crates/dev/scenarios`、`libpanther/testkit`、ワークフローの test / coverage ステップを編集するときに使う。
---

# nyaw-testing-and-verification

nyaw と libpanther のテストの層分け、テストキット（`testkit`）と `scenarios` の正しい使い方、CI と `#[ignore]`・カバレッジの対応、境界・設定ファイルの検査を定める。Web（`apps/web`）の Playwright E2E のフレーキー対策は `fixing-web-flaky-tests` スキルを使う。

## 最初に読む正本

- `apps/nyaw/AGENTS.md`（「テスト手法」「依存の方向性」「OS 機能の禁止の仕組み」「カバレッジ」関連はルート `AGENTS.md` の「CI とリリース」）
- `packages/libpanther/testkit/AGENTS.md` と **`testkit/src/lib.rs`**（`Driver` トレイトと `on_every_runtime!` マクロの実シグネチャ。文書の型表記は簡略化されている箇所があるのでコードを正本にする）
- `apps/nyaw/crates/dev/scenarios/AGENTS.md` と `crates/dev/scenarios/src/lib.rs`（`scenarios::vr`・`novr`・`desktop` のヘルパー）
- `.github/workflows/ci.yml`（test ジョブ・Test GPU rendering 等の `--ignored` 実行リスト）・`.github/workflows/coverage.yml`・`.github/workflows/windows.yml`

## 1. テストの種類と置き場所（層とライセンスを越えない）

| テストの種類 | 置き場所・クレート | 使うものとルール |
|---|---|---|
| 単体テスト | 各クレート内の `#[cfg(test)] mod tests` | 自層の範囲で完結させる。**`testkit`・`scenarios`・`studio` を参照しない**（dev-dependencies にも足さない）。`tests/boundaries.rs` が dev-dependencies も含めて層と依存方向を検査するため、層 5 の画面が `testkit`（層 7）に依存すると即座に落ちる。外部 VR ランタイムと話す単体テストには `vr::mock::MockBackend` を使う |
| シナリオテスト（nyaw の画面を複数組み合わせて操作） | `apps/nyaw/crates/dev/scenarios/tests/`（層 7・MPL-2.0。`tests/scenarios/` の多くは 1 つのテストバイナリにまとめる） | `testkit` のキットと `Driver` を使う。nyaw の画面と設定を知ってよいのは `scenarios` 側だけ |
| `testkit` 自身の機能テスト・汎用キット拡張 | `packages/libpanther/testkit/`（層 7・**`MIT OR Apache-2.0`**） | **特定アプリの画面・nyaw 固有のクレートを参照しない**（ライセンス境界と再利用性のため）。nyaw 固有の操作手順は `testkit` ではなく `scenarios` に書く |
| 実 GPU での描画確認・フレーム計測 | `crates/dev/scenarios/tests/gpu`（`gpu` テストバイナリのケース） | 本番のフレームループと実 GPU（または CI では lavapipe）で描き、`target/tmp/look-*.bmp` などへ出力する。GPUI のアプリは **1 プロセスで 1 回しか起動できない**のでケースごとに子プロセスを起動する構造を崩さない |
| 実 VR ランタイムの E2E | `crates/dev/scenarios/tests/runtimes.rs`（`#[ignore]`） | `testkit::runtimes` で外部ランタイム（Monado・SteamVR）を起動・停止する |

画面の時間進行・拒否順序・配置計算のように **画面（GPUI）や OS 非依存の純粋ロジック** は、ビューから切り離した小さな状態・関数（例: `ui::quit` の `Sequence`）に分けて単体テストで固めるのが最も速く安定する。E2E でしか確認できない統合の流れだけを `scenarios` に回す。

## 2. `testkit` の `Driver`・キット・マクロの正確な使い方（API を捏造しない）

`testkit/src/lib.rs` の `Driver<V>` のメソッドは次のとおり。**`driver.open(...)` や `driver.has(...)` のようなメソッドは存在しない**。`click` などにパネル ID を第 1 引数に渡す形にもしない。

- セレクタ操作（引数は要素の `debug_selector` 識別子の文字列）: `click(&mut self, selector) -> &mut Self`、`hover`、`down`、`up`（`up` は引数なし）、`drag(from, to)`、`scroll(selector, lines)`（`lines` は `f32`）。戻り値が `&mut Self` なので `.click("a").click("b")` と連鎖できる（ただし関数の戻り値型 `impl Driver<V>` の扱いに合わせる）。
- パネルや状態の参照・ステップ: `read(|view| ...) -> R`、`app(|app| ...) -> R`（GPUI グローバルの読み書き）、`app` で nyaw の設定を変えるときもテスト用コンテキスト内で行う。`color_at(selector) -> u32`（`0xRRGGBB`）、`step() -> &mut Self`（1 フレーム進める）、`settle() -> &mut Self`（`SETTLE_FRAMES` = 60 フレーム進める既定実装で、アニメーションや非同期の再描画を完了させる。`VrKit` 固有の `settle` と区別する）、`select_panel(panel: PanelId) -> &mut Self`（以降の操作・読み取りの対象パネルを選ぶ。アプリ自身が後から開くパネルを操作するとき）、`try_bounds(selector) -> Option<Bounds<Pixels>>`（その要素が描かれていれば範囲、`None` なら未描画。`try_bounds("id").is_some()` で存在確認に使える）、`find(selector) -> Option<PanelId>`（その要素を表示している開いたパネルの ID）、`set_ime(ime: Ime)`（文字変換の差し替え）。
- **パネルを作って開く**: `Driver` の `open` ではなく、テスト側のキットの構築クロージャや `driver.select_panel(...)`・`ui::command`・`PanelSpec` の `spawns` など実際の経路を使う。既存の `scenarios/tests/scenarios/*.rs`（例: `attach.rs`・`emoji.rs`）のキットの作り方・開閉操作を写すのが確実。

### セレクタとコメント

- UI の操作対象には GPUI の **`.debug_selector(|| "識別名".into())`** を付ける（引数はクロージャ。文字列だけを直接渡す形とは違う）。シナリオ側ではその識別子の文字列（`"nav-close"` など）を `kit.click("nav-close")` の引数に渡す。テストに生のピクセル座標の計算やコントローラ機種プロファイル名（`"valve/index_controller"` 等）を直書きしない（機種の切り替えは `VrKit::profile(...)` を使う）。
- キーの待機に `std::thread::sleep` を使わず、キットの `step`・`settle` やフレーム進行で状態を進める（実時間のタイマーに依存して CI の CPU 競合で落ちやすくするため）。`settle` で待つ間に実時間の経過が必要な特殊な検証を除き、状態を確かめてから次へ進む。

### `on_every_runtime!` と `ui::install`（最重要のハマりどころ）

`testkit` の `on_every_runtime!` マクロの形は次の 2 通り（`testkit/src/lib.rs` の定義）:

- 2 引数: `on_every_runtime!(シナリオ関数の名前, ビュー生成クロージャ)` — 第 2 引数は **`view_factory`（`FnOnce` 等のビューを作るクロージャ、例: `|_, _| EmojiTest::default()`）であって、シナリオ本体の関数ではない**。
- 3 引数: `on_every_runtime!(シナリオ名, ビュー生成クロージャ, setup)` — 第 3 引数 `setup` は `fn(&mut gpui::App)` で、**キットを作る前に `App` へ実行される**（`ui::install` を渡すための引数）。シナリオ名の前に付けた属性（`#[ignore = "..."]` 等）は生成される `novr`・`vr` 両方の `#[gpui::test]` に付く。

シナリオ本体は次の形で書き、全ランタイムで動く基本操作は `Driver` に対して 1 回だけ書く（`testkit` の `Driver` を `use` して使う）:

```rust
use testkit::Driver;

fn click_target(kit: &mut impl Driver<MyView>) {
    kit.click("my-button");
    assert!(kit.read(|v| v.pressed));
}

// nyaw の画面を対象にするなら 3 引数で ui::install を渡す
testkit::on_every_runtime!(click_target_test, |_, cx| my_view(cx), ui::install);
```

マクロは生成されたテスト内で `$crate::NoVrKit::new(...)` と `$crate::VrKit::new(...)` を直接呼ぶため、**3 引数の `ui::install` を省略すると nyaw の `Shell`（テーマ・言語・ナビゲーションバー・リンク確認など）が差し込まれず、単体の基盤既定の動作で走ってしまう**。一方、`crates/dev/scenarios/src/lib.rs` の **`scenarios::vr(cx, build)`・`scenarios::novr(cx, build)`・`scenarios::desktop(...)` ヘルパーは内部で `cx.update(ui::install)` を実行している**ので、これらのヘルパーでキットを作る場合は `ui::install` が自動で入る（二重に入れる必要はない）。マクロや関数のどちらを使う場合も、`scenarios` クレートのテストでは `scenarios::vr` / `scenarios::novr` を使う既存形式か、`testkit::Driver` と 3 引数の `ui::install` を使う形式にそろえる。`#[gpui::test]` を直接書いてフレームループを介さず `sync_panel`・`dispatch_input`・`PanelRoot` 等を呼ぶテストでは、`ui::install`（Panther 基盤単体なら `panels::set_shell`）を先に呼んでシェルを差し込む（`ui/AGENTS.md`・`panels/AGENTS.md`）。

### キット別の使い分け

- `NoVrKit`（`scenarios::novr`）: ヘッドレスのエミュレーターで動くレイアウト・表示ロジックの確認。マウス・キー入力の注入、`screenshot()`・`color_on_screen` での画面検証、`find` でのパネル探索。
- `VrKit`（`scenarios::vr`）: 6DoF 空間・コントローラ操作。`hand` での把持、`profile` での機種切り替え、`input` での生入力（親指タッチ・トリガー浅引きなど `Action` で表せない入力）、**`render_model` でレンダーモデル名を偽装して操作ガイドの機種判定を試す**、空間ドラッグ（`drag_panel`）や照準（`aim_at`）、頭の移動（`move_head`）や姿勢変更、`bounds`/`try_bounds`。
  - `VrKit::check_usable` は「今の頭の姿勢でパネルが目の前に出てレーザーで操作できるか」（視線からの角度・面の向き・傾き・レーザーが中心に届くか）を判定する。**トリガーを押している間はレーザーが押したパネルに留まって遮蔽判定をできないため不合格になりうる**点に注意する。
  - `check_usable` を使う寝転がり検査 `scenarios/tests/scenarios/lying.rs` の **`every_panel_is_usable` には、頭の前に出す新しいパネルを足したら必ずチェックを追加する**（全姿勢マクロで各姿勢のテストが回る）。
- `DesktopKit`: パネルウィンドウへの直接入力や実ランタイムへの描画転送の検証用。

## 3. `#[ignore]` と CI・カバレッジの対応（抜け道に注意）

`cargo test` では `#[ignore]` 付きのテストは既定でスキップされる。**CI で `#[ignore]` 付きテストを実行させているのは、ワークフローが個別のステップで `--ignored` とテスト名のフィルタを明示しているから**である。`#[ignore]` を付けただけでは CI では一切実行されないし、フィルタに名前を足し忘れても「CI が緑」になる。

- **ワークフローに `#[ignore]` テストを足したら**:
  1. 目的のジョブ（`ci.yml` の該当ステップ、`windows.yml` など）の `cargo test ... -- --ignored ...` の **フィルタ引数の並びにテスト名（またはその部分文字列）を足す**（libtest のフィルタは指定した語のいずれかをテスト名に含むものに一致する）。OS 固有のテストはその OS のジョブに足す（`windows.yml` の `ime --features desktop -- --ignored --test-threads=1` など）。
  2. **`.github/workflows/coverage.yml` にも同じテストの実行を足す**（ルート `AGENTS.md`・`coverage.yml` のコメント「CI の test ジョブと windows.yml が `#[ignore]` を付けて実行するテストも計測に含める」）。`coverage.yml` は対象の `cargo test` を `cargo llvm-cov` の計測下で回すため、`--ignored` のリストが欠けるとそのテストの行がカバレッジに乗らない。ただし `coverage.yml` では `--no-fail-fast` や末尾の `|| true` が付く箇所があるので既存の形式に合わせる。
  3. **既存の意図的な除外を消さない**: `coverage.yml` の GPU テストリストには `tutorial` が入っていないが、これは **`tutorial` を計測付きの遅い実行で流すと開始が間に合わず失敗するため意図的に除外している**から（`ci.yml` には `tutorial` がある）。リストの機械的な完全一致を強制するために `coverage.yml` へ `tutorial` を足したり、逆に `ci.yml` から `tutorial` を消したりしない。新たに CI のフィルタへ名前を足すときは `coverage.yml` の該当リストにも足し、既存の除外理由コメントを残す。
- **CI で実行する `#[ignore]` の例（現状の区分）**:
  - `audio` の `steam_audio_spatializes_with_hrtf`（`env -u PANTHER_SKIP_PHONON` 付きで実行）、`fake_phonon`（Linux）、`ime` の mozc の Windows テスト（`windows.yml`）、Linux の `monado` の `fake_libmonado`、`vr` の GPU 取り込み（`import`・`gpu::tests` を lavapipe で、`PANTHER_REQUIRE_GPU_IMPORT=1` や skip を無効にして「検証せず通過」を防ぐステップがある）と novr の `hidden_panel_upload_replaces_gpu_texture`（Xvfb）、`desktop` の X11 `linux_capture` の `x11_`（`PANTHER_X11_SERVER=xvfb` や Xvfb 下で `--test-threads=1`）やドラッグ＆ドロップのテスト、および `scenarios --test gpu` のうち CI で lavapipe 実行するケース名の並び（`ci.yml` の `Test GPU rendering` ステップのリスト）。
- **CI には入れず、関係コードを変えたとき手元で `--ignored` を付けて実行するもの**:
  - 実 VR ランタイムを起動するもの（`scenarios/tests/runtimes.rs` 全体や `kernel/overlay/tests/animation_runtime.rs` のうち CI 対象外のもの。CI は Monado の指定ケースのみ実行）。
  - 実 GPU や画面依存の重い・不安定なケース: `scenarios --test gpu` の `site`（描画倍率を変えられるのは Windows のみ・Linux はスキップ）、`stress`（負荷計測）、`anim_cost`、`keyboard_hands`、`settings_hover`、Windows 専用の `guide` や `novr_keys` など（`ci.yml` の GPU リストにこれらを入れない）。
  - 対話中のデスクトップ・表示サーバー・OS 状態を使うもの（`windows_capture.rs`、portal のテスト、`wayland_compositor` の起動テスト、`scenarios` の `desktop_stream`、OS キーボード・通知の実機検証）、音声出力デバイスを鳴らす `output_device_plays_to_the_end`、GitHub と通信して実際に nyaw をインストールする `scenarios` の `update`、性能計測の `launcher_redraw_cost`。
- **カバレッジの仕様**: アプリのカバレッジは日次の `coverage.yml`、Web は `web.yml` の Vitest で測り、**下限（閾値）は設けない**。nyaw のテストが実行した Panther の行を nyaw の `lcov.info` に含める仕組み（`--dep-coverage` で Panther のパッケージ名を指定）があり、Codecov で libpanther 側と合わせる（概要の表には含めない）。アプリの集計からは検証用画面の `testing` と支援コードの `testkit`・`scenarios` を除外する設定（`coverage.yml` の ignore 正規表現）が入っているので消さない。`coverage.yml` はビルドをキャッシュしない（2 ワークスペース合わせて 5GB を超えるため）・`main` push と日次等の設定に沿う。

## 4. 実ランタイムや実環境を使うテストの隔離

- **利用者の環境・設定を壊さない**: `testkit::runtimes` はテスト完了時にランタイムプロセスを安全に停止して後始末し、**起動中のランタイムがある場合は設定を壊さないようにテストを省略する**。新しいランタイムテストでもこの保護を外さない。
- **Monado**: Windows は GitLab CI のビルドを取得してシミュレーション HMD で動かし、Linux は OS パッケージの Monado を HMD・ディスプレイ無し向けに模擬 HMD と null compositor（合成省略）で起動する。CI の lavapipe 上で動かす。Linux では送った画像が表示されたかを確かめられない制約がある。`fake_libmonado` のテストのように FFI 経由の検証は C コンパイラが要るので Linux 限定である。
- **SteamVR**: 一時の `VR_CONFIG_PATH` に null ドライバを有効化した独立設定を作って起動する（本物の SteamVR の設定ディレクトリを汚さない）。物理 HMD が無いため Linux では direct mode を無効化し、`allowFallbackMirrorWindowLinux` でウィンドウフォールバックを許可する。このフォールバックは X11 専用なので、起動時に **`SDL_VIDEODRIVER=x11` を設定し、`WAYLAND_DISPLAY` を外す**（XWayland 経由にする）。CI で Monado を動かすステップのように失敗時にログを出して原因を残す形にする。

## 5. 境界テストと `clippy.toml`・OS API 制限に関わるテスト

- **層・ライセンスの検査**: nyaw 側は `apps/nyaw/tests/boundaries.rs`（`every_crate_is_mpl`、`layer()` のクレート→層マップ、`allowed` の依存許可・dev-dependencies も同規則、`rejects_reverse_and_unlisted_screen_dependencies` の負例、`gpui_is_the_same_as_in_panther` で `apps/nyaw/Cargo.toml` と `packages/libpanther/Cargo.toml` の `gpui` 指定・`[patch]` 行の一致）。Panther 側は `packages/libpanther/starter/tests/boundaries.rs`（ライセンス・層・依存・`the_code_does_not_name_nyaw` 等）。新規クレートを足したら `layer()` への追加が必須で、同層の画面依存を勝手に許可しない。`the_code_does_not_name_nyaw` は `git grep -inI nyaw`（Markdown・lock・テスト自身と `github.com/nekochanfood/nyaw`・`apps/nyaw` 以外を除外）なので、Panther の `.rs` や `Cargo.toml` のコメントに「nyaw」と書いても落ちる。
- **`clippy.toml` の継承と複製テスト**: clippy はクレートのディレクトリから親へ向かって見つけた **最初の 1 つだけ**を使う（継承・結合しない）。
  - OS 機能を許可するクレート（`libpanther/kernel`、`libpanther/foundation/logger`、`libpanther/subsystems`、`libpanther/testkit`、`apps/nyaw/crates/dev/{scenarios,studio,features}`）にはルートの `clippy.toml` のうち OS 以外の URL 制限だけを写した短い `clippy.toml` がある。ルートの OS 以外の禁止規則を変えたらこれらも揃える。
  - `libpanther/kernel/overlay` は親の `kernel/clippy.toml` の OS 許可を打ち消すため **ルートの `clippy.toml` 全体を完全に複製**してあり、`libpanther/kernel/overlay/tests/clippy_config.rs` がバイト単位の一致を検査する。ルートの `clippy.toml` を編集したらコピーも更新して一致させる（片方だけ編集するとテストが落ちる）。
  - 上位層の `build.rs`（コード生成）やファイル・プロセスを使うテスト（`tests/boundaries.rs` 等）で `std::fs`・`Command` が必要なら、ファイルまたは関数の先頭に **`#![allow(clippy::disallowed_methods, clippy::disallowed_types)]` と理由のコメント**を付ける（`cargo clippy --workspace --all-targets -- -D warnings` でテストも検査されるため）。**通常のアプリ本体コードに `allow` を付けて禁止を逃げない**（`clippy::disallowed_methods` の局所 `#[allow]` も理由がなければ避ける）。
- ログ・出力の規則: テストコード以外で `println!`・`eprintln!` をデバッグ用に残さない（`logger` の構造化マクロを使う）。`#[test]` を足したら単体テストなら該当クレートの `cargo test -p <crate>`、シナリオなら `cargo test -p scenarios --test scenarios -- <フィルタ>` や `--test <バイナリ名> -- <フィルタ>` で実行し、GPU・実機テストは環境が許すものだけ `--ignored` を付けて実行する。未実行の重いテスト・未検証 OS は報告で未実行と明記する。
