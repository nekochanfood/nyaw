#!/usr/bin/env bash
# triage.sh の判定の確認。`bash .github/scripts/triage.test.sh`
cd "$(dirname "$0")" || exit 1
failed=0
check() { # <pr|issue> <期待するラベル（, 区切り）> <入力> [PR タイトル]
  local got
  got=$(printf '%b' "$3" | PR_TITLE="${4:-}" bash triage.sh "$1" | paste -sd ',' -)
  if [ "$got" != "$2" ]; then
    echo "NG: $1 ${4:+[$4] }$3 -> $got（期待: $2）"
    failed=1
  fi
}
# ファイルパスによるスコープとサイズ、クライアント影響の判定
check pr "scope: nyaw,size: XS" 'apps/nyaw/src/main.rs\t9'
check pr "scope: panther,size: XS" 'packages/libpanther/kernel/src/lib.rs\t9'
check pr "scope: nyaw,scope: panther,size: S" 'apps/nyaw/src/main.rs\t10\npackages/libpanther/kernel/src/lib.rs\t5'
check pr "scope: panther,scope: web,size: S" 'packages/libpanther/kernel/src/lib.rs\t10\napps/web/src/router.tsx\t5'
check pr "scope: web,skip-changelog,size: S" 'apps/web/src/router.tsx\t10\npackage.json\t2'
check pr "scope: nyaw,scope: web,size: M" 'apps/nyaw/src/main.rs\t40\napps/web/src/router.tsx\t10'
check pr "scope: nyaw,scope: web,size: XS" 'assets/logos/Logo_Full_Dark.svg\t2'
check pr "scope: nyaw,size: XS" 'locales/ja/app.toml\t2'
check pr "scope: web,skip-changelog,size: XS" 'locales/ja/web.json\t2'
check pr "scope: nyaw,scope: web,size: XS" 'locales/languages.json\t2'
check pr "scope: web,skip-changelog,size: XS" 'docs/en/index.mdx\t2'
check pr "scope: repo,skip-changelog,size: L" '.github/workflows/ci.yml\t250'
check pr "scope: nyaw,scope: panther,size: XS" 'apps/nyaw/Cargo.lock\t5000\npackages/libpanther/vendor/gpui/src/app.rs\t900\napps/nyaw/Cargo.toml\t1'
check pr "scope: nyaw,size: XL" 'apps/nyaw/src/main.rs\t1000'
# 除外指定の「.」は、任意の1文字ではなく「.」だけに一致する
check pr "scope: nyaw,size: M" 'apps/nyaw/CargoXlock\t100'
# クライアント配布物に含まれないファイル（文書・開発専用・テスト）のみの変更は skip-changelog
check pr "scope: nyaw,skip-changelog,size: XS" 'apps/nyaw/README.md\t5'
check pr "scope: nyaw,skip-changelog,size: S" 'apps/nyaw/crates/dev/scenarios/src/lib.rs\t20'
check pr "scope: panther,skip-changelog,size: S" 'packages/libpanther/testkit/src/lib.rs\t20'
check pr "scope: nyaw,skip-changelog,size: XS" 'locales/ja/testing.toml\t5'
# PR タイトルの Conventional Commits 種別と破壊的変更によるラベル・除外判定
check pr "scope: nyaw,enhancement,size: XS" 'apps/nyaw/src/main.rs\t5' 'feat(settings): 新機能を追加する'
check pr "scope: panther,bug,size: XS" 'packages/libpanther/kernel/src/lib.rs\t5' 'fix(vr): 描画の不具合を直す'
check pr "scope: panther,perf,size: XS" 'packages/libpanther/kernel/src/lib.rs\t5' 'perf(lottie): 読み込みを速くする'
check pr "scope: nyaw,breaking,enhancement,size: XS" 'apps/nyaw/src/main.rs\t5' 'feat(wrist)!: 文字盤をプラグインに移す'
check pr "scope: nyaw,skip-changelog,size: XS" 'apps/nyaw/src/main.rs\t5' 'refactor(ui): 内部構造を整理する'
check pr "scope: nyaw,skip-changelog,size: XS" 'apps/nyaw/src/main.rs\t5' 'test(settings): 単体テストを追加する'
check pr "scope: nyaw,skip-changelog,size: XS" 'apps/nyaw/Cargo.toml\t5' 'build(deps): bump toml'
check pr "scope: nyaw,scope: web,enhancement,skip-changelog,size: XS" 'assets/logos/Logo_Full_Dark.svg\t2\napps/web/src/router.tsx\t5' 'feat(web): ダウンロードページを更新する'
check pr "scope: nyaw,breaking,skip-changelog,size: XS" 'apps/nyaw/README.md\t5' 'docs!: ドキュメント構成を変える'
# Issue の対象判定
check issue "scope: nyaw" '## 対象\r\n- [x] nyaw（アプリ）\r\n- [ ] web（ウェブサイト）\r\n'
check issue "scope: nyaw" '### Target / 対象\r\n\r\n- [x] nyaw (App / アプリ)\r\n- [ ] panther (VR foundation / VR 基盤)\r\n- [ ] web (Website / ウェブサイト)\r\n'
check issue "scope: panther" '### Target / 対象\n\n- [ ] nyaw (App / アプリ)\n- [x] panther (VR foundation / VR 基盤)\n- [ ] web (Website / ウェブサイト)\n'
check issue "scope: web" '### Target / 対象\n\n- [ ] nyaw (App / アプリ)\n- [x] web (Website / ウェブサイト)\n'
check issue "scope: nyaw,scope: panther,scope: web" '- [X] nyaw\n- [x] panther\n* [x] web（ウェブサイト）\n'
check issue "scope: nyaw" '### Target / 対象\n\n- [x] nyaw (App / アプリ)\n\n### Do you want to address this bug yourself? / 自分でこの不具合を修正したいですか？\n\n- [x] Yes, I will fix this myself / はい、自分で修正します\n'
check issue "" '- [ ] nyaw（アプリ）\n本文に web と書いただけ\n- [x] webhook の追加\n'
check issue "" ''
[ "$failed" = 0 ] && echo "ok"
exit "$failed"
