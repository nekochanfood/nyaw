# AGENTS.md

本リポジトリは nyaw のモノレポである。この文書はリポジトリ全体の構成と共有の規約だけを扱う。各パッケージの設計と規約は、それぞれの `AGENTS.md` に記載する。

文書やロケールを追加・変更・レビューするときは、[共通の執筆ルール](locales/GUIDELINES.md)と対象言語のガイドラインに従う。先に機能の動作と差し込み値を確認し、新しい用語は[用語辞書](locales/dictionary.json)に登録する。CI の `locale-terms` は文書、Web、nyaw、プラグインの翻訳を検査する。ローカルでは `pnpm run locales:check` で再現できる。

翻訳キー・表示言語・用語辞書を追加・変更するときは、先に [localization-and-terms](.agents/skills/localization-and-terms/SKILL.md) を読む。

コード内のコメントを追加・変更・レビューするときは、[コメント用語辞書](comment-dictionary.json)に従う。開発者向けの標準的な技術用語を日本語の常体で使い、外来語の語末長音は原則として付ける。和欧文間には半角スペースを入れ、和数間には入れない（例: `2回`）。新しい概念を導入したときは同辞書に登録する。変更分のコメントは `pnpm run comments:check:diff`（全体集計は `pnpm run comments:summary`）で検査できる。 CI の `comment-terms` は辞書の整合性と対象ファイル全体を検査する。ローカルでは `pnpm run comments:test` と `pnpm run comments:check` で再現できる。

コード内コメントを書く・直すときは、先に [code-comment-conventions](.agents/skills/code-comment-conventions/SKILL.md) を読む。コメントから `AGENTS.md` への参照は書かず、案内は `AGENTS.md` からコードへの一方向とする。

## 構成

| 場所 | 内容 | ドキュメント |
|---|---|---|
| `apps/nyaw/` | VR オーバーレイアプリ（Cargo ワークスペース） | [`apps/nyaw/AGENTS.md`](apps/nyaw/AGENTS.md) |
| `apps/web/` | ウェブサイト（TanStack Start、Cloudflare Workers） | [`apps/web/AGENTS.md`](apps/web/AGENTS.md) |
| `packages/libpanther/` | VR アプリを作るための、再利用できる基盤（Cargo ワークスペース）。`apps/nyaw/` が使う | [`packages/libpanther/README.md`](packages/libpanther/README.md) |
| `assets/` | ロゴとアイコン（パッケージ間で共有する） | — |
| `locales/` | アプリとウェブサイトの翻訳。言語の一覧（`languages.json`）と、言語ごとの文言 | [`locales/GUIDELINES.md`](locales/GUIDELINES.md) |
| `comment-dictionary.json` | コード内コメント向けの用語辞書と表記ルール（常体・長音あり・スペース規則） | — |
| `docs/` | 利用者と開発者向けの文書（MDX。言語ごとのディレクトリ） | [`docs/GUIDELINES.md`](docs/GUIDELINES.md) |
| `.github/` | CI、リリース、Issue・PR テンプレート | — |

利用者に届けるものは `apps/` に、ほかのプロジェクトでも使える基盤は `packages/` に置く。固有の話題は、それぞれのディレクトリの中に閉じる。

ライセンスは、アプリとパッケージごとに定め、全文をそれぞれのディレクトリの直下に置く。ルートの [`LICENSE.md`](LICENSE.md) はその一覧である。`packages/` から `apps/` には依存しない。依存すると、基盤を利用する側にもアプリのライセンス（MPL-2.0）の条件が及ぶ。

## 文書の配置

