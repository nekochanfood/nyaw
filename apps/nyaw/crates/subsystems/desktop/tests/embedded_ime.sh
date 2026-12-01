#!/bin/sh
# IME のスモークテスト（embedded_ime.rs）を、アプリごとに実行する。
# 使い方: embedded_ime.sh <入力メソッド> <配列> [アプリ...]（既定のアプリは foot）
#   例: embedded_ime.sh mozc jp foot org.gnome.TextEditor featherpad firefox
# アプリごとに、IME が学習したデータを消し、fcitx5 をその入力メソッドだけにして D-Bus のセッションごと始め直す。
# 結果は /tmp/ime-<入力メソッド>-<アプリ>.log に残す。NYAW_SMOKE_SCENARIOS と NYAW_SMOKE_SHOTS はそのまま渡す。
# エディターで確かめるには、ホストの表示サーバー（DISPLAY か WAYLAND_DISPLAY）が要る。
set -u
im=$1
layout=$2
shift 2
[ $# -eq 0 ] && set -- foot
here=$(cd "$(dirname "$0")" && pwd)
status=0
for app in "$@"; do
    pkill -x fcitx5; pkill -x mozc_server; pkill -x foot; pkill -x featherpad; pkill -x gnome-text-edit; pkill -x firefox; pkill -x chromium; pkill -x xterm
    sleep 1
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
    log=/tmp/ime-$im-$app.log
    LANG=C.UTF-8 NYAW_SMOKE_IME=$im NYAW_SMOKE_APP=$app XKB_DEFAULT_LAYOUT=$layout MOZ_DISABLE_AUTO_SAFE_MODE=1 \
        dbus-run-session -- sh -c "
            fcitx5 -d --replace >/tmp/fcitx-$im.log 2>&1
            sleep 3
            cd '$here' && cargo test -p desktop --test embedded_ime -- --ignored --nocapture > '$log' 2>&1
            echo \$? > '$log.status'
            pkill -x fcitx5; pkill -x xclip; pkill -x wl-copy
        " 2>/dev/null
    grep -E "^(ok|FAIL) " "$log"
    [ "$(cat "$log.status")" = 0 ] || status=1
done
exit $status
