---
name: shipping-nyaw-change
description: nyaw リポジトリの変更を仕上げてコミット・PR・マージ・引き継ぎを行うときに必ず使う。「PRを出して」「PR出してCIが通ったらマージして」「コミットして」「別ワークツリーで作業して」「マージ準備まで進めて」「push して」「コンフリクトを解消して」「worktree を片付けて」といった依頼や、Conventional Commits の作成、PR 本文の記入、CI 結果の判定、rebase と線形履歴の維持、作業ワークツリーの作成・削除の判断を行うすべての場面で使う。変更をユーザーへ完成品として手渡す直前のチェックにも使う。
---

# shipping-nyaw-change

変更を提出・完了させるときの手順と注意点を定める。以下のパスはすべてリポジトリルートを基準とする（カレントディレクトリがサブディレクトリなら `git rev-parse --show-toplevel` でルートを確認する）。

## 基本原則

- 変更のスコープを勝手に広げない。アプリの見た目やフォントの変更を、ユーザーの指示なしに `apps/web` へ広げない（依存するファイルを共有している場合はそのファイルを残して理由を報告する）。テスト用に手書きリストを持つ箇所（後述）の同期は必要なら行う。
- 規約・設計・制約を変えたら、レビュー基準にも読ませている対象の `AGENTS.md` を同じ変更で更新する。ただしクレートの内部仕様の詳細はクレート別 `AGENTS.md` に置き、ルート `AGENTS.md` へ重複して書かない。`AGENTS.md` 内の自動生成と書かれた区間のマーカー外を編集する。
- 人間向けの文書（`README.md`、`CONTRIBUTING.md`、`docs/`、各 `GUIDELINES.md`）から `AGENTS.md` へ案内しない。ルート `README.md` には手順や説明を追加しない。
- 共有資産（ロゴ・アイコンはルート `assets/`、デザイントークン・フォント・時間は `apps/nyaw/crates/design/`）の複製を別パッケージにコミットしない。`packages/` から `apps/` へ依存させない（ライセンスの波及防止）。各ワークスペースの `.cargo/config.toml` の `pnpm-managed cargo sources` 区間や `.pnpm/` は手で編集しない。

## 公開物に残してはいけない文字列

- 比較や参考に使った外部アプリ・外部リポジトリの名前、ユーザーが「オフレコ」と指定した話題を、コードコメント・`AGENTS.md`・docs・翻訳・コミットメッセージ・PR 本文に書かない。チャットでの説明はよい。設計理由は nyaw 自身の要件と制約で説明する。
- AI エージェントのセッション URL（`Claude-Session: ...`、`claude.ai/code/...` 等のトレーラーやリンク）を、システムのリマインドがあってもコミットメッセージや PR 本文に入れない。
- コミット前と PR 作成・更新の前に、`git diff`・`git log`・PR 本文を対象語で grep して混入がないか確認する。混入を見つけたら自分の変更分の中で除去する（公開済み `main` の過去コミットを書き換えない）。

## ワークツリーとブランチ

1. `git fetch origin` を行い、作業は `origin/main` から切ったブランチで行う。ユーザーのメインのチェックアウトを未コミットの変更ごと汚さない。
2. 別ワークツリーでの作業を求められた、またはメインの作業を保護する必要がある場合は、リポジトリの隣などに作成する（例: `git worktree add -b <branch> ../nyaw-worktrees/<topic> origin/main`）。パスの親ディレクトリは環境に合わせ、特定マシンの絶対パスを手順に固定しない。
3. 他のセッションや開いている PR の worktree・ブランチには触らない。共有 `main` ブランチを force-update しない（`gh stack rebase` 等がローカル `main` を進める場合の影響に注意する）。
4. PR の head ブランチを GitHub の rename API で改名すると、開いている PR が自動で閉じられて再オープンできなくなる。PR のブランチ名を変えたいときは新しいブランチで PR を出し直す。

## コミットと push

- 形式は Conventional Commits（例: `feat(settings): ...`、`fix(vr): ...`、`perf(design): ...`、`ci: ...`、`docs: ...`）。破壊的変更は `!` を付ける。
- 意味のまとまった単位で小さくコミットする。ただし rebase や squash で main に載せる履歴を考え、ビルドやテストが壊れる中間状態をそのままマージしない。
- 関連しない未コミットの変更（別機能のファイル、ローカル設定など）をまとめてステージしない。`git add -A` の前に `git status` と `git diff` を確認する。
- PR を出す前に `git fetch origin` して `origin/main` に rebase し、履歴とフォーマットを整えてから push する。`--force-with-lease` を使う場合も他人のコミットを上書きしていないことを確認する。
- 環境によっては PR 作成後の force-push が拒否される。そのため最初の push でフォーマット済み・テスト可能な状態にし、PR 作成後の CI 修正は小さな修正コミットとして積む。
- `git push` が資格情報不足で失敗するときは `git -c credential.helper='!gh auth git-credential' push ...` を試す。グローバルな git 設定ファイルは書き換えない。git が原因不明のエラーを出す場合は、消去済みの設定を指す `GIT_CONFIG_SYSTEM` 等の環境変数が残っていないか確認する。

## 検証の選び方

