//! 内蔵コンポジター（`desktop::embedded_display`）が、アプリのウィンドウを管理することを、テスト内の Wayland
//! クライアントで確認する。装飾をサーバー側にすること、ミラーリングからの大きさの変更、文字入力欄の検知、ダイアログを親のミラーリングに
//! 重ねて映して入力を届けること、ポインターの固定と相対移動、
//! アプリの最小化の要求と戻し方、閉じる要求。ホストの表示サーバーは不要。
//! コンポジターはプロセスに1つなので、他のテストと混ざらないよう、別のファイル（別のプロセス）にしてある。
#![cfg(target_os = "linux")]

use std::{
    os::{fd::AsFd, unix::net::UnixStream},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use desktop::{Pixels, Source, SourceKind, Sources, Status, Stream, Touch, TouchPhase};
use rustix::{fs, mm};
use wayland_client::{
    Connection, Dispatch, QueueHandle, WEnum,
    protocol::{
        wl_buffer, wl_callback, wl_compositor, wl_keyboard, wl_pointer, wl_region, wl_registry,
        wl_seat, wl_shm, wl_shm_pool, wl_surface,
    },
};
use wayland_protocols::{
    wp::{
        pointer_constraints::zv1::client::{zwp_locked_pointer_v1, zwp_pointer_constraints_v1},
        relative_pointer::zv1::client::{zwp_relative_pointer_manager_v1, zwp_relative_pointer_v1},
    },
    xdg::{
        decoration::zv1::client::{zxdg_decoration_manager_v1, zxdg_toplevel_decoration_v1},
        shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base},
    },
};

const APP_ID: &str = "test-window-management-test";
/// 共有メモリーの大きさ（親のウィンドウの画像2048×2048まで）。
const POOL: usize = 2048 * 2048 * 4 + DIALOG.0 as usize * DIALOG.1 as usize * 4;
/// ダイアログの大きさと色。
const DIALOG: (i32, i32) = (200, 100);
const DIALOG_COLOR: [u8; 3] = [200, 30, 40];
const WINDOW_COLOR: [u8; 3] = [20, 90, 160];

/// テストからクライアントへの要求。
enum Ask {
    OpenDialog,
    CreateUnmappedDialog,
    CloseDialog,
    HideDialog,
    HideParent,
    Rename,
    Minimize,
    /// 親のウィンドウのサーフェスにポインターを固定し、相対移動を受け取る。
    Lock,
    /// 左上の 100x100 だけを範囲にして固定を要求する。
    LockRegion,
    Unlock,
}

/// クライアントのサーフェス（ポインターとキーボードがどちらに入ったか）。
fn name(surface: &wl_surface::WlSurface, main: &Option<wl_surface::WlSurface>) -> &'static str {
    if main.as_ref() == Some(surface) {
        "main"
    } else {
        "dialog"
    }
}

#[derive(Default)]
struct Client {
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    wm: Option<xdg_wm_base::XdgWmBase>,
    seat: Option<wl_seat::WlSeat>,
    decorations: Option<zxdg_decoration_manager_v1::ZxdgDecorationManagerV1>,
    main: Option<wl_surface::WlSurface>,
    pointer: Option<wl_pointer::WlPointer>,
    constraints: Option<zwp_pointer_constraints_v1::ZwpPointerConstraintsV1>,
    relative: Option<zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1>,
    /// 親のウィンドウの、最後の `configure` の大きさ（0はアプリが決める）。
    size: (i32, i32),
    /// `configure` を受け取り、まだ再描画していない。
    configured: bool,
    closed: bool,
    events: Arc<Mutex<Vec<String>>>,
}

