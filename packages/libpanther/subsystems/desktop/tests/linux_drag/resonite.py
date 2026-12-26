# Resonite を模した受け手。tests/vr_games.rs が使う。
# 使い方: python3 resonite.py <タイトル> <ログ>
#
# Resonite は、ウィンドウに落としたファイルを取り込む。Proton では、X11 の XDND のドロップが Windows の
# ファイルのドロップ（`WM_DROPFILES`）になり、ゲームはファイルのパスだけを受け取って内容を読む。
# そのため、受け取るのはファイルの一覧（text/uri-list）だけにして、ローカルのファイルでなければ取り込まない。
# ゲームはツールキットの部品を持たないので、ウィンドウ全体をドロップ先にする。
# 取り込んだファイルごとに「import <名前> <大きさ> <SHA-256>」を、取り込めなかったものは「skip <URI>」を記録する。
import hashlib
import os
import sys

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
from gi.repository import Gdk, GLib, Gtk

title, path = sys.argv[1:]


def put(line):
    with open(path, "a", encoding="utf-8") as log:
        print(line, file=log)


def dropped(_widget, _context, _x, _y, data, _info, _time):
    for uri in data.get_uris():
        try:
            file = GLib.filename_from_uri(uri)[0]
            with open(file, "rb") as f:
                content = f.read()
        except (GLib.Error, OSError):
            put("skip " + uri)
            continue
        put("import %s %d %s" % (os.path.basename(file), len(content), hashlib.sha256(content).hexdigest()))


window = Gtk.Window(title=title)
window.set_default_size(400, 300)
window.add(Gtk.DrawingArea())
window.drag_dest_set(Gtk.DestDefaults.ALL, [], Gdk.DragAction.COPY)
window.drag_dest_add_uri_targets()
window.connect("drag-data-received", dropped)
window.connect("map-event", lambda *_: put("ready"))
window.connect("destroy", Gtk.main_quit)
window.show_all()
Gtk.main()
