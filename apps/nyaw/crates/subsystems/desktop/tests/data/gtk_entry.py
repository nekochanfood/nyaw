"""文字入力欄だけの GTK のアプリ（`embedded_windows.rs` の検証用）。引数は GTK の版（3 か 4）。"""
import sys

import gi

version = sys.argv[1]
gi.require_version("Gtk", f"{version}.0")
from gi.repository import Gtk  # noqa: E402

if version == "4":
    app = Gtk.Application(application_id="org.nyaw.GtkEntryTest")

    def activate(app):
        window = Gtk.ApplicationWindow(application=app, title="GTK entry")
        entry = Gtk.Entry()
        window.set_child(entry)
        window.present()
        entry.grab_focus()

    app.connect("activate", activate)
    app.run([])
else:
    Gtk.init()
    window = Gtk.Window(title="GTK entry")
    window.connect("destroy", Gtk.main_quit)
    entry = Gtk.Entry()
    window.add(entry)
    window.show_all()
    entry.grab_focus()
    Gtk.main()