impl Client {
    fn log(&self, text: impl Into<String>) {
        self.events.lock().unwrap().push(text.into());
    }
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
            match interface.as_str() {
                "wl_compositor" => state.compositor = Some(registry.bind(name, 4, qh, ())),
                "wl_shm" => state.shm = Some(registry.bind(name, 1, qh, ())),
                "xdg_wm_base" => state.wm = Some(registry.bind(name, 1, qh, ())),
                "wl_seat" => state.seat = Some(registry.bind(name, 9, qh, ())),
                "zwp_pointer_constraints_v1" => {
                    state.constraints = Some(registry.bind(name, 1, qh, ()))
                }
                "zwp_relative_pointer_manager_v1" => {
                    state.relative = Some(registry.bind(name, 1, qh, ()))
                }
                "zxdg_decoration_manager_v1" => {
                    state.decorations = Some(registry.bind(name, 1, qh, ()))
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

/// `&'static str` は、どのウィンドウの xdg_surface か（"main" か "dialog"）。
impl Dispatch<xdg_surface::XdgSurface, &'static str> for Client {
    fn event(
        state: &mut Self,
        surface: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        which: &&'static str,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            surface.ack_configure(serial);
            if *which == "main" {
                state.configured = true;
            }
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, &'static str> for Client {
    fn event(
        state: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        which: &&'static str,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            xdg_toplevel::Event::Configure {
                width,
                height,
                states,
            } => {
                let maximized = states
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| u32::from_ne_bytes(*c))
                    .any(|s| s == xdg_toplevel::State::Maximized as u32);
                if *which == "main" {
                    state.size = (width, height);
                }
                state.log(format!("configure {which} {width} {height} {maximized}"));
            }
            xdg_toplevel::Event::Close if *which == "main" => {
                state.closed = true;
                state.log("close main");
            }
            _ => {}
        }
    }
}

