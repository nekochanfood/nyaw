#!/usr/bin/env bash
# VR のゲームを模した受け手への転送のテスト（vr_games.rs）を実行する。
# 使い方（packages/libpanther で）: bash subsystems/desktop/tests/vr_games.sh x11|sway|hyprland|session [テストの絞り込み]
# - x11、sway、hyprland: そのデスクトップを画面の無いモードで起動して、その中で実行する。
# - session: 実行中のデスクトップ（GNOME、KDE Plasma など）の中で実行する。GNOME では、エージェント
#   （wm/agents/gnome）を有効にしておく。
# 要るもの: python3 の GTK 3（gi）、xvfb-run（x11）、sway と wtype（sway）、Hyprland（hyprland）。
set -euo pipefail

test=(cargo test --locked -p desktop --test vr_games)
run=("${test[@]}" -- --ignored --test-threads=1 --nocapture "${@:2}")
"${test[@]}" --no-run

# Hyprland と sway の中で実行し、終わったらデスクトップを閉じる。
nested() {
  local exit=$1
  cat <<SCRIPT
$(printf '%q ' "${run[@]}") >"$work/log" 2>&1
echo \$? >"$work/status"
$exit
SCRIPT
}

finish() {
  cat "$work/log" 2>/dev/null || cat "$work/desktop.log"
  exit "$(cat "$work/status" 2>/dev/null || echo 1)"
}

case "${1-}" in
x11)
  # ウィンドウマネージャーの無い X サーバーなので、ゲームは X11 のウィンドウだけにする。
  env -u WAYLAND_DISPLAY -u SWAYSOCK -u HYPRLAND_INSTANCE_SIGNATURE PANTHER_GAME_BACKENDS=x11 \
    timeout 600 xvfb-run -a -s "-screen 0 1280x800x24" "${run[@]}"
  ;;
sway)
  work=$(mktemp -d)
  trap 'rm -rf "$work"' EXIT
  # 画面の無い環境にはキーボードが無いので、wtype の仮想キーボードを置いたままにする。
  { echo "wtype -s 600000 -k Shift_L &"; echo "sleep 1"; nested "swaymsg exit"; } >"$work/test.sh"
  cat >"$work/config" <<CONFIG
output HEADLESS-1 resolution 1280x800 position 0 0
exec bash $work/test.sh
CONFIG
  env -u DISPLAY -u WAYLAND_DISPLAY -u APP_CAPTURE \
    WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman \
    timeout 600 sway -c "$work/config" >"$work/desktop.log" 2>&1 || true
  finish
  ;;
hyprland)
  work=$(mktemp -d)
  trap 'rm -rf "$work"' EXIT
  nested "hyprctl dispatch 'hl.dsp.exit()'" >"$work/test.sh"
  # 画面の無い出力の名前は `WAYLAND-1`。スケール1にしないと、出力の大きさと座標に誤差が出る。
  cat >"$work/hyprland.lua" <<CONFIG
hl.monitor({ output = "WAYLAND-1", mode = "1280x720", position = "0x0", scale = 1 })
hl.on("hyprland.start", function()
    hl.exec_cmd("bash $work/test.sh")
end)
CONFIG
  # Wayland のセッションの中ではネストし、そうでなければ画面の無いモードで起動する。ネストした Hyprland の
  # Xwayland は、GPU のバッファーを渡すと落ちる（`wl_surface.attach` の引数の誤り）ので、glamor を使わせない。
  headless=()
  [ -n "${WAYLAND_DISPLAY-}" ] || headless=(AQ_BACKEND=headless)
  env -u DISPLAY -u SWAYSOCK "${headless[@]}" XWAYLAND_NO_GLAMOR=1 \
    timeout 600 Hyprland -c "$work/hyprland.lua" >"$work/desktop.log" 2>&1 || true
  finish
  ;;
session)
  "${run[@]}"
  ;;
*)
  echo "usage: $0 x11|sway|hyprland|session" >&2
  exit 2
  ;;
esac
