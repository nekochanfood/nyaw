# nyaw へのコントリビューション規約

本リポジトリにおける開発方針、スコープの判断基準、アーキテクチャ境界、および変更提案の手順を定めています。参加にあたっては、あらかじめ [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md) を確認してください。

## 1. プロジェクトの立ち位置と開発姿勢

### VR からデスクトップを操作するためのミドルウェア

nyaw は、**VR ユーザーが普段使っているデスクトップ環境をそのまま操作できるようにするためのミドルウェア**です。

利用者が使い慣れた環境を変えずに済むよう、OS（Windows / Linux）、VR ランタイム（SteamVR / OpenXR / 非 VR エミュレーター `novr`）、表示サーバー（X11 / Wayland）、ディスプレイマネージャー（DM）、ウィンドウマネージャーやコンポジタ（KDE Plasma / GNOME / wlroots 系など）といったグラフィカルなデスクトップソフトウェアとの統合を積極的に追求します。デスクトップ側のプロトコルや実装の違いに向き合い、画面・ウィンドウのミラーリング、入力注入、IME 変換、クリップボード連携、通知、メディア操作が自然に機能することを目指します。

### 環境差異の吸収と対等なランタイム

多様な環境に対応する一方で、環境ごとの差異をアプリケーション全体に散らさないように設計します。

- **下位層での差異吸収**: OS、表示サーバー、WM、VR ランタイム、コントローラ機種やハンドトラッキングの差異はすべて Subsystems 層で吸収し、上位の UI 層や画面クレートには環境別の条件分岐を持ち込みません。入力イベントやプロファイルの語彙、3次元座標系は下位層で正規化してから上位層へ渡します。
- **`novr` の常時維持**: ウィンドウ型エミュレーターである `novr` はテスト用の仮実装ではなく、VR 実機を持たない環境や日常の開発で常時利用できる正式かつ対等なランタイムとして扱います。ハードウェア固有の6自由度操作を除き、ポインタによる基本操作や画面遷移はすべてのランタイムで同一に動作させます。

## 2. スコープの判断基準（フィーチャークリープの回避）

機能の無秩序な追加（フィーチャークリープ）やソフトウェアの肥大化（ブロート）を避けるため、機能提案や実装にあたっては常に**「それは nyaw 本体にとって必須でなければならないか？」**を基準に判断します。

新しい機能や変更を検討するときは、次の順で配置先と採否を切り分けます。

1. **再利用可能な VR 基盤として必須か（`packages/libpanther/`）**: VR オーバーレイやデスクトップ統合の基盤として必須であり、かつ nyaw 固有の見た目・画面・識別情報を含まない汎用的な機能であれば Panther に実装します。
2. **nyaw 本体として必須か（`apps/nyaw/`）**: デスクトップ操作のミドルウェアおよび標準 UI として、すべての利用者に標準で提供すべき必須機能であれば nyaw 本体に実装します。
3. **プラグインにするか、見送るべきか**: 特定の用途・外部サービスとの連携・個別のワークフロー向けの機能や、本体にとって必須かどうか曖昧な機能は、**nyaw 本体には追加しません**。これらは Luau プラグインとして開発するか、コントリビュートを見送る道を選びます。実際、追加の文字盤や配色テーマも本体コードには抱え込まず、同梱プラグイン（`apps/nyaw/plugins/extras`）として分離しています。

### プラグインと拡張の境界

プラグインで拡張できる範囲を広げる場合も、本体の安定性、安全性、デザインの一貫性を損なわない境界を維持します（型定義や同梱プラグインの構成は [`apps/nyaw/plugins/README.md`](apps/nyaw/plugins/README.md) を参照してください）。

- **サンドボックスと実行予算**: プラグインは Luau のソースコードのみを受け付け（バイトコードは拒否）、読み込み時間・1回の呼び出し時間・メモリ・ファイルサイズに上限を設けてメインスレッドの停止を防ぎます。管理者（Linux では root）権限で起動された場合は、権限悪用を防ぐためプロセス全体でプラグイン機能を凍結します。
- **明示的な権限と指紋による承認**: 外部通信の接続先オリジンやメディア操作などの権限はマニフェスト（`plugin.toml`）で宣言させ、ファイル内容の SHA-256 指紋が変化した場合は利用者に再承認を求めます。
- **デザインの一貫性の保護**: テーマ切り替えやコントラスト基準を崩さないため、プラグイン UI の色は生のカラーコードではなくテーマの役割名（デザイントークン）で指定させます。

