#!/usr/bin/env bash
# 削除する Actions のキャッシュの ID を出力する（cache-cleanup.yml）。
# 引数: <開いている PR の番号の一覧（空白区切り）>
# 標準入力: キャッシュ一覧の API の要素（actions_caches[]）を 1 行に 1 件の JSON で渡す。
set -euo pipefail
jq -rs --arg open "${1-}" '
  ($open | split(" ") | map(select(. != "") | "refs/pull/\(.)/merge")) as $open
  # 閉じた PR のキャッシュは、どの実行からも復元できない
  | def closed: (.ref | startswith("refs/pull/")) and (.ref as $r | $open | index($r) | not);
  (map(select(closed))[].id),
  # 同じ ref の同じ種類（キー末尾のハッシュを除いた部分）は、最新の 1 件を残す
  (map(select(closed | not))
    | group_by([.ref, .version, (.key | sub("-[0-9a-f]{8,}$"; ""))])[]
    | sort_by(.created_at)[:-1][].id)
'
