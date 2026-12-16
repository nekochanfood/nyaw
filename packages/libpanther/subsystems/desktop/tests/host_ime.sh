#!/bin/sh
# デスクトップのアプリ（内蔵コンポジタの外）でも、fcitx5 のハングル入力で変換できることを確かめる。embedded_ime.sh と同時に
# 動かし、内蔵コンポジタが同じ fcitx5 につないでいる間もデスクトップの入力が壊れないことを見る。
# 使い方: host_ime.sh <エディターのコマンド（引数を含めてよい）> <止める合図のファイル>
#   合図のファイルができるまで、エディターを開いて打ち、コピーした文字列を比べることを繰り返す。結果は 1 行ずつ出す。
#   embedded_ime.sh がテストを実行している間（目印の /tmp/test-ime-running がある間）だけ確かめ、途中でテストが
#   終わった回は数えない（次のアプリのためにセッションを止めると、デスクトップの入力も止まるため）。
# キーは ydotool（uinput の仮想キーボード）で打つので、ydotoold が動いていること（YDOTOOL_SOCKET）。fcitx5 は
# ハングル（hangul）を入れておき、デスクトップのセッションの環境変数は、そのセッションの fcitx5 から引き継ぐ。
set -u
editor=$1
stop=$2
key() {
    for k in "$@"; do ydotool key "$k" >/dev/null; sleep 0.08; done
}
while [ ! -e "$stop" ]; do
    [ -e /tmp/test-ime-running ] || { sleep 1; continue; }
    pid=$(pgrep -n -x fcitx5) || { sleep 2; continue; }
    # セッションの表示サーバーと D-Bus を使う。
    eval "$(tr '\0' '\n' < "/proc/$pid/environ" |
        grep -E '^(DBUS_SESSION_BUS_ADDRESS|WAYLAND_DISPLAY|DISPLAY|XAUTHORITY)=' |
        sed "s/^/export /; s/=\(.*\)/='\1'/")"
    rm -f /tmp/host-ime.txt
    # GNOME はログインするとアクティビティ画面になり、キーがその検索欄に入るので、閉じておく。
    key 1:1 1:0
    sh -c "$editor" >/dev/null 2>&1 &
    sleep 6
    # 한/영 で入れて「한글」と打ち、切って全選択し、コピーする。
    key 122:1 122:0 34:1 34:0 37:1 37:0 31:1 31:0 19:1 19:0 50:1 50:0 33:1 33:0 122:1 122:0
    key 29:1 30:1 30:0 29:0 29:1 46:1 46:0 29:0
    sleep 1
    got=$(timeout 3 wl-paste -n 2>/dev/null || xclip -o -selection clipboard 2>/dev/null)
    if [ ! -e /tmp/test-ime-running ]; then
        :
    elif [ "$got" = "한글" ]; then
        echo "ok   host $(date +%T)"
    else
        echo "FAIL host $(date +%T): $got"
    fi
    pkill -x "$(basename "${editor%% *}" | cut -c1-15)"
    sleep 2
done