- **利用者と開発者向けの文書**: ルートの `docs/` に集約し（ウェブサイトが読む）、利用者向けと開発者向けのカテゴリに分ける。執筆の規約と書式は [`docs/GUIDELINES.md`](docs/GUIDELINES.md)、ウェブサイト側の実装構成は [`apps/web/AGENTS.md`](apps/web/AGENTS.md) の「ドキュメント」の節に記載する。アプリの手順、動作の条件、対応状況、ライセンスを変えたら、対応するページを更新する。
  - 公開ドキュメントの MDX を追加・更新するときは [writing-docs-mdx](.agents/skills/writing-docs-mdx/SKILL.md) を読む。
- **ルートの `README.md`**: ロゴ、アプリを説明する一文、バッジ、ウェブサイトへのリンク、コントリビューター、Star History だけを掲載し、手順や説明は追加しない。
- **ルートの `CONTRIBUTING.md` と `CODE_OF_CONDUCT.md`**: 人間向けの開発方針、スコープの判断基準、貢献手順は [`CONTRIBUTING.md`](CONTRIBUTING.md)、コミュニティの行動規範は [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md) に記載する。各パッケージの人間向け開発ガイドは [`apps/nyaw/README.md`](apps/nyaw/README.md)、[`apps/web/README.md`](apps/web/README.md)、[`packages/libpanther/README.md`](packages/libpanther/README.md) に置く。
- **各 `AGENTS.md`**: AI エージェントおよび自動レビュー向けの内部設計と規約を記載する。人間向けのドキュメントには `AGENTS.md` を案内せず、上記の `CONTRIBUTING.md` や各 `README.md`・`GUIDELINES.md` を参照させる。

## 共有する資産

- **ロゴとアイコン**: ルートの `assets/` を正本とする。
- **デザイントークンとフォント**: アプリの `apps/nyaw/crates/design/`（`tokens.json`、`fonts/`）を正本とする。アニメーションの時間は `apps/nyaw/crates/design/durations.json` を正本とする。
- 他のパッケージは複製をコミットせず、直接参照するか、ビルド時に生成する。

## pnpm と Cargo

パッケージ管理には pnpm を使う。版はルート `package.json` の `packageManager` で固定する。