## 3. 基盤（Panther）とアプリ（nyaw）の分離・ライセンス境界

本リポジトリは、汎用的な VR 基盤である `packages/libpanther/` と、利用者向けアプリである `apps/nyaw/` およびウェブサイト `apps/web/` のモノレポで構成されています。パッケージ管理には `pnpm` を使用し、Rust 側は `apps/nyaw/` と `packages/libpanther/` の2つの独立した Cargo ワークスペースに分かれています（ライセンス一覧は [`LICENSE.md`](LICENSE.md) を参照してください）。

| 場所 | 役割 | ライセンス |
|---|---|---|
| `packages/libpanther/` | VR アプリを作るための再利用可能な基盤（Panther）です。nyaw 固有の画面や識別情報は含みません。 | MIT OR Apache-2.0 |
| `apps/nyaw/` | nyaw の画面、デザイン寸法・動きの値、設定、プラグイン実行環境を担います。 | MPL-2.0 |
| `apps/web/` | 公式ウェブサイトとドキュメントを提供します。 | MPL-2.0 |
| ブランド資産 | 名称「nyaw」、ロゴ、アイコン、ロゴアニメーション（`assets/`）です。 | [`LICENSE-BRAND`](LICENSE-BRAND)（オープンソースライセンスの対象外） |

- **依存とライセンス汚染の防止**: `packages/libpanther/` のクレートから `apps/` への依存は、開発用依存（`dev-dependencies`）を含め一切禁止します。依存すると Panther を利用する他のプロジェクトにも MPL-2.0 の条件が及ぶためです。
- **識別情報の非固定**: Panther のコード内には `"nyaw"` の名称、保存先パス、ランタイム登録キー、更新の取得元をハードコードせず、起動時にアプリ側から `AppInfo` を通じて注入します。
- **ブランド資産の扱い**: 改変したビルドやフォークを外部へ配布・公開する場合は、[`LICENSE-BRAND`](LICENSE-BRAND) に従いブランド資産を事前に削除または差し替える必要があります。

## 4. レイヤードアーキテクチャと参照方向

アプリケーションと基盤は関心事ごとに8つの層に分割し、原則として **1責務1クレート** で構成します。すべてのクレートはいずれかの層に所属します（主なクレート構成と開発コマンドは [`apps/nyaw/README.md`](apps/nyaw/README.md) を参照してください）。

| 層 | 名前 | 責務 |
|---|---|---|
| 0 | 基盤 | どの層からも参照できる共有クレート（ロガー、アニメーション計算、寸法・画素の型など）です。他クレートへの実行時依存を持ちません。 |
| 1 | Subsystems | OS、表示サーバー、WM、VR ランタイム、入力機器、描画環境、音声、IME などの環境差異を吸収します。 |
| 2 | オーバーレイ | 3次元空間内でのパネル配置、姿勢計算、レーザーの交差判定、掴み移動を処理します（`kernel` の内部部品）。 |
| 3 | カーネル | 設定管理、フレームサイクルの進行、パネル操作とシステム要求を統括します。 |
| 4 | UI | GPUI のオフスクリーンウィンドウによるパネル描画、デザインシステム、多言語化、プラグイン実行環境などを担います。 |
| 5 | 画面 | ダッシュボード、手首の時計、通知トースト、設定、初回セットアップなどの個別機能画面を提供します。 |
| 6 | ブート | 常駐パネルと画面の開閉を調停する `app_shell` およびエントリポイント（`main.rs`、`starter`）です。 |
| 7 | テスト | 宣言的 E2E テスト基盤（`testkit`）、シナリオテスト（`scenarios`）、撮影ツール（`studio`）などの開発専用クレートです。本番バイナリには含めません。 |

### 参照方向の規則

```text
Subsystems (vr / desktop / os など) ← overlay ← kernel ← panels ← ui ← 画面 (dashboard / wrist など) ← app_shell / main
```

