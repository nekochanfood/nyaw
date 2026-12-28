#!/usr/bin/env bash
# 実際の fcitx5 と変換エンジンを使うテスト（`#[ignore]` を付けたもの）を実行する。エンジンは学習した内容を HOME に置き、
# 候補の順に使うため、テストごとに新しい HOME で実行する（ユーザーのデスクトップの学習にも触れない）。
# 使い方（packages/libpanther で）: bash subsystems/ime/fcitx/test.sh
# 要るもの: `fcitx5`、`fcitx5-mozc`、`fcitx5-chinese-addons`、`fcitx5-chewing`、`fcitx5-hangul`、`dbus-daemon`、`Xvfb`。
set -euo pipefail

test=(cargo test --locked -p ime --features desktop --lib -- --ignored)
mapfile -t names < <("${test[@]}" --list | sed -n 's/: test$//p')
if [ "${#names[@]}" -eq 0 ]; then
  echo "no tests were found" >&2
  exit 1
fi

# Ubuntu のエンジンは古く、一部の機能がない。その部分だけ、古いバージョンの動作になることを確認する（新しくなれば失敗するので、外す）
if grep -qx 'ID=ubuntu' /etc/os-release; then
  export PANTHER_OLD_ENGINES=1
fi

# rustup と cargo は HOME から探すので、変える前の場所を渡す
export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}" CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
work=$(mktemp -d)
# mozc_server はテストの後も残るので、ここで起動したもの（HOME が使い捨てのもの）だけを終わらせる
clean() {
  for pid in $(pgrep -x mozc_server || true); do
    if tr '\0' '\n' <"/proc/$pid/environ" 2>/dev/null | grep -q "^HOME=$work/"; then
      kill "$pid" 2>/dev/null || true
    fi
  done
  rm -rf "$work"
}
trap clean EXIT

failed=()
for i in "${!names[@]}"; do
  home="$work/$i"
  # Mozc は、設定の保存先の親ディレクトリーまでは作らない（無いとサーバーが起動せず、呼び出しが時間切れになる）
  mkdir -p "$home/.config" "$home/.local/share"
  HOME="$home" XDG_CONFIG_HOME="$home/.config" XDG_DATA_HOME="$home/.local/share" \
    timeout 300 "${test[@]}" --exact "${names[$i]}" || failed+=("${names[$i]}")
done
if [ "${#failed[@]}" -gt 0 ]; then
  printf 'failed: %s\n' "${failed[@]}" >&2
  exit 1
fi
