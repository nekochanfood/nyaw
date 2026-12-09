// nyaw の GNOME Shell のエージェント。契約（../interface.xml。導入時に同じディレクトリへ写す）を
// セッションバスで公開し、Mutter の内部の API との変換だけを行う。判断は nyaw 側で行う。
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import * as Config from 'resource:///org/gnome/shell/misc/config.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

const NAME = 'io.github.nekochanfood.Nyaw.Agent';
const PATH = '/io/github/nekochanfood/Nyaw/Agent';
const VERSION = 1;

// サンドボックス（Flatpak）の中のアプリには応じない。サンドボックスの外の同じ利用者のプロセスは、
// Mutter の RemoteDesktop を許可なしで呼べるので、ここで応じても新たに渡す権限は無い。
function sandboxed(pid) {
    return GLib.file_test(`/proc/${pid}/root/.flatpak-info`, GLib.FileTest.EXISTS);
}

function callerPid(invocation) {
    const [pid] = Gio.DBus.session.call_sync(
        'org.freedesktop.DBus', '/org/freedesktop/DBus', 'org.freedesktop.DBus',
        'GetConnectionUnixProcessID', new GLib.Variant('(s)', [invocation.get_sender()]),
        new GLib.VariantType('(u)'), Gio.DBusCallFlags.NONE, -1, null).deepUnpack();
    return pid;
}

function stackedWindows() {
    // 重なり順（奥から）を手前からに並べ替える。
    const windows = global.get_window_actors()
        .map(actor => actor.meta_window)
        .filter(Boolean);
    return global.display.sort_windows_by_stacking(windows).reverse();
}

// キーが届くウィンドウ。Shell がキーを掴んでいる間（オーバービュー、メニュー）や、Shell の部品がキーの
// フォーカスを持っている間（閉じたオーバービューの検索欄など）は、どのウィンドウにも届かない。
function keyboardFocus() {
    const actor = global.stage.get_key_focus();
    const stage = actor === null || actor === global.stage;
    return Main.modalCount === 0 && stage ? global.display.focus_window : null;
}

class Agent {
    constructor() {
        // 仮想キーボードは先に作っておく。席にキーボードが無い環境（ヘッドレス）では、作った後でアプリが
        // キーボードを掴むので、送る直前に作ると最初のキーが届かない。
        // GNOME 45 の Clutter には Actor.get_context が無い（46 から）。
        const backend = global.stage.get_context?.().get_backend() ?? Clutter.get_default_backend();
        const seat = backend.get_default_seat();
        this._keyboard = seat.create_virtual_device(Clutter.InputDeviceType.KEYBOARD_DEVICE);
        this._pointer = seat.create_virtual_device(Clutter.InputDeviceType.POINTER_DEVICE);
        // 呼び出し元ごとの、押したままのキーとボタン（離す関数）。
        this._held = new Map();
    }

    // 押したままのキーやボタンを覚え、呼び出し元がバスから消えたら（落ちたときも）離す。離さないと、
    // 拡張の仮想デバイスは押したままになり、以後のキー入力すべてに修飾キーが付く。
    _hold(sender, id, down, release) {
        let held = this._held.get(sender);
        if (!held && down) {
            held = {releases: new Map()};
            this._held.set(sender, held);
            held.watch = Gio.bus_watch_name_on_connection(Gio.DBus.session, sender,
                Gio.BusNameWatcherFlags.NONE, null, () => {
                    Gio.bus_unwatch_name(held.watch);
                    this._held.delete(sender);
                    for (const up of held.releases.values())
                        up();
                });
        }
        if (down)
            held.releases.set(id, release);
        else
            held?.releases.delete(id);
    }

    Describe() {
        return [VERSION, `gnome-shell ${Config.PACKAGE_VERSION}`, ['windows', 'activate', 'keys', 'pointer']];
    }

    Windows() {
        const focus = keyboardFocus();
        // 見えているものだけ返す（前面化はほかのワークスペースのウィンドウにもできる）。
        const workspace = global.workspace_manager.get_active_workspace();
        return stackedWindows().filter(w => w.located_on_workspace(workspace)).map(w => {
            const r = w.get_frame_rect();
            return {
                id: new GLib.Variant('s', String(w.get_id())),
                pid: new GLib.Variant('u', Math.max(w.get_pid(), 0)),
                title: new GLib.Variant('s', w.get_title() ?? ''),
                x: new GLib.Variant('i', r.x),
                y: new GLib.Variant('i', r.y),
                width: new GLib.Variant('i', r.width),
                height: new GLib.Variant('i', r.height),
                focused: new GLib.Variant('b', w === focus),
                xwayland: new GLib.Variant('b', w.get_client_type() === Meta.WindowClientType.X11),
                minimized: new GLib.Variant('b', w.minimized),
            };
        });
    }

