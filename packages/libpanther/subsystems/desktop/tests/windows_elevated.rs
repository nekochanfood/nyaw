//! 権限の高いウィンドウ（タスクマネージャー）が前面にあって入力が捨てられるとき、タスクビューへ抜け出すことを確認する。
//!
//! 実デスクトップの前面のウィンドウとマウスを動かすので、操作中には実行しない。管理者のアカウントで、UAC を有効にして
//! 通常の権限で実行する。タスクマネージャーはこの権限では閉じられないので、開いたまま残る。
//! `cargo test -p desktop --test windows_elevated -- --ignored --nocapture`
#![cfg(windows)]

use desktop::{SourceKind, Sources, Status, Stream, Touch, TouchPhase};
use std::{
    process::Command,
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::*,
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        },
        UI::{
            Accessibility::{CUIAutomation, IUIAutomation, TreeScope_Descendants},
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
            Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON},
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, w},
};

const TITLE: &str = "test elevated escape";

#[test]
#[ignore = "uses the interactive Windows desktop and mouse, and leaves Task Manager open"]
fn input_dropped_by_an_elevated_window_opens_task_view() {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
    }
    let window = window();
    let (stream, screen) = primary_screen();

    // 直前に入力が届いていれば、タスクビューがそのまま開く。
    touch(&stream, screen, TouchPhase::Move, center(window));
    wait(Duration::from_millis(200));

    // ポインターの移動は捨てられるだけで、タスクビューは開かない。
    open_task_manager();
    let before = cursor();
    let away = if before.x > screen.left + 400 {
        100
    } else {
        700
    };
    touch(
        &stream,
        screen,
        TouchPhase::Move,
        POINT {
            x: screen.left + away,
            y: screen.top + 300,
        },
    );
    wait(Duration::from_millis(500));
    assert_eq!(cursor(), before, "Windows drops the input");
    assert_eq!(class(foreground()), "TaskManagerWindow");

    let middle = center(window);
    touch(&stream, screen, TouchPhase::Down, middle);
    until("a press opens Task View", task_view);
    touch(&stream, screen, TouchPhase::Up, middle);
    assert!(!held(), "the dropped press is not sent to Task View");
    choose(&stream, screen, window);

    open_task_manager();
    stream.scroll(0.5, 0.5, 0.0, 3.0).unwrap();
    until("a scroll opens Task View", task_view);
    choose(&stream, screen, window);

    // 遮断されたまま時間が経つと、タスクビューは直接には開かない。最小化して抜け出してから開く。
    open_task_manager();
    wait(Duration::from_secs(30));
    touch(&stream, screen, TouchPhase::Down, middle);
    until("a late press opens Task View", task_view);
    touch(&stream, screen, TouchPhase::Up, middle);
    choose(&stream, screen, window);

    // 押した後に遮断されても、ボタンは押されたままにならない。
    touch(&stream, screen, TouchPhase::Down, middle);
    until("the button is pressed", held);
    open_task_manager();
    touch(&stream, screen, TouchPhase::Up, middle);
    until("a release opens Task View", task_view);
    until("the button is released", || !held());
    choose(&stream, screen, window);

    assert!(!matches!(
        stream.poll().map(|update| update.status),
        Some(Status::Failed(_) | Status::Closed)
    ));
    unsafe { DestroyWindow(window) }.unwrap();
}

/// タスクビューから `window` を押して選び、操作が戻ることを確認する。
#[track_caller]
fn choose(stream: &Stream, screen: RECT, window: HWND) {
    let mut last = RECT::default();
    // 開く動きが終わって、位置が変わらなくなるまで待つ。
    until("the window is listed in Task View", || {
        wait(Duration::from_millis(200));
        let rect = thumbnail().unwrap_or_default();
        rect.right > rect.left && std::mem::replace(&mut last, rect) == rect
    });
    let at = POINT {
        x: (last.left + last.right) / 2,
        y: (last.top + last.bottom) / 2,
    };
    touch(stream, screen, TouchPhase::Down, at);
    touch(stream, screen, TouchPhase::Up, at);
    until("the chosen window comes to the front", || {
        foreground() == window
    });
    let target = center(window);
    touch(stream, screen, TouchPhase::Move, target);
    until("the pointer moves again", || {
        let now = cursor();
        (now.x - target.x).abs() <= 1 && (now.y - target.y).abs() <= 1
    });
}

