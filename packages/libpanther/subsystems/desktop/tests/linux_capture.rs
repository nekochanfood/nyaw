//! Linux の実機の取り込みと入力注入（表示サーバーが要る。`cargo test -p desktop --test linux_capture -- --ignored --test-threads=1`）。
//! X11 は rootful の Xwayland を別に起動して検証する（デスクトップに小さなウィンドウが一時的に開く）。
//! `PANTHER_X11_SERVER=xvfb` を付けると、Xwayland の代わりに Xvfb を使い、デスクトップを要らなくする。
//! portal は確認画面で画面の共有を許可する操作が要る（復元のトークンが保存されていれば出ない）。
#![cfg(target_os = "linux")]

use std::{
    process::{Child, Command},
    sync::Arc,
    time::{Duration, Instant},
};

use desktop::{Frame, Pixels, SourceKind, Sources, Status, Stream, Touch, TouchPhase};
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xproto::{
            AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, CreateGCAux, CreateWindowAux,
            EventMask, InputFocus, PropMode, Rectangle, WindowClass,
        },
    },
    wrapper::ConnectionExt as _,
};

fn until<T>(what: &str, timeout: Duration, mut f: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn sources() -> Vec<desktop::Source> {
    let pending = Sources::refresh().unwrap();
    until("sources", Duration::from_secs(10), || pending.poll()).unwrap()
}

fn frame(stream: &Stream, timeout: Duration) -> Arc<Frame> {
    until("a frame", timeout, || {
        let update = stream.poll()?;
        if let Status::Failed(e) = &update.status {
            panic!("capture failed: {e}");
        }
        update.frame
    })
}

/// RGBA のピクセル（取り込めた画像は `ExternalImage` の共有メモリーから読む）。
fn pixel(frame: &Frame, x: u32, y: u32) -> [u8; 4] {
    if let Pixels::External(image) = &frame.pixels {
        let (bytes, stride) = image.host_bytes().expect("shared memory image");
        let i = y as usize * stride + x as usize * 4;
        let p = &bytes[i..i + 4];
        let [r, g, b] = if image.format().bgr() {
            [p[2], p[1], p[0]]
        } else {
            [p[0], p[1], p[2]]
        };
        return [r, g, b, if image.format().opaque() { 255 } else { p[3] }];
    }
    let i = ((y * frame.width + x) * 4) as usize;
    frame.rgba().unwrap()[i..i + 4].try_into().unwrap()
}

/// 検証用の X サーバー。既定ではデスクトップに小さなウィンドウを開く rootful の Xwayland で、
/// `PANTHER_X11_SERVER=xvfb` なら表示を持たない Xvfb（CI 用）。
struct Server(Child);
impl Server {
    fn start(display: &str) -> Self {
        let xvfb = std::env::var("PANTHER_X11_SERVER").is_ok_and(|v| v == "xvfb");
        let mut command = if xvfb {
            let mut c = Command::new("Xvfb");
            c.args([
                display,
                "-screen",
                "0",
                "320x240x24",
                "-noreset",
                "-nolisten",
                "tcp",
            ]);
            c
        } else {
            let mut c = Command::new("Xwayland");
            c.args([display, "-geometry", "320x240", "-noreset"]);
            c
        };
        Self(command.spawn().expect("X server (Xwayland or Xvfb)"))
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// X11: 画面を XSHM でキャプチャーし（RGBA と、ランタイムへ渡す共有メモリーの両方）、XTest のクリックがウィンドウへ届く。
#[test]
#[ignore = "starts a rootful Xwayland on the desktop"]
fn x11_captures_the_screen_and_clicks_through_xtest() {
    let display = ":57";
    let _server = Server::start(display);
    let (conn, screen) = until("the X server", Duration::from_secs(10), || {
        x11rb::connect(Some(display)).ok()
    });
    // SAFETY: このテストは単独で実行する（--test-threads=1）。
    unsafe {
        std::env::set_var("DISPLAY", display);
        std::env::set_var("APP_CAPTURE", "x11");
    }
    let root = conn.setup().roots[screen].root;
    let window = conn.generate_id().unwrap();
    conn.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT,
        window,
        root,
        40,
        30,
        100,
        80,
        0,
        WindowClass::INPUT_OUTPUT,
        x11rb::COPY_FROM_PARENT,
        &CreateWindowAux::new()
            .background_pixel(0x3366cc)
            .override_redirect(1)
            .event_mask(EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE),
    )
    .unwrap();
    conn.map_window(window).unwrap();
    conn.flush().unwrap();

    let screens = sources();
    assert_eq!(screens.len(), 1, "{screens:?}");
    assert_eq!(screens[0].kind, SourceKind::Screen);
    for import in [
        None,
        Some(pixels::ImportFormats {
            host_alignment: Some(4096),
            ..Default::default()
        }),
    ] {
        let lent = import.is_some();
        let stream = Stream::start_with(screens[0].clone(), 60, import).unwrap();
        let shot = until("the window on screen", Duration::from_secs(5), || {
            let f = frame(&stream, Duration::from_secs(5));
            (pixel(&f, 90, 70) == [0x33, 0x66, 0xcc, 255]).then_some(f)
        });
        assert_eq!((shot.width, shot.height), (320, 240));
        assert_eq!(shot.rgba().is_none(), lent);
        drop(shot);

        // ウィンドウの中央（90, 70）をクリックする。
        let at = |phase| Touch {
            id: 0,
            phase,
            x: 90.0 / 319.0,
            y: 70.0 / 239.0,
        };
        stream.touch(at(TouchPhase::Down)).unwrap();
        stream.touch(at(TouchPhase::Up)).unwrap();
        let press = until("a click", Duration::from_secs(5), || {
            match conn.poll_for_event().unwrap()? {
                Event::ButtonPress(e) => Some(e),
                _ => None,
            }
        });
        assert_eq!((press.detail, press.event_x, press.event_y), (1, 50, 40));
    }

    // ポインターの位置: XTest で動かしたピクセルに X サーバーのポインターがあり、キャプチャーもその位置を通知する。
    let stream = Stream::start(screens[0].clone()).unwrap();
    frame(&stream, Duration::from_secs(5));
    for (x, y) in [(0.25, 0.75), (0.0, 0.0), (1.0, 1.0), (0.5, 0.5)] {
        stream
            .touch(Touch {
                id: 0,
                phase: TouchPhase::Move,
                x,
                y,
            })
            .unwrap();
        let want = ((319.0 * x).round() as i16, (239.0 * y).round() as i16);
        until("the X pointer", Duration::from_secs(5), || {
            let p = conn.query_pointer(root).unwrap().reply().unwrap();
            ((p.root_x, p.root_y) == want).then_some(())
        });
        let reported = until("the reported pointer", Duration::from_secs(5), || {
            stream.pointer().filter(|p| {
                (p.0 * 319.0).round() as i16 == want.0 && (p.1 * 239.0).round() as i16 == want.1
            })
        });
        assert!((reported.0 - x).abs() < 0.01 && (reported.1 - y).abs() < 0.01);
    }

    // カーソルの画像: 左半分が赤く右半分が透明な16×16（ホットスポット `(3, 5)`）をウィンドウに設定し、ポインターを
    // ウィンドウに入れると、その画像とホットスポットが XFixes から読める。
    let (source, mask) = (conn.generate_id().unwrap(), conn.generate_id().unwrap());
    conn.create_pixmap(1, source, root, 16, 16).unwrap();
    conn.create_pixmap(1, mask, root, 16, 16).unwrap();
    let fill = |pixmap, value, width| {
        let gc = conn.generate_id().unwrap();
        conn.create_gc(gc, pixmap, &CreateGCAux::new().foreground(value))
            .unwrap();
        conn.poly_fill_rectangle(
            pixmap,
            gc,
            &[Rectangle {
                x: 0,
                y: 0,
                width,
                height: 16,
            }],
        )
        .unwrap();
        conn.free_gc(gc).unwrap();
    };
    fill(source, 1, 16);
    fill(mask, 0, 16);
    fill(mask, 1, 8);
    let cursor = conn.generate_id().unwrap();
    conn.create_cursor(cursor, source, mask, 65535, 0, 0, 0, 0, 0, 3, 5)
        .unwrap();
    conn.change_window_attributes(window, &ChangeWindowAttributesAux::new().cursor(cursor))
        .unwrap();
    conn.flush().unwrap();
    let outside = until("the root cursor", Duration::from_secs(5), || {
        stream.cursor()
    });
    stream
        .touch(Touch {
            id: 0,
            phase: TouchPhase::Move,
            x: 90.0 / 319.0,
            y: 70.0 / 239.0,
        })
        .unwrap();
    let shown = until("the window's cursor", Duration::from_secs(5), || {
        stream.cursor().filter(|c| !Arc::ptr_eq(c, &outside))
    });
    assert_eq!((shown.image.width, shown.image.height), (16, 16));
    assert_eq!(shown.hotspot, (3, 5));
    let px = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * 16 + x) * 4;
        shown.image.rgba[i..i + 4].try_into().unwrap()
    };
    assert_eq!(px(2, 9), [255, 0, 0, 255]);
    assert_eq!(px(12, 9), [0, 0, 0, 0]);
}

