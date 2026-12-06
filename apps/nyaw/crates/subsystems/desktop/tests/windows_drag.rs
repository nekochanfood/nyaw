//! 配信したウィンドウ（本物の RichEdit）のあいだの、選択した文字のドラッグ＆ドロップと、プロセスのウィンドウへの
//! 入力。実デスクトップのマウス、キー、クリップボードを使うので、`--ignored` を指定した場合にだけ実行する。
#![cfg(windows)]

use desktop::{Source, Sources, Stream, Touch, TouchPhase};
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            Gdi::ClientToScreen,
        },
        System::{LibraryLoader::LoadLibraryW, Ole::OleInitialize},
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
            Input::KeyboardAndMouse::SetFocus,
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, w},
};

const EM_SETSEL: u32 = 0x00b1;
const EM_POSFROMCHAR: u32 = 0x00d6;
const TEXT: &str = "nyawdrag";
const NAME: &str = "selected_text_is_dragged_between_windows_and_typed";

unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // 前に出されたら、中の入力欄にフォーカスを渡す。
    if message == WM_SETFOCUS
        && let Ok(child) = unsafe { GetWindow(hwnd, GW_CHILD) }
    {
        let _ = unsafe { SetFocus(Some(child)) };
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// 入力欄を持つウィンドウを開く。返すのは（ウィンドウ, 入力欄）。
unsafe fn open(title: PCWSTR, text: PCWSTR, x: i32, width: i32) -> (HWND, HWND) {
    unsafe {
        let window = CreateWindowExW(
            WS_EX_TOPMOST,
            w!("nyaw.drag.e2e"),
            title,
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            x,
            200,
            width,
            240,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let mut client = RECT::default();
        GetClientRect(window, &mut client).unwrap();
        let edit = CreateWindowExW(
            Default::default(),
            w!("RICHEDIT50W"),
            text,
            // 複数行（ES_MULTILINE）で、選択をフォーカスが無くても残す（ES_NOHIDESEL）。
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(0x0004 | 0x0100),
            0,
            0,
            client.right,
            client.bottom,
            Some(window),
            None,
            None,
            None,
        )
        .unwrap();
        (window, edit)
    }
}

/// 画面の点を、ウィンドウの取り込み範囲の中の位置（0〜1）にする。
unsafe fn normalized(window: HWND, point: POINT) -> (f32, f32) {
    let mut bounds = RECT::default();
    unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut bounds as *mut _ as _,
            size_of::<RECT>() as u32,
        )
        .unwrap();
    }
    (
        (point.x - bounds.left) as f32 / (bounds.right - bounds.left - 1) as f32,
        (point.y - bounds.top) as f32 / (bounds.bottom - bounds.top - 1) as f32,
    )
}

/// ウィンドウを持つ子プロセスにする指定。
const HOST: &str = "NYAW_DRAG_HOST";

struct Windows {
    /// 入力欄（取得元, 移動先）。
    edits: [isize; 2],
    /// 選択した文字の上の位置と、移動先の入力欄の中の位置。
    from: (f32, f32),
    to: (f32, f32),
}

/// ウィンドウを開いて位置を書き出し、終了させられるまで動かす。ドラッグ中はアプリのスレッドが待つので、また
/// UI Automation は別のプロセスから読むので、ウィンドウは子プロセスに置く。
unsafe fn host_windows() {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        OleInitialize(None).unwrap();
        LoadLibraryW(w!("Msftedit.dll")).unwrap();
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            lpszClassName: w!("nyaw.drag.e2e"),
            ..Default::default()
        };
        assert_ne!(RegisterClassW(&class), 0);
        let (from, source) = open(w!("nyaw drag source"), w!("nyawdrag"), 100, 400);
        // 入力は、プロセスのいちばん大きいウィンドウに届くので、移動先を大きくする。
        let (to, target) = open(w!("nyaw drag target"), w!(""), 600, 480);
        let _ = SetForegroundWindow(from);
        let _ = SetFocus(Some(source));
        SendMessageW(
            source,
            EM_SETSEL,
            Some(WPARAM(0)),
            Some(LPARAM(TEXT.len() as isize)),
        );
        let mut at = POINT::default();
        // 3 文字目の位置（RichEdit は、座標を書く場所を WPARAM で受け取る）。
        SendMessageW(
            source,
            EM_POSFROMCHAR,
            Some(WPARAM(&raw mut at as usize)),
            Some(LPARAM(3)),
        );
        at.x += 2;
        at.y += 8;
        let _ = ClientToScreen(source, &mut at);
        let mut inside = POINT { x: 60, y: 40 };
        let _ = ClientToScreen(target, &mut inside);
        let (from, to) = (normalized(from, at), normalized(to, inside));
        println!(
            "HOST {} {} {} {} {} {}",
            source.0 as isize, target.0 as isize, from.0, from.1, to.0, to.1
        );
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