    Activate(pid) {
        const window = stackedWindows().find(w => w.get_pid() === pid && !w.is_skip_taskbar() &&
            [Meta.WindowType.NORMAL, Meta.WindowType.DIALOG, Meta.WindowType.MODAL_DIALOG]
                .includes(w.get_window_type()));
        if (!window)
            return false;
        // オーバービュー（起動直後に出る）が閉じるまでは、Shell がキーを掴んでいる。閉じてから前面にする。
        // 閉じた後も検索欄がキーのフォーカスを持ち続けるので、外す。呼び出し側は、移るまで呼び直す。
        const focus = () => {
            Main.activateWindow(window);
            if (Main.modalCount === 0)
                global.stage.set_key_focus(null);
        };
        if (Main.overview.visible) {
            if (this._overviewHidden)
                Main.overview.disconnect(this._overviewHidden);
            this._overviewHidden = Main.overview.connect('hidden', () => {
                Main.overview.disconnect(this._overviewHidden);
                this._overviewHidden = 0;
                focus();
            });
            Main.overview.hide();
            return false;
        }
        focus();
        return keyboardFocus() === window;
    }

    Key(keysym, down, sender) {
        const key = state => this._keyboard?.notify_keyval(GLib.get_monotonic_time(), keysym, state);
        key(down ? Clutter.KeyState.PRESSED : Clutter.KeyState.RELEASED);
        this._hold(sender, `key ${keysym}`, down, () => key(Clutter.KeyState.RELEASED));
    }

    Pointer(x, y) {
        this._pointer.notify_absolute_motion(GLib.get_monotonic_time(), x, y);
    }

    Button(button, down, sender) {
        const press = state => this._pointer?.notify_button(GLib.get_monotonic_time(), button, state);
        press(down ? Clutter.ButtonState.PRESSED : Clutter.ButtonState.RELEASED);
        this._hold(sender, `button ${button}`, down, () => press(Clutter.ButtonState.RELEASED));
    }

    destroy() {
        // 無効にした後で、待っていた前面化が起きないようにする。
        if (this._overviewHidden)
            Main.overview.disconnect(this._overviewHidden);
        this._overviewHidden = 0;
        for (const held of this._held.values())
            Gio.bus_unwatch_name(held.watch);
        this._held.clear();
        this._keyboard?.run_dispose();
        this._pointer?.run_dispose();
        this._keyboard = this._pointer = null;
    }
}

// 呼び出し元を確かめてから、同期のメソッドを呼ぶ。
function guarded(agent, name) {
    return (params, invocation) => {
        try {
            if (sandboxed(callerPid(invocation))) {
                invocation.return_dbus_error('org.freedesktop.DBus.Error.AccessDenied',
                    'sandboxed callers are not served');
                return;
            }
            // 呼び出し元の名前は、押したままのキーを離すため（Key、Button）に渡す。
            const result = agent[name](...params, invocation.get_sender());
            invocation.return_value(result === undefined ? null : wrap(name, result));
        } catch (e) {
            invocation.return_dbus_error('org.freedesktop.DBus.Error.Failed', String(e));
        }
    };
}

let info = null;

function wrap(name, result) {
    const method = info.lookup_method(name);
    const signature = `(${method.out_args.map(a => a.signature).join('')})`;
    return new GLib.Variant(signature, method.out_args.length === 1 ? [result] : result);
}

export default class NyawAgent extends Extension {
    enable() {
        const [, xml] = GLib.file_get_contents(GLib.build_filenamev([this.path, 'interface.xml']));
        info = Gio.DBusNodeInfo.new_for_xml(new TextDecoder().decode(xml)).interfaces[0];
        this._agent = new Agent();
        const methods = Object.fromEntries(info.methods.map(m => [`${m.name}Async`, guarded(this._agent, m.name)]));
        this._object = Gio.DBusExportedObject.wrapJSObject(info, methods);
        this._object.export(Gio.DBus.session, PATH);
        this._name = Gio.bus_own_name_on_connection(Gio.DBus.session, NAME,
            Gio.BusNameOwnerFlags.NONE, null, null);
    }

    disable() {
        Gio.bus_unown_name(this._name);
        this._object.unexport();
        this._agent.destroy();
        this._object = this._agent = null;
    }
}