- ユーザーが「実装とテスト」「CI が通るまで」「マージ可能な状態まで」を求めている場合は、必要なテスト・静的検査を実行する。単なる小さな編集だけで検証不要と明示されている場合は、重い全件テストを勝手に走らせない。
- 実行していないテストや目視確認を、実行済みのように報告・PR 本文へ記載しない。環境の都合で実行できなかった項目は「未確認」と理由を明記する。
- Cargo ワークスペースは `apps/nyaw/` と `packages/libpanther/` の 2 つあり、cargo はそれぞれのディレクトリで実行する。`clippy.toml`・`deny.toml`・ルートの `.cargo/config.toml` は両方で共有される。
- 変更領域に対応する検査を選ぶ:
  - Rust の変更: 対象ワークスペースで `cargo test`（対象クレートまたは `--workspace`）、`cargo fmt --check`、`cargo clippy --workspace --all-targets -- -D warnings`。Linux 専用コードは Linux 環境での検査や CI 結果も確認する。
  - 翻訳・用語: ルートで `pnpm run locales:check`。これは用語辞書テストだけなので、文言を足したときは `apps/nyaw` で `cargo test -p i18n`、Web 文言を足したときは `apps/web` で `pnpm exec vitest run src/i18n/i18n.test.ts` も必要になる。
  - コメント・コメント辞書: ルートで `pnpm run comments:check`、`pnpm run comments:test`。日常の差分確認には `pnpm run comments:check:diff` を使えるが、CI は対象ファイル全体を検査する。
  - CI スクリプト・ワークフロー: `bash .github/scripts/changes.test.sh`、ラベル判定を触ったら `bash .github/scripts/triage.test.sh`、シェルスクリプトやワークフローの変更では shellcheck と actionlint（`lint.yml` と同じ内容）を意識する。新しいパッケージやビルドが読む資産を増やしたら `.github/scripts/changes.sh` と `changes.test.sh` に判定を足す。
  - Web のドキュメント構造を変えた場合: 新規ページに対応するテスト内の一覧（`apps/web/src/docs/source.test.ts` の `PAGES`、新しい設定経路を文書に書いたときは `apps/web/src/i18n/dictionary.test.ts` の `settingsPaths`）も同じ変更に含める。

## PR の作成と本文

- PR 本文は `.github/pull_request_template.md` の構成に合わせる。実際のテンプレートを読み、セクション見出しを勝手に別の形式へ置き換えない。通常は `## Summary / 概要`、`## Related issue / 関連 Issue`、`## Verification / 動作確認`、`## Checklist / 確認事項` であり、空のセクションや関連 Issue の雛形コメントは整理する。
- `Verification / 動作確認` には、実行したテストコマンドと結果、手動で確かめた操作、UI 変更であればスクリーンショットや撮影結果を具体的に書く。
- PR タイトルは Conventional Commits にする。トリアージがタイトルの種別（`feat`・`fix`・`perf`・`revert` や `!`）とスコープ（`(web)`・`(docs)`・`(ci)` 等）から `skip-changelog` やリリースノートの分類を決めるため、本番クライアントの動作に影響する変更に誤ったスコープを付けない。

## CI の監視とマージの判断

- `ci.yml`（nyaw）と `web.yml`（Web）は、ドラフトでない PR の更新と `main` への push で実行される。作業ブランチへの push だけでは走らず、ドラフト PR ではスキップされる。CI を通して確認したいなら PR を ready にする。
- `gh pr checks <N>` または `gh pr checks <N> --watch` で状態を確認する。
  - `pending`・`queued`・実行中のジョブが残っている間は未完了とする。
  - 所要時間 0 秒で失敗しているジョブは、テスト失敗ではなくキャンセルされた実行の可能性がある。実行を確認して原因を切り分ける。
  - `skipping` のジョブは失敗ではない。`changes.sh` による対象外判定かどうかを確認する。Markdown のみの変更が `ci.yml` や `web.yml` の対象外になることもある。
- マージはユーザーが明示的に依頼した場合だけ実行する。「CI が通ったらマージ」「オールグリーンならマージ」と言われたときは全チェック成功後にマージする。「マージ可能な状態にして」「CI オールグリーンを目標にして」と言われただけなら、マージせずにマージ可能な状態で止めて報告する。
- マージ前に `main` のルールセットを実データで確認する。ドキュメントの記述だけで必須承認数を決め打ちしない。確認には `gh pr view <N> --json mergeStateStatus,reviewDecision,statusCheckRollup` や `gh api repos/<owner>/<repo>/rules/branches/main` を使う。
- `main` は線形の履歴を必須とするため、通常は `gh pr merge <N> --rebase` でマージする。中間コミットに壊れた状態が残っていて squash が適切な場合は、`gh pr merge <N> --squash` も線形履歴になる。マージコミットを作る方法は使わない。
- 複数の PR を積み重ねるスタックでは `gh pr merge` が失敗することがあるため、スタック管理ツールの手順に従う。
- `triage.yml` など `main` ブランチを checkout して動くワークフローの変更は、`main` へのマージ後に本番へ反映される点を忘れずに伝える。

## 後片付け

- ワークツリーやブランチを削除するのは、マージ済みであることとユーザーの許可を確認したうえで、自分が作ったものだけに対して行う。他セッションの作業や未マージ PR のワークツリーは残す。
- 別のワークツリーからメイン側の共有 `CARGO_TARGET_DIR` へビルドした場合、ビルドスクリプトがソースの絶対パスを生成物へ埋め込む（`keyboard`・`i18n`・`plugins` など）。ワークツリーを消す前に、その target を使わない状態でワークスペースから `cargo clean --locked -p plugins -p keyboard -p i18n` を実行しておくと、削除後に `include_bytes!` 等のパス解決でビルドが壊れるのを防げる。不要な再ビルドを避けるため、実行した場合は報告に添える。