/// portal: 確認画面で選んだ画面を PipeWire で受け取り、RemoteDesktop でポインターを動かす。
#[test]
#[ignore = "needs a Wayland session with xdg-desktop-portal, and may ask for permission"]
fn portal_streams_a_screen() {
    // SAFETY: このテストは単独で実行する（--test-threads=1）。
    unsafe { std::env::set_var("APP_CAPTURE", "portal") };
    let screens = sources();
    assert!(!screens.is_empty());
    for import in [
        None,
        Some(pixels::ImportFormats {
            host_alignment: Some(4096),
            ..Default::default()
        }),
    ] {
        let lent = import.is_some();
        let stream = Stream::start_with(screens[0].clone(), 60, import).unwrap();
        let first = frame(&stream, Duration::from_secs(120));
        eprintln!(
            "{}: {}x{} external={}",
            screens[0].name,
            first.width,
            first.height,
            first.rgba().is_none()
        );
        assert!(first.width > 0 && first.height > 0);
        if !lent {
            let len = (first.width * first.height * 4) as usize;
            assert_eq!(first.rgba().unwrap().len(), len);
        }
        stream
            .touch(Touch {
                id: 0,
                phase: TouchPhase::Move,
                x: 0.5,
                y: 0.5,
            })
            .unwrap();
    }

    // ポインターの位置: RemoteDesktop で動かした位置を、表示サーバーがカーソルのメタデータで通知する。
    let stream = Stream::start(screens[0].clone()).unwrap();
    let shot = frame(&stream, Duration::from_secs(10));
    let (w, h) = (shot.width as f32, shot.height as f32);
    for (x, y) in [(0.25, 0.5), (0.75, 0.25), (0.5, 0.5)] {
        stream
            .touch(Touch {
                id: 0,
                phase: TouchPhase::Move,
                x,
                y,
            })
            .unwrap();
        // 送ったピクセルと同じピクセルに置かれる。
        let want = (((w - 1.0) * x).round(), ((h - 1.0) * y).round());
        let reported = until("the reported pointer", Duration::from_secs(5), || {
            stream
                .pointer()
                .filter(|p| ((p.0 * (w - 1.0)).round(), (p.1 * (h - 1.0)).round()) == want)
        });
        eprintln!("pointer at {x}, {y}: reported {reported:?}");
    }
    // カーソルの画像: 映像に焼き込まれず、画像とホットスポットが届く。
    let cursor = until("the cursor", Duration::from_secs(5), || stream.cursor());
    let (cw, ch) = (cursor.image.width, cursor.image.height);
    eprintln!("cursor: {cw}x{ch}, hotspot {:?}", cursor.hotspot);
    assert!((8..=256).contains(&cw) && (8..=256).contains(&ch));
    assert!(cursor.hotspot.0 < cw && cursor.hotspot.1 < ch);
    let alpha: Vec<u8> = cursor
        .image
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| p[3])
        .collect();
    assert!(
        alpha.contains(&255) && alpha.contains(&0),
        "an opaque arrow on a clear background"
    );
}

