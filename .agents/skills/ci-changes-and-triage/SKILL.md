---
name: ci-changes-and-triage
description: >-
  nyaw リポジトリの GitHub Actions ワークフロー、変更検知スクリプト（changes.sh / changes.yml）、ラベルトリアージ（triage.sh / triage.yml / triage-pr.yml）、CI 補助スクリプトとその .test.sh、actionlint / shellcheck 設定（lint.yml・actionlint.yaml）を追加・変更・レビューするときに必ず使う。「CI の変更検知に新しいパッケージを足して」「changes.sh」「triage.sh」「scope: や skip-changelog が変」「ラベルが毎回上書きされる」「pull_request_target の権限」「workflow_run でトリアージ」「ワークフロー名の命名規則」「ドラフト PR では CI を回さない」「actionlint の誤検知を除外」「cargo.enabled / pnpm のキャッシュ」「size: ラベルの境界」などの話題や、`.github/` 配下の YAML・シェルスクリプトを編集するときに使う。
---

# ci-changes-and-triage

CI の対象判定、ラベルトリアージ、ワークフローの権限とシェルの安全性の規則をまとめる。以下のパスはリポジトリルート基準。判定の実体は `.github/scripts/changes.sh` と `.github/scripts/triage.sh` であり、文書と食い違うときはスクリプト本体とテストを読んで確認する。

## 最初に読む正本と検証コマンド

- ルート `AGENTS.md` の「CI とリリース」「トリアージ」「pnpm と Cargo」
- `.github/scripts/changes.sh` と `changes.test.sh`、`.github/scripts/triage.sh` と `triage.test.sh`
- `.github/workflows/changes.yml`・`ci.yml`・`web.yml`・`lint.yml`・`triage.yml`・`triage-pr.yml`・`deny.yml`・`coverage.yml`

スクリプトやワークフローを変えたらローカルで実行して確認する。**同じテストを二重に実行しない**ため、次の使い分けにする（MSYS・Git Bash 上の外部コマンド群の実行は遅いので重複実行は時間を無駄にする）:

- 通常のルール変更: 変更したスクリプトに対応する `.test.sh` だけを実行する（例: `changes.sh` なら `bash -n .github/scripts/changes.sh .github/scripts/changes.test.sh` と `bash .github/scripts/changes.test.sh` の 1 セット）。編集直後の 1 回の成功確認に絞り、内容を変えていないのに同じテストを何度も並べて呼ばない。
- テストファイルの追加・命名変更や共通の仕組み・lint の流れを変えた場合だけ、`lint.yml` と同じ `for test in .github/scripts/*.test.sh; do bash "$test" || exit 1; done` のループを **個別実行とは別に追加せず、まとめて 1 回だけ** 実行する（このループ自体が `.test.sh` を全件実行するため）。
- `shellcheck` と `actionlint` が手元にあれば実行し、無ければ実行できた検査と未実行の検査を分けて報告する。

`actionlint` や `shellcheck` が未インストールなら、実行できた検査と未実行の検査を分けて報告する。

## 1. ワークフロー名・ジョブ名・起動条件

- ワークフローの `name`（`ci.yml` は `nyaw CI`、`web.yml` は `web CI`）について: **アプリ専用は `nyaw` で始まる名前、ウェブサイト専用は `web` で始まる名前**にする。GitHub の画面では「ワークフロー名 / ジョブ名」と並ぶので、ジョブ名に対象名（`nyaw`・`web`）を繰り返さない。ジョブに `name:` を付ける場合も固定の短い名前にし、`${{ matrix... }}` などの式を `name` に入れない（スキップされたジョブでは式が展開されず、式の文字列がそのままジョブ名に表示される）。`ci.yml`・`web.yml` はジョブに `name:` を付けず ID をそのまま表示させている。
- **アプリ（`ci.yml`）とウェブ（`web.yml`）の検査が動くのは、ドラフトでない PR の更新と `main` への push だけ**。作業ブランチへの push では動かさないので、`push:` には `branches: [main]` を付ける。`pull_request` の `types` は `[opened, synchronize, reopened, ready_for_review]`（`draft` の間も `synchronize` 等のイベント自体は来るので、ジョブ側の `if` でもドラフトを除外する）。`ci.yml` は `release.yml` から呼ぶため `workflow_call` も受ける。
- 変更対象によるジョブの絞り込みは、`changes` ジョブ（`uses: ./.github/workflows/changes.yml`）の出力を `needs: changes` を持つジョブの `if` で見る:
  `if: needs.changes.outputs.nyaw == 'true' && (github.event_name != 'pull_request' || !github.event.pull_request.draft)`（web は `outputs.web`）。`changes.yml` からの出力 `nyaw` / `web` を増やすときは `workflow_call.outputs` とジョブの `outputs` の両方に定義する。
