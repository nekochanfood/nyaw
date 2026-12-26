//! ミラーリングしながらのドラッグ＆ドロップの受け渡しを、本物のウィンドウ（RichEdit、シェルのファイルのドラッグ、
//! `WM_DROPFILES` の受け手）で確認する。テストの名前は、受け渡しの組み合わせを表す。2つの画面をまたぐ
//! `case1` は画面が2つ必要なので、画面が1つの CI ランナーではスキップする（`--skip case1`）。実デスクトップのマウスとキーを使うので、`--ignored` を
//! 指定した場合にだけ実行する: `cargo test -p desktop --test windows_drag -- --ignored --test-threads=1`
#![cfg(windows)]

use desktop::{Source, SourceKind, Sources, Status, Stream, Touch, TouchPhase};
use std::{
    io::{BufRead, BufReader},
    os::windows::ffi::OsStrExt as _,
    path::PathBuf,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            Gdi::{ClientToScreen, EnumDisplayMonitors, HDC, HMONITOR},
        },
        System::{
            Com::IDataObject,
            DataExchange::{
                CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
            },
            LibraryLoader::LoadLibraryW,
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
            Ole::{CF_UNICODETEXT, DROPEFFECT_COPY, IDropSource, OleInitialize},
        },
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
            Input::KeyboardAndMouse::SetFocus,
            Shell::{
                BHID_DataObject, DragFinish, DragQueryFileW, HDROP, IShellItem,
                SHCreateItemFromParsingName, SHDoDragDrop,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, w},
};