/// 届いたキーの押下を、今の配列で文字（keysym）に戻す。Shift の押下中は2段目を読む。
fn typed(conn: &impl Connection, events: &[Event]) -> Vec<u32> {
    let setup = conn.setup();
    let (min, max) = (setup.min_keycode, setup.max_keycode);
    let map = conn
        .get_keyboard_mapping(min, max - min + 1)
        .unwrap()
        .reply()
        .unwrap();
    let per = map.keysyms_per_keycode as usize;
    let syms = |k: u8| &map.keysyms[(k - min) as usize * per..][..per];
    let mut shift = false;
    let mut out = Vec::new();
    for event in events {
        match event {
            Event::KeyPress(e) if [0xffe1, 0xffe2].contains(&syms(e.detail)[0]) => shift = true,
            Event::KeyRelease(e) if [0xffe1, 0xffe2].contains(&syms(e.detail)[0]) => shift = false,
            Event::KeyPress(e) => {
                let s = syms(e.detail);
                out.push(if shift && s[1] != 0 { s[1] } else { s[0] });
            }
            _ => {}
        }
    }
    out
}

/// X11: OS キーボードは XTest でフォーカス中のウィンドウへ、キー（修飾キー付き）と、配列に無い文字を含む文字列を送る。
#[test]
#[ignore = "starts a rootful Xwayland on the desktop"]
fn x11_types_keys_and_text_into_the_focused_window() {
    use os::keyboard::{Output, chord};
    let display = ":58";
    let _server = Server::start(display);
    let (conn, screen) = until("the X server", Duration::from_secs(10), || {
        x11rb::connect(Some(display)).ok()
    });
    // SAFETY: このテストは単独で実行する（--test-threads=1）。
    unsafe {
        std::env::set_var("DISPLAY", display);
        std::env::set_var("APP_CAPTURE", "x11");
    }
    let root = conn.setup().roots[screen].root;
    let window = conn.generate_id().unwrap();
    conn.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT,
        window,
        root,
        0,
        0,
        320,
        240,
        0,
        WindowClass::INPUT_OUTPUT,
        x11rb::COPY_FROM_PARENT,
        &CreateWindowAux::new()
            .override_redirect(1)
            .event_mask(EventMask::KEY_PRESS | EventMask::KEY_RELEASE),
    )
    .unwrap();
    conn.map_window(window).unwrap();
    conn.get_input_focus().unwrap().reply().unwrap();
    conn.set_input_focus(InputFocus::POINTER_ROOT, window, x11rb::CURRENT_TIME)
        .unwrap();
    conn.get_input_focus().unwrap().reply().unwrap();

    let keyboard = desktop::os_keyboard();
    let settings = until("the focused window", Duration::from_secs(5), || {
        let s = keyboard.settings();
        (s.foreground == u64::from(window)).then_some(s)
    });
    assert!(settings.error.is_none(), "{:?}", settings.error);
    // キーの押下・解放だけを数える（Xwayland は起動直後に配列の変更を通知する）。
    let events = |n: usize| {
        let mut got = Vec::new();
        until("the keys", Duration::from_secs(5), || {
            while let Some(e) = conn.poll_for_event().unwrap() {
                if matches!(e, Event::KeyPress(_) | Event::KeyRelease(_)) {
                    got.push(e);
                }
            }
            (got.len() >= n).then_some(())
        });
        got
    };

    // Shift + A（evdev 42と30）
    keyboard
        .send(settings.foreground, Output::Keys(chord(&[42], 30)))
        .unwrap();
    let got = events(4);
    assert_eq!(typed(&conn, &got), [u32::from(b'A')]);

    // 配列にある文字（H は Shift 付き）と、無い文字（é、語）。
    keyboard
        .send(settings.foreground, Output::Text("Hé語".into()))
        .unwrap();
    let got = events(8);
    assert_eq!(typed(&conn, &got), [u32::from(b'H'), 0xe9, 0x0100_8a9e]);
    assert!(keyboard.settings().error.is_none());
}