impl Dispatch<zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1, ()> for Client {
    fn event(
        state: &mut Self,
        _: &zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1,
        event: zxdg_toplevel_decoration_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zxdg_toplevel_decoration_v1::Event::Configure {
            mode: WEnum::Value(mode),
        } = event
        {
            state.log(format!("decoration {mode:?}"));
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
        match event {
            wl_pointer::Event::Enter {
                surface,
                surface_x,
                surface_y,
                ..
            } => {
                let which = name(&surface, &state.main);
                state.log(format!("enter {which} {surface_x} {surface_y}"));
            }
            wl_pointer::Event::Leave { .. } => state.log("leave"),
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => state.log(format!("motion {surface_x} {surface_y}")),
            wl_pointer::Event::Button {
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                ..
            } => state.log("press"),
            _ => {}
        }
    }
}

impl Dispatch<zwp_locked_pointer_v1::ZwpLockedPointerV1, ()> for Client {
    fn event(
        state: &mut Self,
        _: &zwp_locked_pointer_v1::ZwpLockedPointerV1,
        event: zwp_locked_pointer_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_locked_pointer_v1::Event::Locked = event {
            state.log("locked");
        }
    }
}

impl Dispatch<zwp_relative_pointer_v1::ZwpRelativePointerV1, ()> for Client {
    fn event(
        state: &mut Self,
        _: &zwp_relative_pointer_v1::ZwpRelativePointerV1,
        event: zwp_relative_pointer_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_relative_pointer_v1::Event::RelativeMotion { dx, dy, .. } = event {
            state.log(format!("relative {dx} {dy}"));
        }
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
        if let wl_keyboard::Event::Enter { surface, .. } = event {
            let which = name(&surface, &state.main);
            state.log(format!("keyboard {which}"));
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
    wl_buffer::WlBuffer,
    wl_surface::WlSurface,
    wl_region::WlRegion,
    wl_callback::WlCallback,
    zxdg_decoration_manager_v1::ZxdgDecorationManagerV1,
    zwp_pointer_constraints_v1::ZwpPointerConstraintsV1,
    zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1
);

/// テストのクライアントを動かすスレッドとの共有。
struct App {
    events: Arc<Mutex<Vec<String>>>,
    asks: Sender<Ask>,
    thread: Option<thread::JoinHandle<()>>,
}

impl App {
    fn events(&self) -> Vec<String> {
        self.events.lock().unwrap().clone()
    }

    fn ask(&self, ask: Ask) {
        self.asks.send(ask).unwrap();
    }

    /// `text` を記録するまで待つ（`from` 番目より後に）。
    fn saw(&self, from: usize, text: &str) {
        wait(text, Duration::from_secs(5), || {
            self.events()[from..]
                .iter()
                .any(|e| e == text)
                .then_some(())
        });
    }
}

impl Drop for App {
    fn drop(&mut self) {
        // 要求のチャンネルを閉じると、クライアントは終了する。
        let (dead, _) = mpsc::channel();
        self.asks = dead;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// 親のウィンドウを開くクライアントを立てる。`configure` の大きさで、単色で再描画する。
fn open_window(display: &str) -> App {
    let runtime = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").expect("XDG_RUNTIME_DIR"));
    let stream = UnixStream::connect(runtime.join(display)).expect("connect to the compositor");
    let events = Arc::new(Mutex::new(Vec::new()));
    let (asks, received) = mpsc::channel();
    let client_events = events.clone();
    let thread = thread::spawn(move || run(stream, client_events, received));
    App {
        events,
        asks,
        thread: Some(thread),
    }
}

fn run(stream: UnixStream, events: Arc<Mutex<Vec<String>>>, asks: Receiver<Ask>) {
    let conn = Connection::from_socket(stream).unwrap();
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let mut state = Client {
        events,
        ..Client::default()
    };
    queue.roundtrip(&mut state).unwrap();
    let compositor = state.compositor.clone().unwrap();
    let wm = state.wm.clone().unwrap();
    let surface = compositor.create_surface(&qh, ());
    state.main = Some(surface.clone());
    let xdg = wm.get_xdg_surface(&surface, &qh, "main");
    let toplevel = xdg.get_toplevel(&qh, "main");
    toplevel.set_app_id(APP_ID.into());
    toplevel.set_title("main window".into());
    let decoration = state
        .decorations
        .as_ref()
        .expect("the compositor offers xdg-decoration")
        .get_toplevel_decoration(&toplevel, &qh, ());
    // アプリ自身で描画したいと要求しても、サーバー側にされる。
    decoration.set_mode(zxdg_toplevel_decoration_v1::Mode::ClientSide);
    surface.commit();

    let fd = fs::memfd_create(c"test-window", fs::MemfdFlags::CLOEXEC).unwrap();
    fs::ftruncate(&fd, POOL as u64).unwrap();
    let ptr = unsafe {
        mm::mmap(
            std::ptr::null_mut(),
            POOL,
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
        .create_pool(fd.as_fd(), POOL as i32, &qh, ());
    let fill = |at: usize, count: usize, [r, g, b]: [u8; 3]| {
        for i in 0..count {
            unsafe {
                std::ptr::copy_nonoverlapping([b, g, r, 255].as_ptr(), ptr.add(at + i * 4), 4)
            };
        }
    };
    let dialog_at = 2048 * 2048 * 4;
    fill(dialog_at, (DIALOG.0 * DIALOG.1) as usize, DIALOG_COLOR);
    let dialog_buffer = pool.create_buffer(
        dialog_at as i32,
        DIALOG.0,
        DIALOG.1,
        DIALOG.0 * 4,
        wl_shm::Format::Argb8888,
        &qh,
        (),
    );
    let mut buffer: Option<wl_buffer::WlBuffer> = None;
    let mut dialog: Option<(
        wl_surface::WlSurface,
        xdg_surface::XdgSurface,
        xdg_toplevel::XdgToplevel,
    )> = None;
    let mut lock = None;
    let mut parent_hidden = false;
    loop {
        if state.configured && !parent_hidden {
            state.configured = false;
            let (w, h) = match state.size {
                (w, h) if w > 0 && h > 0 => (w.min(2048), h.min(2048)),
                _ => (64, 32),
            };
            fill(0, (w * h) as usize, WINDOW_COLOR);
            if let Some(old) = buffer.take() {
                old.destroy();
            }
            let b = pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Xrgb8888, &qh, ());
            surface.attach(Some(&b), 0, 0);
            surface.damage_buffer(0, 0, w, h);
            surface.frame(&qh, ());
            surface.commit();
            buffer = Some(b);
        }
        loop {
            match asks.try_recv() {
                Ok(ask @ (Ask::OpenDialog | Ask::CreateUnmappedDialog)) => {
                    let s = compositor.create_surface(&qh, ());
                    let x = wm.get_xdg_surface(&s, &qh, "dialog");
                    let t = x.get_toplevel(&qh, "dialog");
                    t.set_parent(Some(&toplevel));
                    t.set_title("dialog".into());
                    t.set_app_id(APP_ID.into());
                    s.commit();
                    queue.roundtrip(&mut state).unwrap();
                    if matches!(ask, Ask::OpenDialog) {
                        s.attach(Some(&dialog_buffer), 0, 0);
                        s.damage_buffer(0, 0, DIALOG.0, DIALOG.1);
                        s.commit();
                    } else {
                        state.log("unmapped dialog configured");
                    }
                    dialog = Some((s, x, t));
                }
                Ok(Ask::CloseDialog) => {
                    if let Some((s, x, t)) = dialog.take() {
                        t.destroy();
                        x.destroy();
                        s.destroy();
                    }
                }
                Ok(Ask::HideDialog) => {
                    let (s, _, _) = dialog.as_ref().unwrap();
                    s.attach(None, 0, 0);
                    s.commit();
                }
                Ok(Ask::HideParent) => {
                    surface.attach(None, 0, 0);
                    surface.commit();
                    parent_hidden = true;
                }
                Ok(Ask::Rename) => toplevel.set_title("renamed without drawing".into()),
                Ok(Ask::Minimize) => toplevel.set_minimized(),
                Ok(ask @ (Ask::Lock | Ask::LockRegion)) => {
                    let pointer = state.pointer.clone().unwrap();
                    let relative = state
                        .relative
                        .as_ref()
                        .expect("the compositor offers relative pointers")
                        .get_relative_pointer(&pointer, &qh, ());
                    let region = matches!(ask, Ask::LockRegion).then(|| {
                        let region = compositor.create_region(&qh, ());
                        region.add(0, 0, 100, 100);
                        region
                    });
                    let locked = state
                        .constraints
                        .as_ref()
                        .expect("the compositor offers pointer constraints")
                        .lock_pointer(
                            &surface,
                            &pointer,
                            region.as_ref(),
                            zwp_pointer_constraints_v1::Lifetime::Persistent,
                            &qh,
                            (),
                        );
                    lock = Some((relative, locked));
                }
                Ok(Ask::Unlock) => {
                    if let Some((relative, locked)) = lock.take() {
                        locked.destroy();
                        relative.destroy();
                    }
                    // 解除がコンポジターに届いてから記録する。
                    queue.roundtrip(&mut state).unwrap();
                    state.log("unlocked");
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return,
            }
        }
        conn.flush().unwrap();
        if state.closed {
            // 閉じるよう頼まれたら、ウィンドウを閉じる。
            toplevel.destroy();
            xdg.destroy();
            surface.destroy();
            conn.flush().unwrap();
            queue.roundtrip(&mut state).unwrap();
            return;
        }
        // 届いた分だけ処理する（要求を待つため、止まらない）。
        if let Some(guard) = queue.prepare_read() {
            let _ = guard.read();
        }
        queue.dispatch_pending(&mut state).unwrap();
        thread::sleep(Duration::from_millis(2));
    }
}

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

/// `from` 番目より後に受け取った移動量。
fn relatives(app: &App, from: usize) -> Vec<String> {
    let events = app.events().split_off(from);
    events
        .into_iter()
        .filter(|e| e.starts_with("relative"))
        .collect()
}

/// このテストのアプリのウィンドウ（取得元の一覧から）。
fn windows() -> Vec<Source> {
    let pending = Sources::refresh().unwrap();
    wait("sources", Duration::from_secs(5), || pending.poll())
        .unwrap_or_default()
        .into_iter()
        .filter(|s| s.kind == SourceKind::Window && s.app.as_deref() == Some(APP_ID))
        .collect()
}

/// 次の画像の大きさと RGBA。
fn next_frame(stream: &Stream, what: &str) -> (u32, u32, Vec<u8>) {
    wait(what, Duration::from_secs(5), || {
        let update = stream.poll()?;
        let frame = update.frame?;
        let Pixels::Rgba(rgba) = &frame.pixels else {
            panic!("windows are sent as RGBA")
        };
        Some((frame.width, frame.height, rgba.clone()))
    })
}

fn tap(stream: &Stream, x: f32, y: f32) {
    for phase in [TouchPhase::Move, TouchPhase::Down, TouchPhase::Up] {
        stream.touch(Touch { id: 0, phase, x, y }).unwrap();
    }
}

fn assert_host_click_clears_queued_focus(app: &App) {
    let window = compositor::windows()
        .into_iter()
        .find(|w| w.app_id == APP_ID)
        .unwrap();
    let (started, starting) = mpsc::channel();
    let (resume, paused) = mpsc::channel();
    let paused = Mutex::new(Some(paused));
    let capture = compositor::Capture::new(
        compositor::Host {
            system_layout: || None,
        },
        window.id,
        Arc::new(move || {
            if let Some(recv) = paused.lock().unwrap().take() {
                started.send(()).unwrap();
                let _ = recv.recv_timeout(Duration::from_secs(5));
            }
        }),
    )
    .unwrap();
    // フレームの通知中にフォーカスの要求をキューへ積み、ホスト側の操作で解除する。
    starting.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(compositor::focused(), None);
    capture.focus().unwrap();
    compositor::blur();
    // 大きさの変更が届けば、コンポジターはそれより前のコマンドを処理済み。
    capture.resize(640, 400).unwrap();
    resume.send(()).unwrap();
    app.saw(0, "configure main 640 400 true");
    assert_eq!(compositor::focused(), None);
    let seen = app.events().len();
    capture.resize(1280, 800).unwrap();
    app.saw(seen, "configure main 1280 800 true");
}

#[test]
fn windows_are_managed_like_a_desktop() {
    let display = desktop::embedded_display().unwrap();
    let changed = desktop::embedded_windows_changed();
    let app = open_window(&display);
    // 装飾: アプリが自分で描画したいと要求しても、パネルのナビゲーションバーが担うので、サーバー側にする。新しいウィンドウは
    // 既定の大きさで最大化する。
    app.saw(0, "decoration ServerSide");
    app.saw(0, "configure main 1280 800 true");
    let source = wait("the window", Duration::from_secs(5), || {
        windows().into_iter().next()
    });
    // 一覧の変化は、画面を調べずに分かる。
    assert!(desktop::embedded_windows_changed() > changed);
    assert!(
        desktop::embedded_windows()
            .iter()
            .any(|s| s.same_target(&source))
    );
    assert_host_click_clears_queued_focus(&app);
    let stream = Stream::start(source.clone()).unwrap();
    wait(
        "the first frame at the default size",
        Duration::from_secs(5),
        || {
            let (w, h, _) = next_frame(&stream, "a frame");
            ((w, h) == (1280, 800)).then_some(())
        },
    );

    app.ask(Ask::Rename);
    wait(
        "the title without a surface commit",
        Duration::from_secs(5),
        || {
            windows()
                .iter()
                .any(|s| s.name == "renamed without drawing")
                .then_some(())
        },
    );

    // 大きさ: ミラーリングから要求すると、アプリはその大きさ（最大化のまま）で再描画する。
    let seen = app.events().len();
    stream.resize(640, 400).unwrap();
    app.saw(seen, "configure main 640 400 true");
    wait("the resized frame", Duration::from_secs(5), || {
        let (w, h, _) = next_frame(&stream, "a frame");
        ((w, h) == (640, 400)).then_some(())
    });

    let seen = app.events().len();
    stream.focus().unwrap();
    app.saw(seen, "keyboard main");

    let seen = app.events().len();
    app.ask(Ask::CreateUnmappedDialog);
    app.saw(seen, "unmapped dialog configured");
    let dialog_count = || {
        desktop::embedded_apps()
            .into_iter()
            .find(|a| a.id == APP_ID)
            .unwrap()
            .dialogs
    };
    assert_eq!(dialog_count(), 0);
    app.ask(Ask::CloseDialog);

    // ダイアログ: 親のあるウィンドウは一覧に載せず、親のミラーリングの中央に重ねて映す。出たダイアログにフォーカスが移り、
    // 押すとダイアログに届く。
    let seen = app.events().len();
    app.ask(Ask::OpenDialog);
    let popups = wait("the dialog", Duration::from_secs(5), || {
        let _ = stream.poll();
        let popups = stream.popups();
        (!popups.is_empty()).then(|| popups.to_vec())
    });
    assert_eq!(popups.len(), 1);
    assert_eq!(dialog_count(), 1);
    let area = popups[0].area;
    let expected = [
        (640.0 - DIALOG.0 as f32) / 2.0 / 640.0,
        (400.0 - DIALOG.1 as f32) / 2.0 / 400.0,
        DIALOG.0 as f32 / 640.0,
        DIALOG.1 as f32 / 400.0,
    ];
    for (a, e) in area.iter().zip(expected) {
        assert!((a - e).abs() < 1e-4, "{area:?} != {expected:?}");
    }
    let [r, g, b] = DIALOG_COLOR;
    assert_eq!(popups[0].image.rgba[..4], [r, g, b, 255]);
    assert_eq!(windows().len(), 1, "ダイアログは一覧に出ない");
    app.saw(seen, "keyboard dialog");
    let seen = app.events().len();
    tap(&stream, 0.5, 0.5);
    app.saw(seen, "enter dialog 100 50");
    app.saw(seen, "press");
    // ダイアログの外は、親に届く。
    let seen = app.events().len();
    tap(&stream, 0.1, 0.1);
    wait("the pointer on the window", Duration::from_secs(5), || {
        app.events()[seen..]
            .iter()
            .any(|e| e.starts_with("enter main"))
            .then_some(())
    });
    // ミラーリングを前に出すと、手前のダイアログにフォーカスが移る。閉じると重ねるのをやめ、フォーカスは親に戻る。
    let seen = app.events().len();
    stream.focus().unwrap();
    app.saw(seen, "keyboard dialog");
    let seen = app.events().len();
    app.ask(Ask::CloseDialog);
    wait("the dialog to go", Duration::from_secs(5), || {
        let _ = stream.poll();
        stream.popups().is_empty().then_some(())
    });
    app.saw(seen, "keyboard main");

    let seen = app.events().len();
    app.ask(Ask::OpenDialog);
    app.saw(seen, "keyboard dialog");
    let seen = app.events().len();
    app.ask(Ask::HideDialog);
    app.saw(seen, "keyboard main");
    app.ask(Ask::CloseDialog);

    // 固定: 固定したアプリには、位置ではなく指した位置の差を送る。
    let point = |x: f32, y: f32| {
        stream
            .touch(Touch {
                id: 0,
                phase: TouchPhase::Move,
                x,
                y,
            })
            .unwrap();
    };
    let seen = app.events().len();
    point(0.25, 0.25);
    app.saw(seen, "motion 160 100");
    let seen = app.events().len();
    app.ask(Ask::Lock);
    app.saw(seen, "locked");
    let seen = app.events().len();
    point(0.5, 0.5);
    app.saw(seen, "relative 160 100");
    assert!(!app.events()[seen..].iter().any(|e| e.starts_with("motion")));
    // SDL は、別の所へ移るときに固定をやめ、ポインターが戻った後に再要求する（osu!lazer の高精度マウス）。固定を有効に
    // したときに、前の固定の間に伝えた位置との差を受け取る。
    app.ask(Ask::Unlock);
    let seen = app.events().len();
    // ミラーリングは続く移動を最新の1件にまとめるので、離れたことを確認してから戻る。
    point(1.5, 0.5);
    app.saw(seen, "leave");
    point(0.125, 0.25);
    app.saw(seen, "enter main 80 100");
    let seen = app.events().len();
    app.ask(Ask::Lock);
    app.saw(seen, "locked");
    app.saw(seen, "relative -240 -100");
    // 固定を残したまま移って戻ったときも、同じく差を受け取る。
    let seen = app.events().len();
    // ミラーリングは続く移動を最新の1件にまとめるので、離れたことを確認してから戻る。
    point(1.5, 0.5);
    app.saw(seen, "leave");
    point(0.5, 0.25);
    app.saw(seen, "locked");
    app.saw(seen, "relative 240 0");
    let unlock = || {
        let seen = app.events().len();
        app.ask(Ask::Unlock);
        app.saw(seen, "unlocked");
    };
    let lock = || {
        let seen = app.events().len();
        app.ask(Ask::Lock);
        app.saw(seen, "locked");
    };
    unlock();
    // 面を離れずに固定をやめて動かした後は、固定し直しても差を送らない（ドラッグの間だけ固定するアプリ）。
    let seen = app.events().len();
    point(0.75, 0.5);
    app.saw(seen, "motion 480 200");
    let seen = app.events().len();
    lock();
    point(0.5, 0.5);
    app.saw(seen, "relative -160 0");
    assert_eq!(relatives(&app, seen), ["relative -160 0"]);
    // 固定中に大きさが変わっても、移動量はアプリに伝えた位置（ピクセル）との差にする。
    let resize = |width: u32, height: u32| {
        let seen = app.events().len();
        stream.resize(width, height).unwrap();
        app.saw(seen, &format!("configure main {width} {height} true"));
        wait("the resized frame", Duration::from_secs(5), || {
            let (w, h, _) = next_frame(&stream, "a frame");
            ((w, h) == (width, height)).then_some(())
        });
    };
    resize(1280, 800);
    let seen = app.events().len();
    point(0.5, 0.5);
    app.saw(seen, "relative 320 200");
    resize(640, 400);
    let seen = app.events().len();
    point(0.5, 0.5);
    app.saw(seen, "relative -320 -200");
    // ボタンを押している間は、面の外を指しても固定を続け、位置は送らない。
    let button = |phase, x| {
        stream
            .touch(Touch {
                id: 0,
                phase,
                x,
                y: 0.5,
            })
            .unwrap();
    };
    let seen = app.events().len();
    button(TouchPhase::Down, 0.5);
    app.saw(seen, "press");
    point(1.5, 0.5);
    app.saw(seen, "relative 640 0");
    assert!(
        !app.events()[seen..]
            .iter()
            .any(|e| e.starts_with("motion") || e == "leave")
    );
    let seen = app.events().len();
    point(0.5, 0.5);
    app.saw(seen, "relative -640 0");
    button(TouchPhase::Up, 0.5);
    unlock();
    // 範囲を指定した固定は、ポインターが範囲に入るまで有効にしない。
    let seen = app.events().len();
    point(0.25, 0.25);
    app.saw(seen, "motion 160 100");
    let seen = app.events().len();
    app.ask(Ask::LockRegion);
    point(0.5, 0.25);
    app.saw(seen, "motion 320 100");
    assert!(!app.events()[seen..].iter().any(|e| e == "locked"));
    let seen = app.events().len();
    point(0.0625, 0.125);
    app.saw(seen, "motion 40 50");
    app.saw(seen, "locked");
    unlock();

    // 最小化: アプリが要求するとミラーリングが最小化を伝えて止まる（上位層がパネルをしまう）。ミラーリングを再開すると、アプリに
    // `configure` を送り直して戻す（Qt は、送り直すまで描画を止める）。
    app.ask(Ask::Minimize);
    wait("the minimized status", Duration::from_secs(5), || {
        (stream.poll()?.status == Status::Minimized).then_some(())
    });
    drop(stream);
    let seen = app.events().len();
    let stream = Stream::start(source.clone()).unwrap();
    app.saw(seen, "configure main 640 400 true");
    next_frame(&stream, "a frame after the restore");

    // 閉じる: ミラーリングから要求するとアプリに `close` が届き、アプリが閉じるとミラーリングが終わる。
    stream.close().unwrap();
    app.saw(0, "close main");
    wait("the stream to close", Duration::from_secs(5), || {
        (stream.poll()?.status == Status::Closed).then_some(())
    });
    assert!(windows().is_empty());

    let app = open_window(&display);
    let parent = wait("the second parent", Duration::from_secs(5), || {
        windows().into_iter().next()
    });
    let stream = Stream::start(parent.clone()).unwrap();
    next_frame(&stream, "the second parent's frame");
    stream.focus().unwrap();
    app.saw(0, "keyboard main");
    app.ask(Ask::OpenDialog);
    app.saw(0, "keyboard dialog");
    app.ask(Ask::HideParent);
    wait(
        "the child becomes an independent source",
        Duration::from_secs(5),
        || {
            let sources = windows();
            (sources.len() == 1 && sources[0].name == "dialog" && !sources[0].same_target(&parent))
                .then_some(())
        },
    );
}
