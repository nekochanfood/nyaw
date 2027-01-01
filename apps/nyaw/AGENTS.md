# AGENTS.md

nyaw は、GPUI で GUI を描画する VR オーバーレイシステムである。Cargo ワークスペースを採用しており、関心事に応じて層を定義し、原則として 1 つの責務に対して 1 クレートを割り当てる。

この文書はアプリ（`apps/nyaw/`）を対象とする。パスとコマンドは、このディレクトリを起点とする。リポジトリ全体の構成と共有の規約はルートの [`AGENTS.md`](../../AGENTS.md) を参照する。

`libpanther/` で始まるパスは、基盤のワークスペース [`packages/libpanther/`](../../packages/libpanther/README.md) の中の場所を指す。設計の全体は両方にまたがるため、この文書にまとめて記載する。

## プラグインテーマの表現を変更するとき

見た目の変更はプラグイン側（テーマの `.toml` と `shaders/*.glsl`）で行う。nyaw 本体が行うのは、指定を省略したときの見た目を一切変えない共通 API と UI の拡張性の追加だけとする。

- nyaw の画面や部品のコードに、特定テーマの見た目を作るためのハードコード（特定部品の角丸・色・影・質感を固定値で上書きする、テーマ ID で出し分けるなど）を書かない。色、形状、陰影、模様、動きの指定値とシェーダーコードはプラグインが持ち、nyaw は `Surfaces` の部品スロットなどの API を通じてそれを受け取るだけにする。副操作ボタンが `secondary` スロットを使うなど、部品の種類に応じた意味のあるスロットの割り当ては共通 API としてよい。
- まず既存のテーマ API とプラグインの GLSL で実現できるか確認する。足りない場合は、他のテーマでも利用できる汎用 API を nyaw 側に追加し、プラグイン側の `.toml` や GLSL に値を書いて表現する。
- nyaw 本体や描画基盤に特定のテーマ名・ID による分岐や、特定の質感専用のプロパティを追加しない。テーマの色や角丸などの指定値を、nyaw 側で無視・固定値に上書きしない（プレビューなどの縮尺変換は倍率を掛けるにとどめる）。
- API やスロットを追加したら、省略時の既定値は `None`（従来の面・色・形状を使う状態）とし、指定を省略した既存テーマの表示が変わらないことをテストで確かめる。[テーマ API の説明と使用例](plugins/extras/theme/README.md) とテストも更新する。

## ディレクトリとライセンス

アプリは 2 つの Cargo ワークスペースに分かれる。

| 場所 | 内容 | ライセンス |
|---|---|---|
| `apps/nyaw/`（このディレクトリ） | nyaw の画面、デザイン、設定、プラグインの実行環境。 | [MPL-2.0](LICENSE) |
| [`packages/libpanther/`](../../packages/libpanther/README.md) | VR アプリを作るための、再利用できる基盤。nyaw の画面と識別情報を含まない。 | MIT OR Apache-2.0 |

どちらに置くかは、次の基準で決める。

- **nyaw**: 動き、見た目、機能のうち、nyaw ならではのもの。
- **Panther**: 汎用で、nyaw ならではの部分を含まないもの。仕組みが汎用でも、動きの長さや寸法のようにデザインを決める値は nyaw に置く。

nyaw は、Panther のクレートをパスの依存として使う。逆向きの依存はない。改変版の GPUI（`libpanther/vendor/`）の指定は `[patch]` で行う。`[patch]` は、ビルドを始めたワークスペースのものだけが使われるため、両方の `Cargo.toml` に同じ内容を書く。ずれていないことは `tests/boundaries.rs` が検査する。

## アーキテクチャの階層構造

システムは下位から上位へ向かう 8 つの層で構成される。すべてのクレートはいずれかの層に属する。新しいクレートを追加する場合も、所属する層を決定したうえで本目次へ追加する。

| 層 | 名前 | 位置づけ |
|---|---|---|
| 0 | 基盤 | どの層からも参照できる共有クレート。他クレートへの実行時コード依存を持たない。 |
| 1 | Subsystems | OS、VR ランタイム、入力機器、描画環境などの差異を吸収する。 |
| 2 | オーバーレイ | 3 次元空間内におけるパネルの配置、姿勢計算、当たり判定を処理する。 |
| 3 | カーネル | アプリケーション設定、フレーム進行、パネル操作を統括する。 |
| 4 | UI | GPUI の非表示ウィンドウを用いたパネル描画と、入力イベントの変換を行う。 |
| 5 | 画面 | UI 層の上に構築される個別の機能画面（ダッシュボードや設定画面など）。 |
| 6 | ブート | エントリポイント（`src/main.rs`）。設定読み込みとランタイム初期化を行い、イベントループを開始する。 |
| 7 | テスト | 開発専用のエンドツーエンド（E2E）テスト基盤。本番バイナリには含まれない。 |

### クレート一覧

各クレートの詳細な責務や公開 API については、それぞれのリンク先にある `AGENTS.md` を参照する。

