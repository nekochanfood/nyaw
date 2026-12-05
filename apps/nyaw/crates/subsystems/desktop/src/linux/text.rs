//! 選択した文字の読み取り（primary selection）と、プロセスのウィンドウへの貼り付け（X11。SteamVR のゲームは、
//! Wayland のセッションでも Xwayland のウィンドウを持つ）。

use std::{
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

use arboard::{Clipboard, GetExtLinux, LinuxClipboardKind};
use x11rb::{
    connection::Connection,
    protocol::{
        xproto::{
            AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask, InputFocus,
            KEY_PRESS_EVENT, KEY_RELEASE_EVENT, MapState, Window,
        },
        xtest::ConnectionExt as _,
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

use crate::{Error, Icon, Selection, Source, SourceKind};

/// 前面化を待つ時間。
const FOREGROUND_WAIT: Duration = Duration::from_secs(1);
/// キーを押している時間。ゲームはフレームごとに入力を調べるので、押してすぐ離すと見落とすことがある。
const KEY_HOLD: Duration = Duration::from_millis(50);
const XK_CONTROL_L: u32 = 0xffe3;
const XK_V: u32 = 0x76;

/// 選択している文字。nyaw の中のコンポジタのウィンドウは、そのウィンドウの選択を読み、ホストの画面は画面の選択を
/// 読む。押した所が選択の中かは分からず、ホストの選択はアプリが解除しても残ることがある。
pub(crate) fn selected(source: &Source) -> Selection {
    let text = if source.kind == SourceKind::Window {
        compositor::primary_selection(source.target as u64)
    } else {
        Clipboard::new()
            .ok()
            .and_then(|mut c| c.get().clipboard(LinuxClipboardKind::Primary).text().ok())
    };
    Selection { text, image: None }
}

/// nyaw の中のコンポジタで、ドラッグ中のアプリが指先に出している絵。
pub(crate) fn drag_image() -> Option<Icon> {
    compositor::drag_icon().map(|i| Icon {
        width: i.width,
        height: i.height,
        rgba: i.rgba,
    })
}

/// X11 のクリップボードは、置いたプロセスが貼り付けに応答するので、置いた後も保持する。
static CLIPBOARD: Mutex<Option<Clipboard>> = Mutex::new(None);

/// `text` をクリップボードに置き、プロセス `pid` のウィンドウを前に出して Ctrl+V を送る。ウィンドウが見つからない
/// か前に出せなければ、ほかのアプリに貼り付けないよう、キーは送らない。
pub(crate) fn paste(pid: u32, text: &str) -> Result<(), Error> {
    {
        let mut clipboard = CLIPBOARD.lock().unwrap();
        let error = |e: arboard::Error| Error(format!("clipboard: {e}"));
        if clipboard.is_none() {
            *clipboard = Some(Clipboard::new().map_err(error)?);
        }
        if let Some(clipboard) = clipboard.as_mut() {
            clipboard.set_text(text).map_err(error)?;
        }
    }
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let window =
        window_of(&conn, root, pid)?.ok_or_else(|| Error("the game has no X11 window".into()))?;
    activate(&conn, root, window)?;
    let control = keycode(&conn, XK_CONTROL_L)?;
    let v = keycode(&conn, XK_V)?;
    let key = |kind, code| -> Result<(), Error> {
        conn.xtest_fake_input(kind, code, x11rb::CURRENT_TIME, root, 0, 0, 0)?;
        conn.flush()?;
        Ok(())
    };
    key(KEY_PRESS_EVENT, control)?;
    key(KEY_PRESS_EVENT, v)?;
    thread::sleep(KEY_HOLD);
    key(KEY_RELEASE_EVENT, v)?;
    key(KEY_RELEASE_EVENT, control)?;
    conn.sync()?;
    Ok(())
}

fn atom(conn: &RustConnection, name: &str) -> Result<u32, Error> {
    Ok(conn.intern_atom(false, name.as_bytes())?.reply()?.atom)
}

/// `_NET_WM_PID` が `pid` の、画面に出ているウィンドウのうち、最も大きいもの。ウィンドウマネージャーが一覧
/// （`_NET_CLIENT_LIST`）を出さなければ、ルートの子と孫を調べる。
fn window_of(conn: &RustConnection, root: Window, pid: u32) -> Result<Option<Window>, Error> {
    let list = atom(conn, "_NET_CLIENT_LIST")?;
    let mut windows: Vec<Window> = conn
        .get_property(false, root, list, AtomEnum::WINDOW, 0, u32::MAX)?
        .reply()?
        .value32()
        .map(Iterator::collect)
        .unwrap_or_default();
    if windows.is_empty() {
        for child in conn.query_tree(root)?.reply()?.children {
            windows.push(child);
            if let Ok(tree) = conn.query_tree(child)?.reply() {
                windows.extend(tree.children);
            }
        }
    }
    let wm_pid = atom(conn, "_NET_WM_PID")?;
    let mut best: Option<(u32, Window)> = None;
    for window in windows {
        // 調べる間に閉じたウィンドウは飛ばす。
        let Ok(property) = conn
            .get_property(false, window, wm_pid, AtomEnum::CARDINAL, 0, 1)?
            .reply()
        else {
            continue;
        };
        if property.value32().and_then(|mut v| v.next()) != Some(pid) {
            continue;
        }
        let (Ok(attributes), Ok(geometry)) = (
            conn.get_window_attributes(window)?.reply(),
            conn.get_geometry(window)?.reply(),
        ) else {
            continue;
        };
        let area = u32::from(geometry.width) * u32::from(geometry.height);
        if attributes.map_state == MapState::VIEWABLE && best.is_none_or(|(a, _)| area > a) {
            best = Some((area, window));
        }
    }
    Ok(best.map(|(_, window)| window))
}

/// `window` を前に出してフォーカスする。ウィンドウマネージャーには `_NET_ACTIVE_WINDOW` で頼み、無ければ入力の
/// フォーカスを直接移す。
fn activate(conn: &RustConnection, root: Window, window: Window) -> Result<(), Error> {
    let active = atom(conn, "_NET_ACTIVE_WINDOW")?;
    // data[0] = 2 は、ページャーなど利用者の操作を代わりに行うプログラムからの依頼。
    let message = ClientMessageEvent::new(32, window, active, [2, 0, 0, 0, 0]);
    conn.send_event(
        false,
        root,
        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
        message,
    )?;
    conn.set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME)?;
    conn.flush()?;
    let since = Instant::now();
    loop {
        let focused = conn.get_input_focus()?.reply()?.focus;
        let named = conn
            .get_property(false, root, active, AtomEnum::WINDOW, 0, 1)?
            .reply()?
            .value32()
            .and_then(|mut v| v.next());
        if focused == window || named == Some(window) {
            return Ok(());
        }
        if since.elapsed() > FOREGROUND_WAIT {
            return Err(Error("the game window did not get the focus".into()));
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// `keysym` を出すキー。
fn keycode(conn: &RustConnection, keysym: u32) -> Result<u8, Error> {
    let (min, max) = (conn.setup().min_keycode, conn.setup().max_keycode);
    let mapping = conn.get_keyboard_mapping(min, max - min + 1)?.reply()?;
    mapping
        .keysyms
        .chunks(usize::from(mapping.keysyms_per_keycode).max(1))
        .position(|syms| syms.first() == Some(&keysym))
        .map(|i| min + i as u8)
        .ok_or_else(|| Error(format!("no key for keysym {keysym:#x}")))
}
