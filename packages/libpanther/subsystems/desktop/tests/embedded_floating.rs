//! X11 のアプリが追加で開く、親のあるウィンドウの扱いを、nyaw の中のコンポジタと xwayland-satellite で確かめる。
//! xwayland-satellite が無ければ何もしない。
#![cfg(target_os = "linux")]

use std::{
    thread,
    time::{Duration, Instant},
};

use desktop::Source;
use x11rb::{
    connection::Connection as _,
    protocol::xproto::{
        AtomEnum, ConnectionExt as _, CreateWindowAux, PropMode, Window, WindowClass,
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

fn wait<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "waiting for {what}"
        );
        thread::sleep(Duration::from_millis(50));
    }
}

fn find(title: &str) -> Option<Source> {
    desktop::embedded_windows()
        .into_iter()
        .find(|s| s.name == title)
}

/// `title` の通常の種類のウィンドウを出す。`parent` があれば、親（`WM_TRANSIENT_FOR`）に指定する。
fn open(conn: &RustConnection, screen: usize, title: &str, parent: Option<Window>) -> Window {
    let screen = &conn.setup().roots[screen];
    let window = conn.generate_id().unwrap();
    conn.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT,
        window,
        screen.root,
        0,
        0,
        400,
        300,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new().background_pixel(screen.white_pixel),
    )
    .unwrap();
    let atom = |name: &str| {
        conn.intern_atom(false, name.as_bytes())
            .unwrap()
            .reply()
            .unwrap()
            .atom
    };
    let string = |property: u32, value: &str| {
        conn.change_property8(
            PropMode::REPLACE,
            window,
            property,
            AtomEnum::STRING,
            value.as_bytes(),
        )
        .unwrap();
    };
    string(AtomEnum::WM_NAME.into(), title);
    string(AtomEnum::WM_CLASS.into(), "floating-test\0floating-test\0");
    conn.change_property32(
        PropMode::REPLACE,
        window,
        atom("_NET_WM_WINDOW_TYPE"),
        AtomEnum::ATOM,
        &[atom("_NET_WM_WINDOW_TYPE_NORMAL")],
    )
    .unwrap();
    if let Some(parent) = parent {
        conn.change_property32(
            PropMode::REPLACE,
            window,
            AtomEnum::WM_TRANSIENT_FOR,
            AtomEnum::WINDOW,
            &[parent],
        )
        .unwrap();
    }
    conn.map_window(window).unwrap();
    conn.flush().unwrap();
    window
}

/// 親のある通常の種類のウィンドウは、付属するウィンドウ（[`Source::floating`]）として一覧に載る。本体は付属ではない。
#[test]
fn a_normal_transient_x11_window_is_listed_as_floating() {
    desktop::embedded_display().unwrap();
    let Some(display) = compositor::running_displays().and_then(|(_, x11)| x11) else {
        eprintln!("skip: xwayland-satellite is not available");
        return;
    };
    let (conn, screen) = wait("the X server", || x11rb::connect(Some(&display)).ok());
    // xwayland-satellite がウィンドウマネージャーになる前に出したウィンドウは、扱われないことがある。
    let wm = conn
        .intern_atom(false, b"WM_S0")
        .unwrap()
        .reply()
        .unwrap()
        .atom;
    wait("the window manager", || {
        let owner = conn.get_selection_owner(wm).unwrap().reply().unwrap().owner;
        (owner != x11rb::NONE).then_some(())
    });
    let main = open(&conn, screen, "main", None);
    let source = wait("the main window", || find("main"));
    assert!(!source.floating);
    open(&conn, screen, "tool", Some(main));
    let tool = wait("the floating window", || find("tool"));
    assert!(tool.floating);
    assert!(tool.same_app(&source));
    assert!(tool.belongs_to("floating-test"));
    desktop::shutdown_embedded_apps();
}
