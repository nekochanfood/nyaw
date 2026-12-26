#!/bin/sh
# IME のスモークテスト（embedded_ime.rs）を、アプリごとに実行する。
# 使い方: embedded_ime.sh <入力メソッド> <配列> [アプリ...]（既定のアプリは foot）
#   例: `embedded_ime.sh mozc jp foot org.gnome.TextEditor featherpad firefox`
# アプリごとに、IME が学習したデータを消し、fcitx5 をその入力メソッドだけにして再起動してから実行する。
# 結果は /tmp/ime-<入力メソッド>-<アプリ>.log に残す。`PANTHER_SMOKE_SCENARIOS` と `PANTHER_SMOKE_SHOTS` はそのまま渡す。
# エディターで確認するには、ホストの表示サーバー（`DISPLAY` か `WAYLAND_DISPLAY`）が必要。
#
# デスクトップ環境が起動した fcitx5 で確認するときは、デスクトップのセッションを止めるコマンドと始めるコマンドを
# `PANTHER_IME_STOP` と `PANTHER_IME_START` に渡す（例: 自動ログインのディスプレイマネージャーを止めて始める）。セッションを
# 止めてから学習したデータを消し、再起動したセッションの fcitx5 から、表示サーバーと D-Bus の環境変数を引き継ぐ。
set -u
im=$1
layout=$2
shift 2
[ $# -eq 0 ] && set -- foot
here=$(cd "$(dirname "$0")" && pwd)
status=0

reset() {
    rm -rf ~/.config/mozc ~/.mozc ~/.local/share/fcitx5 ~/.local/share/chewing ~/.chewing ~/.cache/fcitx5
    mkdir -p ~/.config/fcitx5
    cat > ~/.config/fcitx5/profile <<EOF
[Groups/0]
Name=Default
Default Layout=$layout
DefaultIM=$im

[Groups/0/Items/0]
Name=keyboard-$layout
Layout=

[Groups/0/Items/1]
Name=$im
Layout=

[GroupOrder]
0=Default
EOF
}

stop_apps() {
    pkill -x foot; pkill -x featherpad; pkill -x gnome-text-edit; pkill -x firefox; pkill -x chromium; pkill -x xterm
}

for app in "$@"; do
    log=/tmp/ime-$im-$app.log
    test="cd '$here' && cargo test -p desktop --test embedded_ime -- --ignored --nocapture > '$log' 2>&1; echo \$? > '$log.status'"
    export LANG=C.UTF-8 PANTHER_SMOKE_IME="$im" PANTHER_SMOKE_APP="$app" XKB_DEFAULT_LAYOUT="$layout" MOZ_DISABLE_AUTO_SAFE_MODE=1
    stop_apps
    if [ -n "${PANTHER_IME_START:-}" ]; then
        sh -c "$PANTHER_IME_STOP"
        while pgrep -x fcitx5 >/dev/null; do sleep 1; done
        pkill -x mozc_server
        reset
        sh -c "$PANTHER_IME_START"
        # セッションの fcitx5 が起動するまで待ち、その環境変数（表示サーバーと D-Bus）を引き継ぐ。
        pid=
        for _ in $(seq 120); do
            pid=$(pgrep -n -x fcitx5) && break
            sleep 1
        done
        session=$(tr '\0' '\n' < "/proc/$pid/environ" |
            grep -E '^(DBUS_SESSION_BUS_ADDRESS|WAYLAND_DISPLAY|DISPLAY|XAUTHORITY|XDG_CURRENT_DESKTOP|XDG_SESSION_TYPE)=' |
            sed "s/^/export /; s/=\(.*\)/='\1'/")
        sleep 10
        # テストの間だけマーカーを置く（`host_ime.sh` は、マーカーのある間だけデスクトップの入力を確認する）。
        touch /tmp/test-ime-running
        (unset WAYLAND_DISPLAY DISPLAY XAUTHORITY; eval "$session"; sh -c "$test")
        rm -f /tmp/test-ime-running
    else
        pkill -x fcitx5; pkill -x mozc_server
        sleep 1
        reset
        dbus-run-session -- sh -c "
            fcitx5 -d --replace >/tmp/fcitx-$im.log 2>&1
            sleep 3
            $test
            pkill -x fcitx5; pkill -x xclip; pkill -x wl-copy
        " 2>/dev/null
    fi
    stop_apps
    grep -E "^(ok|FAIL) " "$log"
    [ "$(cat "$log.status")" = 0 ] || status=1
done
exit $status
