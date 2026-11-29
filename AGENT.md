# AGENT.md

本リポジトリは nyaw のモノレポである。この文書はリポジトリ全体の構成と共有の規約だけを扱う。各パッケージの設計と規約は、それぞれの `AGENT.md` に記載する。

## 構成

| 場所 | 内容 | ドキュメント |
|---|---|---|
| `apps/nyaw/` | VR オーバーレイアプリ（Cargo ワークスペース） | [`apps/nyaw/AGENT.md`](apps/nyaw/AGENT.md) |
| `apps/web/` | ウェブサイト（TanStack Start、Cloudflare Workers） | [`apps/web/AGENT.md`](apps/web/AGENT.md) |
| `assets/` | ロゴとアイコン（パッケージ間で共有する）。ルートの README に載せる図と、その生成スクリプト | [`assets/license-diagram/README.md`](assets/license-diagram/README.md) |
| `docs/` | 利用者と開発者向けの文書（今後作成するドキュメントページの原稿） | [`docs/README.md`](docs/README.md) |
| `.github/` | CI、リリース、Issue テンプレート | — |

パッケージは `apps/` に置き、固有の話題はそのパッケージの中に閉じる。

## 文書の配置

- **ルートの `README.md`**: 概要（何をするアプリか、主な機能、動作環境、入手先、文書への案内、ライセンス）だけを記載する。手順と条件は `docs/` の文書に記載して README からリンクする。Standard Readme が要求する「インストール」と「使い方」のコードブロックは、最小の例にとどめる。README の記述を変えるときは、対応する文書も確認する。
- **`docs/`**: 利用者向けの詳しい情報（導入、起動、更新、ライセンスなど）、参加の方法、開発者向けの手順（ビルド、配布物の作成）を記載する。今後作成するドキュメントページの原稿とするため、Markdown の文書を置き、生成スクリプトと生成物は `assets/` に置く。文書を増やしたら `docs/README.md` の目次に足す。
- **各 `AGENT.md`**: 設計と規約を記載する。`docs/` には複製せず、リンクで参照する。
- **OS と VR ランタイムの違い**: `README.md` と `docs/` では、OS や VR ランタイムによって内容が異なる事項は、事項ごとに一つの節を設け、その中で区別して記載する。特定の環境を基準にして、ほかの環境を補足として書き足さない。

## README の規約