| 層 | クレート | 概要 |
|---|---|---|
| 0 | [`libpanther/foundation/logger`](../../packages/libpanther/foundation/logger/AGENTS.md) | logfmt 形式に対応した横断的構造化ロガー。 |
| 0 | [`libpanther/foundation/animation`](../../packages/libpanther/foundation/animation/AGENTS.md) | アニメーションの計算と遷移の状態の管理。長さや緩急の値は持たない。GPUI や UI 部品には依存しない。 |
| 0 | [`libpanther/foundation/appinfo`](../../packages/libpanther/foundation/appinfo/AGENTS.md) | アプリの識別情報の定義（名前、識別子、登録キー、バージョン、取得元）。保持は `os` が行う。 |
| 0 | [`crates/languages`](crates/languages/AGENTS.md) | 対応する言語（コードと自称名）。一覧はルートの `locales/languages.json` から生成する。 |
| 0 | [`crates/lottie`](crates/lottie/AGENTS.md) | Lottie の再生（指定フレームの描画、押した位置の部品の判定、区間の名前）。GPUI には依存しない。 |
| 0 | `libpanther/foundation/metrics` | オーバーレイ層とデザイン層が共有する、パネルの寸法の型。値は `design` が持つ。 |
| 0 | [`libpanther/foundation/pixels`](../../packages/libpanther/foundation/pixels/AGENTS.md) | 画面を取り込む側と VR ランタイムが受け渡す、画素の並びと画像の型。 |
| 1 | [`libpanther/subsystems`](../../packages/libpanther/subsystems/AGENTS.md) | 各サブシステムの再エクスポートと、VR ランタイムの入力から共通フレーム情報を作る処理。 |
| 1 | [`libpanther/subsystems/apps`](../../packages/libpanther/subsystems/apps/AGENTS.md) | インストール済みアプリの解決（名前・実行ファイル名・アイコン）と Windows での起動。Linux の起動は `desktop` が行う。 |
| 1 | [`libpanther/subsystems/os`](../../packages/libpanther/subsystems/os/AGENTS.md) | データ保存先パス、ランタイム検出、高精度タイマーなどの OS 差異の吸収。 |
| 1 | [`libpanther/subsystems/vr`](../../packages/libpanther/subsystems/vr/AGENTS.md) | OpenVR、OpenXR、および非 VR 用エミュレーター（novr）のランタイム抽象化。 |
| 1 | [`libpanther/subsystems/vr/openxr_scene`](../../packages/libpanther/subsystems/vr/openxr_scene/AGENTS.md) | OpenXR の主アプリ候補を探す内部部品。 |
| 1 | [`libpanther/subsystems/vr/monado`](../../packages/libpanther/subsystems/vr/monado/AGENTS.md) | Monado 系ランタイム固有の処理。 |
| 1 | [`libpanther/subsystems/input`](../../packages/libpanther/subsystems/input/AGENTS.md) | コントローラの機種別入力マッピングと骨格ハンドトラッキングの処理。 |
| 1 | [`libpanther/subsystems/rendering`](../../packages/libpanther/subsystems/rendering/AGENTS.md) | GPUI のオフスクリーン描画、ピクセル読み戻し、VR ランタイムへの転送。 |
| 1 | [`libpanther/subsystems/audio`](../../packages/libpanther/subsystems/audio/AGENTS.md) | 音声出力および Steam Audio による空間音響処理。 |
| 1 | [`libpanther/subsystems/keyboard`](../../packages/libpanther/subsystems/keyboard/AGENTS.md) | 仮想キーボードのレイアウト定義、文字入力、修飾キー状態の管理。 |
| 1 | [`libpanther/subsystems/desktop`](../../packages/libpanther/subsystems/desktop/AGENTS.md) | 画面・ウィンドウのキャプチャ、画像取得、OS 側への入力注入。 |
| 1 | [`libpanther/subsystems/desktop/compositor`](../../packages/libpanther/subsystems/desktop/compositor/AGENTS.md) | `desktop` の内部部品。Linux で nyaw の中のアプリのウィンドウを配信する Wayland コンポジタ（`desktop` だけが依存する）。 |
| 1 | [`libpanther/subsystems/ime`](../../packages/libpanther/subsystems/ime/AGENTS.md) | アプリの中の入力欄に打った文字の変換（IME）。 |
| 1 | [`libpanther/subsystems/media`](../../packages/libpanther/subsystems/media/AGENTS.md) | システム内で再生中のメディア情報の取得と再生制御。 |
| 1 | [`libpanther/subsystems/notifications`](../../packages/libpanther/subsystems/notifications/AGENTS.md) | OS 通知の取得と、通知クリック時の対象アプリ起動連携。 |
| 1 | [`libpanther/subsystems/update`](../../packages/libpanther/subsystems/update/AGENTS.md) | リリース一覧の取得、インストーラーのダウンロードと検証、インストーラーの起動。 |
| 1 | [`libpanther/subsystems/net`](../../packages/libpanther/subsystems/net/AGENTS.md) | プラグインの通信（HTTP(S)）。本文の大きさ、時間、リダイレクトの上限。 |
| 1 | [`libpanther/subsystems/diagnostics`](../../packages/libpanther/subsystems/diagnostics/AGENTS.md) | 起動時の診断情報（版、配布形式、OS、CPU、GPU、ランタイム、デバイス）の収集とログ出力。 |
| 2 | [`libpanther/kernel/overlay`](../../packages/libpanther/kernel/overlay/AGENTS.md) | パネル配置、アタッチ処理、光線交差判定、掴み移動、親子関係、暗転演出の制御（`kernel` の内部部品。`kernel` だけが依存する）。 |
| 3 | [`libpanther/kernel`](../../packages/libpanther/kernel/AGENTS.md) | 設定管理、毎フレームの更新サイクル、パネル操作を統合する中核。 |
| 4 | [`libpanther/panels`](../../packages/libpanther/panels/AGENTS.md) | パネルの基盤。GPUI のオフスクリーンウィンドウによる描画、ポインタイベント変換、フレームループ。 |
| 4 | [`crates/ui`](crates/ui/AGENTS.md) | nyaw の画面で共有する部品と、パネルの基盤に差し込む nyaw の動作。 |
| 4 | [`crates/virtual_keyboard`](crates/virtual_keyboard/AGENTS.md) | 仮想キーボードと、打った文字の送り先。`ui` が `ui::keyboard` として公開する。 |
| 4 | [`libpanther/requests`](../../packages/libpanther/requests/AGENTS.md) | 部品からフレームループへの依頼（描き直し、効果音、ツールチップ、リンク、画像の解放）。 |
| 4 | [`crates/design`](crates/design/AGENTS.md) | デザインシステム（トークン、共通コンポーネント、テーマ管理）。 |
| 4 | [`libpanther/profiler`](../../packages/libpanther/profiler/AGENTS.md) | 計測時のみ動作する軽量プロファイラ。 |
| 4 | [`crates/i18n`](crates/i18n/AGENTS.md) | 画面表示文字列の多言語対応。 |
| 4 | [`crates/gestures`](crates/gestures/AGENTS.md) | nyaw ならではの、空間での操作（両手のグリップで出す枠、画面を掴んで着脱する磁石、手との間のポータル、配信からゲームへのドラッグ）。オーバーレイ層に差し込む。 |
| 4 | [`crates/guide`](crates/guide/AGENTS.md) | コントローラの操作ガイド（レンダリング画像の操作部分を円で囲み、テールで説明と結ぶ）。 |
| 4 | [`crates/identity`](crates/identity/AGENTS.md) | nyaw の識別情報（名前、保存先、SteamVR のアプリキー、更新の取得元）。 |
| 4 | [`crates/preferences`](crates/preferences/AGENTS.md) | カーネルが解釈しない nyaw の設定（画面の見た目と動作）の定義、読み込み、保存。 |
| 4 | [`crates/plugins`](crates/plugins/AGENTS.md) | Luau で書いたプラグインの読み込み、実行（時間とメモリーの上限、サンドボックス）、ページの描画。 |
| 4 | [`crates/updater`](crates/updater/AGENTS.md) | 更新の状態と、更新確認・インストールの操作（ダッシュボードと設定画面が共有する。画面ではない）。 |
| 5 | [`crates/screens/testing`](crates/screens/testing/AGENTS.md) | 開発時の動作確認・E2E テスト用の各種検証画面。 |
| 5 | [`crates/screens/wrist`](crates/screens/wrist/AGENTS.md) | 手首に常駐する腕時計型パネル。 |
| 5 | [`crates/screens/toast`](crates/screens/toast/AGENTS.md) | OS 通知のトースト表示（HUD、手首、ダッシュボード間を移動）。 |
| 5 | [`crates/screens/dashboard`](crates/screens/dashboard/AGENTS.md) | ランチャー、画面配信、再生制御、クイック設定を統合したダッシュボード。 |
| 5 | [`crates/screens/settings`](crates/screens/settings/AGENTS.md) | カテゴリ別に整理されたアプリケーション詳細設定画面。 |
| 5 | [`crates/screens/setup`](crates/screens/setup/AGENTS.md) | 初回起動時や設定リセット時に表示するセットアップウィザード。 |
| 5 | [`crates/screens/beam`](crates/screens/beam/AGENTS.md) | コントローラのレーザー光線、カーソル表示、ドラッグ挙動、ツールチップ。 |
| 6 | [`crates/app_shell`](crates/app_shell/AGENTS.md) | 常駐パネルと画面の生成・開閉を調停する。 |
| 6 | `src/main.rs` | アプリケーション起動処理。ロガー初期化、設定読み込み、初期パネル生成を担う。 |
| 6 | [`libpanther/starter`](../../packages/libpanther/starter/AGENTS.md) | Panther のクレートだけで作る最小の VR アプリ。Panther のクレートの境界の検査を持つ。 |
| 7 | [`libpanther/testkit`](../../packages/libpanther/testkit/AGENTS.md) | 宣言的な E2E テストの基盤（開発専用）。 |
| 7 | [`crates/dev/scenarios`](crates/dev/scenarios/AGENTS.md) | nyaw の画面を操作する E2E シナリオテストと、実ランタイムの導入コマンド（開発専用）。 |
| 7 | [`crates/dev/features`](crates/dev/features/AGENTS.md) | 足す機能、外す機能、同梱するプラグインを選んでビルドする `cargo nyaw`（開発専用）。 |
| 7 | [`crates/dev/studio`](crates/dev/studio/AGENTS.md) | nyaw を起動して台本のとおりに操作し、ウェブサイトなどに載せる UI の絵と動画を撮る（開発専用）。 |