- `lint.yml` は `.github/**` と `**/*.sh` の変更（`push` は `main`、`pull_request` は paths 指定）で動く。**`.github/scripts/*.test.sh` という名前にしておけば、`lint.yml` の `for test in .github/scripts/*.test.sh` のループが自動で拾う**。新しいテストのたびに `lint.yml` へ個別の実行ステップを足さない。テストスクリプトはネットワークや外部サービスに頼らず、一時ディレクトリか自分のディレクトリだけで完結させ、失敗が 1 つあっても残りを実行してまとめて非ゼロ終了する（既存の `failed=0` パターン）。
- `lint.yml` の shellcheck は `vendor/` を除いた `*.sh`、actionlint は `SHELLCHECK_OPTS: --severity=warning` 付きでワークフロー内の `run` も検査する。actionlint が誤りでないものを指摘するときだけ、`.github/actionlint.yaml` の該当ワークフローの `ignore` に正確な指摘文を入れ、**直前のコメントに理由を書く**。
- どのワークフローのジョブにも `timeout-minutes` を付ける（既定の 6 時間でハングさせない）。`permissions` は `contents: read` など必要最小限にする。`actions/checkout` では `persist-credentials: false` を付ける。キャッシュの書き込みは `main` のみ（PR は復元のみ）、`coverage.yml` はキャッシュしない。`concurrency` は `main` をキャンセル対象外にし、実行ごとに独立したグループにする（後続の push で main の保存・公開が消えないようにする）。

## 2. `changes.sh`（CI で何を検査するか）の規則

標準入力に変更ファイルパス（1 行 1 件）を受け取り、**`nyaw=<true|false>` と `web=<true|false>` の 2 行だけ**を出力する。判定の順序と例外に注意する。

- **Markdown は場所によらず一旦除外するが、`vendor/` か `data/` の下にある `.md` は残す**（`gpui` は README.md をクレートの文書として取り込み、`keyboard` は `data/` をまとめて埋め込むためビルドに影響する）。awk の条件は `!/\.md$/ || /(^|\/)(vendor|data)\//`。`README.md` や `AGENTS.md` だけの変更ではどちらも `false` になる。`awk`・正規表現の `.` は必ず `\.` とエスケープする（`clippy.toml` を `clippy.toml$` と書くと `clippyXtoml` にもマッチする）。
- `nyaw=true` になるもの: `apps/nyaw/`、`packages/`（現状アプリが使う基盤は `packages/libpanther/` 配下のみ。別用途の `packages/<新規>` を足すならこの `packages/` を `packages/libpanther/` に限定して誤マッチを防ぐ）、`clippy.toml`（正規表現では `clippy\.toml` とエスケープ）、`.cargo/`、`apps/web/studio/`（撮影台本はアプリの studio テストが読む）、`assets/`、`locales/`（全ファイル）、`ci.yml`、`.github/scripts/vendor-tests.sh` と `.github/scripts/linux-deps.sh`、`shared`（`.gitattributes` と `changes.yml`）。
  - `apps/nyaw/crates/design/(tokens|durations)\.json` と `design/fonts/` は `apps/nyaw/` にあるので当然 `nyaw` にも入り、さらに Web が読むので `web` にも入る（両方 `true`）。
- `web=true` になるもの: `apps/web/`、`assets/`、`locales/`、`docs/`、`apps/nyaw/plugins/.+/locales/`（プラグインの文言を web の辞書テストが読む）、`design/(tokens|durations)\.json` と `design/fonts/`、ルートの `package.json`・`pnpm-lock.yaml`・`pnpm-workspace.yaml`、`web.yml`、`shared`。
  - ルートの `package.json` や `pnpm-lock.yaml` は Web の依存解決には影響するが現状の `changes.sh` では **`web` のみ `true`、`nyaw` は `false`**。不用意に nyaw 側の広い `packages/` 正規表現へ混ぜない。