/// X11: ゲームへの入力は、指定したプロセスのウィンドウにフォーカスして、クリップボードを借りて貼り付ける。改行は空白にする。
#[test]
#[ignore = "starts a rootful Xwayland on the desktop"]
fn x11_types_into_the_window_of_a_process() {
    let display = ":59";
    let _server = Server::start(display);
    let (conn, screen) = until("the X server", Duration::from_secs(10), || {
        x11rb::connect(Some(display)).ok()
    });
    // SAFETY: このテストは単独で実行する（--test-threads=1）。
    unsafe {
        std::env::set_var("DISPLAY", display);
        std::env::set_var("APP_CAPTURE", "x11");
    }
    let root = conn.setup().roots[screen].root;
    let window = conn.generate_id().unwrap();
    conn.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT,
        window,
        root,
        0,
        0,
        100,
        80,
        0,
        WindowClass::INPUT_OUTPUT,
        x11rb::COPY_FROM_PARENT,
        &CreateWindowAux::new()
            .event_mask(EventMask::KEY_PRESS | EventMask::KEY_RELEASE | EventMask::BUTTON_RELEASE),
    )
    .unwrap();
    let pid = conn
        .intern_atom(false, b"_NET_WM_PID")
        .unwrap()
        .reply()
        .unwrap()
        .atom;
    conn.change_property32(
        PropMode::REPLACE,
        window,
        pid,
        AtomEnum::CARDINAL,
        &[std::process::id()],
    )
    .unwrap();
    conn.map_window(window).unwrap();
    conn.get_input_focus().unwrap().reply().unwrap();

    let stream = Stream::start(sources().remove(0)).unwrap();
    stream.type_into(std::process::id(), "ab\n語");
    // 貼り付けで届く: クリップボードを借りて Ctrl+V が送られるので、受け手のアプリのように選択を取りに行く。
    let clipboard = conn
        .intern_atom(false, b"CLIPBOARD")
        .unwrap()
        .reply()
        .unwrap()
        .atom;
    let utf8 = conn
        .intern_atom(false, b"UTF8_STRING")
        .unwrap()
        .reply()
        .unwrap()
        .atom;
    let property = conn
        .intern_atom(false, b"PANTHER_PASTE")
        .unwrap()
        .reply()
        .unwrap()
        .atom;
    let mut got = Vec::new();
    let mut pasted: Option<String> = None;
    let mut asked = false;
    until("the pasted text", Duration::from_secs(10), || {
        while let Some(e) = conn.poll_for_event().unwrap() {
            match e {
                Event::KeyPress(_) | Event::KeyRelease(_) => got.push(e),
                Event::SelectionNotify(n) if n.property != x11rb::NONE && pasted.is_none() => {
                    let reply = conn
                        .get_property(false, window, property, AtomEnum::ANY, 0, 4096)
                        .unwrap()
                        .reply()
                        .unwrap();
                    pasted = Some(String::from_utf8_lossy(&reply.value).into_owned());
                }
                _ => {}
            }
        }
        // Ctrl+V の v が来たら、借りている間（元へ戻すまで）に選択を要求する。
        if !asked && typed(&conn, &got).contains(&u32::from(b'v')) {
            conn.convert_selection(window, clipboard, utf8, property, x11rb::CURRENT_TIME)
                .unwrap();
            conn.flush().unwrap();
            asked = true;
        }
        pasted.clone()
    });
    assert_eq!(pasted.as_deref(), Some("ab 語"));
    assert_eq!(typed(&conn, &got), [0xffe3, u32::from(b'v')]);

    // ファイルなどのドロップは、ポインターをウィンドウの中央へ運んで離す。
    let touch = |phase| Touch {
        id: 0,
        phase,
        x: 0.9,
        y: 0.9,
    };
    stream.touch(touch(TouchPhase::Down)).unwrap();
    stream
        .drop_into(touch(TouchPhase::Up), std::process::id())
        .unwrap();
    let released = until("the release", Duration::from_secs(5), || {
        match conn.poll_for_event().unwrap() {
            Some(Event::ButtonRelease(e)) => Some((e.event_x, e.event_y)),
            _ => None,
        }
    });
    assert_eq!(released, (50, 40));
}