## ドキュメントの配置方針

本リポジトリでは、情報の重複と散逸を防ぐためにドキュメントの記載範囲を厳密に分離する。

- **ルート `AGENTS.md` の役割**: システム全体の目次、アーキテクチャ境界、層間の依存関係、共通の設計思想および規約のみを記載する。特定のクレート単体に閉じた話題はここに含めない。
- **クレート別 `AGENTS.md` の役割**: 各クレートの責務、公開 API、内部設計、テスト手順は `crates/<クレート名>/AGENTS.md` か `libpanther/<クレート名>/AGENTS.md`（サブシステムは `libpanther/subsystems/<名前>/AGENTS.md`、入れ子のクレートはそのディレクトリ）に記載する。他のクレートの仕様を複製せず、`../kernel/AGENTS.md` のように相対リンクで参照する。
- **構成の統一**: 各クレートの `AGENTS.md` は、冒頭に「層」と「責務」を明記し、続いて「主な公開 API」、その後に設計思想や固有の仕様を記述する構成とする。

## 依存関係とフィーチャー設計

モジュール間の疎結合性を維持し、ビルド時間とテスト実行速度を最適化するために、依存の方向とフィーチャーの切り替えを厳格に管理する。

### 依存の方向性

<!-- coderabbit-ai-generated:v1 -->

<!-- coderabbit-ai-generated-section:v1:509047235509123a196ad98b49fd192f0c99f2ac6c08c984fa4b59dbfb28d9c2 -->

依存関係は原則として上位層から下位層への単方向とする。逆方向の依存や循環依存は禁止する。依存（開発用も含む）と所属の層は、nyaw のクレートは `tests/boundaries.rs`、Panther のクレートは `libpanther/starter/tests/boundaries.rs` で検査する。

<!-- /coderabbit-ai-generated:v1 -->

```
vr・input・rendering など ← overlay・subsystems ← kernel ← panels ← ui ← 画面 (dashboard / wrist など) ← main
```

- **同じ層の中の依存**: 許可する組を検査に列挙する。層 4 は `design`・`i18n`・`panels` ← `gestures`・`guide`・`preferences` ← `virtual_keyboard` ← `ui` ← `plugins`・`updater` の順とし、`requests` は `design` と `panels` が、`profiler` は `panels` と `ui` が使う。
- **テストの依存**: 開発用の依存も同じ規則に従う。上の層のクレートと組み合わせるテストは、層 7 の `scenarios` に置く。
- **カーネルとサブシステムの関係**: カーネルは設定およびフレーム進行の目的で `subsystems` を参照する。Subsystems 内部の依存順序は `os ← vr ← input / rendering`、`os ← keyboard`、`os ← apps / desktop / update`、`os ← media / notifications / ime`、`apps ← desktop / media / notifications`（アプリ情報の解決は `apps` にまとめ、Linux の起動だけ `desktop` が持つため）とし、上位層への逆参照は行わない。`audio` は他サブシステムに依存せず、位置計算には `glam` を用いる。`desktop` は `vr` に依存せず、画像の型は基盤の `pixels` を `vr` と共有する。部分クレート同士では、`compositor` が `os` に、`monado` が `openxr_scene` に、`diagnostics` が `vr`・`input`・`update`・`audio` に依存する（いずれも下位への依存）。`media` と `notifications` の `os` 依存は Linux 限定である。
- **OS 機能へのアクセス**: OS の API（プロセス・ファイル・通信、`windows` クレートなど）を直接呼べるのは、サブシステム・カーネル（内部部品の `kernel/overlay` を除く）・`logger`・`testkit`・`scenarios`・`studio`・`features`・ブート層（`src/main.rs` の `windows_subsystem` 属性と `build.rs` の Windows 資源の埋め込みに限る）だけである。上位層（UI や画面など）が OS の機能を使うときは、サブシステムの関数（`kernel` の再エクスポート経由）か、カーネルへの依頼（パネルへの操作は `PanelCommand`、システムへの要求は `Request`）を通す。必要な関数がなければ、先にサブシステムへ追加する。この規則は `clippy.toml` の `disallowed-methods` / `disallowed-types` が検査する（後述の「OS 機能の禁止の仕組み」）。
- **型の共通語彙**: UI 層、画面、`testkit` が参照する下位の型は、`kernel` の再エクスポート経由で取得する。カーネルが使わないサブシステム（`net`・`update`・`diagnostics`）は再エクスポートせず、使うクレートが直接依存する。`overlay` は `vr` の型（`Pose` など）を共通語彙として直接利用してよい。
- **横断クレートの例外**: `logger` はすべての層から直接参照できる唯一の横断クレートである。ただし、`logger` 自体はワークスペース内の自前クレートに一切依存しない。
- **OS キーボードの依存**: Linux の `desktop` は、コンポジタの配列を配列データベースで特定するため `keyboard` を参照する（`keyboard ← desktop`）。
- **寸法と動きの値**: パネルの寸法と、動きの長さと緩急は nyaw の見た目を決めるため、`design` が持つ。Panther は、値の型と、値に沿って動かす仕組みだけを持つ。`overlay` はパネルの移動や余白の計算にも同じ値を使うため、`ui` が `overlay::Style` にまとめ、`Shell::style` で渡す。
- **ライセンスの境界**: Panther のクレート（`MIT OR Apache-2.0`）は、nyaw のクレート（`MPL-2.0`）に依存してはならない（開発用の依存も同様）。依存すると、Panther を利用する側にも MPL の条件が及ぶ。新しいクレートは、どちらに置くかを決める。ライセンスは、それぞれのワークスペースの指定を継承する（`license.workspace = true`）。ライセンスと、Panther の依存が外に出ないことは、上記の 2 つの検査が確かめる。