/// タスクビューの中の、テストのウィンドウの縮小表示の範囲。
fn thumbnail() -> Option<RECT> {
    unsafe {
        let automation: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
        let items = automation
            .ElementFromHandle(foreground())
            .ok()?
            .FindAll(
                TreeScope_Descendants,
                &automation.CreateTrueCondition().ok()?,
            )
            .ok()?;
        (0..items.Length().ok()?).find_map(|i| {
            let item = items.GetElement(i).ok()?;
            let name = String::from_utf16_lossy(&item.CurrentName().ok()?);
            name.contains(TITLE)
                .then(|| item.CurrentBoundingRectangle().ok())?
        })
    }
}

fn touch(stream: &Stream, screen: RECT, phase: TouchPhase, at: POINT) {
    stream
        .touch(Touch {
            id: 0,
            phase,
            x: (at.x - screen.left) as f32 / (screen.right - screen.left - 1) as f32,
            y: (at.y - screen.top) as f32 / (screen.bottom - screen.top - 1) as f32,
        })
        .unwrap();
}

#[track_caller]
fn open_task_manager() {
    // 昇格が要るので、シェル経由で起動する。起動済みなら、そのウィンドウが前面に出る。
    assert!(
        Command::new("cmd")
            .args(["/c", "start", "taskmgr"])
            .status()
            .unwrap()
            .success()
    );
    until("Task Manager comes to the front", || {
        class(foreground()) == "TaskManagerWindow"
    });
    wait(Duration::from_millis(500));
}

fn task_view() -> bool {
    class(foreground()) == "XamlExplorerHostIslandWindow"
}

fn foreground() -> HWND {
    unsafe { GetForegroundWindow() }
}

fn held() -> bool {
    unsafe { GetAsyncKeyState(VK_LBUTTON.0.into()) < 0 }
}

fn class(window: HWND) -> String {
    let mut name = [0; 256];
    let len = unsafe { GetClassNameW(window, &mut name) };
    String::from_utf16_lossy(&name[..len as usize])
}

fn cursor() -> POINT {
    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point) }.unwrap();
    point
}

fn center(window: HWND) -> POINT {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(window, &mut rect) }.unwrap();
    POINT {
        x: (rect.left + rect.right) / 2,
        y: (rect.top + rect.bottom) / 2,
    }
}

/// 主モニターに出す、通常の権限のウィンドウ。
fn window() -> HWND {
    unsafe extern "system" fn procedure(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        unsafe { DefWindowProcW(h, m, w, l) }
    }
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            lpszClassName: w!("test.desktop.elevated"),
            hbrBackground: HBRUSH(GetStockObject(WHITE_BRUSH).0),
            ..Default::default()
        };
        assert_ne!(RegisterClassW(&class), 0);
        CreateWindowExW(
            WS_EX_TOPMOST,
            w!("test.desktop.elevated"),
            w!("test elevated escape"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            100,
            100,
            480,
            320,
            None,
            None,
            None,
            None,
        )
        .unwrap()
    }
}

/// 主モニターのミラーリングと、その範囲。
fn primary_screen() -> (Stream, RECT) {
    unsafe extern "system" fn collect(_: HMONITOR, _: HDC, rect: *mut RECT, data: LPARAM) -> BOOL {
        unsafe { (*(data.0 as *mut Vec<RECT>)).push(*rect) };
        true.into()
    }
    let mut monitors = Vec::<RECT>::new();
    unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&raw mut monitors as isize),
        )
    }
    .ok()
    .unwrap();
    let sources = Sources::refresh().unwrap();
    let mut list = None;
    until("the sources are listed", || {
        list = sources.poll();
        list.is_some()
    });
    // 一覧のモニターは、この列挙と同じ順に並ぶ。
    let (source, rect) = list
        .unwrap()
        .unwrap()
        .into_iter()
        .filter(|s| s.kind == SourceKind::Screen)
        .zip(monitors)
        .find(|(_, rect)| rect.left == 0 && rect.top == 0)
        .expect("the primary monitor");
    let stream = Stream::start(source).unwrap();
    until("the stream starts", || {
        stream
            .poll()
            .is_some_and(|update| matches!(update.status, Status::Streaming))
    });
    (stream, rect)
}

fn pump() {
    unsafe {
        let mut message = MSG::default();
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&message);
        }
    }
}

fn wait(time: Duration) {
    let end = Instant::now() + time;
    while Instant::now() < end {
        pump();
        thread::sleep(Duration::from_millis(5));
    }
}

#[track_caller]
fn until(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !check() {
        assert!(
            Instant::now() < deadline,
            "timed out: {what} (front: {}, held: {})",
            class(foreground()),
            held()
        );
        wait(Duration::from_millis(5));
    }
}