/// portal（KDE など）の一連の流れ: 保存した選択を消して確認画面を出させ、許可待ちが報告されることと、許可したら
/// 再試行なしでミラーリングが始まることを確認する。続けて、ポインターの位置と、フォーカスしたテスト用ウィンドウへの
/// OS キーボードの送信を確認する。確認画面での許可の操作が必要。
#[test]
#[ignore = "needs a Wayland session with xdg-desktop-portal and someone to allow the dialog"]
fn portal_waits_for_permission_then_streams_points_and_types() {
    use os::keyboard::{Output, chord};
    use x11rb::wrapper::ConnectionExt as _;
    // SAFETY: このテストは単独で実行する（--test-threads=1）。
    unsafe { std::env::set_var("APP_CAPTURE", "portal") };
    let token = os::data_dir().unwrap().join("screencast-token");
    // PANTHER_KEEP_CHOICE を指定すると、保存した選択を残して確認画面を出さない（許可待ちの確認を省く）。
    let ask = std::env::var_os("PANTHER_KEEP_CHOICE").is_none();
    if ask {
        let _ = std::fs::remove_file(&token);
    }
    let screens = sources();

    // 許可待ち → 許可 → ミラーリング
    let stream = Stream::start(screens[0].clone()).unwrap();
    if ask {
        until("the permission state", Duration::from_secs(10), || {
            stream.poll().filter(|u| u.status == Status::Permission)
        });
    }
    eprintln!(">>> waiting for permission: allow the dialog on the desktop");
    let asked = Instant::now();
    let first = frame(&stream, Duration::from_secs(300));
    eprintln!(
        "streaming {}x{} {:?} after permission",
        first.width,
        first.height,
        asked.elapsed()
    );
    assert!(token.exists(), "the choice is saved for the next time");

    // マウス: 送ったピクセルに OS のポインターが置かれる。
    let (w, h) = (first.width as f32, first.height as f32);
    for (x, y) in [(0.2, 0.3), (0.8, 0.7)] {
        stream
            .touch(Touch {
                id: 0,
                phase: TouchPhase::Move,
                x,
                y,
            })
            .unwrap();
        let want = (((w - 1.0) * x).round(), ((h - 1.0) * y).round());
        until("the reported pointer", Duration::from_secs(5), || {
            stream
                .pointer()
                .filter(|p| ((p.0 * (w - 1.0)).round(), (p.1 * (h - 1.0)).round()) == want)
        });
    }

    // キーボード: Xwayland のテスト用ウィンドウにフォーカスがあることを確認してから送る（他のアプリへ誤って入力しない）。
    let (conn, screen) = x11rb::connect(None).expect("XWayland");
    let root = conn.setup().roots[screen].root;
    let window = conn.generate_id().unwrap();
    conn.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT,
        window,
        root,
        100,
        100,
        320,
        200,
        0,
        WindowClass::INPUT_OUTPUT,
        x11rb::COPY_FROM_PARENT,
        &CreateWindowAux::new()
            .background_pixel(0x204060)
            .event_mask(EventMask::KEY_PRESS | EventMask::KEY_RELEASE | EventMask::FOCUS_CHANGE),
    )
    .unwrap();
    conn.change_property8(
        x11rb::protocol::xproto::PropMode::REPLACE,
        window,
        x11rb::protocol::xproto::AtomEnum::WM_NAME,
        x11rb::protocol::xproto::AtomEnum::STRING,
        b"test keyboard test",
    )
    .unwrap();
    conn.map_window(window).unwrap();
    conn.flush().unwrap();
    let focused = || conn.get_input_focus().unwrap().reply().unwrap().focus == window;
    until(
        "the test window to be focused",
        Duration::from_secs(10),
        || focused().then_some(()),
    );
    let keyboard = desktop::os_keyboard();
    let settings = until("the keyboard", Duration::from_secs(10), || {
        let s = keyboard.settings();
        (s.foreground != 0 || s.error.is_some()).then_some(s)
    });
    assert!(settings.error.is_none(), "{:?}", settings.error);
    let mut events = Vec::new();
    let mut keys = |n: usize| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while events.len() < n {
            while let Some(e) = conn.poll_for_event().unwrap() {
                if matches!(e, Event::KeyPress(_) | Event::KeyRelease(_)) {
                    events.push(e);
                }
            }
            assert!(
                Instant::now() < deadline,
                "{} of {n} key events arrived ({:?}); keyboard error: {:?}; focused: {}",
                events.len(),
                events
                    .iter()
                    .map(|e| match e {
                        Event::KeyPress(k) => format!("+{}", k.detail),
                        Event::KeyRelease(k) => format!("-{}", k.detail),
                        _ => String::new(),
                    })
                    .collect::<Vec<_>>(),
                keyboard.settings().error,
                conn.get_input_focus().unwrap().reply().unwrap().focus == window
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        std::mem::take(&mut events)
    };
    assert!(focused(), "focus moved away; not sending keys");
    keyboard
        .send(settings.foreground, Output::Keys(chord(&[42], 30)))
        .unwrap();
    let got = keys(4);
    assert_eq!(typed(&conn, &got), [u32::from(b'A')]);
    assert!(focused(), "focus moved away; not sending keys");
    keyboard
        .send(settings.foreground, Output::Text("Hi!".into()))
        .unwrap();
    // H と ! は Shift 付き（押下と解放が4件ずつ）、i は2件。
    let got = keys(10);
    assert_eq!(
        typed(&conn, &got),
        [u32::from(b'H'), u32::from(b'i'), u32::from(b'!')]
    );
    eprintln!("keyboard: {:?}", keyboard.settings().error);
}

