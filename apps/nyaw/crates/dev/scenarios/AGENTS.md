# crates/dev/scenarios

層: 7 テスト

## 責務

nyaw の画面を実 GPU で描くテスト、[`testkit`](../../../../../packages/libpanther/testkit/AGENTS.md) のキットで画面を操作する E2E シナリオテスト、nyaw として実ランタイムを導入するコマンドを持つ。開発専用であり、本番バイナリには含まれない。nyaw の画面と設定を参照するため、ライセンスは MPL-2.0 とする。

## 主な公開 API

```rust
scenarios::vr(cx, build);           // nyaw の動作を差し込んだ VrKit
scenarios::novr(cx, build);         // nyaw の動作を差し込んだ NoVrKit
scenarios::desktop(cx, vr, build);  // nyaw の動作を差し込んだ DesktopKit
```

`on_every_runtime!` を使うシナリオは、3 番目の引数に `ui::install` を指定する。

## シナリオテスト

`tests/scenarios/` のシナリオは 1 つのバイナリにまとめる。実時間に依存する判定を含む `tests/audio.rs`、`tests/notifications.rs`、`tests/pointer_mode.rs` は、CPU の競合で判定が不安定にならないように別のバイナリにする。

### 寝転がり操作の合否

`tests/scenarios/lying.rs` は、仰向け、横向き、高い枕にもたれた姿勢などで各画面を実際に開き、目の前に出てレーザーで操作できるかを判定する（`VrKit::check_usable`）。姿勢ごとに 1 つのテストがあり、パネルごとの合否と不合格の理由は次のコマンドで表示する。

```sh
cargo test -p scenarios --test scenarios -- lying:: --nocapture
```

頭の前に出すパネルを足したら、`every_panel_is_usable` にも足す。

## 実 GPU を用いたテスト

`tests/gpu/` は、本番のフレームループと GPU で画面を描き、結果の画像の検証と、フレームの時間の計測を行う。GPUI のアプリは 1 プロセスで 1 回しか起動できないため、ケースごとに子プロセスを起動する。

- **実 GPU 描画検証 (look)**: `cargo test -p scenarios --test gpu -- --ignored look` を実行し、テーマやアクセントカラーごとの描画結果を画像ファイル（`target/tmp/look-*.bmp`）に出力して検証する。
- **アクセシビリティ検証 (a11y)**: `cargo test -p scenarios --test gpu -- --ignored a11y` を実行し、各スケール設定下におけるフォント描画の整合性を検査する。
- **チュートリアルの通し確認 (tutorial)**: `cargo test -p scenarios --test gpu -- --ignored tutorial` を実行し、本番のフレームループで wrist・ダッシュボード・セットアップを動かして、セットアップの完了からチュートリアルの完了までを「次へ」で通す。各手順のエミュレーター画面を `target/tmp/tutorial-*.bmp` に書き出す。セットアップの完了、ショートカットの二回押しが数えられたこと、チュートリアルの開始と終了は、決まった時間を待たずにアプリの状態を確かめて待つ（遅いランナーでも通るように、数えられなければ押し直す）。
- **負荷ストレステスト (stress)**: `cargo test -p scenarios --test gpu -- --ignored stress` を実行し、多数のパネルやアニメーション動作時における FPS、フレーム落ち率、各処理フェーズの平均および p95 処理時間を計測する。
- **両手のキーボードの計測 (keyboard_hands)**: `cargo test -p scenarios --test gpu -- --ignored keyboard_hands` で、仮想キーボードを片手・両手で指したとき（静止・揺らす・キーをなぞる）の FPS、フレーム落ち率、各処理フェーズの時間を計測し、`target/tmp/keyboard_hands.txt` に書き出す。
- **設定画面のホバーの計測 (settings_hover)**: `cargo test -p scenarios --test gpu -- --ignored settings_hover` で、中身の軽いカテゴリ（一般）、重いカテゴリ（外観）、同梱のテーマを読み込んだテーマの一覧の設定画面を並べ、サイドバーと本体をなぞったときの同じ値を計測し、`target/tmp/settings_hover.txt` に書き出す。どちらの計測も、描き直したフレームの数（`drawn`）と、描き直したフレームだけの組み立ての時間（`draw/drawn`。1 回の描き直しの重さ）を出す。

## 実ランタイムを用いた E2E テスト

外部の VR ランタイムプロセスを実際に起動し、本番同等のパイプラインで動作を検証する（`tests/runtimes.rs`、`#[ignore]` 指定）。ランタイムの起動と停止は `testkit::runtimes` が行う。

- **実行コマンド**: `cargo test -p scenarios --test runtimes -- --ignored [monado|steamvr]`
- **画面の配信の検証 (`NYAW_E2E_DESKTOP`)**: `1` を指定すると、ランタイムが取り込める形式でこのセッションの画面を配信し（Wayland では portal 経由の DMA-BUF）、フレームをランタイムへ送って読み戻す。Windows では WGC と DXGI でそれぞれ試す。XWayland の帯を塗り替え続けて画面を動かし、1 フレームの送信時間を出力する。`rgba` を指定すると、比較のため RGBA で送る。SteamVR は Wayland なしで起動するため、この検証の間だけ `WAYLAND_DISPLAY` を戻す。
- **環境構築ツール (`cargo runtimes`)**: テストに必要なランタイムの取得・インストールを行うヘルパーコマンド（保存先はアプリのデータ保存先の `runtimes`。nyaw の識別情報を指定するため、Windows では `%LOCALAPPDATA%\nyaw\runtimes`。本体は [`testkit::cli`](../../../../../packages/libpanther/testkit/AGENTS.md)）。

シナリオテストや GPU・ランタイムテストの追加・CI 登録を行うときは、先に [nyaw-testing-and-verification](../../../../../.agents/skills/nyaw-testing-and-verification/SKILL.md) を読む。
