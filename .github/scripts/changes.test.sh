#!/usr/bin/env bash
# changes.sh の判定の確認。`bash .github/scripts/changes.test.sh`
cd "$(dirname "$0")" || exit 1
failed=0
check() { # <期待する nyaw> <期待する web> <変更ファイル>...
  local want="nyaw=$1 web=$2" got
  shift 2
  got=$(printf '%s\n' "$@" | bash changes.sh | paste -sd ' ')
  if [ "$got" != "$want" ]; then
    echo "NG: $* -> $got（期待: $want）"
    failed=1
  fi
}
check false true apps/web/src/routes/index.tsx
check false true apps/web/package.json pnpm-lock.yaml pnpm-workspace.yaml package.json
check true false apps/nyaw/crates/ui/src/lib.rs
check true false packages/libpanther/kernel/src/lib.rs
check true false clippy.toml
check true false .cargo/config.toml
check true false apps/nyaw/Cargo.lock .github/workflows/ci.yml
# 撮影の台本はアプリのテスト（studio）が調べ、書き出したものはウェブサイトが読む
check true true apps/web/studio/about.toml
check true true apps/nyaw/crates/design/tokens.json
check true true packages/libpanther/foundation/animation/durations.json
check true true apps/nyaw/crates/design/fonts/0xProto-Regular.ttf
check true true assets/logos/Logo_Full_Dark.svg
check true true locales/ja/web.json locales/languages.json
# プラグインの文言は、ウェブサイトの用語の辞書のテストが読む
check true true apps/nyaw/plugins/examples/counter/locales/ja.toml
check false true docs/en/index.mdx
check true true .github/workflows/changes.yml
# CI の補助スクリプトは、それぞれのテストで確かめる（判定の規則は changes ジョブが毎回テストする）
check false false .github/scripts/triage.sh .github/scripts/triage.test.sh .github/workflows/triage.yml
check false false .github/scripts/changes.sh .github/scripts/changes.test.sh
# vendor のテストの手順は、アプリのテストで確かめる
check true false .github/scripts/vendor-tests.sh
check true false .github/scripts/linux-deps.sh
check true true apps/web/package.json apps/nyaw/src/main.rs
check false false README.md AGENT.md .github/workflows/release.yml
# 文書だけの変更は、アプリやウェブサイトのディレクトリの中でも検査しない
check false false apps/nyaw/AGENT.md apps/nyaw/crates/design/GUIDELINES.md apps/web/AGENT.md assets/renders/acknowledgements.md
check true false apps/nyaw/AGENT.md apps/nyaw/src/main.rs
# ビルドが読む Markdown は検査する
check true false packages/libpanther/vendor/gpui/README.md
check true false packages/libpanther/subsystems/keyboard/data/README.nyaw.md
check false false ""
[ "$failed" = 0 ] && echo "ok"
exit "$failed"