### OS 機能の禁止の仕組み

リポジトリのルートの `clippy.toml` は、標準ライブラリのプロセス・ファイル・通信の API（`std::process::Command`、`std::fs::*`、`std::net::*`）と、`ureq`・gpui の OS 機能（`App::open_url` など）の使用を禁止する。CI の `cargo clippy --workspace --all-targets -- -D warnings` が違反を検出する。上位層は `windows` クレートに依存していないため、その API を呼ぶコードはコンパイルできない。

- **許可する側の設定**: clippy は設定ファイルを継承・結合せず、クレートのディレクトリから親へ向かって最初に見つけた 1 つだけを使う。そのため `libpanther/kernel`・`libpanther/foundation/logger`・`libpanther/subsystems`・`libpanther/testkit`・`crates/dev/scenarios`・`crates/dev/studio`・`crates/dev/features` は、OS の機能以外の規則（URL を開く処理の制限）だけを複製した `clippy.toml` を持つ。ルートの規則を変えたら複製も揃える。許可するクレートの下に置いた許可しないクレート（`libpanther/kernel/overlay`）は、親の設定を引き継がないようにルートの `clippy.toml` 全体を複製し、テスト（`tests/clippy_config.rs`）で一致を検査する。
- **ビルドスクリプトとテスト**: 上位層のビルドスクリプト（コード生成）と、ファイルやプロセスを使うテスト（`tests/boundaries.rs` など）は、ファイルや関数の先頭に `#![allow(clippy::disallowed_methods, clippy::disallowed_types)]` と理由のコメントを置く。アプリ本体のコードには置かない。

### フィーチャーによる依存の制御

VR ランタイムや重い依存関係（wgpu、minifb、OpenVR、OpenXR）は Cargo フィーチャーによって局所化する。

- `vr` のバックエンド切り替えフィーチャー（`novr` / `openvr` / `openxr`）は、`subsystems` および `kernel` を通じて同名で転送される。
- ワークスペース設定において、`vr`、`subsystems`、`kernel` の依存は `default-features = false` を基本とする。`kernel` の既定は最小限（基本型、モック、接続インターフェースのみ）とし、`overlay` や `kernel` 単体のテストでは重いランタイムをリンクしない。
- 実際のアプリケーションバイナリ（`nyaw`）や、実描画・エミュレーターを必要とする `ui` および `testkit`・`scenarios` のテストでのみ必要なフィーチャーを有効化する。無効化されたランタイムへの接続要求に対しては `VrError::NoRuntime` を返す。

#### リリースに含めない機能

`main` に入れても一般向けのリリースには出さない機能は、フィーチャーに分けて `apps/nyaw/Cargo.toml` の `default` に並べる。ソースからのビルド（`cargo run`、CI の clippy とテスト）には含まれる。外す機能は OS ごとに決め、配布物を作るワークフローのビルドで `--features-exclude` に明示する。Windows は `release.yml` と `windows.yml`、Linux は `linux.yml` がビルドする。

```bash
cargo nyaw build --release --features-exclude="desktop-ime"   # 複数は "A;B;C"
```

`cargo nyaw` は引数をそのまま cargo に渡すので、`run` や `check` にも付けられる（[`crates/dev/features`](crates/dev/features/AGENTS.md)）。

- **足すとき**: `[features]` にフィーチャーを足して `default` に並べ、外す OS のワークフローの `--features-exclude` に名前を足す（外すものが無ければ `cargo build` のままでよい）。機能が下の層にあれば、同名のフィーチャーで `kernel`、`subsystems` へ転送する。
- **外れたときの動き**: 設定などの画面には、フィーチャーではなく、機能が使えるかをカーネルに尋ねて出す。フィーチャーが無いビルドでは、下の層が使えないと答える。配布物に残ると困るもの（ファイル、PC への登録）は、`installer/smoke.ps1`（Linux は `installer/smoke.sh`）で無いことを確かめる。
- **リリースに含めるとき**: ワークフローの `--features-exclude` から名前を消し、配布物に無いことの確認も消す。
- **確認**: `cargo nyaw check --features-exclude="..."` で、外したビルドが通ることを確かめる。CI の clippy は外したビルドを見ない。

今外しているのは、Windows の `desktop-ime` だけである。PC 全体に登録する DLL にコード署名が付くまで外す。Linux のリリースには含める。

#### 明示したビルドにだけ含める機能

配布物にだけ必要で、ソースからのビルドに入ると困る機能は、フィーチャーに分け、`default` には並べない。含めるビルドでは `--features-include` に明示する。`--features-exclude` と一緒に指定できる。

```bash
cargo nyaw build --release --features-include="updater"   # 複数は "A;B;C"
```

今あるのは `updater`（アプリの更新）だけである。`update` サブシステムは、Windows のビルドをすべてインストーラーで導入したものとして扱う。更新を常に有効にすると、自分でビルドした nyaw が、新しいリリースが出た後に公式のビルドへ置き換わる。

- **CI**: 配布物を作るワークフロー（`release.yml`、`windows.yml`、`linux.yml`）のビルドには、必ず `updater` を指定する。指定を忘れてもビルドは成功するが、その版の利用者は以後アプリから更新できなくなる。そのため `installer/smoke.ps1` と `installer/smoke.sh` が、配布物で更新を確認できることを確かめる。
- **コードの分け方**: 無効なビルドでもコードはコンパイルし、`cfg!(feature = "...")` で動作だけを止める。CI の clippy とテストは、フィーチャーを指定しなくても `updater` のコードを検査できる。
- **無いときの動き**: [`updater`](crates/updater/AGENTS.md) の「更新できるビルド」に書く。

#### 同梱するプラグイン

文字盤とテーマのプラグイン（`plugins/extras`）は、ビルドの引数で指定したときだけ同梱する。指定しないビルドには何も同梱せず、警告を出す。

```bash
cargo nyaw run --bundle-plugins="plugins/extras" -- --novr
cargo nyaw build --release --bundle-plugins="plugins/extras;../../../my-plugins"
```

