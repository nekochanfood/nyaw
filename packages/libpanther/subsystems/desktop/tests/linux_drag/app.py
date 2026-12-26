# tests/linux_drag.rs の送り手と受け手の GTK アプリ。
# 使い方: python3 app.py source|link|image|target <タイトル> <x> <y> <ファイル|ログ>
# link は、ブラウザーのリンクのドラッグと同じ形式（リンク先と、画像のアドレスを持つ HTML）を渡す。
# `image` は、ブラウザーの画像のドラッグのように、ファイルの無い PNG の内容だけを渡す。渡す内容をファイルにも書く。
import os
import sys

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
gi.require_version("GdkPixbuf", "2.0")
from gi.repository import Gdk, GdkPixbuf, Gtk

role, title, x, y, path = sys.argv[1:]
window = Gtk.Window(title=title)
window.set_default_size(400, 300)

LINK = "http://example.test/link"
LINK_DATA = {
    "text/x-moz-url": LINK,
    "text/html": '<a href="%s"><img src="http://example.test/pic.png"></a>' % LINK,
    "text/plain": LINK,
}

if role == "link":
    box = Gtk.EventBox()
    box.add(Gtk.Label(label="drag me"))
    window.add(box)
    targets = [Gtk.TargetEntry.new(mime, 0, 0) for mime in LINK_DATA]
    box.drag_source_set(Gdk.ModifierType.BUTTON1_MASK, targets, Gdk.DragAction.COPY)
    box.connect(
        "drag-data-get",
        lambda w, c, data, i, t: data.set(data.get_target(), 8, LINK_DATA[data.get_target().name()].encode()),
    )
elif role == "image":
    pixbuf = GdkPixbuf.Pixbuf.new(GdkPixbuf.Colorspace.RGB, False, 8, 4, 4)
    pixbuf.fill(0x3366CCFF)
    _, png = pixbuf.save_to_bufferv("png", [], [])
    with open(path, "wb") as f:
        f.write(png)
    box = Gtk.EventBox()
    box.add(Gtk.Label(label="drag me"))
    window.add(box)
    box.drag_source_set(Gdk.ModifierType.BUTTON1_MASK, [Gtk.TargetEntry.new("image/png", 0, 0)], Gdk.DragAction.COPY)
    box.connect("drag-data-get", lambda w, c, data, i, t: data.set(data.get_target(), 8, png))
elif role == "source":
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

    # 貼り付けの受け手（ゲームの入力欄）。内容が変わるたびに、全文を記録する。
    # Entry がウィンドウいっぱいに広がると、URI のドロップを Entry が奪ってしまうので、上部だけに置く。
    entry = Gtk.Entry()
    entry.connect("changed", lambda e: put("text " + e.get_text()))
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
    box.pack_start(entry, False, False, 0)
    box.pack_start(Gtk.Label(label="drop here"), True, True, 0)
    window.add(box)
    window.drag_dest_set(Gtk.DestDefaults.ALL, [], Gdk.DragAction.COPY)
    window.drag_dest_add_uri_targets()
    window.connect("drag-data-received", lambda w, c, x, y, data, i, t: put("got " + " ".join(data.get_uris())))
    window.connect("key-press-event", lambda w, event: put("key " + event.string))
    window.connect("map-event", lambda w, event: put("ready"))
    # `PANTHER_FOCUS_SELF` があれば、表示したときに自分へフォーカスを移す（ウィンドウマネージャーの無い X サーバーでは、
    # ユーザーがフォーカスを移す手段が無い）。
    if os.environ.get("PANTHER_FOCUS_SELF"):
        window.connect("map-event", lambda w, event: w.get_window().focus(Gdk.CURRENT_TIME))

# ウィンドウマネージャーの無い X11 では、アプリが指定した位置に出る。sway では設定の規則が位置を決める。
window.move(int(x), int(y))
window.show_all()
Gtk.main()