`README.md` は、構成を [Standard Readme](https://github.com/RichardLitt/standard-readme/blob/main/spec.md) に、書き方を Google の [README のガイド](https://google.github.io/styleguide/docguide/READMEs.html)と [Markdown のスタイルガイド](https://google.github.io/styleguide/docguide/style.html)に合わせる。両者が異なる場合は、ルートの `README.md` では Standard Readme を優先する。

リポジトリのルートで実行する。

| コマンド | 内容 |
| --- | --- |
| `pnpm run readme:lint` | `vendor/` を除くすべての `README.md` を検査する |
| `pnpm run readme:fmt` | 自動で直せる指摘（箇条書きの字下げ、行末の空白など）を整形する |
| `pnpm run readme:test` | 独自の規則の判定を確かめる |

設定は `.markdownlint-cli2.jsonc`、独自の規則は `.github/markdownlint/` にある。CI は `readme.yml` が同じ検査を実行する。

### ルートの README の構成

Standard Readme は、節の見出しを README の言語に翻訳することを要求する。節は次の順に置き、ほかの節（追加の節）は「使い方」と「API」の間に置く。

| 順 | 見出し | 仕様の名前 | 扱い |
| --- | --- | --- | --- |
| 1 | 題名（ロゴ）、短い説明、長い説明 | Title など | 題名と短い説明は必須。説明には見出しを付けない |
| 2 | 目次 | Table of Contents | 100 行以上なら必須 |
| 3 | セキュリティ | Security | 任意 |
| 4 | 背景 | Background | 任意 |
| 5 | インストール | Install | 必須。コードブロックを置く。依存関係は「依存関係」の小節に書く |
| 6 | 使い方 | Usage | 必須。「コマンドライン」の小節にコードブロックを置く |
| 7 | （追加の節） | Extra Sections | 任意 |
| 8 | API | API | 任意 |
| 9 | メンテナー | Maintainers | 任意 |
| 10 | 謝辞 | Thanks | 任意 |
| 11 | コントリビューション | Contributing | 必須。質問の場所、PR の受け付け方、条件を書く |
| 12 | ライセンス | License | 必須で、最後に置く。SPDX の識別子と著作権者を書く |

- **短い説明**: 120 文字未満の 1 行とする。ルート `package.json` の `description` と、GitHub のリポジトリの説明に同じ文を使う。前者は検査するが、後者は検査しないため、変えるときは両方を直す。
- **題名**: ロゴの画像を `<h1>` で囲み、代替テキストをリポジトリ、フォルダ、アプリのクレートの名前（`nyaw`）にする。ロゴが題名を兼ねるため、バナーは置かない。ルート `package.json` の `name`（`nyaw-monorepo`）は公開しない名前のため、対象にしない。

### 書き方

- 見出しは `#` の形式とし（ルートの README の題名を除く）、1 つの文書の中で重複させない（「Windows での起動」のように、対象を含める）。
- 箇条書きの記号は `-` とし、本文の開始位置を 4 桁にそろえる。番号は連番で書く。
- コードブロックはバッククォートで囲み、言語を指定する。
- リンクの文字列は、行き先が分かる語にする。画像には代替テキストを付ける。
- HTML は、Markdown で表現できない画像の配置と、テーマによる画像の切り替えに限る。
- Google のガイドのうち、次の指定は適用しない。
  - 80 桁の折り返し: 日本語の文の途中で改行すると、表示に空白が入る。
  - `[TOC]`: GitHub が対応していないため、目次を手で書く。
  - 見出しごとの明示的なアンカー: GitHub が見出しから作るアンカーを使う。
  - `../` を使う相対パスの回避: 下位のディレクトリの README からの参照に必要になる。

## 共有する資産

- **ロゴとアイコン**: ルートの `assets/` を正本とする。
- **デザイントークンとフォント**: アプリの `apps/nyaw/crates/design/`（`tokens.json`、`fonts/`）を正本とする。アニメーションの時間は `apps/nyaw/crates/animation/durations.json` を正本とする。
- 他のパッケージは複製をコミットせず、直接参照するか、ビルド時に生成する。

## pnpm と Cargo

パッケージ管理には pnpm を使う。版はルート `package.json` の `packageManager` で固定する。

- **依存の取得**: `pnpm-workspace.yaml` の `cargo.enabled` により、`pnpm install` は Cargo の依存も取得する。pnpm の実験的な機能であり、設定や書き出す配置は pnpm の更新で変わる可能性がある（[pnpm.io/cargo](https://pnpm.io/cargo)）。
- **ビルド**: コンパイルは cargo が行う。cargo は `.cargo/config.toml` をカレントディレクトリから探すため、`apps/nyaw/` で実行する。
- **生成物**: `pnpm install` は取得したソースを `apps/nyaw/.pnpm/` に置き（コミットしない）、`apps/nyaw/.cargo/config.toml` の `pnpm-managed cargo sources` の区間から読み込ませる。この区間は pnpm が管理するため手で編集しない。`.pnpm/` がなければ（`pnpm install` をしていない CI など）、cargo は通常どおりレジストリから取得する。この読み込みの指定には Cargo 1.95 以降が必要である。
- **ロックファイル**: クレートは `Cargo.lock`、npm パッケージは `pnpm-lock.yaml` に記録する。
- **vendor の除外**: `packages` の `!**/vendor/**` を外すと、pnpm は `apps/nyaw/vendor/` のクレートを独立したプロジェクトとみなし、`Cargo.lock` と `.cargo/` を書き込む。公式ドキュメントにない挙動のため、pnpm を更新したら確かめる。

## CI とリリース

- **名前**: アプリ専用とウェブサイト専用のワークフロー名は、`nyaw`・`web` で始める。画面では「ワークフロー名 / ジョブ名」と並ぶため、ジョブ名には対象を繰り返さない。
- **変更の判定**: `changes.yml`が変更されたファイルから対象を判定し、`ci.yml`（アプリ）と `web.yml`（ウェブサイト。Cargo の依存は取得しない）は関係するジョブだけを実行する。対象外のジョブは「スキップ」になる。`ci.yml` の `fmt` と `test` は push で実行し、PR では push の実行が検査しない内容（フォークの PR、base とのマージで内容が変わる PR）の場合にだけ実行する。Markdown は文書として判定から除く。ただし、ビルドが読む `vendor/` と `data/` の中は対象にする。`assets/license-diagram/` は、どのパッケージも読まないため除く。判定の規則は `.github/scripts/changes.sh` にあり、変えたら `bash .github/scripts/changes.test.sh` で確かめる。パッケージやそれが読むファイルを増やしたら、規則にも足す（足し忘れると検査されない）。
- **README の検査**: `readme.yml` が、PR と `main` への push で `README.md` を検査する（規約は「README の規約」）。リンク先のファイルを移動した場合も検出するため、変更したファイルによらず実行する。
- **ワークフローとスクリプトの検査**: `lint.yml` は、`.github/` かシェルスクリプトの変更で、actionlint、shellcheck、`.github/scripts/*.test.sh` を実行する。actionlint が誤りでないものを指摘する場合は、`.github/actionlint.yaml` に理由を添えて除外する。
- **依存の監査**: `deny.yml` が cargo-deny で、依存の脆弱性、ライセンス、取得元を検査する（設定は `apps/nyaw/deny.toml`）。依存を変える PR と `main` への push に加え、公表される脆弱性は変化するため毎週実行する。指摘を除外する場合は、理由を設定に記載する。cargo と GitHub Actions の更新の PR は Dependabot（`.github/dependabot.yml`）が毎週作成する。npm の依存は、pnpm が cargo の依存も解決する構成のため対象にできず、手で更新する。
- **カバレッジ**: アプリは `coverage.yml` が `main` への push で計測し、ウェブサイトは `web.yml` の単体テストが計測する。どちらも実行の概要に結果を載せる。下限は設けない。
- **CodeQL**: PR の Rust の解析だけを、アプリに関係する変更があるときに限る。
- **`main` への push による `release.yml`**: `apps/nyaw/`・`assets/`・`release.yml` の変更だけで実行する。Markdown と `assets/license-diagram/` の扱いは変更の判定と同じで、規則は `release.yml` の `paths` にも書く。
- **Windows の配布物**: 配布物の構成や依存に関わる PR は `windows.yml` が、公開用のビルドは `release.yml` がインストーラーを作成し、`apps/nyaw/installer/smoke.ps1` で導入と起動を確認する。
- **公開の条件**: `release.yml` は、公開するコミットで `ci.yml` のテストが成功した場合に限り公開する。失敗した場合は、原因を直すか失敗したジョブを再実行する。
- **リリース**: バージョン（CalVer）、タグ、GitHub Releases はアプリ専用とする（アプリの更新確認が参照する）。ウェブサイトだけの PR は `skip-changelog` ラベル（トリアージが付ける）で、リリースノートから除外する（`.github/release.yml`）。
- **ビルド番号**: アプリのビルド番号はリポジトリ全体のコミット数のため、他のパッケージのコミットでも増える（大小比較には影響しない）。

## トリアージ

`triage.yml` が Issue と PR にラベルを付ける。判定の規則は `.github/scripts/triage.sh` にあり、変えたら `bash .github/scripts/triage.test.sh` で確かめる。

| ラベル | 付け方 |
|---|---|
| `app: nyaw` / `app: web` | PR は変更したファイルの場所で判定する（`assets/` は両方。`assets/license-diagram/` は対象外）。Issue はテンプレートの「対象」のチェックで判定する。 |
| `repo` | PR がどのアプリのファイルも変えない場合（CI、ルートの文書など）。 |
| `size: XS`・`S`・`M`・`L`・`XL` | PR の変更行数が 10 未満・50 未満・250 未満・1000 未満・それ以上。ロックファイル、生成物、`vendor/` は数えない。Issue の規模は機械的に決められないため、手で付ける。 |
| `skip-changelog` | ウェブサイトのファイルを変え、アプリのファイルを変えない PR。 |
| `needs-triage` | 「対象」が選ばれていない Issue。対象を選ぶか `app:` のラベルを付ける。 |

PR の `app:`・`size:`・`repo`・`skip-changelog` は、更新のたびに判定し直す（手で変えても戻る）。パッケージを増やしたら規則とテンプレートに足す。

## 規約

- コミットは Conventional Commits の形式とする。
- `main` への変更は Pull Request を通し、CI がすべて成功してからマージする。`main` は線形の履歴を必須とする。