/// 調査用: 確認画面で許可した直後に、portal の OS キーボードの最初のキーが届かないことがある。フォーカスの出入りと
/// キーの到着を時刻付きで記録し、1文字ずつ間隔を空けて送って、最初だけ落ちるのか、しばらく落ち続けるのかを見る。
#[test]
#[ignore = "needs a Wayland session with xdg-desktop-portal and someone to allow the dialog"]
fn portal_trace_keys_right_after_permission() {
    use os::keyboard::{Output, chord};
    // SAFETY: このテストは単独で実行する（--test-threads=1）。
    unsafe { std::env::set_var("APP_CAPTURE", "portal") };
    let start = Instant::now();
    let t = || start.elapsed().as_millis();
    if std::env::var_os("PANTHER_KEEP_CHOICE").is_none() {
        let _ = std::fs::remove_file(os::data_dir().unwrap().join("screencast-token"));
    }
    let screens = sources();
    let stream = Stream::start(screens[0].clone()).unwrap();
    eprintln!(">>> allow the dialog on the desktop (if it appears)");
    frame(&stream, Duration::from_secs(300));
    eprintln!("[{}] streaming", t());

    let (conn, screen) = x11rb::connect(None).expect("XWayland");
    let root = conn.setup().roots[screen].root;
    let window = conn.generate_id().unwrap();
    conn.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT,
        window,
        root,
        100,
        100,
        320,
        200,
        0,
        WindowClass::INPUT_OUTPUT,
        x11rb::COPY_FROM_PARENT,
        &CreateWindowAux::new()
            .background_pixel(0x602040)
            .event_mask(EventMask::KEY_PRESS | EventMask::KEY_RELEASE | EventMask::FOCUS_CHANGE),
    )
    .unwrap();
    conn.map_window(window).unwrap();
    conn.flush().unwrap();
    let mut log: Vec<String> = Vec::new();
    let pump = |log: &mut Vec<String>| {
        while let Some(e) = conn.poll_for_event().unwrap() {
            match e {
                Event::FocusIn(f) => log.push(format!("[{}] FocusIn mode={:?}", t(), f.mode)),
                Event::FocusOut(f) => log.push(format!("[{}] FocusOut mode={:?}", t(), f.mode)),
                Event::KeyPress(k) => log.push(format!("[{}] KeyPress {}", t(), k.detail)),
                Event::KeyRelease(k) => log.push(format!("[{}] KeyRelease {}", t(), k.detail)),
                _ => {}
            }
        }
    };
    until(
        "the test window to be focused",
        Duration::from_secs(10),
        || {
            pump(&mut log);
            (conn.get_input_focus().unwrap().reply().unwrap().focus == window).then_some(())
        },
    );
    log.push(format!("[{}] focused", t()));
    let keyboard = desktop::os_keyboard();
    let settings = until("the keyboard", Duration::from_secs(10), || {
        let s = keyboard.settings();
        (s.foreground != 0 || s.error.is_some()).then_some(s)
    });
    log.push(format!(
        "[{}] keyboard ready, error {:?}",
        t(),
        settings.error
    ));
    // a, s, d, f を 300ms おきに1文字ずつ送る。
    let mut arrived = Vec::new();
    for code in [30u16, 31, 32, 33] {
        let focused = conn.get_input_focus().unwrap().reply().unwrap().focus == window;
        log.push(format!("[{}] send {code} (focused {focused})", t()));
        keyboard
            .send(settings.foreground, Output::Keys(chord(&[], code)))
            .unwrap();
        let deadline = Instant::now() + Duration::from_millis(300);
        let before = log.len();
        while Instant::now() < deadline {
            pump(&mut log);
            std::thread::sleep(Duration::from_millis(5));
        }
        arrived.push(
            log[before..]
                .iter()
                .any(|l| l.contains(&format!("KeyPress {}", code + 8))),
        );
    }
    std::thread::sleep(Duration::from_millis(300));
    pump(&mut log);
    log.push(format!(
        "[{}] keyboard error after: {:?}",
        t(),
        keyboard.settings().error
    ));
    for line in &log {
        eprintln!("{line}");
    }
    eprintln!("arrived: {arrived:?}");
    assert!(
        arrived.iter().all(|a| *a),
        "some keys did not arrive: {arrived:?}"
    );
}
