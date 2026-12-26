//! 内蔵コンポジター（`desktop::embedded_display`）に、テスト内の Wayland クライアントを接続して確認する。
//! ウィンドウが取得元の一覧に出ること、ミラーリングの画像、ポインターとキーが届くこと、ミラーリングが取り込むまで次の描画を待たせること、
//! ウィンドウを閉じるとミラーリングが終わること。ホストの表示サーバーは不要。
#![cfg(target_os = "linux")]

#[path = "embedded_compositor/drag.rs"]
mod drag;

use std::{
    io::Write,
    os::{fd::AsFd, unix::net::UnixStream},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use desktop::{Pixels, Source, SourceKind, Sources, Status, Stream, Touch, TouchPhase};
use os::keyboard::Output;
use rustix::{fs, mm};
use wayland_client::{
    Connection, Dispatch, QueueHandle, WEnum,
    protocol::{
        wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_pointer, wl_registry, wl_seat,
        wl_shm, wl_shm_pool, wl_subcompositor, wl_subsurface, wl_surface,
    },
};
use wayland_protocols::{
    wp::text_input::zv3::client::{zwp_text_input_manager_v3, zwp_text_input_v3},
    xdg::shell::client::{xdg_popup, xdg_positioner, xdg_surface, xdg_toplevel, xdg_wm_base},
};
use wayland_protocols_misc::zwp_input_method_v2::client::{
    zwp_input_method_keyboard_grab_v2, zwp_input_method_manager_v2, zwp_input_method_v2,
    zwp_input_popup_surface_v2,
};
use xkbcommon::xkb;

const WIDTH: i32 = 64;
const HEIGHT: i32 = 32;

/// `(x, y)` のピクセル色（R, G, B）。`n` は何枚目の画像か。
fn color(x: i32, y: i32, n: u8) -> [u8; 3] {
    [x as u8 * 3, y as u8 * 7, n]
}

#[derive(Default)]
struct Client {
    compositor: Option<wl_compositor::WlCompositor>,
    subcompositor: Option<wl_subcompositor::WlSubcompositor>,
    shm: Option<wl_shm::WlShm>,
    wm: Option<xdg_wm_base::XdgWmBase>,
    seat: Option<wl_seat::WlSeat>,
    text_inputs: Option<zwp_text_input_manager_v3::ZwpTextInputManagerV3>,
    /// コンポジターが見せたグローバルの名前。
    globals: Vec<String>,
    /// 最後に受け取った配列での、キーの状態（押したキーを文字にする）。
    xkb: Option<xkb::State>,
    configured: Option<u32>,
    closed: bool,
    pointer: Option<wl_pointer::WlPointer>,
    /// 最後に入ったときの serial（カーソルの指定に使う）。
    entered: Option<u32>,
    /// 最後に押したときの serial（メニューの grab に使う）。
    pressed: Option<u32>,
    popup_done: bool,
    /// 受け取ったポインターとキーの操作。
    events: Arc<Mutex<Vec<String>>>,
    /// 届いたフレームコールバックの数。
    frames: Arc<AtomicU32>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for Client {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name, interface, ..
        } = event
        {
            state.globals.push(interface.clone());
            match interface.as_str() {
                "wl_compositor" => state.compositor = Some(registry.bind(name, 4, qh, ())),
                "wl_subcompositor" => state.subcompositor = Some(registry.bind(name, 1, qh, ())),
                "wl_shm" => state.shm = Some(registry.bind(name, 1, qh, ())),
                "xdg_wm_base" => state.wm = Some(registry.bind(name, 1, qh, ())),
                "wl_seat" => state.seat = Some(registry.bind(name, 9, qh, ())),
                "zwp_text_input_manager_v3" => {
                    state.text_inputs = Some(registry.bind(name, 1, qh, ()))
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for Client {
    fn event(
        _: &mut Self,
        wm: &xdg_wm_base::XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for Client {
    fn event(
        state: &mut Self,
        surface: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            surface.ack_configure(serial);
            state.configured = Some(serial);
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for Client {
    fn event(
        state: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_toplevel::Event::Close = event {
            state.closed = true;
        }
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for Client {
    fn event(
        state: &mut Self,
        _: &wl_callback::WlCallback,
        event: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            state.frames.fetch_add(1, Ordering::AcqRel);
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Client {
    fn event(
        state: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(caps),
        } = event
        {
            if caps.contains(wl_seat::Capability::Pointer) {
                state.pointer = Some(seat.get_pointer(qh, ()));
            }
            if caps.contains(wl_seat::Capability::Keyboard) {
                seat.get_keyboard(qh, ());
            }
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for Client {
    fn event(
        state: &mut Self,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let text = match event {
            wl_pointer::Event::Enter {
                serial,
                surface_x,
                surface_y,
                ..
            } => {
                state.entered = Some(serial);
                format!("enter {surface_x} {surface_y}")
            }
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => format!("motion {surface_x} {surface_y}"),
            wl_pointer::Event::Button {
                serial,
                button,
                state: WEnum::Value(s),
                ..
            } => {
                if s == wl_pointer::ButtonState::Pressed {
                    state.pressed = Some(serial);
                }
                format!("button {button:#x} {s:?}")
            }
            wl_pointer::Event::AxisValue120 { axis, value120 } => {
                format!("wheel {axis:?} {value120}")
            }
            _ => return,
        };
        state.events.lock().unwrap().push(text);
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Client {
    fn event(
        state: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let text = match event {
            wl_keyboard::Event::Enter { .. } => "keyboard enter".into(),
            wl_keyboard::Event::Leave { .. } => "keyboard leave".into(),
            wl_keyboard::Event::Keymap { fd, size, .. } => {
                let len = size as usize;
                let ptr = unsafe {
                    mm::mmap(
                        std::ptr::null_mut(),
                        len,
                        mm::ProtFlags::READ,
                        mm::MapFlags::PRIVATE,
                        &fd,
                        0,
                    )
                }
                .unwrap();
                let bytes = unsafe { std::slice::from_raw_parts(ptr as *const u8, len) };
                let text = bytes.split(|&b| b == 0).next().unwrap();
                let keymap = xkb::Keymap::new_from_string(
                    &xkb::Context::new(xkb::CONTEXT_NO_FLAGS),
                    String::from_utf8_lossy(text).into_owned(),
                    xkb::KEYMAP_FORMAT_TEXT_V1,
                    xkb::KEYMAP_COMPILE_NO_FLAGS,
                )
                .expect("the keymap compiles");
                unsafe { mm::munmap(ptr, len).unwrap() };
                state.xkb = Some(xkb::State::new(&keymap));
                return;
            }
            wl_keyboard::Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => {
                if let Some(xkb) = &mut state.xkb {
                    xkb.update_mask(mods_depressed, mods_latched, mods_locked, 0, 0, group);
                }
                return;
            }
            // 押したキーを、その時点の配列と修飾キーで文字にする（Shift などの文字の無いキーは記録しない）。
            wl_keyboard::Event::Key {
                key,
                state: WEnum::Value(wl_keyboard::KeyState::Pressed),
                ..
            } => {
                let typed = state
                    .xkb
                    .as_ref()
                    .expect("a keymap before keys")
                    .key_get_utf8(xkb::Keycode::new(key + 8));
                if typed.is_empty() {
                    return;
                }
                format!("key {typed}")
            }
            _ => return,
        };
        state.events.lock().unwrap().push(text);
    }
}

impl Dispatch<zwp_text_input_v3::ZwpTextInputV3, ()> for Client {
    fn event(
        state: &mut Self,
        _: &zwp_text_input_v3::ZwpTextInputV3,
        event: zwp_text_input_v3::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let text = match event {
            zwp_text_input_v3::Event::Enter { .. } => "text-input enter".into(),
            zwp_text_input_v3::Event::PreeditString {
                text: Some(text), ..
            } => format!("text-input preedit {text}"),
            zwp_text_input_v3::Event::CommitString { text } => {
                format!("text-input commit {}", text.unwrap_or_default())
            }
            zwp_text_input_v3::Event::Done { serial } => format!("text-input done {serial}"),
            _ => return,
        };
        state.events.lock().unwrap().push(text);
    }
}

impl Dispatch<xdg_popup::XdgPopup, ()> for Client {
    fn event(
        state: &mut Self,
        _: &xdg_popup::XdgPopup,
        event: xdg_popup::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_popup::Event::PopupDone = event {
            state.popup_done = true;
        }
    }
}

macro_rules! ignore {
    ($($proxy:ty),*) => {$(
        impl Dispatch<$proxy, ()> for Client {
            fn event(_: &mut Self, _: &$proxy, _: <$proxy as wayland_client::Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        }
    )*};
}
ignore!(
    wl_compositor::WlCompositor,
    wl_shm::WlShm,
    wl_shm_pool::WlShmPool,
    wl_subcompositor::WlSubcompositor,
    wl_subsurface::WlSubsurface,
    wl_buffer::WlBuffer,
    wl_surface::WlSurface,
    xdg_positioner::XdgPositioner,
    zwp_text_input_manager_v3::ZwpTextInputManagerV3
);

/// メニューの大きさと、メニューを出す位置（ウィンドウの座標。右端からはみ出す）。
const POPUP: (i32, i32) = (20, 10);
const POPUP_AT: (i32, i32) = (51, 21);
const POPUP_COLOR: [u8; 3] = [10, 20, 30];
/// カーソルの大きさとホットスポット。
const CURSOR: i32 = 4;
const HOTSPOT: (i32, i32) = (1, 2);

/// テストのクライアントを動かすスレッドとの共有。
struct App {
    events: Arc<Mutex<Vec<String>>>,
    frames: Arc<AtomicU32>,
    /// 立てると、ウィンドウを閉じてクライアントを終える。
    quit: Arc<AtomicBool>,
    /// 立てると、次の画像（`n` を1増やした色）を描画する。
    redraw: Arc<AtomicBool>,
    /// 立てると、最後に押した位置の操作でメニューを出す（grab する）。
    popup: Arc<AtomicBool>,
    /// 立てると、文字入力欄を有効にし、コンポジターが受け取ってから `"text-input enabled"` を記録する。
    enable_text_input: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl App {
    fn events(&self) -> Vec<String> {
        self.events.lock().unwrap().clone()
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// `display` のコンポジターに、`app_id` のウィンドウを開くクライアントを立てる。
fn open_window(display: &str, app_id: &'static str) -> App {
    let runtime = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").expect("XDG_RUNTIME_DIR"));
    let stream = UnixStream::connect(runtime.join(display)).expect("connect to the compositor");
    let events = Arc::new(Mutex::new(Vec::new()));
    let frames = Arc::new(AtomicU32::new(0));
    let quit = Arc::new(AtomicBool::new(false));
    let redraw = Arc::new(AtomicBool::new(false));
    let popup = Arc::new(AtomicBool::new(false));
    let enable_text_input = Arc::new(AtomicBool::new(false));
    let shared = (
        events.clone(),
        frames.clone(),
        quit.clone(),
        redraw.clone(),
        popup.clone(),
        enable_text_input.clone(),
    );
    let thread = thread::spawn(move || {
        let (events, frames, quit, redraw, want_popup, enable_text_input) = shared;
        let conn = Connection::from_socket(stream).unwrap();
        let mut queue = conn.new_event_queue();
        let qh = queue.handle();
        conn.display().get_registry(&qh, ());
        let mut state = Client {
            events,
            frames,
            ..Client::default()
        };
        queue.roundtrip(&mut state).unwrap();
        state
            .events
            .lock()
            .unwrap()
            .extend(state.globals.iter().map(|g| format!("global {g}")));
        let text_input = state
            .text_inputs
            .as_ref()
            .expect("the compositor offers text-input-v3")
            .get_text_input(state.seat.as_ref().unwrap(), &qh, ());
        let surface = state.compositor.as_ref().unwrap().create_surface(&qh, ());
        let xdg = state
            .wm
            .as_ref()
            .unwrap()
            .get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg.get_toplevel(&qh, ());
        toplevel.set_app_id(app_id.into());
        toplevel.set_title(format!("{app_id} window"));
        surface.commit();
        while state.configured.is_none() {
            queue.blocking_dispatch(&mut state).unwrap();
        }
        // ウィンドウの2枚の画像を交互に使う。その後ろにメニューとカーソルの画像を置く。
        let stride = WIDTH * 4;
        let size = (stride * HEIGHT) as usize;
        let popup_at = size * 2;
        let cursor_at = popup_at + (POPUP.0 * POPUP.1 * 4) as usize;
        let total = cursor_at + (CURSOR * CURSOR * 4) as usize;
        let fd = fs::memfd_create(c"test-window", fs::MemfdFlags::CLOEXEC).unwrap();
        fs::ftruncate(&fd, total as u64).unwrap();
        let ptr = unsafe {
            mm::mmap(
                std::ptr::null_mut(),
                total,
                mm::ProtFlags::READ | mm::ProtFlags::WRITE,
                mm::MapFlags::SHARED,
                &fd,
                0,
            )
        }
        .unwrap() as *mut u8;
        let pool = state
            .shm
            .as_ref()
            .unwrap()
            .create_pool(fd.as_fd(), total as i32, &qh, ());
        let fill = |at: usize, count: i32, bgra: [u8; 4]| {
            for i in 0..count as usize {
                unsafe { std::ptr::copy_nonoverlapping(bgra.as_ptr(), ptr.add(at + i * 4), 4) };
            }
        };
        let [r, g, b] = POPUP_COLOR;
        fill(popup_at, POPUP.0 * POPUP.1, [b, g, r, 255]);
        // カーソルは半透明（事前乗算で50% の白）。
        fill(cursor_at, CURSOR * CURSOR, [128, 128, 128, 128]);
        let popup_buffer = pool.create_buffer(
            popup_at as i32,
            POPUP.0,
            POPUP.1,
            POPUP.0 * 4,
            wl_shm::Format::Argb8888,
            &qh,
            (),
        );
        let cursor_buffer = pool.create_buffer(
            cursor_at as i32,
            CURSOR,
            CURSOR,
            CURSOR * 4,
            wl_shm::Format::Argb8888,
            &qh,
            (),
        );
        let cursor = state.compositor.as_ref().unwrap().create_surface(&qh, ());
        cursor.attach(Some(&cursor_buffer), 0, 0);
        cursor.commit();
        let mut popup: Option<(
            wl_surface::WlSurface,
            xdg_surface::XdgSurface,
            xdg_popup::XdgPopup,
        )> = None;
        let buffers: Vec<_> = (0..2)
            .map(|i| {
                pool.create_buffer(
                    (size * i) as i32,
                    WIDTH,
                    HEIGHT,
                    stride,
                    wl_shm::Format::Xrgb8888,
                    &qh,
                    (),
                )
            })
            .collect();
        let draw = |n: u8| {
            let slot = n as usize % 2;
            for y in 0..HEIGHT {
                for x in 0..WIDTH {
                    let [r, g, b] = color(x, y, n);
                    let at = slot * size + (y * stride + x * 4) as usize;
                    unsafe {
                        std::ptr::copy_nonoverlapping([b, g, r, 0].as_ptr(), ptr.add(at), 4);
                    }
                }
            }
            surface.attach(Some(&buffers[slot]), 0, 0);
            surface.damage_buffer(0, 0, WIDTH, HEIGHT);
            surface.frame(&qh, ());
            surface.commit();
        };
        let mut n = 0;
        draw(n);
        conn.flush().unwrap();
        while !quit.load(Ordering::Acquire) && !state.closed {
            if redraw.swap(false, Ordering::AcqRel) {
                n += 1;
                draw(n);
            }
            if enable_text_input.swap(false, Ordering::AcqRel) {
                text_input.enable();
                text_input.commit();
                queue.roundtrip(&mut state).unwrap();
                state
                    .events
                    .lock()
                    .unwrap()
                    .push("text-input enabled".into());
            }
            if let (Some(serial), Some(pointer)) = (state.entered.take(), &state.pointer) {
                pointer.set_cursor(serial, Some(&cursor), HOTSPOT.0, HOTSPOT.1);
            }
            if let Some(serial) = state
                .pressed
                .filter(|_| want_popup.swap(false, Ordering::AcqRel))
            {
                let wm = state.wm.as_ref().unwrap();
                let positioner = wm.create_positioner(&qh, ());
                positioner.set_size(POPUP.0, POPUP.1);
                positioner.set_anchor_rect(POPUP_AT.0 - 1, POPUP_AT.1 - 1, 1, 1);
                positioner.set_anchor(xdg_positioner::Anchor::BottomRight);
                positioner.set_gravity(xdg_positioner::Gravity::BottomRight);
                let menu = state.compositor.as_ref().unwrap().create_surface(&qh, ());
                let menu_xdg = wm.get_xdg_surface(&menu, &qh, ());
                let menu_popup = menu_xdg.get_popup(Some(&xdg), &positioner, &qh, ());
                menu_popup.grab(state.seat.as_ref().unwrap(), serial);
                state.configured = None;
                menu.commit();
                while state.configured.is_none() {
                    queue.blocking_dispatch(&mut state).unwrap();
                }
                menu.attach(Some(&popup_buffer), 0, 0);
                menu.damage_buffer(0, 0, POPUP.0, POPUP.1);
                menu.commit();
                popup = Some((menu, menu_xdg, menu_popup));
            }
            if std::mem::take(&mut state.popup_done)
                && let Some((menu, menu_xdg, menu_popup)) = popup.take()
            {
                state.events.lock().unwrap().push("popup done".into());
                menu_popup.destroy();
                menu_xdg.destroy();
                menu.destroy();
            }
            conn.flush().unwrap();
            if let Some(guard) = queue.prepare_read() {
                let fd = guard.connection_fd();
                let mut poll = [rustix::event::PollFd::new(
                    &fd,
                    rustix::event::PollFlags::IN,
                )];
                let timeout = rustix::event::Timespec {
                    tv_sec: 0,
                    tv_nsec: 10_000_000,
                };
                if rustix::event::poll(&mut poll, Some(&timeout)).unwrap_or(0) > 0 {
                    let _ = guard.read();
                }
            }
            queue.dispatch_pending(&mut state).unwrap();
        }
        toplevel.destroy();
        xdg.destroy();
        surface.destroy();
        let _ = conn.flush();
        let _ = queue.roundtrip(&mut state);
        unsafe { mm::munmap(ptr.cast(), total).unwrap() };
    });
    App {
        events,
        frames,
        quit,
        redraw,
        popup,
        enable_text_input,
        thread: Some(thread),
    }
}

/// 変換候補ウィンドウの大きさ。
const IME_POPUP: (i32, i32) = (30, 12);

/// テストの IME（input-method-v2 のクライアント）への指示。
enum Act {
    Grab,
    Preedit(String),
    Commit(String),
    /// 変換候補ウィンドウを出す。
    Popup,
    HidePopup,
}

/// テストの IME。`desktop::embedded_input_method` の接続を使う。
struct InputMethod {
    events: Arc<Mutex<Vec<String>>>,
    acts: Option<std::sync::mpsc::Sender<Act>>,
    thread: Option<thread::JoinHandle<()>>,
}

#[derive(Default)]
struct Ime {
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    seat: Option<wl_seat::WlSeat>,
    manager: Option<zwp_input_method_manager_v2::ZwpInputMethodManagerV2>,
    /// 受け取った done の数（commit で返す serial）。
    done: u32,
    events: Arc<Mutex<Vec<String>>>,
}

impl InputMethod {
    fn connect() -> Self {
        let stream = desktop::embedded_input_method().unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let (acts, received) = std::sync::mpsc::channel::<Act>();
        let log = events.clone();
        let thread = thread::spawn(move || {
            let conn = Connection::from_socket(stream).unwrap();
            let mut queue = conn.new_event_queue();
            let qh = queue.handle();
            conn.display().get_registry(&qh, ());
            let mut state = Ime {
                events: log,
                ..Ime::default()
            };
            queue.roundtrip(&mut state).unwrap();
            let im = state
                .manager
                .as_ref()
                .expect("the IME connection sees input-method-v2")
                .get_input_method(state.seat.as_ref().unwrap(), &qh, ());
            queue.roundtrip(&mut state).unwrap();
            state.events.lock().unwrap().push("ready".into());
            // 変換候補ウィンドウの画像。
            let size = (IME_POPUP.0 * IME_POPUP.1 * 4) as usize;
            let fd = fs::memfd_create(c"test-ime", fs::MemfdFlags::CLOEXEC).unwrap();
            let bgra: Vec<u8> = [50u8, 100, 200, 255].repeat(size / 4);
            rustix::io::write(&fd, &bgra).unwrap();
            let pool = state
                .shm
                .as_ref()
                .unwrap()
                .create_pool(fd.as_fd(), size as i32, &qh, ());
            let buffer = pool.create_buffer(
                0,
                IME_POPUP.0,
                IME_POPUP.1,
                IME_POPUP.0 * 4,
                wl_shm::Format::Argb8888,
                &qh,
                (),
            );
            let popup = state.compositor.as_ref().unwrap().create_surface(&qh, ());
            let _role = im.get_input_popup_surface(&popup, &qh, ());
            loop {
                match received.recv_timeout(Duration::from_millis(10)) {
                    Ok(Act::Grab) => {
                        im.grab_keyboard(&qh, ());
                        queue.roundtrip(&mut state).unwrap();
                        state.events.lock().unwrap().push("grabbed".into());
                    }
                    Ok(Act::Preedit(text)) => {
                        im.set_preedit_string(text, 0, 0);
                        im.commit(state.done);
                    }
                    Ok(Act::Commit(text)) => {
                        im.commit_string(text);
                        im.commit(state.done);
                    }
                    Ok(Act::Popup) => {
                        popup.attach(Some(&buffer), 0, 0);
                        popup.damage_buffer(0, 0, IME_POPUP.0, IME_POPUP.1);
                        popup.commit();
                    }
                    Ok(Act::HidePopup) => {
                        popup.attach(None, 0, 0);
                        popup.commit();
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }
                conn.flush().unwrap();
                if let Some(guard) = queue.prepare_read() {
                    let fd = guard.connection_fd();
                    let mut poll = [rustix::event::PollFd::new(
                        &fd,
                        rustix::event::PollFlags::IN,
                    )];
                    let timeout = rustix::event::Timespec {
                        tv_sec: 0,
                        tv_nsec: 1_000_000,
                    };
                    if rustix::event::poll(&mut poll, Some(&timeout)).unwrap_or(0) > 0 {
                        let _ = guard.read();
                    }
                }
                queue.dispatch_pending(&mut state).unwrap();
            }
            im.destroy();
            let _ = conn.flush();
        });
        Self {
            events,
            acts: Some(acts),
            thread: Some(thread),
        }
    }

    fn events(&self) -> Vec<String> {
        self.events.lock().unwrap().clone()
    }

    fn act(&self, act: Act) {
        self.acts.as_ref().unwrap().send(act).unwrap();
    }
}

impl Drop for InputMethod {
    fn drop(&mut self) {
        self.acts.take();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for Ime {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name, interface, ..
        } = event
        {
            match interface.as_str() {
                "wl_compositor" => state.compositor = Some(registry.bind(name, 4, qh, ())),
                "wl_shm" => state.shm = Some(registry.bind(name, 1, qh, ())),
                "wl_seat" => state.seat = Some(registry.bind(name, 1, qh, ())),
                "zwp_input_method_manager_v2" => {
                    state.manager = Some(registry.bind(name, 1, qh, ()))
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<zwp_input_method_v2::ZwpInputMethodV2, ()> for Ime {
    fn event(
        state: &mut Self,
        _: &zwp_input_method_v2::ZwpInputMethodV2,
        event: zwp_input_method_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let text = match event {
            zwp_input_method_v2::Event::Activate => "activate",
            zwp_input_method_v2::Event::Deactivate => "deactivate",
            zwp_input_method_v2::Event::Done => {
                state.done += 1;
                return;
            }
            _ => return,
        };
        state.events.lock().unwrap().push(text.into());
    }
}

impl Dispatch<zwp_input_method_keyboard_grab_v2::ZwpInputMethodKeyboardGrabV2, ()> for Ime {
    fn event(
        state: &mut Self,
        _: &zwp_input_method_keyboard_grab_v2::ZwpInputMethodKeyboardGrabV2,
        event: zwp_input_method_keyboard_grab_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_input_method_keyboard_grab_v2::Event::Key {
            key,
            state: WEnum::Value(wl_keyboard::KeyState::Pressed),
            ..
        } = event
        {
            state.events.lock().unwrap().push(format!("key {key}"));
        }
    }
}

macro_rules! ime_ignores {
    ($($proxy:ty),*) => {$(
        impl Dispatch<$proxy, ()> for Ime {
            fn event(_: &mut Self, _: &$proxy, _: <$proxy as wayland_client::Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        }
    )*};
}
ime_ignores!(
    wl_compositor::WlCompositor,
    wl_shm::WlShm,
    wl_shm_pool::WlShmPool,
    wl_buffer::WlBuffer,
    wl_surface::WlSurface,
    wl_seat::WlSeat,
    zwp_input_method_manager_v2::ZwpInputMethodManagerV2,
    zwp_input_popup_surface_v2::ZwpInputPopupSurfaceV2
);

fn wait<T>(what: &str, timeout: Duration, mut f: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

/// 取得元の一覧。表示サーバーの無い環境（CI）でウィンドウも無ければ、一覧の取得は失敗するので空とみなす。
fn sources() -> Vec<Source> {
    let pending = Sources::refresh().unwrap();
    wait("sources", Duration::from_secs(5), || pending.poll()).unwrap_or_default()
}

fn window(app_id: &str) -> Source {
    wait("the window in the sources", Duration::from_secs(5), || {
        sources()
            .into_iter()
            .find(|s| s.kind == SourceKind::Window && s.app.as_deref() == Some(app_id))
    })
}

/// 届いた画像の `(x, y)` のピクセル（R, G, B）。
fn rgb(stream: &Stream) -> impl FnMut() -> Option<(u32, u32, Vec<u8>)> + '_ {
    move || {
        let update = stream.poll()?;
        assert!(
            !matches!(update.status, Status::Failed(_)),
            "{:?}",
            update.status
        );
        let frame = update.frame?;
        let Pixels::Rgba(rgba) = &frame.pixels else {
            panic!("windows are sent as RGBA");
        };
        Some((frame.width, frame.height, rgba.clone()))
    }
}

fn at(rgba: &[u8], width: u32, x: i32, y: i32) -> [u8; 3] {
    let i = ((y as u32 * width + x as u32) * 4) as usize;
    [rgba[i], rgba[i + 1], rgba[i + 2]]
}

fn touch(phase: TouchPhase, x: f32, y: f32) -> Touch {
    Touch { id: 0, phase, x, y }
}

/// 1つのテストで、コンポジターの一連の動き（一覧、画像、ポインター、キー、描画の待たせ方、閉じる）を確認する。
/// コンポジターはプロセスに1つなので、テストを分けると互いのウィンドウとフォーカスが干渉する。
#[test]
fn an_app_window_is_streamed_and_operated() {
    let display = desktop::embedded_display().unwrap();
    assert_eq!(
        desktop::embedded_display().unwrap(),
        display,
        "同じコンポジタを使う"
    );
    let app = open_window(&display, "test-embedded-test");
    let source = window("test-embedded-test");
    assert_eq!(source.name, "test-embedded-test window");

    // 画像: ウィンドウの範囲のピクセルが RGBA で届く。
    let stream = Stream::start(source.clone()).unwrap();
    let id = stream.window().expect("a window stream knows its window");
    let (width, height, rgba) = wait("the first frame", Duration::from_secs(5), rgb(&stream));
    assert_eq!((width, height), (WIDTH as u32, HEIGHT as u32));
    assert_eq!(at(&rgba, width, 0, 0), color(0, 0, 0));
    assert_eq!(at(&rgba, width, 63, 31), color(63, 31, 0));

    // 再描画すると次の画像が届き、そのたびにアプリへ次の描画を許す。
    let before = app.frames.load(Ordering::Acquire);
    app.redraw.store(true, Ordering::Release);
    let (_, _, rgba) = wait("the redrawn frame", Duration::from_secs(5), rgb(&stream));
    assert_eq!(at(&rgba, width, 10, 5), color(10, 5, 1));
    wait("a frame callback", Duration::from_secs(5), || {
        (app.frames.load(Ordering::Acquire) > before).then_some(())
    });

    // 一時停止中は取り込まないので、アプリは次の描画を許されない。
    stream.set_paused(true);
    thread::sleep(Duration::from_millis(100));
    let paused = app.frames.load(Ordering::Acquire);
    app.redraw.store(true, Ordering::Release);
    thread::sleep(Duration::from_millis(200));
    assert_eq!(
        app.frames.load(Ordering::Acquire),
        paused,
        "取り込むまで待たせる"
    );
    stream.set_paused(false);
    let (_, _, rgba) = wait(
        "the frame after resuming",
        Duration::from_secs(5),
        rgb(&stream),
    );
    assert_eq!(at(&rgba, width, 10, 5), color(10, 5, 2));

    // ポインター: 0〜1の座標がウィンドウのピクセル位置で届き、押すとキーボードのフォーカスも移る。
    stream.touch(touch(TouchPhase::Move, 0.25, 0.5)).unwrap();
    stream.touch(touch(TouchPhase::Down, 0.5, 0.5)).unwrap();
    stream.touch(touch(TouchPhase::Up, 1.0, 1.0)).unwrap();
    stream.scroll(0.5, 0.5, 0.0, 3.0).unwrap();
    let expected = [
        "enter 16 16",
        "motion 32 16",
        "keyboard enter",
        "button 0x110 Pressed",
        "motion 63.5 31.5",
        "button 0x110 Released",
        "motion 32 16",
        "wheel Value(VerticalScroll) -120",
    ];
    let pointer = || -> Vec<String> {
        app.events()
            .into_iter()
            // 文字入力欄の enter は、IME がつながっているときだけ届く（ホストで fcitx5 が動いている環境など）。
            .filter(|e| !e.starts_with("global ") && e != "text-input enter")
            .collect()
    };
    wait("the pointer events", Duration::from_secs(5), || {
        (pointer().len() >= expected.len()).then_some(())
    });
    assert_eq!(pointer(), expected);
    // アプリには、IME 用のグローバル（キーを読み、送れる）は見えない。
    let globals: Vec<_> = app
        .events()
        .into_iter()
        .filter_map(|e| Some(e.strip_prefix("global ")?.to_owned()))
        .collect();
    assert!(globals.iter().any(|g| g == "zwp_text_input_manager_v3"));
    for hidden in [
        "zwp_input_method_manager_v2",
        "zwp_virtual_keyboard_manager_v1",
    ] {
        assert!(!globals.iter().any(|g| g == hidden), "{hidden}");
    }

    // キー: フォーカスのあるウィンドウが OS キーボードの入力先になり、キーコードと文字列が届く。
    let keyboard = desktop::os_keyboard();
    wait(
        "the window to become the input target",
        Duration::from_secs(5),
        || (keyboard.settings().foreground == id).then_some(()),
    );
    // 文字入力欄が無効な間は、文字列もキーで届く。アプリは受け取った配列で、キーを文字にする。
    let a = || Output::Keys(os::keyboard::chord(&[], 30));
    keyboard.send(id, a()).unwrap();
    keyboard.send(id, Output::Text("é".into())).unwrap();
    keyboard.send(id, Output::Text("A".into())).unwrap();
    keyboard.send(id, Output::Text("日本語😀".into())).unwrap();
    keyboard.send(id, a()).unwrap();
    keyboard.send(id, Output::Text("é1".into())).unwrap();
    let typed = || -> Vec<String> {
        app.events()
            .into_iter()
            .filter_map(|e| Some(e.strip_prefix("key ")?.to_owned()))
            .collect()
    };
    wait("the keys", Duration::from_secs(5), || {
        (typed().len() >= 10).then_some(())
    });
    // 配列に無い文字（US 配列の é、日本語、絵文字）は、配列の空いたキーに足して送る。足した後も、もとのキー（a）は
    // そのまま使え、足した文字（é）は同じキーで送る。
    assert_eq!(
        typed(),
        ["a", "é", "A", "日", "本", "語", "😀", "a", "é", "1"]
    );

    // IME: このプロセスがつないだ IME（fcitx5 など）は、文字入力欄を有効にしたアプリのキーを受け取り、変換した文字列と
    // 変換候補ウィンドウをアプリに出す。
    let seen = app.events().len();
    let ime = InputMethod::connect();
    let ime_saw = |what: &str| {
        let what = what.to_owned();
        let ime = &ime;
        move || ime.events().contains(&what).then_some(())
    };
    wait(
        "the IME to connect",
        Duration::from_secs(5),
        ime_saw("ready"),
    );
    // IME がつながると、フォーカスのあるアプリの文字入力欄に enter が届く。
    let app_saw = |what: &'static str| {
        let app = &app;
        move || app.events()[seen..].iter().any(|e| e == what).then_some(())
    };
    wait(
        "text-input enter",
        Duration::from_secs(5),
        app_saw("text-input enter"),
    );
    app.enable_text_input.store(true, Ordering::Release);
    wait(
        "the IME to activate",
        Duration::from_secs(5),
        ime_saw("activate"),
    );
    // IME がキーボードを取ると、キーはアプリではなく IME に届く。
    ime.act(Act::Grab);
    wait("the grab", Duration::from_secs(5), ime_saw("grabbed"));
    let typed_before = typed().len();
    keyboard.send(id, a()).unwrap();
    wait(
        "the key in the IME",
        Duration::from_secs(5),
        ime_saw("key 30"),
    );
    // IME が確定した文字列と、変換中の文字列（preedit）がアプリに届く。
    ime.act(Act::Preedit("にほんご".into()));
    wait(
        "the preedit",
        Duration::from_secs(5),
        app_saw("text-input preedit にほんご"),
    );
    ime.act(Act::Commit("日本語".into()));
    wait(
        "the committed text",
        Duration::from_secs(5),
        app_saw("text-input commit 日本語"),
    );
    assert_eq!(
        typed().len(),
        typed_before,
        "IME が取ったキーはアプリに届かない"
    );
    // 変換候補ウィンドウは、フォーカスのあるウィンドウのメニューとしてミラーリングに届く。
    ime.act(Act::Popup);
    let popups = wait("the candidate window", Duration::from_secs(5), || {
        Some(stream.popups()).filter(|p| !p.is_empty())
    });
    assert_eq!(
        popups[0].area,
        [
            0.0,
            0.0,
            IME_POPUP.0 as f32 / WIDTH as f32,
            IME_POPUP.1 as f32 / HEIGHT as f32
        ]
    );
    assert_eq!(popups[0].image.rgba[..4], [200, 100, 50, 255]);
    ime.act(Act::HidePopup);
    wait(
        "the candidate window to hide",
        Duration::from_secs(5),
        || stream.popups().is_empty().then_some(()),
    );
    // VR の仮想キーボードの文字列（OS と配列が違うときなど）は、IME を介さずに確定した文字列として届く。
    keyboard.send(id, Output::Text("é😀".into())).unwrap();
    wait(
        "the text from test",
        Duration::from_secs(5),
        app_saw("text-input commit é😀"),
    );
    // IME が変換中のときは、IME より先に届かないよう、キーとして IME に渡す（IME が順に処理する）。
    ime.act(Act::Preedit("かな".into()));
    wait(
        "the second preedit",
        Duration::from_secs(5),
        app_saw("text-input preedit かな"),
    );
    let keys_before = ime.events().iter().filter(|e| *e == "key 30").count();
    keyboard.send(id, Output::Text("a".into())).unwrap();
    wait(
        "the text as a key in the IME",
        Duration::from_secs(5),
        || (ime.events().iter().filter(|e| *e == "key 30").count() > keys_before).then_some(()),
    );
    assert!(
        !app.events()[seen..]
            .iter()
            .any(|e| e == "text-input commit a"),
        "変換中は IME を追い越さない"
    );
    drop(ime);

    // カーソル: アプリが指定した画像とホットスポットが、ストレートアルファで届く。
    let cursor = wait("the cursor", Duration::from_secs(5), || stream.cursor());
    assert_eq!(cursor.hotspot, (HOTSPOT.0 as u32, HOTSPOT.1 as u32));
    assert_eq!(
        (cursor.image.width, cursor.image.height),
        (CURSOR as u32, CURSOR as u32)
    );
    assert_eq!(cursor.image.rgba[..4], [255, 255, 255, 128]);

    // メニュー: 押した操作で出したメニューは、ウィンドウの外へはみ出した位置ごと別の画像で届く。
    app.popup.store(true, Ordering::Release);
    let popups = wait("the popup", Duration::from_secs(5), || {
        Some(stream.popups()).filter(|p| !p.is_empty())
    });
    assert_eq!(popups.len(), 1);
    let w = WIDTH as f32;
    let h = HEIGHT as f32;
    assert_eq!(
        popups[0].area,
        [
            POPUP_AT.0 as f32 / w,
            POPUP_AT.1 as f32 / h,
            POPUP.0 as f32 / w,
            POPUP.1 as f32 / h
        ]
    );
    let image = &popups[0].image;
    assert_eq!(
        (image.width, image.height),
        (POPUP.0 as u32, POPUP.1 as u32)
    );
    assert_eq!(image.rgba[..4], [10, 20, 30, 255]);
    // メニューのウィンドウの外の部分も指せる。
    let seen = app.events().len();
    stream
        .touch(touch(TouchPhase::Move, 68.0 / w, 25.0 / h))
        .unwrap();
    wait("the pointer on the popup", Duration::from_secs(5), || {
        app.events()[seen..]
            .iter()
            .any(|e| e == "enter 17 4")
            .then_some(())
    });
    // 何も無い所を押すと、メニューは閉じる。
    stream.touch(touch(TouchPhase::Down, -0.5, -0.5)).unwrap();
    stream.touch(touch(TouchPhase::Up, -0.5, -0.5)).unwrap();
    wait("the popup to close", Duration::from_secs(5), || {
        stream.popups().is_empty().then_some(())
    });
    assert!(app.events().iter().any(|e| e == "popup done"));

    // 閉じる: ウィンドウを閉じるとミラーリングが終わり、一覧から消える。
    drop(app);
    wait("the stream to close", Duration::from_secs(5), || {
        let update = stream.poll()?;
        (update.status == Status::Closed).then_some(())
    });
    assert!(
        !sources()
            .iter()
            .any(|s| s.app.as_deref() == Some("test-embedded-test")),
        "閉じたウィンドウは一覧に出ない"
    );
    wait("the focus to leave", Duration::from_secs(5), || {
        (keyboard.settings().foreground != id).then_some(())
    });

    nested_popups_are_streamed_and_operated(&display);
    drag::between_windows(&display);
}

/// サブメニューの重なりと、子面だけの描画を、実際の Wayland 接続で確認する。
fn nested_popups_are_streamed_and_operated(display: &str) {
    const ID: &str = "test-nested-popup-test";
    const PARENT: [u8; 3] = [10, 20, 30];
    const CHILD: [u8; 3] = [40, 50, 60];
    const PIXELS: [[u8; 3]; 2] = [[70, 80, 90], [100, 110, 120]];
    let runtime = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap());
    let conn =
        Connection::from_socket(UnixStream::connect(runtime.join(display)).unwrap()).unwrap();
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    let mut state = Client::default();
    conn.display().get_registry(&qh, ());
    queue.roundtrip(&mut state).unwrap();

    let mut file =
        std::fs::File::from(fs::memfd_create(c"nested-popups", fs::MemfdFlags::CLOEXEC).unwrap());
    let buffers = [
        (WIDTH, HEIGHT, [0; 3]),
        (18, 16, PARENT),
        (12, 10, CHILD),
        (1, 1, PIXELS[0]),
        (1, 1, PIXELS[1]),
    ]
    .into_iter()
    .map(|(w, h, [r, g, b])| {
        let offset = file.metadata().unwrap().len() as i32;
        file.write_all(&[b, g, r, 255].repeat((w * h) as usize))
            .unwrap();
        (offset, w, h)
    })
    .collect::<Vec<_>>();
    let pool = state.shm.as_ref().unwrap().create_pool(
        file.as_fd(),
        file.metadata().unwrap().len() as i32,
        &qh,
        (),
    );
    let mut buffers = buffers.into_iter().map(|(offset, w, h)| {
        pool.create_buffer(offset, w, h, w * 4, wl_shm::Format::Xrgb8888, &qh, ())
    });
    let root_buffer = buffers.next().unwrap();
    let parent_buffer = buffers.next().unwrap();
    let child_buffer = buffers.next().unwrap();
    let pixels: Vec<_> = buffers.collect();

    let compositor = state.compositor.clone().unwrap();
    let wm = state.wm.clone().unwrap();
    let root = compositor.create_surface(&qh, ());
    let root_xdg = wm.get_xdg_surface(&root, &qh, ());
    let toplevel = root_xdg.get_toplevel(&qh, ());
    toplevel.set_app_id(ID.into());
    root.commit();
    queue.roundtrip(&mut state).unwrap();
    root.attach(Some(&root_buffer), 0, 0);
    root.commit();
    queue.roundtrip(&mut state).unwrap();

    let mut menu = |parent, at: (i32, i32), size: (i32, i32), buffer| {
        let surface = compositor.create_surface(&qh, ());
        let xdg = wm.get_xdg_surface(&surface, &qh, ());
        let positioner = wm.create_positioner(&qh, ());
        positioner.set_size(size.0, size.1);
        positioner.set_anchor_rect(at.0 - 1, at.1 - 1, 1, 1);
        positioner.set_anchor(xdg_positioner::Anchor::BottomRight);
        positioner.set_gravity(xdg_positioner::Gravity::BottomRight);
        let popup = xdg.get_popup(Some(parent), &positioner, &qh, ());
        positioner.destroy();
        surface.commit();
        queue.roundtrip(&mut state).unwrap();
        surface.attach(Some(buffer), 0, 0);
        surface.commit();
        queue.roundtrip(&mut state).unwrap();
        (surface, xdg, popup)
    };
    let (parent, parent_xdg, parent_popup) = menu(&root_xdg, (4, 5), (18, 16), &parent_buffer);
    let (child, child_xdg, child_popup) = menu(&parent_xdg, (2, 3), (12, 10), &child_buffer);

    let stream = Stream::start(window(ID)).unwrap();
    let popups = wait("both nested popups", Duration::from_secs(5), || {
        let popups = stream.popups();
        (popups.len() == 2).then_some(popups)
    });
    assert_eq!(popups[0].image.rgba[..3], CHILD);
    assert_eq!(popups[1].image.rgba[..3], PARENT);

    let seen = state.events.lock().unwrap().len();
    stream
        .touch(touch(
            TouchPhase::Move,
            10.0 / WIDTH as f32,
            12.0 / HEIGHT as f32,
        ))
        .unwrap();
    wait(
        "the pointer to enter the topmost popup",
        Duration::from_secs(5),
        || {
            queue.roundtrip(&mut state).unwrap();
            state.events.lock().unwrap()[seen..]
                .iter()
                .any(|e| e == "enter 4 4")
                .then_some(())
        },
    );

    let pixel = compositor.create_surface(&qh, ());
    let sub = state
        .subcompositor
        .as_ref()
        .unwrap()
        .get_subsurface(&pixel, &child, &qh, ());
    sub.set_desync();
    let mut latency = Vec::new();
    for i in 0..20 {
        let k = i % pixels.len();
        pixel.attach(Some(&pixels[k]), 0, 0);
        pixel.damage_buffer(0, 0, 1, 1);
        let started = Instant::now();
        pixel.commit();
        conn.flush().unwrap();
        wait(
            "the popup pixel after a subsurface-only commit",
            Duration::from_secs(5),
            || {
                let popups = stream.popups();
                (popups[0].image.rgba[..3] == PIXELS[k]).then_some(())
            },
        );
        latency.push(started.elapsed());
        queue.roundtrip(&mut state).unwrap();
    }
    latency.sort_unstable();
    eprintln!(
        "popup commit to captured pixels (n={}): p50={:?}, p95={:?}, max={:?}",
        latency.len(),
        latency[9],
        latency[18],
        latency[19]
    );

    sub.destroy();
    pixel.destroy();
    child_popup.destroy();
    child_xdg.destroy();
    child.destroy();
    parent_popup.destroy();
    parent_xdg.destroy();
    parent.destroy();
    toplevel.destroy();
    root_xdg.destroy();
    root.destroy();
    queue.roundtrip(&mut state).unwrap();
}
