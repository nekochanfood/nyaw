#!/usr/bin/env bash
# ドラッグ＆ドロップの受け渡しのテスト（linux_drag.rs）を、画面の無い X サーバーか sway で実行する。
# 文字の転送だけなら、実行中の GNOME か画面の無い Hyprland でも確かめられる。
# 使い方（apps/nyaw で）: bash crates/subsystems/desktop/tests/linux_drag.sh x11|sway|gnome|hyprland
# 要るもの: python3 の GTK 3（gi）、xvfb-run（x11）、sway と Xwayland と wtype（sway）。
# gnome は実行中の GNOME セッション（WAYLAND_DISPLAY と DISPLAY が入っていること）の中で実行する。
# hyprland は Hyprland を画面の無いモードで起動して実行する。
set -euo pipefail

test=(cargo test --locked -p desktop --test linux_drag)
run=("${test[@]}" -- --ignored --test-threads=1 --nocapture)
# 文字の転送の手動テスト（text.rs の manual_text_forward_to_a_game_window）。
text_test=(cargo test --locked -p desktop --lib manual_text_forward_to_a_game_window)
text_run=("${text_test[@]}" -- --ignored --nocapture)
"${test[@]}" --no-run
"${text_test[@]}" --no-run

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
gnome)
  # 実行中の GNOME セッションの中で、Xwayland と Wayland の受け手へ文字を送る。
  # Wayland の受け手には、エージェント（wm/agents/gnome）が要る。
  NYAW_TEXT_TARGET=x11 "${text_run[@]}"
  NYAW_TEXT_TARGET=wayland "${text_run[@]}"
  ;;
hyprland)
  command -v Hyprland >/dev/null || {
    echo "Hyprland が見つかりません。インストールするか (pacman -S hyprland)、Wayland セッションの中でネストして実行してください。" >&2
    exit 2
  }
  work=$(mktemp -d)
  trap 'rm -rf "$work"' EXIT
  cat >"$work/test.sh" <<SCRIPT
NYAW_TEXT_TARGET=x11 $(printf '%q ' "${text_run[@]}") >"$work/x11.log" 2>&1
echo \$? >"$work/x11.status"
NYAW_TEXT_TARGET=wayland $(printf '%q ' "${text_run[@]}") >"$work/wayland.log" 2>&1
echo \$? >"$work/wayland.status"
hyprctl dispatch 'hl.dsp.exit()'
SCRIPT
  # 画面の無い出力の名前は WAYLAND-1。スケール 1 にしないと、出力の大きさと座標がずれる。
  cat >"$work/hyprland.lua" <<CONFIG
hl.monitor({
    output = "WAYLAND-1",
    mode = "1280x720",
    position = "0x0",
    scale = 1,
})
hl.on("hyprland.start", function()
    hl.exec_cmd("bash $work/test.sh")
end)
CONFIG
  env -u DISPLAY AQ_BACKEND=headless \
    timeout 600 Hyprland -c "$work/hyprland.lua" >"$work/hyprland.log" 2>&1 &
  hypr_pid=$!
  # 起動直後に死ぬ環境では、600 秒待たずに前提条件を案内して終わる。
  for _ in $(seq 1 30); do
    [ -f "$work/wayland.status" ] && break
    kill -0 $hypr_pid 2>/dev/null || {
      echo "Hyprland が起動直後に終了しました。ログは $work/hyprland.log です。" >&2
      cat "$work/hyprland.log" >&2
      echo "画面の無い起動 (AQ_BACKEND=headless) ができない環境では、Wayland セッションの中でネストして実行してください。" >&2
      exit 2
    }
    sleep 1
  done
  wait $hypr_pid || true
  cat "$work/x11.log" "$work/wayland.log" 2>/dev/null || cat "$work/hyprland.log"
  test "$(cat "$work/x11.status" 2>/dev/null)" = 0 && test "$(cat "$work/wayland.status" 2>/dev/null)" = 0
  ;;
*)
  echo "usage: $0 x11|sway|gnome|hyprland" >&2
  exit 2
  ;;
esac