- **上位から下位への単方向依存**: クレート間の依存（開発用依存を含む）は「上位層 → 下位層」の単方向のみとし、下位層から上位層への逆参照および循環依存を禁止します。
- **同層内の依存制限**: 同じ層に属するクレートどうしの依存も無制限には認めず、検査コードに明示した組だけを許可します。特に層5の個別画面クレートどうしは相互に依存させません。複数の画面で共有する部品は層4（UI 層）へ引き上げ、画面間の開閉調停は層6の `app_shell` で行います。
- **内部実装クレートの隠蔽**: `kernel/overlay`（`kernel` 専用）、`desktop/compositor`（`desktop` 専用）、`vr/monado`・`vr/openxr_scene`（`vr` 専用）などの内部クレートには、親クレート以外から直接依存しません。
- **横断クレートの例外**: 構造化ロガー `logger`（層0）のみ全層から直接参照できる唯一の横断クレートとします。ただし `logger` 自体はワークスペース内の他クレートに一切依存しません。
- **OS API 呼び出しの局所化**: ファイル入出力、プロセス起動、ネットワーク通信、OS 固有 API（`windows` クレートなど）を直接呼べるのは、`subsystems`、`kernel`（`overlay` を除く）、`logger`、および層7の開発専用クレートに限ります。層4（UI 層）以上が OS 機能を利用するときは、サブシステムの公開 API（`kernel` の再エクスポート経由）か、カーネルへの非同期要求（`PanelCommand` / `Request`）を通します。

これらの層境界・ライセンス境界は [`apps/nyaw/tests/boundaries.rs`](apps/nyaw/tests/boundaries.rs) と [`packages/libpanther/starter/tests/boundaries.rs`](packages/libpanther/starter/tests/boundaries.rs) が検査し、上位層からの OS API 直接呼び出しはルートの [`clippy.toml`](clippy.toml) が機械的に禁止します。

## 5. ドキュメント・コメント・国際化（i18n）の規律

### 一元管理と複製の禁止（Single Source of Truth）

情報の重複と食い違いを防ぐため、共有資産や規約文書は管理場所を1箇所に絞り、他の場所へ複製せず参照またはビルド時生成で扱います。

- **共有資産**: ロゴとアイコンは `assets/`、デザイントークン・フォント・アニメーション時間は `apps/nyaw/crates/design/` の1箇所で管理します。
- **開発ガイドと規約文書**: リポジトリ全体の方針は本ファイル（`CONTRIBUTING.md`）、各パッケージの構成と手順はそれぞれの `README.md`、ドキュメントと翻訳の規約は [`docs/GUIDELINES.md`](docs/GUIDELINES.md)・[`locales/GUIDELINES.md`](locales/GUIDELINES.md) にまとめ、内容を他のファイルへ複製せずリンクで参照します（なお、各ディレクトリの `AGENTS.md` は AI エージェントおよび自動レビュー向けの内部仕様メモです）。

### コード内コメント

- **言語と分量**: コード内のコメントおよびドキュメンテーションは日本語（常体）で記述します。インラインコメントは原則として1行、必要な場合でも3行以内に収め、コードを見れば分かる処理の言い換えではなく意図や制約を簡潔に記します。
- **表記と用語辞書**: 和欧文の間には半角スペースを1つ入れ、和文と数字の間には入れません（例: `VR 空間`、`2回`）。外来語の語末長音や技術用語の統一は [`comment-dictionary.json`](comment-dictionary.json) に従います。新しい概念を導入した際は同辞書にも登録し、`pnpm run comments:check:diff`（全体は `pnpm run comments:check`）で検査します。

### ドキュメントと中立な国際化

- **言語単位の i18n**: 翻訳の単位は国や地域ではなく「言語」（`ja`、`en` など）とします。国旗の絵文字・アイコンや、特定の国の文化・慣習・通貨・比喩に依存した表現は使いません（詳細は [`locales/GUIDELINES.md`](locales/GUIDELINES.md) を参照してください）。
- **用語辞書と同時更新**: 利用者・開発者向けの用語は [`locales/dictionary.json`](locales/dictionary.json) で一元管理します。アプリの操作手順、動作条件、対応状況、ライセンスを変更した Pull Request では、[`docs/GUIDELINES.md`](docs/GUIDELINES.md) に従い、同じ PR 内ですべての対応言語（`locales/languages.json` に登録された言語）のドキュメント（`docs/<言語>`）と翻訳（`locales/<言語>`）を更新してください。
- **UI 素材の自動撮影**: ドキュメントやウェブサイトに掲載する UI のスクリーンショットや動画は手作業で作成せず、`apps/nyaw/crates/dev/studio` の台本を用いてコードから撮影します。

