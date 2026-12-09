# crates/dev/studio

層: 7 テスト

## 責務

ウェブサイトなどに載せる UI の絵と動画を、nyaw を起動して台本（`apps/web/studio/*.toml`）のとおりに操作して撮る。開発専用で、本番のバイナリには含まれない。nyaw の画面を起動して操作するため、ライセンスは MPL-2.0 とする。

関係は一方向にする。studio が nyaw のクレートに依存して nyaw を操作し、nyaw のクレートは studio を参照しない。nyaw の側にあるのは、どのテストからも使える差し込み口だけである（`i18n` の `test-support` の `set_override` と `set_now`、`desktop` の `test-support` の `show_one_screen`・`set_sample_apps`・`set_sample_windows`、`dashboard` の `test-support` の `hide_debug_menu`・`bar_button_u`、`Kernel::set_notifications`・`Kernel::set_media`、`ui::run_with` の `Hooks`）。

台本の書き方と撮り方は [`apps/web/studio/README.md`](../../../../web/studio/README.md) にある。

## 構成

- **ライブラリ**（nyaw に依存しない）:
  - `script`: 台本の形、読み込み、検査。手順のまとまり（`run`）を展開し、起動する前に分かる誤り（ない役割、ない見え方、録画の始めと終わり、書き出す先の重なり）をすべて集める。
  - `roles`: パネルの役割の見分け。オーバーレイの鍵は番号なので、大きさと絵の画素数で見分ける。決まった役割（`DEFAULTS`）の前に、台本の `[[role]]` を調べる。
  - `film`: 写し取ったパネルを、目から見た 1 枚に描く（`still` と `record`）。
  - `image`: 縮小、PNG の読み書き、色。
  - `scene`: パネルの並び（`scene.json`）と WebP の書き出し、見えているパネルの一覧。
  - `media`: ffmpeg での WebM と WebP の書き出し、画像の読み込み。
- **コマンド**（`src/bin/studio`。`app` フィーチャー、既定で有効）:
  - `main.rs`: 台本を読み、撮る回ごとに自分を子プロセスとして起動し直す（GPUI のアプリは 1 プロセスで 1 回しか起動できない）。
  - `stage.rs`: novr のエミュレーター（窓なし）で、本番と同じパネルの nyaw を起動する。オーバーレイの状態を写し取るバックエンド。
  - `session.rs`: 台本の手順の実行。

## 実行

```sh
cargo run -p studio                    # すべての撮影を撮る（Windows、GPU、ffmpeg が要る）
cargo run -p studio -- about/hero   # <台本の名前>/<撮影の名前> の頭で絞る
cargo run -p studio -- --list          # 撮る回を並べる
cargo run -p studio -- --check         # 台本を調べるだけ
cargo test -p studio --no-default-features   # ライブラリのテスト（nyaw をビルドしない）
```

CI の `studio` ジョブは、ライブラリのテストを ffmpeg を入れて実行し、行のカバレッジが 90% を下回ると失敗にする（`apps/web/studio/` の台本も、テストが読んで調べる）。

## 広げる

- **新しい場面を撮る**: まず台本だけで書けるかを考える。役割は `[[role]]`、指す所は `{ click = { on, at } }`、待つのは `{ until = "役割" }`、くり返す手順は `[sequences]`、見え方は `[views]` で足せる。見えているパネルの鍵と大きさは `"panels"` の手順で表示できる。
- **手順を足す**: `script::Step` に足し、`Script::check` に起動前に分かる誤りの検査を、`session.rs` の `Session::step` に実行を書く。読み込みと検査のテストを `script` に足す。
- **書き出し方を足す**: 描き方や書き出しは、nyaw に依存しないライブラリ側に置いてテストを書き、コマンドからは呼ぶだけにする。
- **決まった役割を足す**: nyaw のパネルが増えたら、`roles::DEFAULTS` に足し、実際の大きさをテスト（`the_app_panels_are_told_apart_by_size`）に足す。