- **パス**: プラグインのフォルダー（`plugin.toml` があるもの）か、プラグインを並べたフォルダーを書く。nyaw のリポジトリの外でもよい。
- **配布物**: Windows は `release.yml` と `windows.yml`、Linux は `linux.yml` が、`plugins/extras` を指定する。指定を忘れてもビルドは成功するため、`installer/smoke.ps1` と `installer/smoke.sh` で、読み込まれたことを確かめる。同梱するものを増やしたら、この 2 つの確認にも足す。
- **同梱しないビルド**: 文字盤はナンバーとリング、テーマは本体の 3 つ、打鍵音は標準の音だけになる。設定で同梱プラグインのものを選んでいたら、本体のもので代わりに描く。
- **テスト**: 同梱用のプラグインを使うテストは、`plugins::load_extras` でフォルダーから読み込む。ビルドの引数によって結果が変わらないようにするためである。

## アプリの識別情報

MIT OR Apache-2.0 のクレート（Subsystems、オーバーレイ層、カーネルなど）は、別のアプリでも利用できるように、アプリの名前、保存先、ランタイムへの登録、更新の取得元をコードに固定しない。`os::AppInfo` から作成し、値はアプリが起動の最初に指定する（[`../../packages/libpanther/subsystems/os/AGENTS.md`](../../packages/libpanther/subsystems/os/AGENTS.md)）。nyaw の値は `identity` クレートが持ち、ブートが指定する。

## ログ設計

ログの整合性と可読性を保つため、出力形式と出力先を統一する。

- **マクロの使用**: ログ出力には必ず `logger` クレートが提供する構造化マクロ（`logger::info!` / `warn!` / `error!`）を使用する。`println!` や `eprintln!` の直接使用は禁止する（テストハーネス内の出力は除く）。
  ```rust
  logger::warn!("パネル描画の取得に失敗しました", error = e, panel = ?panel);
  ```
- **出力フォーマット**: 1 行 1 件の logfmt 形式を採用する。先頭は `ts=... level=... target=... msg=...` で固定し、以降に任意のキー・値フィールドを記述順で続ける。キー名は snake_case とし、`target` には `module_path!()` を記録する。
- **出力先とログ退避**: 出力先は標準エラー出力（`logger::StderrSink`）とローカルログファイル（`logger::FileSink`、Windows 環境では `%LOCALAPPDATA%\nyaw\logs\nyaw.log`、Linux 環境では `$XDG_STATE_HOME/nyaw/logs/nyaw.log`）の 2 系統とする。起動時に前回のログを `nyaw-prev.log` に 1 世代のみ退避し、新規にファイルを作成する。
- **ログレベルの制御**: 環境変数 `NYAW_LOG`（`trace` / `debug` / `info` / `warn` / `error`、既定値は `info`）で動的に制御する。初期化完了前のログは標準エラー出力へ `info` レベル以上で出力される。外部ライブラリ（GPUI など）のログも同ロガーへ転送し、パニック時もフックを通じて `error` として記録する。
- **起動時の環境情報**: 版、配布形式（ソース実行か、どの配布物か）、OS、カーネル、ウィンドウマネージャ、CPU、GPU、グラフィックス API、ランタイム、デバイス、コントローラは [`diagnostics`](../../packages/libpanther/subsystems/diagnostics/AGENTS.md) が集めて 1 つの塊として出力する。版やランタイム選択だけを散らして記録しない。

## ランタイムの設計思想

nyaw において、novr（ウィンドウ型エミュレーター）、SteamVR (OpenVR)、OpenXR はすべて対等な入出力手段として扱う。

- **novr の位置づけ**: novr はテスト専用の暫定実装ではなく、実機 VR を持たない環境や通常開発において日常的に利用される正式なランタイムである。そのため、ビルド済みバイナリにおいても常時利用可能とする。リリースビルドでは自動で novr に切り替えない。VR ランタイムが見つからなければダイアログで伝え、「VR なしモードで起動」が選ばれたときに novr で起動する。
- **上位層の非依存性**: UI 層以上のコンポーネントは、背後で動作しているランタイムの種類によって処理を分岐させない。どのランタイムであっても、パネルは GPUI の非表示オフスクリーンウィンドウ上で描画され、ピクセルデータとして読み戻すか、GPU の共有テクスチャのまま、オーバーレイ層へ転送される（どちらを使うかはランタイムが取り込める形式で決まり、上位層は関知しない）。
- **機能差の許容**: コントローラの 6 自由度トラッキングやパネルの直接掴み移動など、VR ハードウェアに固有の機能が novr 上で代替されないことは仕様として許容する。ただし、ポインタによる基本操作や画面遷移はすべてのランタイムで同一に実行できなければならない。

## 対応 OS

nyaw は Windows と Linux で動作する。OS の差異は Subsystems 層で吸収し、UI 層以上のコードは OS によって処理を分岐させない。

- **保存先・ランタイム検出・タイマーなど**: `libpanther/subsystems/os` が OS ごとのバックエンドを持つ（[`../../packages/libpanther/subsystems/os/AGENTS.md`](../../packages/libpanther/subsystems/os/AGENTS.md)）。
- **パネルの描画**: Windows では GPUI 標準の非表示ウィンドウ（Direct3D）、Linux では表示サーバーに接続しないオフスクリーンのウィンドウ（wgpu）で描画する。差異は `libpanther/subsystems/rendering` が吸収する（[`../../packages/libpanther/subsystems/rendering/AGENTS.md`](../../packages/libpanther/subsystems/rendering/AGENTS.md)）。
- **OS との連携機能**: 画面の配信と入力注入、および OS へのキー入力の送信は、Windows と Linux の両方で実装している（`desktop`。Linux は X11・wlroots・xdg-desktop-portal を使い分ける。詳細は [`../../packages/libpanther/subsystems/desktop/AGENTS.md`](../../packages/libpanther/subsystems/desktop/AGENTS.md)）。再生中のメディアの取得と操作（`media`。Windows は GSMTC、Linux は MPRIS）、OS 通知の取得（`notifications`。Linux は D-Bus の監視。押下と削除の対応範囲は通知サーバーによる。[`../../packages/libpanther/subsystems/notifications/AGENTS.md`](../../packages/libpanther/subsystems/notifications/AGENTS.md)）、アプリ ID からの名前とアイコンの解決（`desktop`）も、Windows と Linux の両方で実装している。アプリの一覧と起動、個別のウィンドウの配信（`desktop`）も両方で実装している。ただし Linux のウィンドウは、nyaw の中の Wayland コンポジタで起動したアプリのものに限る（デスクトップのアプリのウィンドウは扱わない）。

## フレームサイクルの処理手順

メインスレッドにおける 1 フレームの進行（`panels::run_shell`。nyaw は `ui::run` から呼ぶ）は、以下のパイプラインに沿って実行される。周期生成は `poll` が担い、VR 環境ではランタイムの垂直同期信号（vsync）、novr 環境では約 90Hz の周期で駆動する。

