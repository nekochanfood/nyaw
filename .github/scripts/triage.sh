#!/usr/bin/env bash
# Issue と PR に付けるラベルを1行1件で出力する。
#   triage.sh pr    : 標準入力は変更ファイルの「パス<TAB>変更行数」（PR タイトルは環境変数 PR_TITLE）
#   triage.sh issue : 標準入力は Issue の本文
set -euo pipefail

# 規模に数えないファイル（生成物と、取り込んだ上流のソース）
generated='(^|/)(Cargo\.lock|pnpm-lock\.yaml|routeTree\.gen\.ts)$|^packages/libpanther/vendor/'

case "${1:-}" in
  pr)
    input=$(cat)
    paths=$(cut -f1 <<< "$input")
    has() { grep -qE "$1" <<< "$paths"; }
    nyaw=false panther=false web=false
    # locales/ のうち *.toml と languages.json はアプリが使い、*.json と dictionary.json はウェブサイトが使う
    if has '^(apps/nyaw/|assets/|locales/languages\.json$|locales/[^/]+/.*\.toml$)'; then nyaw=true; echo "scope: nyaw"; fi
    if has '^packages/libpanther/'; then panther=true; echo "scope: panther"; fi
    if has '^(apps/web/|assets/|docs/|locales/(languages|dictionary)\.json$|locales/[^/]+/.*\.json$)'; then web=true; echo "scope: web"; fi
    if ! $nyaw && ! $panther && ! $web; then echo "scope: repo"; fi
    # 本番クライアント配布物に含まれないファイル（文書・開発専用・テスト）を除く。
    # Markdown でも vendor/ と data/ の中はビルドが読むため残す（changes.sh と同じ規則）
    client_paths=$(awk '
      /\.md$/ && !/(^|\/)(vendor|data)\// { next }
      /^apps\/nyaw\/(crates\/dev|tests)\// { next }
      /^packages\/libpanther\/(testkit|(.+\/)?tests)\// { next }
      /^locales\/[^/]+\/testing\.toml$/ { next }
      { print }
    ' <<< "$paths")
    client=false
    if grep -qE '^(apps/nyaw/|packages/libpanther/|\.cargo/|assets/|locales/languages\.json$|locales/[^/]+/.*\.toml$)' <<< "$client_paths"; then
      client=true
    fi
    # Conventional Commits 形式の PR タイトルから種別と破壊的変更を判定する
    cc_re='^([a-z]+)(\(([^)]+)\))?(!)?:[[:space:]]'
    title_skip=false
    if [[ "${PR_TITLE:-}" =~ $cc_re ]]; then
      cc_type="${BASH_REMATCH[1]}"
      cc_scope="${BASH_REMATCH[3]}"
      cc_breaking="${BASH_REMATCH[4]}"
      if [ -n "$cc_breaking" ]; then echo "breaking"; fi
      case "$cc_type" in
        feat) echo "enhancement" ;;
        fix) echo "bug" ;;
        perf) echo "perf" ;;
      esac
      # 破壊的変更がなくユーザー向け種別以外、またはクライアント外のスコープならリリースノートから除く
      if [ -z "$cc_breaking" ]; then
        case "$cc_type" in
          feat|fix|perf|revert) ;;
          *) title_skip=true ;;
        esac
      fi
      case "$cc_scope" in
        web|docs|ci|repo|deps|github|workflows) title_skip=true ;;
      esac
    fi
    # アプリのリリースノートから除く（.github/release.yml）
    if ! $client || $title_skip; then echo "skip-changelog"; fi
    # awk の -v はバックスラッシュを解釈するため、正規表現は環境変数で渡す
    lines=$(SKIP=$generated awk -F'\t' '$1 !~ ENVIRON["SKIP"] { sum += $2 } END { print sum + 0 }' <<< "$input")
    if ((lines < 10)); then
      echo "size: XS"
    elif ((lines < 50)); then
      echo "size: S"
    elif ((lines < 250)); then
      echo "size: M"
    elif ((lines < 1000)); then
      echo "size: L"
    else
      echo "size: XL"
    fi
    ;;
  issue)
    # テンプレートの「Target / 対象」でチェックした項目
    body=$(cat)
    for scope in nyaw panther web; do
      if grep -qE "^[[:space:]]*[-*] \[[xX]\] $scope([^[:alnum:]_-]|$)" <<< "$body"; then
        echo "scope: $scope"
      fi
    done
    ;;
  *)
    echo "usage: triage.sh pr|issue" >&2
    exit 2
    ;;
esac
