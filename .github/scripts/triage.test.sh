#!/usr/bin/env bash
# triage.sh の判定の確認。`bash .github/scripts/triage.test.sh`
cd "$(dirname "$0")" || exit 1
failed=0
check() { # <pr|issue> <期待するラベル（, 区切り）> <入力>
  local got
  got=$(printf '%b' "$3" | bash triage.sh "$1" | paste -sd ',' -)
  if [ "$got" != "$2" ]; then
    echo "NG: $1 $3 -> $got（期待: $2）"
    failed=1
  fi
}
check pr "scope: nyaw,size: XS" 'apps/nyaw/src/main.rs\t9'
check pr "scope: panther,size: XS" 'packages/libpanther/kernel/src/lib.rs\t9'
check pr "scope: nyaw,scope: panther,size: S" 'apps/nyaw/src/main.rs\t10\npackages/libpanther/kernel/src/lib.rs\t5'
check pr "scope: panther,scope: web,size: S" 'packages/libpanther/kernel/src/lib.rs\t10\napps/web/src/router.tsx\t5'
check pr "scope: web,skip-changelog,size: S" 'apps/web/src/router.tsx\t10\npackage.json\t2'
check pr "scope: nyaw,scope: web,size: M" 'apps/nyaw/src/main.rs\t40\napps/web/src/router.tsx\t10'
check pr "scope: nyaw,scope: web,size: XS" 'assets/logos/Logo_Full_Dark.svg\t2'
check pr "scope: nyaw,scope: web,size: XS" 'locales/ja/app.toml	2'
check pr "scope: web,skip-changelog,size: XS" 'docs/en/index.mdx	2'
check pr "scope: repo,size: L" '.github/workflows/ci.yml\t250'
check pr "scope: nyaw,scope: panther,size: XS" 'apps/nyaw/Cargo.lock\t5000\npackages/libpanther/vendor/gpui/src/app.rs\t900\napps/nyaw/Cargo.toml\t1'
check pr "scope: nyaw,size: XL" 'apps/nyaw/src/main.rs\t1000'
# 除外指定の「.」は、任意の1文字ではなく「.」だけに一致する
check pr "scope: nyaw,size: M" 'apps/nyaw/CargoXlock	100'
check issue "scope: nyaw" '## 対象\r\n- [x] nyaw（アプリ）\r\n- [ ] web（ウェブサイト）\r\n'
check issue "scope: nyaw" '### Target / 対象\r\n\r\n- [x] nyaw (App / アプリ)\r\n- [ ] panther (VR foundation / VR 基盤)\r\n- [ ] web (Website / ウェブサイト)\r\n'
check issue "scope: panther" '### Target / 対象\n\n- [ ] nyaw (App / アプリ)\n- [x] panther (VR foundation / VR 基盤)\n- [ ] web (Website / ウェブサイト)\n'
check issue "scope: web" '### Target / 対象\n\n- [ ] nyaw (App / アプリ)\n- [x] web (Website / ウェブサイト)\n'
check issue "scope: nyaw,scope: panther,scope: web" '- [X] nyaw\n- [x] panther\n* [x] web（ウェブサイト）\n'
check issue "" '- [ ] nyaw（アプリ）\n本文に web と書いただけ\n- [x] webhook の追加\n'
check issue "" ''
[ "$failed" = 0 ] && echo "ok"
exit "$failed"
