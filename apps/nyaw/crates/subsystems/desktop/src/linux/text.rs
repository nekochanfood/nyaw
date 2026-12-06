//! 選択した文字の読み取り（primary selection）と、プロセスのウィンドウへの文字の入力（X11。SteamVR のゲームは、
//! Wayland のセッションでも Xwayland のウィンドウを持つ）。

use std::{
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

use arboard::{Clipboard, GetExtLinux, LinuxClipboardKind};
use os::keyboard::Output;
use x11rb::{
    connection::Connection,
    protocol::xproto::{
        AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask, InputFocus, MapState, Window,
    },
    rust_connection::RustConnection,
};

use super::keyboard::X11;
use crate::{Error, Icon, Selection, Source, SourceKind};

/// 前面化を待つ時間。
const FOREGROUND_WAIT: Duration = Duration::from_secs(1);
/// 次の文字を入力するまで待つ時間。
// ponytail: 配列に無い文字は空きのキーコードに割り当てて送り、尽きたら使い回す。アプリが配列を読む前に使い回さない
// よう間隔を空ける。文字化けするなら延ばす。CapsLock が入っていると、英字の大小が逆になる。
const CHAR_WAIT: Duration = Duration::from_millis(5);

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
    Selection {
        text,
        ..Selection::default()
    }
}

/// nyaw の中のコンポジタで、ドラッグ中のアプリが指先に出している絵。
pub(crate) fn drag_image() -> Option<Icon> {
    compositor::drag_icon().map(|i| Icon {
        width: i.width,
        height: i.height,
        rgba: i.rgba,
    })
}

/// XTest の送信先。文字を割り当てたキーはアプリが後から読むので、入力した後も割り当てを残す。
static KEYBOARD: Mutex<Option<X11>> = Mutex::new(None);

/// プロセス `pid` のウィンドウを前に出して、`text` を入力する。ウィンドウが見つからないか前に出せない、または途中で
/// フォーカスが移ったら、ほかのアプリに入力しないようにやめる。
pub(crate) fn type_text(pid: u32, text: &str) -> Result<(), Error> {
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let window =
        window_of(&conn, root, pid)?.ok_or_else(|| Error("the game has no X11 window".into()))?;
    activate(&conn, root, window)?;
    let mut keyboard = KEYBOARD.lock().unwrap();
    if keyboard.is_none() {
        *keyboard = Some(X11::new().map_err(Error)?);
    }
    let Some(keyboard) = keyboard.as_mut() else {
        return Ok(());
    };
    for c in text.chars() {
        if !focused(&conn, root, window)? {
            return Err(Error("the game window lost the focus".into()));
        }
        keyboard
            .send(Output::Text(c.into()))
            .map_err(|e| Error(format!("XTest: {e}")))?;
        thread::sleep(CHAR_WAIT);
    }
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
    while !focused(conn, root, window)? {
        if since.elapsed() > FOREGROUND_WAIT {
            return Err(Error("the game window did not get the focus".into()));
        }
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

/// `window` が入力を受ける状態か。
fn focused(conn: &RustConnection, root: Window, window: Window) -> Result<bool, Error> {
    let active = atom(conn, "_NET_ACTIVE_WINDOW")?;
    let focus = conn.get_input_focus()?.reply()?.focus;
    let named = conn
        .get_property(false, root, active, AtomEnum::WINDOW, 0, 1)?
        .reply()?
        .value32()
        .and_then(|mut v| v.next());
    Ok(focus == window || named == Some(window))
}