const EM_SETSEL: u32 = 0x00b1;
const EM_POSFROMCHAR: u32 = 0x00d6;
const TEXT: &str = "testdrag";
/// ドラッグするファイル。
fn file() -> PathBuf {
    std::env::temp_dir().join("test-dropped.txt")
}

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
    // ファイルのドラッグの取得元: 押されたら、エクスプローラーと同じシェルのドラッグを始める。
    if message == WM_LBUTTONDOWN && unsafe { GetWindowLongW(hwnd, GWL_USERDATA) } == 1 {
        let path: Vec<u16> = file().as_os_str().encode_wide().chain([0]).collect();
        unsafe {
            let item: IShellItem =
                SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None).unwrap();
            let data: IDataObject = item.BindToHandler(None, &BHID_DataObject).unwrap();
            let _ = SHDoDragDrop(Some(hwnd), &data, None::<&IDropSource>, DROPEFFECT_COPY);
        }
        return LRESULT(0);
    }
    // `WM_DROPFILES` の受け手: 受け取ったファイルのパスを入力欄に出す。
    if message == WM_DROPFILES {
        let drop = HDROP(wparam.0 as _);
        let mut path = [0u16; 512];
        unsafe {
            DragQueryFileW(drop, 0, Some(&mut path));
            DragFinish(drop);
            if let Ok(child) = GetWindow(hwnd, GW_CHILD) {
                let _ = SetWindowTextW(child, PCWSTR(path.as_ptr()));
            }
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// 入力欄を持つウィンドウを開く。返すのは（ウィンドウ, 入力欄）。
unsafe fn open(
    style: WINDOW_EX_STYLE,
    title: PCWSTR,
    text: PCWSTR,
    x: i32,
    width: i32,
) -> (HWND, HWND) {
    unsafe {
        let window = CreateWindowExW(
            WS_EX_TOPMOST | style,
            w!("test.drag.e2e"),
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

/// 画面の範囲（`EnumDisplayMonitors` の順。取得元の一覧の画面と同じ順）。
fn monitors() -> Vec<RECT> {
    unsafe extern "system" fn push(
        _: HMONITOR,
        _: HDC,
        area: *mut RECT,
        list: LPARAM,
    ) -> windows::core::BOOL {
        // SAFETY: `list` は呼び出し元の Vec で、`area` は呼び出しの間有効。
        unsafe { (*(list.0 as *mut Vec<RECT>)).push(*area) };
        true.into()
    }
    let mut list: Vec<RECT> = Vec::new();
    // SAFETY: コールバックは呼び出しの間だけ `list` を使う。
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = EnumDisplayMonitors(None, None, Some(push), LPARAM(&raw mut list as isize));
    }
    list
}

/// 主ディスプレイの番号（左上が原点の画面）。
fn primary(monitors: &[RECT]) -> usize {
    monitors
        .iter()
        .position(|m| (m.left, m.top) == (0, 0))
        .expect("the primary monitor")
}

/// 画面 `area` の中の位置（0〜1）。
fn on_screen(area: RECT, point: POINT) -> (f32, f32) {
    (
        (point.x - area.left) as f32 / (area.right - area.left - 1) as f32,
        (point.y - area.top) as f32 / (area.bottom - area.top - 1) as f32,
    )
}

/// ウィンドウを持つ子プロセスにする指定（`text`、`two`（移動先を2つ目の画面に置く）、`files`）。
const HOST: &str = "PANTHER_DRAG_HOST";

struct Windows {
    /// 入力欄（取得元, 移動先）。
    edits: [isize; 2],
    /// 選択した文字の上の位置と、移動先の入力欄の中の位置。
    from: (f32, f32),
    to: (f32, f32),
    /// 画面の中の、同じ2つの位置（取得元は主ディスプレイ、移動先は `two` なら2つ目の画面）。
    screen: [(f32, f32); 2],
}

/// 文字の入力欄を2つ開く。返すのは [`Windows`] の内容。
unsafe fn text_windows(target_x: i32) -> ([HWND; 2], POINT, POINT) {
    let none = WINDOW_EX_STYLE(0);
    unsafe {
        let (from, source) = open(none, w!("test drag source"), w!("testdrag"), 100, 400);
        // 入力は、プロセスのいちばん大きいウィンドウに届くので、移動先を大きくする。
        let (_, target) = open(none, w!("test drag target"), w!(""), target_x, 480);
        let _ = SetForegroundWindow(from);
        let _ = SetFocus(Some(source));
        SendMessageW(
            source,
            EM_SETSEL,
            Some(WPARAM(0)),
            Some(LPARAM(TEXT.len() as isize)),
        );
        let mut at = POINT::default();
        // 3文字目の位置（RichEdit は、座標を書く場所を `WPARAM` で受け取る）。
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
        ([source, target], at, inside)
    }
}

/// ファイルの取得元（入力欄を持たず、押されたらドラッグを始める）と、`WM_DROPFILES` の受け手を開く。
unsafe fn file_windows() -> ([HWND; 2], POINT, POINT) {
    std::fs::write(file(), "dropped").unwrap();
    unsafe {
        let none = WINDOW_EX_STYLE(0);
        let (from, edit) = open(none, w!("test drag files"), w!(""), 100, 300);
        // 入力欄は隠して、ウィンドウ自身がマウスを受ける。
        let _ = ShowWindow(edit, SW_HIDE);
        SetWindowLongW(from, GWL_USERDATA, 1);
        let (_, target) = open(WS_EX_ACCEPTFILES, w!("test drop files"), w!(""), 500, 480);
        let mut at = POINT { x: 60, y: 40 };
        let _ = ClientToScreen(from, &mut at);
        let mut inside = POINT { x: 60, y: 40 };
        let _ = ClientToScreen(target, &mut inside);
        ([edit, target], at, inside)
    }
}

/// ウィンドウを開いて位置を書き出し、終了させられるまで動かす。ドラッグ中はアプリのスレッドが待つので、また
/// UI Automation は別のプロセスから読むので、ウィンドウは子プロセスに置く。
#[test]
#[ignore = "the child process of the other tests"]
fn host() {
    let Ok(kind) = std::env::var(HOST) else {
        return;
    };
    // SAFETY: このプロセスは、ウィンドウを動かすためだけに起動した。
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        OleInitialize(None).unwrap();
        LoadLibraryW(w!("Msftedit.dll")).unwrap();
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            lpszClassName: w!("test.drag.e2e"),
            ..Default::default()
        };
        assert_ne!(RegisterClassW(&class), 0);
        let areas = monitors();
        let near = primary(&areas);
        // 移動先を置く画面。2つ目の画面のテストでなければ、主ディスプレイ。
        let far = if kind == "two" {
            (0..areas.len()).find(|&i| i != near).expect("two monitors")
        } else {
            near
        };
        let ([source, target], at, inside) = match kind.as_str() {
            "files" => file_windows(),
            "two" => text_windows(areas[far].left + 100),
            _ => text_windows(600),
        };
        // 画面の中の位置（0〜1）も書き出す。ディスプレイのミラーリングで使う。
        let screen = [on_screen(areas[near], at), on_screen(areas[far], inside)];
        let root = |edit| GetAncestor(edit, GA_ROOT);
        let from_window = if kind == "files" {
            GetParent(source).unwrap()
        } else {
            root(source)
        };
        let (from, to) = (
            normalized(from_window, at),
            normalized(root(target), inside),
        );
        println!(
            "HOST {} {} {} {} {} {} {} {} {} {}",
            source.0 as isize,
            target.0 as isize,
            from.0,
            from.1,
            to.0,
            to.1,
            screen[0].0,
            screen[0].1,
            screen[1].0,
            screen[1].1,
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

fn windows(kind: &str) -> (Host, Windows) {
    // SAFETY: このスレッドの座標を、キャプチャーと同じ物理ピクセルにする。
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "host", "--ignored", "--nocapture"])
        .env(HOST, kind)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let line = lines
        .map(Result::unwrap)
        .find_map(|line| Some(line[line.find("HOST ")? + 5..].to_owned()))
        .expect("the windows open");
    let n: Vec<&str> = line.split(' ').collect();
    let point = |i: usize| (n[i].parse().unwrap(), n[i + 1].parse().unwrap());
    let windows = Windows {
        edits: [n[0].parse().unwrap(), n[1].parse().unwrap()],
        from: point(2),
        to: point(4),
        screen: [point(6), point(8)],
    };
    (Host(child), windows)
}

/// `index` 番目の画面の取得元。
fn screen_at(index: usize) -> Source {
    let sources = Sources::refresh().unwrap();
    let mut screens: Vec<Source> = wait("sources", || sources.poll())
        .unwrap()
        .into_iter()
        .filter(|s| s.kind == SourceKind::Screen)
        .collect();
    assert!(index < screens.len(), "a screen source");
    screens.swap_remove(index)
}

/// 主ディスプレイの取得元。
fn screen() -> Source {
    screen_at(primary(&monitors()))
}

fn stream(source: Source) -> Stream {
    let stream = Stream::start(source).unwrap();
    wait("the stream", || {
        let update = stream.poll()?;
        assert!(
            !matches!(
                update.status,
                Status::Failed(_) | Status::Closed | Status::Minimized
            ),
            "{:?}",
            update.status
        );
        update.frame
    });
    stream
}

/// 押したまま少し動かして、ドラッグを始めさせる。ダブルクリックとみなされないように、先に空ける。
fn start_drag(from: &Stream, at: (f32, f32), by: f32) {
    thread::sleep(Duration::from_millis(600));
    from.touch(touch(TouchPhase::Down, at)).unwrap();
    thread::sleep(Duration::from_millis(200));
    from.touch(touch(TouchPhase::Move, (at.0 + by, at.1)))
        .unwrap();
    thread::sleep(Duration::from_millis(200));
}

/// 押しているミラーリングから、別のミラーリングの `at` へ運んで離す。
fn carry(from: &Stream, onto: &Stream, at: (f32, f32)) {
    for point in [at, (at.0 + 0.01, at.1)] {
        from.drag_to(touch(TouchPhase::Move, point), onto).unwrap();
        thread::sleep(Duration::from_millis(200));
    }
    from.drag_to(touch(TouchPhase::Up, at), onto).unwrap();
}

#[track_caller]
fn contains(edit: isize, value: &str) {
    let found = (0..500).any(|_| {
        thread::sleep(Duration::from_millis(10));
        text(edit).contains(value)
    });
    assert!(found, "{value:?} did not arrive: {:?}", text(edit));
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

/// クリップボードを開く。ほかのアプリが開いている間は、開き直す。
fn open_clipboard() {
    for _ in 0..100 {
        // SAFETY: 所有者のウィンドウは指定しない。
        if unsafe { OpenClipboard(None) }.is_ok() {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("cannot open the clipboard");
}

/// クリップボードの文字。
fn clipboard_text() -> Option<String> {
    open_clipboard();
    // SAFETY: 開いたクリップボードから文字を得る。
    let read = unsafe { GetClipboardData(u32::from(CF_UNICODETEXT.0)) }
        .ok()
        .and_then(|handle| {
            let memory = HGLOBAL(handle.0);
            // SAFETY: 得た `HGLOBAL` を、大きさの範囲で読む。
            let size = unsafe { GlobalSize(memory) };
            // SAFETY: 得たメモリーをロックする。
            let locked = unsafe { GlobalLock(memory) };
            if locked.is_null() {
                return None;
            }
            let units: Vec<u16> =
            // SAFETY: ロックの間、`size` バイトが有効である。
            unsafe { std::slice::from_raw_parts(locked.cast::<u16>(), size / 2) }.to_vec();
            // SAFETY: ロックを解く。
            let _ = unsafe { GlobalUnlock(memory) };
            let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
            Some(String::from_utf16_lossy(&units[..end]))
        });
    // SAFETY: 開いたクリップボードを閉じる。
    let _ = unsafe { CloseClipboard() };
    read
}

/// クリップボードの文字を置き換える。
fn set_clipboard_text(text: &str) {
    let wide: Vec<u8> = text
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    open_clipboard();
    // SAFETY: 開いたクリップボードを空にする。
    unsafe { EmptyClipboard() }.unwrap();
    // SAFETY: 移せるメモリーを確保して、文字を写す。
    let memory = unsafe { GlobalAlloc(GMEM_MOVEABLE, wide.len()) }.unwrap();
    // SAFETY: 得たメモリーをロックし、文字の長さだけ写す。
    let locked = unsafe { GlobalLock(memory) };
    unsafe { std::ptr::copy_nonoverlapping(wide.as_ptr(), locked.cast::<u8>(), wide.len()) };
    // SAFETY: ロックを解く。
    let _ = unsafe { GlobalUnlock(memory) };
    // SAFETY: 開いたクリップボードに置く。成功したら所有権はシステムに移る。
    if unsafe { SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(memory.0))) }.is_err() {
        // SAFETY: 置けなかったメモリーは、まだ自分のものである。
        let _ = unsafe { GlobalFree(Some(memory)) };
        panic!("cannot set the clipboard text");
    }
    // SAFETY: 開いたクリップボードを閉じる。
    let _ = unsafe { CloseClipboard() };
}

#[test]
#[ignore = "opens real windows and drives the real mouse and keyboard"]
fn case3_window_to_window_then_text_and_a_drop_into_a_game() {
    let (host, windows) = windows("text");
    let from = stream(source("test drag source"));
    let onto = stream(source("test drag target"));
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

    // クリップボードを借りて貼り付けで届く（日本語と、サロゲートペアの絵文字を含む）。
    // 貼り付けた文字はクリップボードに残らず、元の文字に戻る。
    let before = format!("clipboard-before-{}", std::process::id());
    set_clipboard_text(&before);
    from.type_into(host.0.id(), "typed 語🐈");
    let typed = (0..300).any(|_| {
        thread::sleep(Duration::from_millis(10));
        text(windows.edits[1]).contains("typed 語🐈")
    });
    assert!(typed, "{:?}", windows.edits.map(text));
    wait("the clipboard restored", || {
        (clipboard_text().as_deref() == Some(before.as_str())).then_some(())
    });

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

#[test]
#[ignore = "opens real windows and drives the real mouse and keyboard"]
fn case2_screen_to_screen_case4_window_to_screen_case5_screen_to_game() {
    let (host, windows) = windows("text");
    let screen = stream(screen());
    let window = stream(source("test drag source"));
    let [from, to] = windows.screen;

    println!("case2: a screen to the same screen");
    start_drag(&screen, from, 0.02);
    carry(&screen, &screen, to);
    contains(windows.edits[1], TEXT);

    println!("case4: a window to a screen");
    set_text(windows.edits[0], "fromwindow");
    set_text(windows.edits[1], "");
    start_drag(&window, windows.from, 0.05);
    carry(&window, &screen, to);
    contains(windows.edits[1], "fromwindow");

    println!("case5: a screen to a game");
    // テストの RichEdit は、ほかのウィンドウから前面になる最初の押下ではドラッグを始めないので、先にクリックする。
    screen.touch(touch(TouchPhase::Down, from)).unwrap();
    screen.touch(touch(TouchPhase::Up, from)).unwrap();
    thread::sleep(Duration::from_millis(600));
    set_text(windows.edits[0], "fromscreen");
    set_text(windows.edits[1], "");
    // 押したまま選択を読み、同じ押下のまま運ぶ（離すと、選択が解除される）。
    thread::sleep(Duration::from_millis(600));
    screen.touch(touch(TouchPhase::Down, from)).unwrap();
    let selection = screen
        .selection([from.0, from.1])
        .recv_timeout(Duration::from_secs(5))
        .unwrap();
    assert_eq!(selection.text.as_deref(), Some("fromscreen"));
    screen
        .touch(touch(TouchPhase::Move, (from.0 + 0.02, from.1)))
        .unwrap();
    thread::sleep(Duration::from_millis(200));
    screen
        .drop_into(touch(TouchPhase::Up, from), host.0.id())
        .unwrap();
    contains(windows.edits[1], "fromscreen");
    screen.type_into(host.0.id(), "typed from the screen");
    contains(windows.edits[1], "typed from the screen");
}

#[test]
#[ignore = "opens real windows and drives the real mouse and keyboard"]
fn case5_and_case6_files_into_a_game_that_takes_wm_dropfiles() {
    let (host, windows) = windows("files");
    let window = stream(source("test drag files"));
    let screen = stream(screen());
    let expected = file().to_string_lossy().into_owned();
    let name = "test-dropped.txt";
    assert!(expected.ends_with(name));

    for (label, from, at) in [
        ("case6: a window to a game", &window, windows.from),
        ("case5: a screen to a game", &screen, windows.screen[0]),
    ] {
        println!("{label}");
        set_text(windows.edits[1], "");
        start_drag(from, at, 0.02);
        from.drop_into(touch(TouchPhase::Up, at), host.0.id())
            .unwrap();
        contains(windows.edits[1], name);
    }
}

#[test]
#[ignore = "needs two monitors, and drives the real mouse"]
fn case1_screen_a_to_screen_b() {
    let areas = monitors();
    assert!(areas.len() >= 2, "needs two monitors");
    let near = primary(&areas);
    let far = (0..areas.len()).find(|&i| i != near).unwrap();
    let (_host, windows) = windows("two");
    let (from, onto) = (stream(screen_at(near)), stream(screen_at(far)));
    let [at, to] = windows.screen;

    set_text(windows.edits[0], "acrossscreens");
    start_drag(&from, at, 0.02);
    carry(&from, &onto, to);
    contains(windows.edits[1], "acrossscreens");
}
