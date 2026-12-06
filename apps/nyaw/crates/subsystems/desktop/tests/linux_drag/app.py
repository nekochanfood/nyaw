# tests/linux_drag.rs の送り手と受け手の GTK アプリ。
# 使い方: python3 app.py source|target <タイトル> <x> <y> <ファイル|ログ>
import sys

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
from gi.repository import Gdk, Gtk

role, title, x, y, path = sys.argv[1:]
window = Gtk.Window(title=title)
window.set_default_size(400, 300)

if role == "source":
    box = Gtk.EventBox()
    box.add(Gtk.Label(label="drag me"))
    window.add(box)
    box.drag_source_set(Gdk.ModifierType.BUTTON1_MASK, [], Gdk.DragAction.COPY)
    box.drag_source_add_uri_targets()
    box.connect("drag-data-get", lambda w, c, data, i, t: data.set_uris(["file://" + path]))
else:

    def put(line):
        with open(path, "a", encoding="utf-8") as log:
            print(line, file=log)

    window.drag_dest_set(Gtk.DestDefaults.ALL, [], Gdk.DragAction.COPY)
    window.drag_dest_add_uri_targets()
    window.connect("drag-data-received", lambda w, c, x, y, data, i, t: put("got " + " ".join(data.get_uris())))
    window.connect("key-press-event", lambda w, event: put("key " + event.string))
    window.connect("map-event", lambda w, event: put("ready"))

# ウィンドウマネージャーの無い X11 では、アプリが指定した位置に出る。sway では設定の規則が位置を決める。
window.move(int(x), int(y))
window.show_all()
Gtk.main()