```
panels::run_shell
 └ panels::pump → kernel.tick()
     ├ subsystems.poll()       → 共通 Frame 生成（HMD姿勢、コントローラ状態、終了要求）
     │   ├ backend.poll()      → ランタイム生入力の取得（Subsystems 内部で完結）
     │   └ input::map          → 機種別変換、ヒステリシス計算（接続変更時に履歴破棄）
     ├ overlay.tick_frame      → 共通フレーム情報をもとにパネルの姿勢・操作を計算
     ├ パネル姿勢更新          → 追従パネルの座標計算（掴み中は手に追従、解放時にオフセット再計算）
     ├ 光線交差判定            → レーザーと各パネルの当たり判定 → Vec<UiEvent> を生成
     ├ ポインタ表示更新        → レーザー長を衝突面まで調整、カーソル座標を設定
     └ vr.set_overlay_pose     → 計算結果の姿勢をランタイムへ反映
 └ PointerBridge::translate    → UiEvent を gpui::PlatformInput に変換し各ウィンドウへ配送
 └ panels::sync_panel          → PanelControl に積まれた操作（アタッチ、ロック等）をカーネルへ反映
 └ PanelControl::spawns        → 新規要求されたパネルのウィンドウを生成
 └ PanelControl::quit          → アプリケーション終了要求の処理
 └ panels::capture(window)     → オフスクリーンウィンドウを描画し RGBA ピクセルを取得
 └ overlay.submit(vr, ...)     → 描画結果を VR ランタイムのオーバーレイへ転送
```

### ウィンドウ管理の注意点

パネル用ウィンドウは `panels::open_panel_window` を用いてオフスクリーン（非表示）として生成する。描画結果の取得には `Window::render_to_image` を使用する。

ルートビューを借用した状態で描画や入力配送を行うと GPUI 内部で多重借用パニックが発生するため、ウィンドウに対する操作は `WindowHandle::update` ではなく、必ず `cx.update_window(handle.into(), ...)` を介して実行する。また、GPU の同期負荷を抑えるため、ピクセル読み戻しは画面内容に変更があった場合、または最低 250ms 間隔に限定して実行する。

## 画面の分離と制御

パネルの基盤（`libpanther/panels`）と、nyaw の画面で共有する部品（`crates/ui`）は、特定の画面の個別仕様を知らない。基盤は nyaw の見た目、素材、画面も参照せず、`ui` が実装する `Shell` を通して呼び出す。各画面は独立したクレート（`crates/screens/dashboard`、`crates/screens/wrist` など）として実装され、実行時に `PanelSpec` の集合として渡される。

<!-- coderabbit-ai-generated:v1 -->

<!-- coderabbit-ai-generated-section:v1:13484ddfb83117ed0766debf8c9684188f0c0fa26bba2b2ee3a38e10c54d69f5 -->

画面どうしは原則として依存しない。複数の画面が使う部品は UI 層に置く（トーストとダッシュボードが使う `ui::notification` など）。画面の組み立てと開発用の例外は次のとおり。

<!-- /coderabbit-ai-generated:v1 -->

<!-- coderabbit-ai-generated:v1 -->

<!-- coderabbit-ai-generated-section:v1:c1889fc49404f3fe9fe85f6bd7a061957b1baa146256f49486418af47509d811 -->

- **アプリの調停**: `app_shell` は腕時計、ダッシュボード、通知を組み立て、開閉とロックダウンを調停する。各画面は互いに依存しない。
- **開発用の `testing`**: 設定画面の部品を検証するため `settings` に依存する。

<!-- /coderabbit-ai-generated:v1 -->

### 画面とカーネル間の通信

画面からカーネルに対する状態変更の要求は、GPUI のグローバルリソースである `PanelControl` を介して非同期に行う。

1. **個別パネルの操作**: パネル固有の操作（取り付け、取り外し、ロック等）は、PanelId を指定して `PanelControl` に `PanelCommand` を積む。フレームループ内の `sync_panel` がこれをカーネルへ適用し、最新の `PanelStatus` を画面側へ書き戻す。
2. **全体設定の変更**: 利き手や UI スケールなど、カーネルが解釈する設定は、`PanelControl::setting_changes` に `Setting` を積む。`sync_settings` がこれをカーネルへ反映し、`PanelControl::settings` を更新する。テーマや言語などの nyaw の設定は `preferences::set` で変更し、同じ `sync_settings` が反映する（[`preferences`](crates/preferences/AGENTS.md)）。
3. **システムへの要求**: メディアの操作や OS の通知の操作など、どのパネルにも属さない要求は、`PanelControl::requests` に `Request` を積む。`sync_settings` がこれをカーネルへ渡す（`Kernel::request`）。
4. **ヘルパー関数の利用**: 画面側からコマンドを発行する際は、重複コードの作成を避け、`ui::command`・`ui::set`・`preferences::set`・`ui::request` などの共通入口関数を使用する。

## パフォーマンス設計原則

オーバーレイはユーザーの視界内に常時表示されるため、フレーム落ち（スタッター）は重大な操作感の低下を招く。メインスレッドにおける処理時間は厳密に管理されなければならない。

- **メインスレッドの非同期化**: ファイル入出力、画像のデコード、フォント読み込み、重い計算処理をメインスレッドのフレームループ内で直接実行することを禁止する。これらはバックグラウンドスレッドで実行し、結果をチャンネル経由で受け取る。処理がフレームに間に合わない場合は、前フレームの状態を維持して描画を進める。
- **データ並列化の推進**: 画素処理や行単位の走査など、相互に独立した処理はスレッドプールを利用して並列化する。たとえば、novr における画面合成処理は画面を水平帯に分割し、`std::thread::scope` を用いて並列実行することで処理時間を大幅に削減している。
- **タイマー精度の確保**: フレーム周期の待機には、OS による丸め誤差の影響を受けない手段を用いる。Windows 環境の通常スリープはミリ秒単位の精度が出ないため、`os::precise_timers` を通じてタイマー分解能を 1ms に引き上げ、バックグラウンドスレッドで高精度な待機を行う。
- **計測に基づく最適化**: 推測による最適化を避け、ストレステスト（`cargo test -p scenarios --test gpu -- --ignored stress`）およびプロファイラ（`--profile`）の実測値に基づいて判断する。改修を行う際は、改修前後の実測数値をコミットメッセージに記録する。
- **デバッグビルド時のシェーダーの最適化**: GPUI の Direct3D のレンダラーは、debug-assertions が有効な場合に HLSL シェーダーを最適化なしでコンパイルし、Direct3D のデバッグ用の層を使うため、描画が遅くなる。これを防ぐため、`Cargo.toml` の `[profile.dev.package.gpui_renderer_d3d11]` で debug-assertions を無効にしている。

## 開発規約

### 座標系と語彙の統一

