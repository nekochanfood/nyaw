# VRChat（Unity の uGUI の Input Field）を模した受け手。tests/vr_games.rs が使う。
# 使い方: python3 vrchat.py <タイトル> <ログ>
#
# Unity のゲームは、ツールキットの入力欄を持たず、自分で描いた入力欄に、毎フレーム読んだキーの状態で入力する。
# そのため、次の点を本物に合わせる。
# - 入力欄（Input Field）は選択済み（アクティブ）で、文字は貼り付け（Ctrl+V）で入る。貼り付ける文字は、
#   Unity の systemCopyBuffer と同じくクリップボードから読む。
# - キーは 30 fps のフレームごとに、その時点で押されているかで読む。フレームの間に押して離したキーは、
#   ゲームからは見えない（VRChat に押してすぐ離した Ctrl+V が届かなかったのと同じ）。
# - VRChat のチャットボックスと同じく、144 文字までしか入らない。
# 入力欄の全文が変わるたびに「text <全文>」を記録する。
import sys

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
from gi.repository import Gdk, GLib, Gtk

title, path = sys.argv[1:]
FRAME_MS = 33
LIMIT = 144
CONTROL = {Gdk.KEY_Control_L, Gdk.KEY_Control_R}


def put(line):
    with open(path, "a", encoding="utf-8") as log:
        print(line, file=log)


held = set()  # OS から届いた、今押されているキー
previous = set()  # 前のフレームで押されていたキー
field = ""

window = Gtk.Window(title=title)
window.set_default_size(400, 300)
window.add(Gtk.DrawingArea())


def press(_, event):
    held.add(Gdk.keyval_to_lower(event.keyval))
    return True


def release(_, event):
    held.discard(Gdk.keyval_to_lower(event.keyval))
    return True


def pasted(_, text):
    global field
    if text is None:
        return
    field = (field + text)[:LIMIT]
    put("text " + field)


def frame():
    global previous
    now = set(held)
    # GetKeyDown(V) と GetKey(Control) を、同じフレームの状態で見る。
    if Gdk.KEY_v in now and Gdk.KEY_v not in previous and now & CONTROL:
        Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD).request_text(pasted)
    previous = now
    return True


window.connect("key-press-event", press)
window.connect("key-release-event", release)
# フォーカスを失うと、ゲームはキーを受け取れない（押したままのキーも離したことになる）。
window.connect("focus-out-event", lambda *_: held.clear())
window.connect("map-event", lambda *_: put("ready"))
window.connect("destroy", Gtk.main_quit)
GLib.timeout_add(FRAME_MS, frame)
window.show_all()
Gtk.main()