struct Host(Child);

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn windows() -> (Host, Windows) {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", NAME, "--ignored", "--nocapture"])
        .env(HOST, "1")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let line = lines
        .map(Result::unwrap)
        .find_map(|line| Some(line[line.find("HOST ")? + 5..].to_owned()))
        .expect("the windows open");
    let n: Vec<&str> = line.split(' ').collect();
    let windows = Windows {
        edits: [n[0].parse().unwrap(), n[1].parse().unwrap()],
        from: (n[2].parse().unwrap(), n[3].parse().unwrap()),
        to: (n[4].parse().unwrap(), n[5].parse().unwrap()),
    };
    (Host(child), windows)
}

#[track_caller]
fn wait<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(value) = f() {
            return value;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

fn source(name: &str) -> Source {
    let sources = Sources::refresh().unwrap();
    wait("sources", || sources.poll())
        .unwrap()
        .into_iter()
        .find(|s| s.name == name)
        .expect("test window in source list")
}

fn text(edit: isize) -> String {
    let mut buffer = [0u16; 256];
    let len = unsafe {
        SendMessageW(
            HWND(edit as _),
            WM_GETTEXT,
            Some(WPARAM(buffer.len())),
            Some(LPARAM(buffer.as_mut_ptr() as isize)),
        )
    };
    String::from_utf16_lossy(&buffer[..len.0 as usize])
}

/// 入力欄の文字を置き換えて、全体を選択する。
fn set_text(edit: isize, value: &str) {
    let wide: Vec<u16> = value.encode_utf16().chain([0]).collect();
    let edit = HWND(edit as _);
    // SAFETY: システムのメッセージなので、文字列はプロセスをまたいで渡る。
    unsafe {
        SendMessageW(edit, WM_SETTEXT, None, Some(LPARAM(wide.as_ptr() as isize)));
        SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
    }
}

fn touch(phase: TouchPhase, (x, y): (f32, f32)) -> Touch {
    Touch { id: 0, phase, x, y }
}

#[test]
#[ignore = "opens real windows and drives the real mouse and keyboard"]
fn selected_text_is_dragged_between_windows_and_typed() {
    if std::env::var_os(HOST).is_some() {
        // SAFETY: このプロセスは、ウィンドウを動かすためだけに起動した。
        unsafe { host_windows() };
        return;
    }
    let (host, windows) = windows();
    let from = Stream::start(source("nyaw drag source")).unwrap();
    let onto = Stream::start(source("nyaw drag target")).unwrap();
    wait("the source stream", || from.poll()?.frame);
    wait("the target stream", || onto.poll()?.frame);
    let pause = || thread::sleep(Duration::from_millis(200));
    let moved = |(x, y): (f32, f32), by: f32| (x + by, y);

    // ゲームへ送るときの取り消し（押した点へ戻してから離す）では、選択した文字は動かない。
    from.touch(touch(TouchPhase::Down, windows.from)).unwrap();
    pause();
    from.touch(touch(TouchPhase::Move, moved(windows.from, 0.2)))
        .unwrap();
    pause();
    from.touch(touch(TouchPhase::Move, windows.from)).unwrap();
    from.touch(touch(TouchPhase::Cancel, windows.from)).unwrap();
    pause();
    assert_eq!(text(windows.edits[0]), TEXT);
    // ダブルクリックとみなされないように空ける。
    thread::sleep(Duration::from_millis(600));

    from.touch(touch(TouchPhase::Down, windows.from)).unwrap();
    pause();
    let selection = from
        .selection([windows.from.0, windows.from.1])
        .recv_timeout(Duration::from_secs(5))
        .unwrap();
    assert_eq!(selection.text.as_deref(), Some(TEXT));
    let image = selection.image.expect("the selected part is copied");
    assert!(
        image.width > 20 && image.height > 5,
        "{}x{}",
        image.width,
        image.height
    );

    from.touch(touch(TouchPhase::Move, moved(windows.from, 0.05)))
        .unwrap();
    pause();
    from.drag_to(touch(TouchPhase::Move, windows.to), &onto)
        .unwrap();
    pause();
    from.drag_to(touch(TouchPhase::Move, moved(windows.to, 0.02)), &onto)
        .unwrap();
    pause();
    from.drag_to(touch(TouchPhase::Up, windows.to), &onto)
        .unwrap();
    wait("the dropped text", || {
        text(windows.edits[1]).contains(TEXT).then_some(())
    });

    // クリップボードを使わず、文字の入力として届く（日本語と、サロゲートペアの絵文字を含む）。
    from.type_into(host.0.id(), "typed 語🐈");
    let typed = (0..300).any(|_| {
        thread::sleep(Duration::from_millis(10));
        text(windows.edits[1]).contains("typed 語🐈")
    });
    assert!(typed, "{:?}", windows.edits.map(text));

    // 項目（ファイルなど）の送信と同じ操作: 押したままプロセスのウィンドウへ運んで離すと、OS のドロップになる。
    set_text(windows.edits[0], "dropme");
    set_text(windows.edits[1], "");
    thread::sleep(Duration::from_millis(600));
    from.touch(touch(TouchPhase::Down, windows.from)).unwrap();
    pause();
    from.touch(touch(TouchPhase::Move, moved(windows.from, 0.05)))
        .unwrap();
    pause();
    from.drop_into(touch(TouchPhase::Up, windows.from), host.0.id())
        .unwrap();
    wait("the text dropped into the process window", || {
        text(windows.edits[1]).contains("dropme").then_some(())
    });
}
