# nyaw（アプリケーション本体）

GPUI で GUI を描画する VR オーバーレイアプリケーションです。Windows と Linux で動作し、SteamVR（OpenVR）、OpenXR、およびヘッドセット不要のデスクトップエミュレーター（`novr`）に対応しています。

汎用的な VR 基盤である [`packages/libpanther/`](../../packages/libpanther/README.md)（Panther）の上に、nyaw 固有の画面、デザインシステム、空間ジェスチャー、設定、Luau プラグイン実行環境を構築しています。

リポジトリ全体の開発方針やスコープ基準は、ルートの [`CONTRIBUTING.md`](../../CONTRIBUTING.md) を参照してください。

## アーキテクチャとディレクトリ構成

関心事ごとに下位から上位へ向かう8つの層を定義し、原則として1つの責務に対して1つのクレートを割り当てています。下位の汎用基盤は `packages/libpanther/` に、nyaw 固有の実装はこのディレクトリ（`apps/nyaw/`）に配置します。

| 層 | 名前 | 主なクレート・場所 | 役割 |
|---|---|---|---|
| 0 | 基盤 | `crates/languages`、`crates/lottie`、`libpanther/foundation/*` | 他クレートへの実行時依存を持たない共有クレート（ロガー、アニメーション計算、言語定義、Lottie 描画、画素・寸法の型）です。 |
| 1 | Subsystems | `libpanther/subsystems/*` | OS、表示サーバー（X11 / Wayland）、WM、VR ランタイム、入力機器、オフスクリーン描画、音声、IME、通知、メディア制御などの環境差異を吸収します。 |
| 2 | オーバーレイ | `libpanther/kernel/overlay` | 3次元空間でのパネル配置、姿勢計算、レーザーの当たり判定、掴み移動を処理します（`kernel` の内部部品）。 |
| 3 | カーネル | `libpanther/kernel` | 設定管理、毎フレームの進行サイクル、パネル操作とシステム要求を統括します。 |
| 4 | UI | `crates/design`、`crates/i18n`、`crates/preferences`、`crates/gestures`、`crates/guide`、`crates/virtual_keyboard`、`crates/ui`、`crates/plugins`、`crates/updater`、`libpanther/panels` | GPUI のオフスクリーンウィンドウによるパネル描画、デザインシステム、多言語対応、設定保存、Luau プラグイン実行環境などを提供します。 |
| 5 | 画面 | `crates/screens/*`（`dashboard`、`wrist`、`toast`、`settings`、`setup`、`beam`、`testing`） | UI 層の上に構築される個別の機能画面です。画面クレートどうしは相互に依存しません。 |
| 6 | ブート | `crates/app_shell`、`src/main.rs` | 常駐パネルと各画面の生成・開閉を調停し、ランタイムを初期化してイベントループを開始します。 |
| 7 | テスト・開発 | `crates/dev/scenarios`、`crates/dev/features`、`crates/dev/studio`、`libpanther/testkit` | E2E シナリオテスト、ビルド補助（`cargo nyaw`）、ドキュメント用 UI 素材の自動撮影ツールです。本番バイナリには含まれません。 |

その他の主なディレクトリは次のとおりです。

- `plugins/`: プラグイン用の Luau 型定義（`nyaw.d.luau`）、サンプル（`examples/`）、配布版に同梱する文字盤・テーマ（`extras/`）を置いています（詳細は [`plugins/README.md`](plugins/README.md)）。
- `installer/`: Windows インストーラーおよび Linux 各パッケージ（AppImage、deb、rpm、pkg.tar.zst、tar.gz）の生成スクリプトとスモークテストです。
- `tests/`: クレート間の依存方向、ライセンス境界、`clippy.toml` の整合性を検証する境界テストです。

### 依存と境界のルール

- **単方向依存**: クレート間の依存（`dev-dependencies` を含む）は上位層から下位層への単方向のみとし、逆参照や循環依存は `tests/boundaries.rs` で禁止しています。
- **OS API の局所化**: ファイル、プロセス、通信、OS 固有 API を直接呼び出せるのは Subsystems、カーネル、`logger`、および層7の開発専用クレートに限ります。UI 層や画面からの直接呼び出しはルートの `clippy.toml` で禁止しているため、必要な操作はカーネルへのコマンド（`PanelCommand` / `Request`）または Subsystems 経由で行います。
- **環境非依存の UI**: UI 層以上のコードでは、OS や背後で動作している VR ランタイムの種類（OpenVR / OpenXR / `novr`）によって処理を分岐させません。

## ビルドとテスト

必要な開発ツール（Rust・Cargo 1.95以降、CMake、C++ コンパイラ、Linux の各種開発パッケージなど）の導入手順は、ビルドガイド（[`docs/ja/(developers)/building.mdx`](../../docs/ja/(developers)/building.mdx)）を参照してください。

以下のコマンドは、すべてこのディレクトリ（`apps/nyaw/`）で実行します。

```bash
# デスクトップエミュレーター（novr）で起動する（VR ヘッドセット不要）
cargo run -- --novr

# 配布版と同じ同梱プラグイン（文字盤・テーマ）を含めて起動する
cargo nyaw run --bundle-plugins="plugins/extras" -- --novr

# フォーマット確認・静的解析・単体テストを実行する
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

- `packages/libpanther/` 側のコードも変更した場合は、`packages/libpanther/` ディレクトリでも同じ検査コマンドを実行してください。
- 実機の VR ランタイム、GPU 描画、OS の表示サーバーや音声デバイスを必要とする重いテストには `#[ignore]` が付いています。関連箇所を変更した場合は、手元で `-- --ignored` を付けて確認してください。

## 開発時の主な規約

- **リアルタイム性と非同期化**: オーバーレイは VR の視界内に常時表示されるため、フレーム落ちを防ぐ必要があります。メインスレッドのフレームループ内でファイル I/O、画像デコード、通信、重い計算を直接実行せず、バックグラウンドスレッドから非同期に結果を受け取ってください。最適化は推測ではなくプロファイラ（`--profile`）やストレステストの実測値に基づいて判断します。
- **構造化ログ**: `println!` や `eprintln!` は使用せず、`logger` クレートのマクロ（`logger::info!` / `warn!` / `error!`）で出力します。ログレベルは環境変数 `NYAW_LOG`（既定は `info`）で切り替えられます。
- **外部 URL の起動**: ブラウザで URL を開く処理は、`cx.open_url` を直接呼ばず、確認ダイアログを表示する `design::link::open` を経由します。
- **座標系と入力語彙**: 3次元空間はメートル単位の右手系（前方 `-Z`、上 `+Y`、右 `+X`）とし、コントローラのプロファイルや入力の識別子は OpenXR の語彙に統一します。
- **コメント表記**: コード内コメントは日本語（常体）で1〜3行以内に簡潔に記述し、用語とスペース規則はルートの [`comment-dictionary.json`](../../comment-dictionary.json) に従います（ルートの `pnpm run comments:check:diff` で検査できます）。

## ライセンス

`apps/nyaw/` のソースコードは [MPL-2.0](LICENSE) で提供されています。名称「nyaw」やロゴ・アイコンなどのブランド資産はオープンソースライセンスの対象外であり、[`LICENSE-BRAND`](../../LICENSE-BRAND) が適用されます。プラグインの型定義やサンプルのライセンスは [`plugins/README.md`](plugins/README.md) を参照してください。