- **`.github/scripts/` の多くのファイルや `triage.yml`・`release.yml` はどちらも `false`**（`changes.sh`・`changes.test.sh` 自身も `false` で、正しさは `changes.yml` の changes ジョブが毎回 `changes.test.sh` を実行して保証する。例外は手順を構成する `vendor-tests.sh` と `linux-deps.sh` のみ）。`deny.yml`・`release.yml` など別の `paths` で起動するワークフローを、安易に `changes.sh` の `nyaw` に足さない。
- **新しいパッケージやビルドが読むファイル・ディレクトリを足したら**、`changes.sh` の正規表現だけでなく `changes.test.sh` にも代表ケース（対象パス、Markdown だけの変更、vendor/data 例外、`true` と `false` の組）を足す。既存の判定を壊していないか `bash .github/scripts/changes.test.sh` で確かめる。`changes.yml` 自体は比較元不明時（`before` が無い・存在しないコミット・手動実行等）に `nyaw=true` と `web=true` を両方出し、比較時は `git diff --name-only --no-renames`（移動元・移動先の両方を変更として扱う）を使う。

## 3. `triage.sh` のラベル判定（出力順序・除外・再判定）

`triage.sh pr` は標準入力 `<パス><TAB>変更行数>` と環境変数 `PR_TITLE` を受け取り、`triage.sh issue` は標準入力の Issue 本文を受け取る。**出力ラベルの順序はテストが `paste -sd ','` で文字列比較しているので固定**である（`pr` の順: `scope: nyaw` -> `scope: panther` -> `scope: web` のうち該当するもの、なければ `scope: repo`、次に `breaking`、種別ラベル `enhancement`/`bug`/`perf`、次に `skip-changelog`、最後に `size: ...`）。

### スコープ（`scope:`）

- `scope: nyaw`: `apps/nyaw/`、`assets/`、`locales/languages.json`、`locales/<言語>/*.toml` のどれかを含む。
- `scope: panther`: `packages/libpanther/` を含む。
- `scope: web`: `apps/web/`、`assets/`、`docs/`、`locales/languages.json`、`locales/dictionary.json`、`locales/<言語>/*.json` のどれかを含む。
- `scope: nyaw` / `panther` / `web` のどれにも該当しない変更（ルートの `package.json`、`.github/`、ルートの Markdown など）だけなら **`scope: repo`** を出す。複数領域に跨る変更は該当する `scope:` を複数出す（順序は nyaw -> panther -> web）。

### クライアント配布物への影響と `skip-changelog`

次のどちらかに当てはまれば `skip-changelog` を出す。

1. **本番クライアントに影響しないファイルだけの変更**: `client_paths` から次を除いた残りがクライアント向けパス（`apps/nyaw/`、`packages/libpanther/`、`.cargo/`、`assets/`、`locales/languages.json`、`locales/<言語>/*.toml`）のどれも含まない場合。
   - 除外されるもの: `vendor/`・`data/` 以外の Markdown 全般、`apps/nyaw/crates/dev/` と `apps/nyaw/tests/`（開発・テスト専用）、`packages/libpanther/testkit/` と `packages/libpanther/**/tests/`（テスト・支援コード）、`locales/<言語>/testing.toml`。
   - `apps/nyaw/README.md` や `apps/nyaw/crates/dev/...` だけの PR は `scope: nyaw` でも `skip-changelog` になる。`assets/` や `locales/<言語>/app.toml` はクライアントに影響するので、`feat` 系タイトルなら `skip-changelog` が付かない。
2. **Conventional Commits タイトルによる除外**（正規表現 `^([a-z]+)(\(([^)]+)\))?(!)?:[[:space:]]` に一致するタイトルの場合）:
   - 破壊的変更マーク `!` が **無い**場合、種別が `feat`・`fix`・`perf`・`revert` のいずれかなら許可し、それ以外（`refactor`・`docs`・`chore`・`test`・`build`・`style`・`ci` 等）なら `title_skip=true` にする。
   - スコープが **`web|docs|ci|repo|deps|github|workflows`** のどれかなら、種別が `feat` でも `fix` でも（`feat(web): ...` でも）`title_skip=true` にする。
   - `!` 付きの破壊的変更は種別による `title_skip` を免除される（`fix(core)!` など）が、クライアント外スコープやクライアント外ファイルのみの変更なら `client=false` で依然として `skip-changelog` が付く（例: README だけの `docs!:` は `breaking,skip-changelog`）。
   - Conventional Commits 形式に合わないタイトルでは `title_skip` を立てず、種別ラベルも付けない（`client` の真偽だけで判定する）。