- **語彙定義**: 入力およびプロファイルに関する識別子は OpenXR の仕様に準拠する（例: プロファイル名 `"valve/index_controller"`、入力名 `"trigger/value"`）。OpenVR バックエンド側でこれらの語彙への相互変換を行う。
- **3 次元座標系**: トラッキング空間はメートル単位の右手系（前方 -Z、上 +Y、右 +X）とする。パネル表面はローカル座標系で +Z 方向を正面とし、パネル内の 2 次元ピクセル座標は左上を原点とする。
- **ハードウェア対応の追加**: 新しい VR コントローラへの対応は `libpanther/subsystems/input` の `PROFILES` 定義に追加することで行う。上位層で機種名を直接判定してはならない。
- **ランタイムの追加**: 新規ランタイムの対応は `libpanther/subsystems/vr` 内に `VrBackend` の実装を追加し、`connect` 関数へ登録する。

### バージョン管理とリリース手順

本プロジェクトは Calendar Versioning（CalVer（現在 `2027.1.1-dev.0`、形式: `YYYY.MINOR.MICRO[-dev.PATCH]`））を採用しており、`Cargo.toml` の `[workspace.package]` で一括管理する。

- **タグ命名規則**: リリースタグは `v<CalVer>`（安定版）または `v<CalVer>-<チャネル名>.<番号>`（プレリリース版）とする。チャネル名は英数字に限る（`release.yml` と `prepare-release.yml` が検査する）。Linux のパッケージのバージョンは非 ASCII 文字を使えず、ハイフンは区切りになるためである。パッケージのバージョンは、deb と rpm では `2026.0.4~beta.1`、pacman では `2026.0.4beta.1` となる。どちらも正式版 `2026.0.4` より古いと判定される。`patch` のように正式版より後に発行するチャネルも同じ扱いになるため、パッケージマネージャーで手動で導入する場合はダウングレードの指定が必要になることがある（アプリの更新はこの指定を含む）。
- **正式リリースの流れ**: GitHub Actions の `prepare-release.yml` ワークフローにバージョン番号を指定して実行すると、バージョン更新の Pull Request が自動生成される。この PR をマージすると、`release.yml` が Windows のインストーラーと Linux の各形式のパッケージ（AppImage と差分更新の索引、tar.gz、deb、rpm、pkg.tar.zst）を用意し、すべてが揃った場合に限り GitHub Releases に正式版を発行する。PR のブランチでは、`release.yml` が配布物のビルドとテストを並行して行う。この実行が成功してからマージすると、同じ内容のコミットであれば、再ビルドも再テストもせずに添付する。発行完了後、`main` ブランチのバージョン番号は自動的に次の版の `-dev.0` へ進む。
- **`stable` と `nightly` ブランチ**: `stable` は最新の正式版、`nightly` はプレリリースも含む最新の版のコミットを指す。ソースからビルドして試す人が同じ版を使えるようにし、不具合の報告を版ごとに比べられるようにする。版の発行の最後に `release.yml` が進める。`main` にないコミットから発行した版では進めない。書き込みは、リポジトリのルールセットで `release.yml` が使うデプロイキーだけに限っている。秘密鍵は Actions のシークレット `RELEASE_BRANCHES_KEY` に置く。
- **プレリリースの発行**: ブランチ上で Actions の `release.yml` をチャネル名（alpha や beta など）を指定して手動実行すると、プレリリースが発行される。この際、`Cargo.toml` のバージョン表記は変更しない。
- **更新判定の基準**: アプリケーション本体による新旧判定は、バージョン文字列ではなくビルド番号（コミット番号およびビルドメタデータ）の大小比較によって行う。

### Linux の配布

- **OpenXR の QR コード読み取り**: [明示 API Layer](installer/openxr-qr/README.md) は主アプリのプロセスで動かす。システムには登録せず `libnyaw_qr.so` と `nyaw.json` を同梱する。tar.gz では直下に、それ以外では `usr/lib/nyaw/openxr-qr` に置く。tar.gz も自分で更新していた以前の nyaw が、この形式へ更新するときに直下のファイルを1つずつ置き換えるためである。

`installer/linux.sh` がリリースビルドから AppImage、tar.gz、deb、rpm、pkg.tar.zst を作成し、`.github/workflows/linux.yml` が CI で実行する。deb、rpm、pkg.tar.zst の定義は `installer/nfpm.yaml` にまとめる。

- **ビルド環境**: CI は、形式ごとのディストリビューションのコンテナで並列にビルドする。AppImage、tar.gz、deb は Debian 12、rpm は Fedora、pkg.tar.zst は Arch Linux でビルドする。ビルドした環境より古い glibc では起動できないため、各パッケージはバイナリが参照する最も新しい glibc の版を依存関係に記載する。広い環境を対象とする AppImage と tar.gz は、最も古い Debian 12（glibc 2.36）でビルドする。Debian 12 では、PipeWire の Rust のバインディングは、Debian 12 標準の 0.3.65 のヘッダーにない定数を参照するため、PipeWire の開発パッケージは `bookworm-backports` から導入する。実行時には標準の PipeWire を使える（`linux.yml` が確認する）。
- **同梱するライブラリ**: Steam Audio（`libphonon.so`）だけを実行ファイルの隣に置く。Vulkan のローダーとドライバ、EGL、ALSA、PipeWire は、実行する環境の設定やプラグインと組み合わせて動作するため同梱しない。他の共有ライブラリも実行する環境のものを使い、パッケージは依存関係として宣言する。依存関係には、リンクの一覧に現れない、実行時に読み込むライブラリ（Vulkan のローダー、EGL、エミュレーターのウィンドウが使う X11 と Wayland のライブラリ）も含める。
- **配置**: パッケージは `/usr/lib/nyaw/` に実行ファイル、Steam Audio、更新情報を置き、`/usr/bin/nyaw` をシンボリックリンクにする。
- **AppImage**: AppRun は実行ファイルへのシンボリックリンクとする。`LD_LIBRARY_PATH` などを設定すると、nyaw が起動する子プロセスにも引き継がれる。ランタイムは静的リンクの type2-runtime であり、実行する環境に libfuse2 は不要だが、マウントには FUSE が必要である。
- **起動用のパス**: AppImage の実行ファイルはマウント先にあるため、アプリのパスを外部に登録する処理は `os::launch_path` を使う（[`../../packages/libpanther/subsystems/os/AGENTS.md`](../../packages/libpanther/subsystems/os/AGENTS.md)）。
- **更新情報**: AppImage は、ランタイムの `.upd_info` セクションに AppImage の仕様の更新情報（`gh-releases-zsync`）を書き込み、差分更新の索引（`.zsync`）をリリースに添付する。他の形式は、同じ書式の `update-info` ファイルを実行ファイルの隣に置く。対象のリリースの範囲は、正式版では `latest`、プレリリース版では `latest-all` とする。更新の仕組みは [`../../packages/libpanther/subsystems/update/AGENTS.md`](../../packages/libpanther/subsystems/update/AGENTS.md) を参照する。
- **アプリの更新**: Linux で自分を更新するのは AppImage だけで、他の形式は新しいリリースの通知だけを行う。他の形式をリポジトリ用に再梱包する場合は、`update-info` を除くと通知も出なくなる。AppImage をそのまま梱包すると更新の機能が残るため、再梱包には他の形式を使う。
- **ファイル名**: アセット名はアプリの更新が配布形式の判別に使う。名前を変える場合は、`update` クレートの `Package` も合わせて変える。
- **外部の道具**: type2-runtime と nfpm は、版と SHA-256 を `installer/linux.sh` で固定する。
- **確認**: 配布物の構成、依存、音声、更新の処理を変更する PR では `linux.yml` が実行される。`installer/smoke.sh` が各形式を Ubuntu、Debian、Fedora、Arch Linux に導入し、VR ランタイムがない場合の終了、仮想ディスプレイ上でのエミュレーターの動作（panic とエラーのログがないこと、GPU での合成の開始）、Steam Audio の読み込みを確認する。パッケージは、各ディストリビューションのパッケージマネージャーで導入する。