- **依存の取得**: `pnpm-workspace.yaml` の `cargo.enabled` により、`pnpm install` は Cargo の依存も取得する。pnpm の実験的な機能であり、設定や書き出す配置は pnpm の更新で変わる可能性がある（[pnpm.io/cargo](https://pnpm.io/cargo)）。
- **ビルド**: コンパイルは cargo が行う。Cargo ワークスペースは `apps/nyaw/` と `packages/libpanther/` の 2 つで、cargo はそれぞれのディレクトリで実行する。cargo は `.cargo/config.toml` をカレントディレクトリから上へ順に探して合わせるため、共通の設定はルートの `.cargo/config.toml` に置く。`clippy.toml` と `deny.toml` も、ルートのものを両方で使う。
- **生成物**: `pnpm install` は取得したソースを各ワークスペースの `.pnpm/` に置き（コミットしない）、各ワークスペースの `.cargo/config.toml` の `pnpm-managed cargo sources` の区間から読み込ませる。この区間は pnpm が管理するため手で編集しない。`.pnpm/` がなければ（`pnpm install` をしていない CI など）、cargo は通常どおりレジストリから取得する。この読み込みの指定には Cargo 1.95 以降が必要である。
- **ロックファイル**: クレートは各ワークスペースの `Cargo.lock`、npm パッケージは `pnpm-lock.yaml` に記録する。
- **vendor の除外**: `packages` の `!**/vendor/**` を外すと、pnpm は `packages/libpanther/vendor/` のクレートを独立したプロジェクトとみなし、`Cargo.lock` と `.cargo/` を書き込む。公式ドキュメントにない挙動のため、pnpm を更新したら確かめる。

## CI とリリース

- **名前**: アプリ専用とウェブサイト専用のワークフロー名は、`nyaw`・`web` で始める。画面では「ワークフロー名 / ジョブ名」と並ぶため、ジョブ名には対象を繰り返さない。
- **変更の判定**: `changes.yml`が変更されたファイルから対象を判定し、`ci.yml`（アプリ）と `web.yml`（ウェブサイト。Cargo の依存は取得しない）は関係するジョブだけを実行する。対象外のジョブは「スキップ」になる。検査するのは、ドラフトでない PR の更新と `main` への push で、作業ブランチへの push では実行しない。Markdown は文書として判定から除く。ただし、ビルドが読む `vendor/` と `data/` の中は対象にする。判定の規則は `.github/scripts/changes.sh` にあり、変えたら `bash .github/scripts/changes.test.sh` で確かめる。パッケージやそれが読むファイルを増やしたら、規則にも足す（足し忘れると検査されない）。
- **ワークフローとスクリプトの検査**: `lint.yml` は、`.github/` かシェルスクリプトの変更で、actionlint、shellcheck、`.github/scripts/*.test.sh` を実行する。actionlint が誤りでないものを指摘する場合は、`.github/actionlint.yaml` に理由を添えて除外する。
- **依存の監査**: `deny.yml` が cargo-deny で、依存の脆弱性、ライセンス、取得元を検査する（設定は `deny.toml`）。依存を変える PR と `main` への push に加え、公表される脆弱性は変化するため毎週実行する。指摘を除外する場合は、理由を設定に記載する。cargo と GitHub Actions の更新の PR は Dependabot（`.github/dependabot.yml`）が毎週作成する。npm の依存は、pnpm が cargo の依存も解決する構成のため対象にできず、手で更新する。
- **2 つのワークスペース**: `ci.yml` の clippy と test、`deny.yml`、`coverage.yml` は、`apps/nyaw/` と `packages/libpanther/` のそれぞれで実行する。Dependabot は両方の `Cargo.lock` を 1 つの PR で更新する。
- **キャッシュ**: ビルドキャッシュは `main` だけで保存し、PR は復元だけを行う。`coverage.yml` のビルドはキャッシュしない。`cache-cleanup.yml` が、`main` への push のたびと毎日、新しい版があるキャッシュと閉じた PR のキャッシュを削除する。予算を使い切るとキャッシュは読み取り専用になり、ほかのワークフローは失敗せずに遅くなる。気付けるよう、毎日の実行では、容量が 50GB 以下であることと、キャッシュを保存できることを確かめ、満たさなければ失敗にする。10GB を超える分は課金されるため、リポジトリの上限は予算に合わせて 65GB にしている（リポジトリの設定）。
- **カバレッジ**: アプリは `coverage.yml` が毎日の定期実行で計測し、ウェブサイトは `web.yml` の単体テストが計測する。どちらも実行の概要に結果を載せる。下限は設けない。`coverage.yml` は、`ci.yml` と `windows.yml` が `#[ignore]` を付けて実行するテストも計測するので、そうしたテストを CI に足したら `coverage.yml` にも足す。nyaw のテストが実行した Panther の行は nyaw の `lcov.info` に含め、Codecov で libpanther の結果と合わせる（概要の表には含めない）。アプリの集計は、検証用の画面の `testing` と、テストの支援コードの `testkit`、`scenarios` を対象にしない。
- **CodeQL**: Rust の解析は時間がかかるため、`main` への push と定期実行で行い、PR では行わない。
- **CodeRabbit**: PR ごとに自動でレビューし、ブロックする指摘がなく、解決すべきスレッドも残らなければ承認する（`.coderabbit.yaml`。ドラフトは対象外）。ワークフローまたは `.coderabbit.yaml` を変える PR は承認しない。`main` のルールセットは、承認者を指定しない承認 1 件を必須とする。通常は CodeRabbit が自動で承認するため、指摘と未解決のスレッドを解消して承認を得てからマージする。ワークフローまたは `.coderabbit.yaml` を変える PR だけは、人が確かめたうえで、リポジトリの管理者が bypass でマージする。各 `AGENTS.md` と `locales/GUIDELINES.md` をレビューの基準に読ませるため、規約を変えたらそこに書く。
- **`main` への push による `release.yml`**: `apps/nyaw/`・`assets/`・`release.yml` の変更だけで実行する。Markdown の扱いは変更の判定と同じで、規則は `release.yml` の `paths` にも書く。
- **Windows の配布物**: 配布物の構成や依存に関わる PR は `windows.yml` が、公開用のビルドは `release.yml` がインストーラーを作成し、`apps/nyaw/installer/smoke.ps1` で導入と起動を確認する。同梱する変換エンジン（mozc）は、`.github/workflows/mozc.yml` がソースからビルドする。数十分かかるため、結果をキャッシュし、`packages/libpanther/subsystems/ime/mozc/` を変えたときだけビルドし直す。
- **公開の条件**: `release.yml` は、公開する内容で `ci.yml` のテストが成功した場合に限り公開する。リリースの PR では、そのブランチの `release.yml` の実行が配布物のビルドと並行してテストし、マージ後は同じ内容であれば成果物とともに結果を使う。そのため、リリースの PR とそのマージでは `ci.yml`・`linux.yml`・`windows.yml` を省く。失敗した場合は、原因を直すか失敗したジョブを再実行する。
- **リリース**: バージョン（CalVer）、タグ、GitHub Releases はアプリ専用とする（アプリの更新確認が参照する）。クライアント配布物に影響しない PR や内部変更の PR は `skip-changelog` ラベル（トリアージが自動付与）および Dependabot 除外でリリースノートから除き、種別ラベルでカテゴリ分けする（`.github/release.yml`）。
- **ビルド番号**: アプリのビルド番号はリポジトリ全体のコミット数のため、他のパッケージのコミットでも増える（大小比較には影響しない）。

## トリアージ

`triage.yml` が Issue と PR にラベルを付ける。PR では、`triage-pr.yml` の完了を受けて起動する（GitHub は公開リポジトリの `pull_request_target` を既定でブロックする）。そのため、`triage.yml` の変更は `main` へのマージ後に反映される。判定の規則は `.github/scripts/triage.sh` にあり、変えたら `bash .github/scripts/triage.test.sh` で確かめる。

| ラベル | 付け方 |
|---|---|
| `scope: nyaw` / `scope: panther` / `scope: web` | PR は変更したファイルの場所で判定する（`locales/*/*.toml` は `nyaw`、`locales/*/*.json`・`docs/` は `web`、`assets/`・`locales/languages.json` は両方、`packages/libpanther/` は `panther`）。Issue はテンプレートの「Target / 対象」のチェックで判定する。 |
| `scope: repo` | PR がどのアプリ・基盤のファイルも変えない場合（CI、ルートの文書など）。 |
| `size: XS`・`S`・`M`・`L`・`XL` | PR の変更行数が 10 未満・50 未満・250 未満・1000 未満・それ以上。ロックファイル、生成物、`vendor/` は数えない。Issue の規模は機械的に決められないため、手で付ける。 |
| `breaking`・`enhancement`・`bug`・`perf` | PR の Conventional Commits タイトル（`!`・`feat`・`fix`・`perf`）から自動付与し、リリースノートのカテゴリ分けに使う。 |
| `skip-changelog` | 本番クライアント配布物（`apps/nyaw/`・`packages/libpanther/` のテスト・開発専用・Markdown を除く、`assets/`、`locales/*/*.toml`、`locales/languages.json`）に影響しない PR、またはタイトルが `feat`・`fix`・`perf`・`revert`（および `!` 破壊的変更）以外、あるいは `(web)`・`(docs)`・`(ci)` 等のクライアント外スコープの PR。手動で `include-changelog` を付けた PR では自動付与を打ち消す。 |
| `needs-triage` | 「Target / 対象」が選ばれていない Issue。対象を選ぶか `scope:` のラベルを付ける。 |

PR の `scope:`・`size:`・`skip-changelog`・`breaking`・`enhancement`・`bug`・`perf` は、更新（push・タイトル編集）のたびに判定し直す（手で変えても戻る）。パッケージを増やしたら規則とテンプレートに足す。

## 規約

- コミットは Conventional Commits の形式とする。
- `main` への変更は Pull Request を通し、CI がすべて成功してからマージする。`main` は線形の履歴を必須とする。
- 変更をコミット・push・PR・マージするとき、または別ワークツリーで作業して仕上げるときは、先に [shipping-nyaw-change](.agents/skills/shipping-nyaw-change/SKILL.md) を読む。
- 設定項目や設定画面の項目を追加・変更するときは、先に [adding-nyaw-setting](.agents/skills/adding-nyaw-setting/SKILL.md) を読む。
- UI の色・角丸・アイコン・モーション・画像・テーマ API を実装・変更するときは、先に [nyaw-ui-design-and-motion](.agents/skills/nyaw-ui-design-and-motion/SKILL.md) を読む。
- Luau プラグインやプラグインのホスト API を作成・変更するときは、先に [luau-plugin-development](.agents/skills/luau-plugin-development/SKILL.md) を読む。
- クレートの層・依存方向・ライセンス・OS 抽象化・`clippy.toml` の境界に関わる変更では、先に [panther-architecture-boundaries](.agents/skills/panther-architecture-boundaries/SKILL.md) を読む。

新規画面クレートやパネルの起動仕様・開閉・ナビゲーションバー・パネル間通信を実装・変更するときは、先に [adding-nyaw-screen-panel](.agents/skills/adding-nyaw-screen-panel/SKILL.md) を読む。

ウェブサイト（`apps/web`）のページ・ルート・リンク・言語リダイレクト・SEO・スタイル・モーション・画像動画・リリース取得を変更するときは、先に [nyaw-web-conventions](.agents/skills/nyaw-web-conventions/SKILL.md) を読む。

GitHub Actions のワークフローや変更検知（`changes.sh`）・ラベルトリアージ（`triage.sh`・`triage.yml`）・CI 補助スクリプトを変更するときは、先に [ci-changes-and-triage](.agents/skills/ci-changes-and-triage/SKILL.md) を読む。

`net`・`update`・`notifications`・`wm`・`ime` の外部通信・更新検証・D-Bus／OS 間の信頼境界に関わるコードを変更するときは、先に [external-contracts-and-security](.agents/skills/external-contracts-and-security/SKILL.md) を読む。

Web の E2E テストがフレーキー（不安定・再試行すると通る）で落ちる原因を調査・修正するときは、先に [fixing-web-flaky-tests](.agents/skills/fixing-web-flaky-tests/SKILL.md) を読む。

リリースの版管理・`cargo nyaw` のビルドフィーチャーや同梱プラグイン・自動更新のゲーティング・配布物の構成を変更するときは、先に [nyaw-release-and-feature-gating](.agents/skills/nyaw-release-and-feature-gating/SKILL.md) を読む。

Rust の単体テスト・`testkit`・`scenarios` のシナリオテスト・`#[ignore]` の CI 登録・カバレッジ・`clippy.toml` の一致を変更するときは、先に [nyaw-testing-and-verification](.agents/skills/nyaw-testing-and-verification/SKILL.md) を読む。

コントローラの入力プロファイル・ヒステリシス・ハンドトラッキングとの切り替え・SteamVR バインド・操作ガイドの機種判定を変更するときは、先に [controller-input-and-guides](.agents/skills/controller-input-and-guides/SKILL.md) を読む。

仮想キーボードの配列・刻印・修飾キー状態（`Latch`）・入力先ルーティングを変更するときは、先に [virtual-keyboard-layouts](.agents/skills/virtual-keyboard-layouts/SKILL.md) を読む。