### 種別ラベルと `size:`

- `breaking` はタイトルに `!` があるときだけ。`feat` -> `enhancement`、`fix` -> `bug`、`perf` -> `perf` を出力する（`revert` は種別ラベルを出さず、`!` が無ければ `skip-changelog` を除く対象外＝changelog に残る）。

  - 種別ラベルはリリースノートのカテゴリ分け（`.github/release.yml`）に対応する。
- `size:` は変更行数の合計から **`Cargo.lock`・`pnpm-lock.yaml`・`routeTree.gen.ts`・`packages/libpanther/vendor/` 配下を除外して**数える。正規表現は `generated='(^|/)(Cargo\.lock|pnpm-lock\.yaml|routeTree\.gen\.ts)$|^packages/libpanther/vendor/'` で、`awk` へは環境変数 `SKIP` 経由で渡す（`awk -v` はバックスラッシュを解釈して壊すため）。`CargoXlock` のような名前を巻き込まないこと。
  - 境界は `10` 未満 `size: XS`、`50` 未満 `size: S`、`250` 未満 `size: M`、`1000` 未満 `size: L`、それ以上 `size: XL`（`10` は `S`、`50` は `M`、`250` は `L`、`1000` は `XL`）。

### Issue の `scope:` と `needs-triage`

- 本文の「Target / 対象」のチェック行だけを見る: 正規表現 `^[[:space:]]*[-*] \[[xX]\] $scope([^[:alnum:]_-]|$)` に一致する行（`- [x] nyaw...`、`* [X] panther`、行頭スペース許可）で判定する。本文の途中に `web` と書くだけや、`- [x] webhook ...` のように `web` の後ろに英数字・`_`・`-` が続くものには反応しない。チェックが無ければ何も出力しない（`triage.sh` 自体は `needs-triage` を出さない）。

## 4. ワークフロー側のラベル適用とトリアージの安全性（重要）

- **自動再判定されるラベルは手で付け直しても戻る**: PR の `scope:`・`size:`・`skip-changelog`・`breaking`・`enhancement`・`bug`・`perf` は、`triage.yml` が `managed='^(scope: |size: |skip-changelog$|breaking$|enhancement$|bug$|perf$)'` に一致する既存ラベルのうち今回の `want` に無いものを削除してから `want` を全て付け直すため、push やタイトル編集のたびに自動判定へ戻る。**`managed` 正規表現に入っていないラベル（手で付けた補助ラベル等）は触らない**。変更のたびに付け外しのループを回すので、個別の `gh label add` 呼び出しに分けず既存の `apply` 関数を使う。
- `include-changelog` を手で付けた PR では、`want` から `skip-changelog` を除いて自動付与を打ち消す（この例外を消さない）。Issue 側の `managed` は `^(scope: |needs-triage$)` で、`triage.sh issue` の結果が空のときは **既に `scope: ` ラベルが付いていない場合だけ** `needs-triage` を付けて終了し、人が `scope:` を付けて再判定されたときは `managed` の除去処理で `needs-triage` が外れる。
- **`pull_request_target` を使って PR のコードを実行しない**（公開リポジトリでは GitHub が既定でブロックするが、仮に有効でも write 権限を持つトークンで未信頼コードを実行すると危険）。このリポジトリは次の 2 段構成にしている:
  - `triage-pr.yml`: `pull_request`（`opened, synchronize, reopened, edited`）で起動し、**`permissions: {}`**、`name: Triage PR`、`timeout-minutes` を持ち、checkout もスクリプト実行もしない `"true"` ジョブで完了だけを通知する。
  - `triage.yml`: `workflow_run`（`workflows: [Triage PR]`、`types: [completed]`）と `issues`（`opened, edited, reopened`）で起動する。**`actions/checkout` は `main`（デフォルトブランチ）の内容を取り、`ref:` に PR のブランチや head SHA を指定しない**。PR の `triage.sh` や PR 内のファイルは実行せず、GitHub API で取得したファイル一覧・タイトル・ラベルを**データとして**渡すだけにする。
