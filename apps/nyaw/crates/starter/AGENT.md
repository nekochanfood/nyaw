# crates/starter

層: 6 ブート

## 責務

`MIT OR Apache-2.0` のクレートだけで作る最小の VR アプリである。VR アプリを作るときの出発点と、MIT のクレートだけでアプリを作れることの検査を兼ねる。nyaw の配布物には含まれない。ライセンスは `MIT OR Apache-2.0` とする。

## アプリが用意するもの

| 用意するもの | このアプリの内容 |
|---|---|
| 識別情報（`os::AppInfo`） | `src/main.rs` の `APP`。保存先やランタイムへの登録に使う。自分のアプリの値に置き換える。 |
| 画面（GPUI のビュー） | 数を増やすボタンと終了ボタンを持つ `Counter`。 |
| パネルの起動仕様（`panels::PanelSpec`） | `spec()`。起動したときの目の前に 1 枚開く。 |
| アプリの動作（`panels::Shell`） | `Starter`。パネルの背景と文字の色だけを指定する。 |

起動の手順は、`os::set_app`、ロガーの初期化、`Kernel::boot`、`panels::run_shell` の順である。書体、効果音、ナビゲーションバー、設定の保存が必要になれば、`Shell` のメソッドと設定のテーブルを追加する（[`panels`](../panels/AGENT.md)）。nyaw の実装（[`ui`](../ui/AGENT.md)）は GPL-3.0-or-later であり、複製して利用する場合は、その条件に従う。

## 実行

```sh
cargo run -p starter              # VR ランタイムを探し、なければエミュレーターで起動する
cargo run -p starter -- --novr    # デスクトップのエミュレーターで起動する
```

## テスト手法

- **画面の操作 (`tests/app.rs`)**: [`testkit`](../testkit/AGENT.md) のキットでボタンを操作する。
- **ライセンスの境界 (`tests/license_boundary.rs`)**: ワークスペース全体を対象に、`MIT OR Apache-2.0` のクレートが `GPL-3.0-or-later` のクレートに依存しないこと（開発用の依存を含む）、すべてのクレートがどちらかのライセンスを指定していること、アプリを作るためのクレートが MIT のままであることを検査する。CI の `cargo test` で実行される。
