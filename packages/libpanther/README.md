# Panther

VR アプリを作るための、再利用できる基盤。独立した Cargo ワークスペースで、[nyaw](../../apps/nyaw) はこの上に作られている。

| 場所 | 内容 |
|---|---|
| `foundation/` | ログ、アニメーション、識別情報などの共有クレート |
| `subsystems/` | OS、VR ランタイム、入力機器、描画環境の差異の吸収 |
| `kernel/` | 設定、フレームの進行、パネルの配置と操作 |
| `panels/`、`requests/`、`profiler/` | GPUI によるパネルの描画、部品からの依頼、計測 |
| `testkit/` | E2E テストの基盤 |
| `starter/` | この基盤だけで作る最小の VR アプリ |
| `vendor/` | 改変版の GPUI。ワークスペースには含まない |

アプリを作るときは、[`starter`](starter/AGENT.md) を出発点にする。全体の設計は [`apps/nyaw/AGENT.md`](../../apps/nyaw/AGENT.md) に記載する。

## ライセンス

[MIT](LICENSE-MIT) と [Apache-2.0](LICENSE-APACHE) のどちらかを選べる（MIT OR Apache-2.0）。同梱する第三者の素材には、それぞれのライセンスを適用する。

ここに置くクレートは、このワークスペースの外のクレートにパスで依存しない。この決まりと、全クレートのライセンスは `starter/tests/boundaries.rs` が検査する。

## 開発

コマンドはこのディレクトリで実行する。

```sh
cargo run -p starter -- --novr    # 最小のアプリを、デスクトップのエミュレーターで起動する
cargo test --workspace
```

バージョンは、アプリのバージョンとは別に `Cargo.toml` の `[workspace.package]` で管理する。

### vendor のテスト

`vendor/` はワークスペースに含まれないため、CI の `test` ジョブが `.github/scripts/vendor-tests.sh <クレート名>` で個別に実行する。対象は、両方の OS では `vendor/gpui`、Linux では `vendor/gpui_renderer_wgpu`、Windows では `vendor/gpui_renderer_d3d11` と `vendor/gpui_platform_windows` であり、いずれも直列（`--test-threads=1`）で実行する。`vendor/gpui` のテストが読み込む上流の素材は複製せず、スクリプトが GPUI のリポジトリの同じコミットから一時的に配置する。GPUI を更新する際は、スクリプトのコミットも合わせる。

## 別のワークスペースから使うとき

crates.io には公開していないため、パスか git の依存として指定する。描画に改変版の GPUI を使うので、`Cargo.toml` の `[patch]` と同じ指定を、利用する側のワークスペースにも書く必要がある。`[patch]` は、ビルドを始めたワークスペースのものだけが使われる。

## 名前

文章の中では Panther と書く。ディレクトリ名、D-Bus の名前、クリップボードの形式名などの ID は `libpanther` とし、環境変数、定数、関数などの変数名には `lib` を付けず `PANTHER_` や `panther` とする。

OS に渡す名前（保存先、D-Bus、GNOME Shell の拡張機能の ID など）と、動作中に読む環境変数の接頭辞は、アプリが起動の最初に `os::set_app` で渡す識別情報から作る（[`os`](subsystems/os/AGENT.md)）。ビルドとテストに使う環境変数の接頭辞は `PANTHER_` である。