- **シェルインジェクション対策**: `github.event.issue.body`、PR タイトル、ブランチ名など攻撃者が制御できる文字列を `run:` ブロックのスクリプト本文へ `${{ ... }}` で直接埋め込まない。必ず `env:` に値を束縛してシェル変数（`"$BODY"`、`"$HEAD_BRANCH"` 等）として扱う。ラベル名を URL パスに入れて DELETE するときは `jq -rn --arg l "$label" '$l | @uri'` で URI エンコードする（`scope: nyaw` のスペースや `:` でパスが壊れるため）。
- **古い実行による上書き防止とフォーク対応**:
  - `workflow_run` から PR を探すときは、`gh api --paginate -X GET "repos/$GITHUB_REPOSITORY/pulls" -f state=open -f "head=$HEAD_OWNER:$HEAD_BRANCH"` のように `-X GET` と `-f` のクエリパラメータで検索し（`-f` は既定で POST になるため `-X GET` が必要）、**`.head.sha == env.HEAD_SHA` で現在の head だけに絞る**。古いコミットで走り終えたワークフローが後からラベルを上書きしないようにするため。フォークの PR は `workflow_run.pull_requests` に含まれないことがあるので、`head` の owner とブランチ名（`HEAD_OWNER`・`HEAD_BRANCH`）から探す。
  - ファイル一覧取得 `pulls/$number/files` には `--paginate` を付ける（ページ境界でラベルや行数が欠けるのを防ぐ）。
  - `concurrency` の `group` は Issue 番号、または `head_repository.full_name:head_branch`（リポジトリをまたぐフォークの同名ブランチが衝突しないように）で分け、`cancel-in-progress: true` にする。
  - `permissions` は `contents: read`・`issues: write`・`pull-requests: write` に限定し、`write-all` にしない。`triage.yml` の変更は **`main` にマージされるまで実行内容に反映されない**ため、`workflow_run` ベースの変更を同じ PR の実行結果だけで検証できたと思い込まない（ローカルでは `triage.sh` と `triage.test.sh` で検証する）。
- スコープのルールを増やすときは、`triage.sh` だけでなく Issue テンプレート（`.github/ISSUE_TEMPLATE/`）の「Target / 対象」チェック項目も一緒に確認・追加する。

## 5. その他の CI との接続（触れたときだけ確認）

- **依存監査（`deny.yml`）**: cargo-deny（`deny.toml`）で脆弱性・ライセンス・取得元を検査し、依存変更 PR・`main` push に加え週次で動かす（新規公開の脆弱性に気付くため）。Dependabot は cargo と GitHub Actions を週次で更新し、両ワークスペースの `Cargo.lock` を 1 つの PR にまとめる。npm の依存は pnpm が Cargo 依存も解決する構成のため Dependabot 対象外で手動更新する。`deny.toml` での除外には理由を書く。
- **カバレッジ（`coverage.yml`）**: アプリは日次定期実行、Web は `web.yml` の単体テストが計測し、下限は設けない。CI で `#[ignore]` 付きだが `ci.yml`・`windows.yml` で実行するテストを足したら `coverage.yml` にも足す。nyaw テストが実行した Panther の行は nyaw の `lcov.info` に含めて Codecov で libpanther と合わせる。`testing`・`testkit`・`scenarios` は集計対象外。
- **リリースとの関係**: `release.yml` は `apps/nyaw/`・`assets/`・`release.yml` の変更（Markdown の扱いは `changes.sh` と同じだが `paths` にも書く）でのみ動く。アプリのバージョンは CalVer（`YYYY.MINOR.MICRO[-dev.PATCH]`）で `[workspace.package]` に置き、新旧判定はバージョン文字列ではなくビルド番号（リリースノートの注釈。ビルド番号はリポジトリ全体のコミット数なので他パッケージのコミットでも増えるが大小比較には影響しない）で比べる。CodeQL の Rust 解析は時間がかかるため PR では行わず `main` push と定期実行にしている。
