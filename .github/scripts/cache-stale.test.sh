#!/usr/bin/env bash
# cache-stale.sh の判定の確認。`bash .github/scripts/cache-stale.test.sh`
cd "$(dirname "$0")" || exit 1
entry() { # <id> <ref> <key> <作成日>
  printf '{"id":%s,"ref":"%s","key":"%s","version":"v","created_at":"%s"}\n' "$@"
}
got=$({
  entry 1 refs/heads/main test-Linux-aaaaaaaa-11111111 2026-01-01
  entry 2 refs/heads/main test-Linux-aaaaaaaa-22222222 2026-01-02
  entry 3 refs/heads/main test-Windows-aaaaaaaa-11111111 2026-01-01
  entry 4 refs/pull/7/merge test-Linux-aaaaaaaa-33333333 2026-01-03
  entry 5 refs/pull/8/merge test-Linux-aaaaaaaa-33333333 2026-01-03
} | bash cache-stale.sh "7" | tr -d '\r' | sort | paste -sd ' ')
# 1は新しいバージョンがある。5は閉じた PR。開いている PR（4）と、ほかの種類（3）は残す
if [ "$got" != "1 5" ]; then
  echo "NG: $got（期待: 1 5）"
  exit 1
fi
echo ok