## 6. テストと品質保証

- **層内で完結する単体テスト**: 各クレート内に `#[cfg(test)]` による単体テストを記述し、モックバックエンド等を用いて自層の範囲内で完結させます。下位層の単体テストから上位層や `testkit`・`scenarios` を参照しないでください。
- **宣言的シナリオテスト**: 複数層にまたがる処理やユーザー操作フローは、`packages/libpanther/testkit` および `apps/nyaw/crates/dev/scenarios` を用いたシナリオテストで検証します。基本操作は `on_every_runtime!` マクロ等で `novr` と VR 環境の双方を対象に検証します。
- **規約の自動テスト化**: 依存方向、ライセンス境界、Clippy 設定の一致、設定ファイルのクレート別テーブル構造、用語辞書の表記ゆれ、ドキュメントのリンクや環境タグ（`<Env>`）の整合性など、継続的に守るべき規約は可能な限りテストコードとして実装し CI で自動検査します。
- **Lint とフォーマット**: CI では `apps/nyaw/` と `packages/libpanther/` の両ワークスペースに対して、Windows と Linux の双方で `cargo fmt --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` が実行されます。警告を残した状態でのマージは行いません。

## 7. コントリビューションの手順と規約

### 1. Issue での事前相談

不具合の報告や機能提案は [GitHub Issues](https://github.com/nekochanfood/nyaw/issues) で受け付けています。誤字修正や明白なバグ修正を除き、新機能の追加やアーキテクチャ境界に関わる変更は、コードを書き始める前に Issue を立てて方針を共有し、「本体または基盤に必須か、プラグインとして実装すべきか」を含めて合意を取ってください。

### 2. 変更の実装とローカル検査

変更対象に対応するガイドラインを確認したうえで実装し、提出前に対応する検査を実行してください。

| 変更対象 | 参照するガイドライン | 主なローカル検査コマンド |
|---|---|---|
| リポジトリ全体・辞書検査 | `CONTRIBUTING.md`（この文書） | `pnpm run comments:check:diff`、`pnpm run locales:check` |
| アプリ本体（`apps/nyaw/`） | [`apps/nyaw/README.md`](apps/nyaw/README.md) | `cargo fmt --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`（`apps/nyaw/` で実行） |
| VR 基盤（`packages/libpanther/`） | [`packages/libpanther/README.md`](packages/libpanther/README.md) | `cargo fmt --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`（`packages/libpanther/` で実行） |
| プラグイン（`apps/nyaw/plugins/`） | [`apps/nyaw/plugins/README.md`](apps/nyaw/plugins/README.md) | `pnpm run locales:check`、`pnpm run comments:check:diff` |
| ウェブサイト（`apps/web/`） | [`apps/web/README.md`](apps/web/README.md) | `pnpm --filter web fmt:check`、`pnpm --filter web lint`、`pnpm --filter web typecheck`、`pnpm --filter web test` |
| ドキュメント（`docs/`） | [`docs/GUIDELINES.md`](docs/GUIDELINES.md) | `pnpm --filter web test`、`pnpm --filter web build` |
| 翻訳（`locales/`） | [`locales/GUIDELINES.md`](locales/GUIDELINES.md) | `pnpm run locales:check` |

### 3. コミット・バージョン管理・Pull Request

- **コミットメッセージと PR タイトル**: [Conventional Commits 1.0.0](https://www.conventionalcommits.org/ja/v1.0.0/) に準拠した形式で記述します（例: `feat: ...`、`fix(vr): ...`、`docs: ...`、`chore: ...`）。
- **ブランチと履歴**: `main` ブランチへの変更はすべて Pull Request を通します。`main` ブランチはリベースマージによる直線的な履歴を維持します。
- **バージョン管理**: アプリは Calendar Versioning（CalVer、形式: `YYYY.MINOR.MICRO[-dev.PATCH]`）を採用し、`Cargo.toml` の `[workspace.package]` で一括管理します。リリース準備ワークフローが更新するため、通常の PR でバージョン番号は変更しないでください。
- **レビューとマージ**: CI のすべての検査が成功し、レビューの指摘と未解決スレッドをすべて解消して承認を得た後にマージします。
