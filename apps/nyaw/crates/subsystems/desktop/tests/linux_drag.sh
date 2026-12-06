#!/usr/bin/env bash
# ドラッグ＆ドロップの受け渡しのテスト（linux_drag.rs）を、画面の無い X サーバーか sway で実行する。
# 使い方（apps/nyaw で）: bash crates/subsystems/desktop/tests/linux_drag.sh x11|sway
# 要るもの: python3 の GTK 3（gi）、xvfb-run（x11）、sway と Xwayland と wtype（sway）。
set -euo pipefail

test=(cargo test --locked -p desktop --test linux_drag)
run=("${test[@]}" -- --ignored --test-threads=1 --nocapture)
"${test[@]}" --no-run

case "${1-}" in
x11)
  # 画面が 1 つの環境なので、2 つの画面が要る case1 は sway で確かめる。
  env -u WAYLAND_DISPLAY -u SWAYSOCK NYAW_CAPTURE=x11 \
    timeout 600 xvfb-run -a -s "-screen 0 1280x800x24" "${run[@]}" --skip case1
  ;;
sway)
  work=$(mktemp -d)
  trap 'rm -rf "$work"' EXIT
  # sway の中で実行する。画面の無い環境にはキーボードが無いので、wtype の仮想キーボードを置いたままにする。
  cat >"$work/test.sh" <<SCRIPT
wtype -s 600000 -k Shift_L &
sleep 1
$(printf '%q ' "${run[@]}") >"$work/log" 2>&1
echo \$? >"$work/status"
swaymsg exit
SCRIPT
  cat >"$work/config" <<CONFIG
output HEADLESS-1 resolution 800x600 position 0 0
output HEADLESS-2 resolution 800x600 position 800 0
focus_follows_mouse no
default_border none
default_floating_border none
for_window [title="^nyaw-source\$"] floating enable, move absolute position 40 100
for_window [title="^nyaw-far\$"] floating enable, move absolute position 840 100
for_window [title="^nyaw-near\$"] floating enable, move absolute position 390 280
for_window [title="^nyaw-x11\$"] floating enable, move absolute position 390 280
exec bash $work/test.sh
CONFIG
  env -u DISPLAY -u WAYLAND_DISPLAY -u NYAW_CAPTURE \
    WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS=2 WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman \
    timeout 600 sway -c "$work/config" >"$work/sway.log" 2>&1 || true
  cat "$work/log" || cat "$work/sway.log"
  exit "$(cat "$work/status" 2>/dev/null || echo 1)"
  ;;
*)
  echo "usage: $0 x11|sway" >&2
  exit 2
  ;;
esac
