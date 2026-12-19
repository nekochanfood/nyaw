# crates/dev/scenarios

層: 7 テスト

## 責務

nyaw の画面を [`testkit`](../../../../../packages/libpanther/testkit/AGENT.md) のキットで操作する E2E シナリオテストと、nyaw として実ランタイムを導入するコマンドを持つ。開発専用であり、本番バイナリには含まれない。nyaw の画面と設定を参照するため、ライセンスは MPL-2.0 とする。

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

## 実ランタイムを用いた E2E テスト

外部の VR ランタイムプロセスを実際に起動し、本番同等のパイプラインで動作を検証する（`tests/runtimes.rs`、`#[ignore]` 指定）。ランタイムの起動と停止は `testkit::runtimes` が行う。

- **実行コマンド**: `cargo test -p scenarios --test runtimes -- --ignored [monado|steamvr]`
- **画面の配信の検証 (`NYAW_E2E_DESKTOP`)**: `1` を指定すると、ランタイムが取り込める形式でこのセッションの画面を配信し（Wayland では portal 経由の DMA-BUF）、フレームをランタイムへ送って読み戻す。Windows では WGC と DXGI でそれぞれ試す。XWayland の帯を塗り替え続けて画面を動かし、1 フレームの送信時間を出力する。`rgba` を指定すると、比較のため RGBA で送る。SteamVR は Wayland なしで起動するため、この検証の間だけ `WAYLAND_DISPLAY` を戻す。
- **環境構築ツール (`cargo runtimes`)**: テストに必要なランタイムの取得・インストールを行うヘルパーコマンド（保存先はアプリのデータ保存先の `runtimes`。nyaw の識別情報を指定するため、Windows では `%LOCALAPPDATA%\nyaw\runtimes`。本体は [`testkit::cli`](../../../../../packages/libpanther/testkit/AGENT.md)）。