### コード規約と UI 規則

- **コメントの記述範囲と用語**: コード内のコメントは原則として1行、不可欠な場合でも3行以内に収める。詳細な設計理由や背景は該当クレートの `AGENTS.md` に記述する。コード内のコメントから `AGENTS.md` への参照は書かず、`AGENTS.md` からコードへの一方向の案内にそろえる。用語と表記はルートの [`comment-dictionary.json`](../../comment-dictionary.json) に従う。
  - コメントを書く・直すときは [code-comment-conventions スキル](../../.agents/skills/code-comment-conventions/SKILL.md) を読む。
- **外部リンクの起動**: ブラウザで URL を開く処理は `design::link::open` を経由しなければならない。`cx.open_url` を直接呼び出すことは `clippy.toml` により禁止されている。実行前に確認ダイアログが表示される。
- **意図的簡略化の明記**: 実装をあえて簡略化している箇所には `// ponytail:` プレフィックスを付けたコメントを配置し、現在の制約と将来の改善案を明記する。
- **ナビゲーションバーの設置基準**: 新規パネルを作成する際は、ナビゲーションバーを付与するか、`PanelSpec::without_nav_bar()` で明示的に除外するかを設計ガイドラインに従って判断する。付与する場合は `.titled("...")` でタイトルを渡し、パネル内部に独自の閉じるボタンや重複した見出しを配置しない。

## テスト手法

テストスイートは単体テスト、UI 検証、E2E シナリオテストに分類される。なお、重い E2E テストはローカル環境で実行し、CI ジョブには含めない。

- **ワークスペース全体のテスト実行**: `apps/nyaw/` と `packages/libpanther/` のそれぞれで `cargo test --workspace` を実行する。ビルドには cmake および C++ コンパイラが必要となる。CI 環境では `cargo fmt --check`、`cargo clippy`、`cargo test` が並列ジョブとして実行される。`cargo clippy` と `cargo test` は Windows と Linux の両方で実行する。OS ごとの実装はその OS でしかコンパイルされないためである。
- **vendor のテスト**: 改変版の GPUI のテストは、[`packages/libpanther/README.md`](../../packages/libpanther/README.md) の「vendor のテスト」を参照する。
- **CI で実行しないテスト**: 次のテストは CI の環境では実行できないか、実行に時間がかかる。関係するコードを変えたら、手元で `--ignored` を付けて実行する。`#[ignore]` のテストのうち CI で実行するのは、`audio` の `steam_audio_spatializes_with_hrtf` と、Windows の `ime` の mozc のテスト（`windows.yml`）と、Linux の `monado` の `fake_libmonado`（C コンパイラが必要で、背景スレッドの検証は Linux のみ）と `audio` の `fake_phonon`、Linux の `vr` の `gpu` の取り込みと転送（DMA-BUF の取り込みは lavapipe に拡張が無くスキップされる）と novr の `hidden_panel_upload_replaces_gpu_texture`（Xvfb）、`desktop` の `tests/linux_capture.rs` の X11 のテスト（Xvfb。`PANTHER_X11_SERVER=xvfb`）、`desktop` のドラッグ＆ドロップのテスト（Linux は `tests/linux_drag.sh` を Xvfb と画面の無い sway で、Windows は `tests/windows_drag.rs`）、`scenarios/tests/gpu` の一部のケース（lavapipe。`.github/workflows/ci.yml` の「Test GPU rendering」）だけである。
  - 実際の VR ランタイムを起動する: `scenarios/tests/runtimes.rs`、`kernel/overlay/tests/animation_runtime.rs`
  - 実際の描画先（GPU）を使う: `scenarios/tests/gpu` のうち CI で実行しないケース（`site`（描画の倍率を変えられるのは Windows だけで、Linux ではスキップする）、`stress`、`anim_cost`、両手で指したときの仮想キーボードの描画を測る `keyboard_hands`、設定画面のホバーの描画を測る `settings_hover`、Windows でしか動かない `guide` と `novr_keys`）
  - 対話中のデスクトップ、表示サーバー、OS の状態を使う: `desktop` の `tests/windows_capture.rs`、`tests/linux_capture.rs` の portal のテスト、`tests/wayland_compositor.rs` の `#[ignore]` のテストと起動のテスト、`scenarios` の `desktop_stream`、`os` のキーボード、`notifications` の実機検証
  - 音声の出力デバイスを使う: `audio` の `output_device_plays_to_the_end`
  - GitHub と通信して nyaw を実際にインストールする: `scenarios` の `update`
  - 性能の計測: `dashboard` の `launcher_redraw_cost`
- **単体テスト**: 各クレート内の `#[cfg(test)]` に記述し、自層の範囲内で完結させる。外部ランタイムとの通信は `vr::mock::MockBackend` を使用する。循環依存を防ぐため、単体テストから `testkit`、`scenarios`、`studio` を参照してはならない（`studio` は nyaw を操作する側で、nyaw のクレートからは参照しない）。
- **シナリオテスト**: nyaw の画面を操作するものは `crates/dev/scenarios/tests/` に配置し、キットは `scenarios::vr` などで作る。GPUI の `.debug_selector(|| "識別名".into())` を指定して要素を探索・操作し、プロファイル名や生の座標計算をテストコードに直接書かない。
  - **全ランタイム共通テスト**: クリックやホバーなどの基本操作は `Driver` インターフェースに対して 1 回記述し、`on_every_runtime!` マクロを用いて novr および VR の両環境で網羅実行する。
  - **novr 専用テスト**: UI のレイアウトや表示ロジックの検証は `NoVrKit` を使用する。エミュレーターをヘッドレスで起動し、マウスやキー入力を注入して `screenshot()` で結果を検証する。
  - **VR 固有機能のテスト**: コントローラ把持、レーザーポインタ、空間配置の検証は `VrKit` を使用して記述する。

新規画面クレートの追加や、パネルの起動仕様・開閉・ナビゲーションバー・子パネル・パネル間通信の実装・変更では、先に [adding-nyaw-screen-panel](../../.agents/skills/adding-nyaw-screen-panel/SKILL.md) を読む。
