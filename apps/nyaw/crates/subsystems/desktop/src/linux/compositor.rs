//! nyaw の中で動く Wayland コンポジタ。ランチャーから起動したアプリはここへ接続し、ウィンドウを画面に出さずに
//! 配信の取得元（[`SourceKind::Window`]）にする。画像は配信が取り込むたびにアプリへ次の描画を許し（フレーム
//! コールバック）、ポインタとキーは seat から直接送る。表示サーバー（X11、Wayland）の種類によらず動く。
//!
//! コンポジタはプロセスに 1 つで、最初に使うときに専用のスレッドで始める。nyaw が終了すると、接続していたアプリは
//! 表示先を失う。

use std::{
    collections::HashMap,
    os::{fd::OwnedFd, unix::net::UnixStream},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use os::keyboard::{KeyEvent, Output as KeyOutput};
use smithay::{
    backend::renderer::utils::{
        RendererSurfaceStateUserData, on_commit_buffer_handler, with_renderer_surface_state,
    },
    delegate_compositor, delegate_data_device, delegate_output, delegate_seat, delegate_shm,
    delegate_viewporter, delegate_virtual_keyboard_manager, delegate_xdg_decoration,
    delegate_xdg_shell,
    desktop::{
        PopupKeyboardGrab, PopupKind, PopupManager, PopupPointerGrab, PopupUngrabStrategy, Window,
        WindowSurfaceType, find_popup_root_surface, utils::bbox_from_surface_tree,
    },
    input::{
        Seat, SeatHandler, SeatState,
        keyboard::{FilterResult, KeyboardHandle, Keycode, XkbConfig, xkb},
        pointer::{
            AxisFrame, ButtonEvent, CursorImageStatus, CursorImageSurfaceData, Focus, MotionEvent,
            PointerHandle,
        },
    },
    output::{Mode, Output, PhysicalProperties, Scale, Subpixel},
    reexports::{
        calloop::{EventLoop, Interest, Mode as IoMode, PostAction, channel, generic::Generic},
        wayland_protocols::wp::text_input::zv3::server::{
            zwp_text_input_manager_v3::ZwpTextInputManagerV3,
            zwp_text_input_v3::{self, ZwpTextInputV3},
        },
        wayland_protocols::xdg::{
            decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as DecorationMode,
            shell::server::xdg_toplevel,
        },
        wayland_protocols_misc::zwp_input_method_v2::server::{
            zwp_input_method_keyboard_grab_v2::ZwpInputMethodKeyboardGrabV2,
            zwp_input_method_manager_v2::ZwpInputMethodManagerV2,
            zwp_input_method_v2::{self, ZwpInputMethodV2},
            zwp_input_popup_surface_v2::ZwpInputPopupSurfaceV2,
        },
        wayland_server::{
            Client, DataInit, Dispatch, Display, DisplayHandle, Resource,
            backend::{ClientData, ClientId, DisconnectReason},
            delegate_dispatch, delegate_global_dispatch,
            protocol::{wl_buffer, wl_seat, wl_shm, wl_surface::WlSurface},
        },
    },
    utils::{IsAlive, Logical, Point, Rectangle, SERIAL_COUNTER, Serial, Transform},
    wayland::{
        buffer::BufferHandler,
        compositor::{
            CompositorClientState, CompositorHandler, CompositorState, TraversalAction, get_parent,
            get_role, with_states, with_surface_tree_downward,
        },
        input_method::{
            INPUT_POPUP_SURFACE_ROLE, InputMethodHandler, InputMethodKeyboardUserData,
            InputMethodManagerGlobalData, InputMethodManagerState, InputMethodPopupSurfaceUserData,
            InputMethodSeat, InputMethodUserData, PopupSurface as ImePopup,
        },
        output::{OutputHandler, OutputManagerState},
        selection::{
            SelectionHandler, SelectionSource, SelectionTarget,
            data_device::{
                ClientDndGrabHandler, DataDeviceHandler, DataDeviceState, ServerDndGrabHandler,
                request_data_device_client_selection, set_data_device_focus,
                set_data_device_selection,
            },
        },
        shell::xdg::{
            PopupSurface, PositionerState, SurfaceCachedState, ToplevelSurface, XdgShellHandler,
            XdgShellState, XdgToplevelSurfaceData,
            decoration::{XdgDecorationHandler, XdgDecorationState},
        },
        shm::{self, ShmHandler, ShmState},
        socket::ListeningSocketSource,
        text_input::{TextInputManagerState, TextInputSeat, TextInputUserData},
        viewporter::ViewporterState,
        virtual_keyboard::VirtualKeyboardManagerState,
    },
};

use super::{Inject, Pointer};
use crate::{
    Button, Cursor, Error, Frame, Icon, Popup, Session, SizeLimits, Source, SourceKind, Touch, Wake,
};

/// ウィンドウの最初の大きさ（論理画素）。
pub(crate) const DEFAULT_SIZE: (i32, i32) = (1280, 800);
/// ウィンドウの ID の始まり。OS キーボードの入力先（`keyboard::FOCUSED` など小さな値）と重ならないようにする。
const FIRST_ID: u64 = 1 << 32;
/// アプリへ送るキーの繰り返しの遅延と速さ。キーは押下と解放を続けて送るので、繰り返しは起きない。
const REPEAT: (i32, i32) = (600, 25);

/// コンポジタへの要求。配信のワーカー、OS キーボード、起動から送る。
enum Command {
    /// `window` の画像を受け取る。受け取った時点の画像も描き直して渡す。
    Subscribe {
        window: u64,
        id: u64,
        wake: Wake,
    },
    Unsubscribe {
        window: u64,
        id: u64,
    },
    /// 配信が画像を取り込んだ。アプリに次の描画を許す。
    Presented {
        window: u64,
    },
    Pointer {
        window: u64,
        event: PointerEvent,
    },
    /// `window` にキーボードのフォーカスを移す。
    Focus {
        window: u64,
    },
    /// フォーカスを外す（ホストの画面を操作した）。
    Blur,
    /// 最小化を頼んだ `window` を戻す（[`State::restore`]）。
    Restore {
        window: u64,
    },
    /// `window` を閉じるようアプリに頼む（xdg_toplevel.close）。保存の確認などで閉じないこともある。
    Close {
        window: u64,
    },
    /// `window` の大きさ（論理画素）を変えるようアプリに頼む。
    Resize {
        window: u64,
        width: i32,
        height: i32,
    },
    Keys(Vec<KeyEvent>),
    Text(String),
    /// アプリがコピーした（`n` 回目の選択）。中身を読んでホストのクリップボードに置く。
    CopyToHost(u64),
    /// `n` 回目の選択の中身をホストに置いた。以後の貼り付けはホストのクリップボードから読む。
    OfferHost(u64),
    /// IME（input-method と仮想キーボードを使えるクライアント）をつなぐ。
    AddInputMethod(UnixStream),
}

/// ホストとやり取りするクリップボードの形式（テキストだけ）。
const TEXT_TYPES: [&str; 5] = [
    "text/plain;charset=utf-8",
    "UTF8_STRING",
    "text/plain",
    "STRING",
    "TEXT",
];

#[derive(Debug, Clone, Copy)]
enum PointerEvent {
    Motion(f32, f32),
    Press(Button, bool),
    Wheel(i32, i32),
}

/// ウィンドウの一覧（取得元の一覧に使う）と、配信のワーカーが読む画像。
struct Shared {
    windows: Mutex<Vec<Listed>>,
    focused: AtomicU64,
    /// ポインタが最後に指したウィンドウ。カーソルはこのウィンドウの配信にだけ渡す。
    pointed: AtomicU64,
    /// アプリが指定したカーソル（隠していれば `None`）。
    cursor: Mutex<Option<Arc<Cursor>>>,
    /// 文字入力欄（text-input-v3）を有効にしている、フォーカスのあるウィンドウ（無ければ 0）。
    typing: AtomicU64,
    /// 取得元の一覧が変わった回数（[`generation`]）。
    generation: AtomicU64,
}

#[derive(Clone)]
struct Listed {
    id: u64,
    title: String,
    app_id: String,
    view: Arc<View>,
}

/// 配信のワーカーとコンポジタのスレッドが共有する、1 つのウィンドウの状態。
#[derive(Default)]
struct View {
    /// まだ取り込まれていない最新の画像。
    frame: Mutex<Option<Frame>>,
    /// 手前に出ているメニュー（手前のものから順に）。
    popups: Mutex<Vec<Popup>>,
    closed: AtomicBool,
    /// アプリが最小化を頼んだ（xdg_toplevel.set_minimized）。配信を始め直すと戻す。
    minimized: AtomicBool,
    /// アプリが申告した大きさの範囲（xdg_toplevel.set_min_size・set_max_size）。
    limits: Mutex<SizeLimits>,
}

pub(crate) struct Handle {
    socket: String,
    /// X11 のアプリが接続する、xwayland-satellite の X ディスプレイ（`:10` など）。
    x11: Option<String>,
    /// fcitx5 をつないだ（アプリには、ホストの IME へ直接つながず、コンポジタを通して使わせる）。
    fcitx: bool,
    /// X11 のアプリ向けに、fcitx5 が xwayland-satellite の X ディスプレイに開いた XIM のサーバー名。
    xim: Option<String>,
    commands: channel::Sender<Command>,
    shared: Arc<Shared>,
    subscribers: AtomicU64,
    icons: Mutex<HashMap<String, Option<Icon>>>,
}

/// xwayland-satellite が動いている間だけ真。
static XWAYLAND_RUNNING: AtomicBool = AtomicBool::new(false);
static HANDLE: OnceLock<Handle> = OnceLock::new();
/// 起動を一つのスレッドに限る。
static STARTING: Mutex<()> = Mutex::new(());

/// コンポジタ（無ければ始める）。起動に失敗した場合は、次の呼び出しで起動をやり直す（一時的な失敗でプロセスの寿命の
/// あいだ使えなくならないようにする）。
pub(crate) fn shared() -> Result<&'static Handle, Error> {
    if let Some(handle) = HANDLE.get() {
        return Ok(handle);
    }
    let _starting = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(handle) = HANDLE.get() {
        return Ok(handle);
    }
    let handle =
        start().map_err(|e| Error(format!("cannot start the embedded Wayland compositor: {e}")))?;
    Ok(HANDLE.get_or_init(|| handle))
}

/// 始まっていれば、そのコンポジタ。
fn running() -> Option<&'static Handle> {
    HANDLE.get()
}

/// コンポジタをバックグラウンドで始める。アプリの起動を押した時点で UI のスレッドが起動を待たないようにする。
pub(crate) fn warm_up() {
    if HANDLE.get().is_some() {
        return;
    }
    let _ = thread::Builder::new()
        .name("compositor-warm-up".into())
        .spawn(|| {
            if let Err(error) = shared() {
                logger::info!(
                    "the embedded Wayland compositor did not start in advance",
                    error = error.to_string()
                );
            }
        });
}

impl Handle {
    /// アプリの `WAYLAND_DISPLAY` に渡すソケットの名前。
    pub(crate) fn socket(&self) -> &str {
        &self.socket
    }

    /// アプリの `DISPLAY` に渡す X ディスプレイ（xwayland-satellite が無いか、終了していれば `None`）。
    pub(crate) fn x11(&self) -> Option<&str> {
        self.x11
            .as_deref()
            .filter(|_| XWAYLAND_RUNNING.load(Ordering::Acquire))
    }

    /// fcitx5 をコンポジタにつないだ。
    pub(crate) fn fcitx(&self) -> bool {
        self.fcitx
    }

    /// X11 のアプリが使う XIM のサーバー名（アプリの `XMODIFIERS` の `@im=` に渡す）。
    pub(crate) fn xim(&self) -> Option<&str> {
        self.xim.as_deref()
    }

    fn send(&self, command: Command) -> Result<(), Error> {
        self.commands
            .send(command)
            .map_err(|_| Error("the embedded Wayland compositor stopped".into()))
    }
}

/// コンポジタのウィンドウ（始まっていなければ無い）。
pub(super) fn sources() -> Vec<Source> {
    let Some(handle) = running() else {
        return Vec::new();
    };
    let windows = handle.shared.windows.lock().unwrap().clone();
    windows
        .into_iter()
        .map(|w| {
            let icon = (!w.app_id.is_empty())
                .then(|| {
                    handle
                        .icons
                        .lock()
                        .unwrap()
                        .entry(w.app_id.clone())
                        .or_insert_with(|| super::apps::installed_app(&w.app_id)?.icon)
                        .clone()
                })
                .flatten();
            Source {
                name: if w.title.is_empty() {
                    w.app_id.clone()
                } else {
                    w.title
                },
                kind: SourceKind::Window,
                icon,
                app: (!w.app_id.is_empty()).then_some(w.app_id),
                target: w.id as isize,
            }
        })
        .collect()
}

/// 取得元の一覧（ウィンドウの出入り、タイトル）が変わった回数。始まっていなければ 0。上位層は、これが変わったときだけ
/// 一覧を取り直す。
pub(super) fn generation() -> u64 {
    running().map_or(0, |h| h.shared.generation.load(Ordering::Acquire))
}

/// 始まっていれば、アプリに渡す `WAYLAND_DISPLAY` と `DISPLAY`（xwayland-satellite が無ければ `None`）。
pub(super) fn running_displays() -> Option<(String, Option<String>)> {
    let handle = running()?;
    Some((handle.socket.clone(), handle.x11.clone()))
}

/// キーボードのフォーカスがあるウィンドウ。
pub(super) fn focused() -> Option<u64> {
    let id = running()?.shared.focused.load(Ordering::Acquire);
    (id != 0).then_some(id)
}

/// ホストの画面を操作したので、コンポジタのウィンドウからフォーカスを外す（キーがホストへ届くようにする）。
pub(super) fn blur() {
    if let Some(handle) = running()
        && handle.shared.focused.swap(0, Ordering::AcqRel) != 0
    {
        let _ = handle.send(Command::Blur);
    }
}

/// フォーカスのあるウィンドウへキーか文字列を送る。
pub(super) fn send_keys(output: KeyOutput) -> Result<(), Error> {
    let handle = running().ok_or_else(|| Error("no embedded window has the focus".into()))?;
    handle.send(match output {
        KeyOutput::Keys(keys) => Command::Keys(keys),
        KeyOutput::Text(text) => Command::Text(text),
    })
}

/// 1 つのウィンドウの配信。
pub(crate) struct Capture {
    window: u64,
    id: u64,
    view: Arc<View>,
    pointer: Pointer,
    handle: &'static Handle,
}

impl Capture {
    pub(crate) fn new(source: Source, wake: Wake) -> Result<Self, Error> {
        let handle = shared()?;
        let window = source.target as u64;
        let view = handle
            .shared
            .windows
            .lock()
            .unwrap()
            .iter()
            .find(|w| w.id == window)
            .map(|w| w.view.clone())
            .ok_or_else(|| Error(crate::failure::WINDOW_HIDDEN.into()))?;
        // 最小化したウィンドウは、配信を始め直すと戻す（[`Session::minimized`]）。フラグはここで下ろし、ワーカーが
        // 始めてすぐ最小化を報告しないようにする。
        if view.minimized.swap(false, Ordering::AcqRel) {
            handle.send(Command::Restore { window })?;
        }
        let id = handle.subscribers.fetch_add(1, Ordering::Relaxed);
        handle.send(Command::Subscribe { window, id, wake })?;
        Ok(Self {
            window,
            id,
            view,
            pointer: Pointer::default(),
            handle,
        })
    }

    fn inject(&self) -> Injector {
        Injector {
            window: self.window,
            handle: self.handle,
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let mut out = self.inject();
        self.pointer.release(&mut out);
        let _ = self.handle.send(Command::Unsubscribe {
            window: self.window,
            id: self.id,
        });
    }
}

impl Session for Capture {
    fn frame(&mut self) -> Result<Option<Frame>, Error> {
        let frame = self.view.frame.lock().unwrap().take();
        if frame.is_some() {
            self.handle.send(Command::Presented {
                window: self.window,
            })?;
        }
        Ok(frame)
    }

    fn touch(&mut self, touch: Touch) -> Result<(), Error> {
        self.button(touch, Button::Left)
    }

    fn button(&mut self, touch: Touch, button: Button) -> Result<(), Error> {
        let mut out = self.inject();
        self.pointer.send(&mut out, touch, button)
    }

    fn scroll(&mut self, x: f32, y: f32, dx: f32, dy: f32) -> Result<(), Error> {
        let mut out = self.inject();
        self.pointer.scroll(&mut out, x, y, dx, dy)
    }

    fn focus(&mut self) -> Result<(), Error> {
        self.handle.send(Command::Focus {
            window: self.window,
        })
    }

    fn close(&mut self) -> Result<(), Error> {
        self.handle.send(Command::Close {
            window: self.window,
        })
    }

    fn resize(&mut self, width: u32, height: u32) -> Result<(), Error> {
        let size = |v: u32| i32::try_from(v.clamp(1, 16384)).unwrap_or(1);
        self.handle.send(Command::Resize {
            window: self.window,
            width: size(width),
            height: size(height),
        })
    }

    fn minimized(&self) -> bool {
        self.view.minimized.load(Ordering::Acquire)
    }

    fn closed(&self) -> bool {
        self.view.closed.load(Ordering::Acquire)
    }

    fn typing(&self) -> bool {
        self.handle.shared.typing.load(Ordering::Acquire) == self.window
    }

    fn size_limits(&self) -> Option<SizeLimits> {
        Some(*self.view.limits.lock().unwrap())
    }

    fn cursor(&mut self) -> Option<Arc<Cursor>> {
        let shared = &self.handle.shared;
        (shared.pointed.load(Ordering::Acquire) == self.window)
            .then(|| shared.cursor.lock().unwrap().clone())
            .flatten()
    }

    fn popups(&mut self) -> Vec<Popup> {
        self.view.popups.lock().unwrap().clone()
    }
}

struct Injector {
    window: u64,
    handle: &'static Handle,
}

impl Injector {
    fn send(&self, event: PointerEvent) -> Result<(), Error> {
        self.handle.send(Command::Pointer {
            window: self.window,
            event,
        })
    }
}

impl Inject for Injector {
    fn motion(&mut self, x: f32, y: f32) -> Result<(), Error> {
        self.send(PointerEvent::Motion(x, y))
    }
    fn press(&mut self, button: Button, down: bool) -> Result<(), Error> {
        self.send(PointerEvent::Press(button, down))
    }
    fn wheel(&mut self, vertical: i32, horizontal: i32) -> Result<(), Error> {
        self.send(PointerEvent::Wheel(vertical, horizontal))
    }
}

/// コンポジタのスレッドを始め、ソケットができるまで待つ。
fn start() -> Result<Handle, String> {
    let (ready, started) = mpsc::sync_channel(1);
    let shared = Arc::new(Shared {
        windows: Mutex::new(Vec::new()),
        focused: AtomicU64::new(0),
        pointed: AtomicU64::new(0),
        cursor: Mutex::new(None),
        typing: AtomicU64::new(0),
        generation: AtomicU64::new(0),
    });
    let state_shared = shared.clone();
    thread::Builder::new()
        .name("wayland-compositor".into())
        .spawn(move || {
            let mut event_loop = match setup(state_shared) {
                Ok((event_loop, state, socket, commands)) => {
                    // 待つ側が時間切れで離れていたら、誰にも使われないコンポジタを動かし続けない。
                    if ready.send(Ok((socket, commands))).is_err() {
                        return;
                    }
                    (event_loop, state)
                }
                Err(error) => {
                    let _ = ready.send(Err(error));
                    return;
                }
            };
            let (event_loop, state) = &mut event_loop;
            let result = event_loop.run(None, state, |state| {
                state.popups.cleanup();
                state.update_typing();
                let _ = state.display.flush_clients();
            });
            if let Err(error) = result {
                logger::warn!(
                    "the embedded Wayland compositor stopped",
                    error = error.to_string()
                );
            }
        })
        .map_err(|e| e.to_string())?;
    let (socket, commands) = started
        .recv_timeout(Duration::from_secs(15))
        .map_err(|e| e.to_string())??;
    let x11 = start_xwayland(&socket);
    let (fcitx, xim) = match connect_fcitx(&commands, x11.as_deref()) {
        Ok(xim) => (true, xim),
        Err(error) => {
            logger::info!("fcitx5 is not connected", error = error);
            (false, None)
        }
    };
    logger::info!(
        "started the embedded Wayland compositor",
        socket = socket,
        x11 = x11.as_deref().unwrap_or("none"),
        fcitx = fcitx,
        xim = xim.as_deref().unwrap_or("none")
    );
    Ok(Handle {
        x11,
        fcitx,
        xim,
        socket,
        commands,
        shared,
        subscribers: AtomicU64::new(0),
        icons: Mutex::new(HashMap::new()),
    })
}

/// IME をつなぐ接続を作る。片方の端をコンポジタのクライアント（input-method と仮想キーボードを使える）にし、もう
/// 片方を返す。
fn input_method_stream(commands: &channel::Sender<Command>) -> Result<UnixStream, Error> {
    let (ours, theirs) = UnixStream::pair().map_err(|e| Error(e.to_string()))?;
    commands
        .send(Command::AddInputMethod(ours))
        .map_err(|_| Error("the embedded Wayland compositor stopped".into()))?;
    Ok(theirs)
}

/// IME をコンポジタにつなぐ接続（テストの IME が使う）。
pub(crate) fn connect_input_method() -> Result<UnixStream, Error> {
    input_method_stream(&shared()?.commands)
}

/// ホストで動いている fcitx5 を、コンポジタにもつなぐ（D-Bus で接続を渡す）。fcitx5 はホストの表示サーバーと
/// 同時に、コンポジタの IME（input-method-v2）として働き、変換候補の窓をコンポジタの中に出す。X11 のアプリ向けに、
/// xwayland-satellite の X ディスプレイにも XIM を開かせ、その XIM のサーバー名を返す。ibus は input-method-v2 に
/// 対応していないので、つながない。
fn connect_fcitx(
    commands: &channel::Sender<Command>,
    x11: Option<&str>,
) -> Result<Option<String>, String> {
    const NAME: &str = "org.fcitx.Fcitx5";
    const CONTROLLER: &str = "org.fcitx.Fcitx.Controller1";
    let bus = zbus::blocking::Connection::session().map_err(|e| e.to_string())?;
    // 動いていなければ、D-Bus に起動させない。
    let running = zbus::blocking::fdo::DBusProxy::new(&bus)
        .map_err(|e| e.to_string())?
        .name_has_owner(
            NAME.try_into()
                .map_err(|e: zbus::names::Error| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    if !running {
        return Err("fcitx5 is not running".into());
    }
    let stream = input_method_stream(commands).map_err(|e| e.0)?;
    let fd = zbus::zvariant::OwnedFd::from(std::os::fd::OwnedFd::from(stream));
    bus.call_method(
        Some(NAME),
        "/controller",
        Some(CONTROLLER),
        "OpenWaylandConnectionSocket",
        &(fd,),
    )
    .map_err(|e| e.to_string())?;
    let Some(display) = x11 else {
        return Ok(None);
    };
    if let Err(error) = bus.call_method(
        Some(NAME),
        "/controller",
        Some(CONTROLLER),
        "OpenX11Connection",
        &(display,),
    ) {
        logger::info!(
            "fcitx5 does not serve X11 apps in nyaw",
            error = error.to_string()
        );
        return Ok(None);
    }
    Ok(xim_server(display))
}

/// `display` の XIM のサーバー名（ルートウィンドウの `XIM_SERVERS` の `@server=` の後ろ）。fcitx5 は XIM を開くのに
/// 少しかかるので、出るまで待つ。fcitx5 の XIM の名前は、fcitx5 の `XMODIFIERS` に合わせて変わる（GNOME では
/// `ibus`）ので、起動するアプリの `XMODIFIERS` はこの名前にする。
fn xim_server(display: &str) -> Option<String> {
    use x11rb::{
        connection::Connection as _,
        protocol::xproto::{AtomEnum, ConnectionExt as _},
    };
    let (conn, screen) = x11rb::connect(Some(display)).ok()?;
    let root = conn.setup().roots[screen].root;
    let servers = conn
        .intern_atom(false, b"XIM_SERVERS")
        .ok()?
        .reply()
        .ok()?
        .atom;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        let atoms: Vec<u32> = conn
            .get_property(false, root, servers, AtomEnum::ATOM, 0, 64)
            .ok()
            .and_then(|c| c.reply().ok())
            .and_then(|r| r.value32().map(Iterator::collect))
            .unwrap_or_default();
        for atom in atoms {
            let name = conn.get_atom_name(atom).ok()?.reply().ok()?.name;
            if let Some(server) = String::from_utf8_lossy(&name).strip_prefix("@server=") {
                return Some(server.to_owned());
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    logger::info!("fcitx5 opened no XIM for X11 apps in nyaw");
    None
}

/// X11 のアプリ向けに、xwayland-satellite をコンポジタのクライアントとして始める。Xwayland は、最初の X11 の
/// アプリが接続したときに xwayland-satellite が始める。導入されていなければ、X11 のアプリは使えない。
fn start_xwayland(socket: &str) -> Option<String> {
    let free = |n: &u32| {
        !std::path::Path::new(&format!("/tmp/.X11-unix/X{n}")).exists()
            && !std::path::Path::new(&format!("/tmp/.X{n}-lock")).exists()
    };
    let display = format!(":{}", (10..100).find(free)?);
    let spawned = std::process::Command::new("xwayland-satellite")
        .arg(&display)
        .env("WAYLAND_DISPLAY", socket)
        .env_remove("DISPLAY")
        .stdin(std::process::Stdio::null())
        .spawn();
    match spawned {
        Ok(mut child) => {
            // X のソケットができるまで待つ（できる前に起動した X11 のアプリは接続に失敗する）。
            let path = format!("/tmp/.X11-unix/X{}", &display[1..]);
            let deadline = Instant::now() + Duration::from_secs(5);
            while !std::path::Path::new(&path).exists() {
                if Instant::now() > deadline || child.try_wait().ok().flatten().is_some() {
                    logger::warn!("xwayland-satellite did not start");
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                thread::sleep(Duration::from_millis(10));
            }
            XWAYLAND_RUNNING.store(true, Ordering::Release);
            let name = display.clone();
            let reaper = thread::Builder::new()
                .name("xwayland-reaper".into())
                .spawn(move || {
                    let status = child.wait();
                    // 終了した X のディスプレイを、以後に起動するアプリへ渡さない。
                    XWAYLAND_RUNNING.store(false, Ordering::Release);
                    logger::warn!(
                        "xwayland-satellite exited",
                        display = name,
                        status = format!("{status:?}")
                    );
                });
            if reaper.is_err() {
                XWAYLAND_RUNNING.store(false, Ordering::Release);
            }
            Some(display)
        }
        Err(error) => {
            logger::info!(
                "X11 apps are unavailable without xwayland-satellite",
                error = error.to_string()
            );
            None
        }
    }
}

type Setup = (
    EventLoop<'static, State>,
    State,
    String,
    channel::Sender<Command>,
);

fn setup(shared: Arc<Shared>) -> Result<Setup, String> {
    let err = |e: &dyn std::fmt::Display| e.to_string();
    let event_loop: EventLoop<State> = EventLoop::try_new().map_err(|e| err(&e))?;
    let display: Display<State> = Display::new().map_err(|e| err(&e))?;
    let dh = display.handle();
    let handle = event_loop.handle();

    let listener = ListeningSocketSource::new_auto().map_err(|e| err(&e))?;
    let socket = listener.socket_name().to_string_lossy().into_owned();
    handle
        .insert_source(listener, |stream, _, state| {
            if let Err(error) = state
                .display
                .insert_client(stream, Arc::new(ClientState::default()))
            {
                logger::warn!("cannot accept a Wayland client", error = error.to_string());
            }
        })
        .map_err(|e| err(&e))?;
    handle
        .insert_source(
            Generic::new(display, Interest::READ, IoMode::Level),
            |_, display, state| {
                // SAFETY: Display はこの source の外で破棄しない。
                // 失敗してもイベントループは止めない（止めると、すべてのアプリが表示先を失う）。
                if let Err(error) = unsafe { display.get_mut().dispatch_clients(state) } {
                    logger::warn!("cannot dispatch Wayland clients", error = error.to_string());
                }
                Ok(PostAction::Continue)
            },
        )
        .map_err(|e| err(&e))?;
    let (commands, receiver) = channel::channel::<Command>();
    handle
        .insert_source(receiver, |event, _, state| {
            if let channel::Event::Msg(command) = event {
                state.command(command);
            }
        })
        .map_err(|e| err(&e))?;

    let mut seat_state = SeatState::new();
    let mut seat = seat_state.new_wl_seat(&dh, "nyaw");
    let pointer = seat.add_pointer();
    let keyboard = add_keyboard(&mut seat)?;
    let output = Output::new(
        "nyaw".into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "nyaw".into(),
            model: "VR".into(),
        },
    );
    let _global = output.create_global::<State>(&dh);
    let mode = Mode {
        size: DEFAULT_SIZE.into(),
        refresh: 90_000,
    };
    output.change_current_state(
        Some(mode),
        Some(Transform::Normal),
        Some(Scale::Integer(1)),
        Some((0, 0).into()),
    );
    output.set_preferred(mode);
    // IME の入力を受け取り、キーを送れるので、nyaw がつないだ IME（[`connect_input_method`]）だけに見せる。
    let ime = |client: &Client| client.get_data::<ClientState>().is_some_and(|c| c.ime);

    let state = State {
        compositor: CompositorState::new::<State>(&dh),
        xdg_shell: XdgShellState::new::<State>(&dh),
        _decoration: XdgDecorationState::new::<State>(&dh),
        shm: ShmState::new::<State>(&dh, vec![]),
        _outputs: OutputManagerState::new_with_xdg_output::<State>(&dh),
        _viewporter: ViewporterState::new::<State>(&dh),
        data_device: DataDeviceState::new::<State>(&dh),
        seat_state,
        seat,
        pointer,
        keyboard,
        output,
        cursor: CursorImageStatus::default_named(),
        popups: PopupManager::default(),
        windows: Vec::new(),
        next_id: FIRST_ID,
        pointed: None,
        pointer_window: None,
        last_motion: HashMap::new(),
        shared,
        display: dh.clone(),
        started: Instant::now(),
        _text_input: TextInputManagerState::new::<State>(&dh),
        _input_method: InputMethodManagerState::new::<State, _>(&dh, ime),
        _virtual_keyboard: VirtualKeyboardManagerState::new::<State, _>(&dh, ime),
        ime_popup: None,
        preedit: (false, None),
        text_fields: Vec::new(),
        base_keymap: None,
        extra_chars: Vec::new(),
        host_clipboard: super::clipboard::available(),
        selections: Arc::new(AtomicU64::new(0)),
        commands: commands.clone(),
    };
    state.offer_host();
    Ok((event_loop, state, socket, commands))
}

/// キーボードを、OS キーボードとして報告する配列（`keyboard::detect_layout`）で作る。
fn add_keyboard(seat: &mut Seat<State>) -> Result<KeyboardHandle<State>, String> {
    let layout = super::keyboard::system_layout();
    let (name, variant) = layout.unwrap_or_default();
    seat.add_keyboard(
        XkbConfig {
            layout: &name,
            variant: &variant,
            ..XkbConfig::default()
        },
        REPEAT.0,
        REPEAT.1,
    )
    .or_else(|_| seat.add_keyboard(XkbConfig::default(), REPEAT.0, REPEAT.1))
    .map_err(|e| e.to_string())
}

/// コンポジタのウィンドウ。
struct Managed {
    id: u64,
    window: Window,
    view: Arc<View>,
    /// 画像を受け取る配信（[`Command::Subscribe`] の ID と起こし方）。
    subscribers: Vec<(u64, Wake)>,
    /// アプリが描き直した後、まだ画像にしていない。
    dirty: bool,
    /// 取得元の一覧に載せたタイトルと app_id（[`listing`]）。
    listed: Option<(String, String)>,
    /// 親のウィンドウ（xdg_toplevel.set_parent。ダイアログなど）。親のあるウィンドウは一覧に載せず、親の配信に
    /// メニューと同じく重ねて映す（[`State::dialogs`]）。
    parent: Option<u64>,
}

pub(crate) struct State {
    compositor: CompositorState,
    xdg_shell: XdgShellState,
    _decoration: XdgDecorationState,
    shm: ShmState,
    _outputs: OutputManagerState,
    /// xwayland-satellite が要る。
    // ponytail: 画像を重ねるときに、viewport による拡大縮小と切り抜きは反映しない（倍率 1 の出力では使われない）。
    _viewporter: ViewporterState,
    data_device: DataDeviceState,
    seat_state: SeatState<State>,
    seat: Seat<State>,
    pointer: PointerHandle<State>,
    keyboard: KeyboardHandle<State>,
    output: Output,
    /// アプリが指定したカーソル。
    cursor: CursorImageStatus,
    popups: PopupManager,
    windows: Vec<Managed>,
    next_id: u64,
    /// ポインタが指しているウィンドウ（ダイアログを含む）と、指しているのがメニューか。
    pointed: Option<(u64, bool)>,
    /// シートのポインタが最後に動いた配信のウィンドウ。
    pointer_window: Option<u64>,
    /// 配信のウィンドウごとの、最後のポインタの位置。両手が別のウィンドウを指すとき、押す前にシートのポインタを
    /// そのウィンドウへ戻すために使う。
    last_motion: HashMap<u64, (f32, f32)>,
    shared: Arc<Shared>,
    display: DisplayHandle,
    started: Instant,
    _text_input: TextInputManagerState,
    _input_method: InputMethodManagerState,
    /// IME が、処理しなかったキーをアプリへ返すのに使う。
    _virtual_keyboard: VirtualKeyboardManagerState,
    /// IME の変換候補の窓。フォーカスのあるウィンドウのメニューとして配信に渡す。
    ime_popup: Option<ImePopup>,
    /// IME が変換中の文字列を出している（確定済みの値と、次の確定で反映する値）。
    preedit: (bool, Option<bool>),
    /// アプリの文字入力欄（text-input-v3）と、有効にしたか（次の commit で反映する値と、反映した値）。smithay は
    /// IME がつながっていないと有効化を捨てるので、仮想キーボードを出すために自前でも記録する（[`State::update_typing`]）。
    text_fields: Vec<(ZwpTextInputV3, Option<bool>, bool)>,
    /// 文字を足す前の配列（最初に文字列を送るときに覚える）。
    base_keymap: Option<String>,
    /// 配列の空いたキーに足した文字（[`super::keyboard::extend_keymap`]）。
    extra_chars: Vec<char>,
    /// ホストのクリップボードと結ぶ（ホストの表示サーバーがある）。
    host_clipboard: bool,
    /// アプリがコピーした回数。古いコピーの中身で、新しいコピーを上書きしないようにする。
    selections: Arc<AtomicU64>,
    commands: channel::Sender<Command>,
}

impl State {
    fn time(&self) -> u32 {
        self.started.elapsed().as_millis() as u32
    }

    fn window(&mut self, id: u64) -> Option<&mut Managed> {
        self.windows.iter_mut().find(|w| w.id == id)
    }

    /// `id` の親をたどった、親の無いウィンドウ（親が閉じていれば、そこで止める）。
    fn root_of(&self, mut id: u64) -> u64 {
        // 親子が輪になっていても止まるよう、ウィンドウの数だけたどる。
        for _ in 0..self.windows.len() {
            match self
                .windows
                .iter()
                .find(|w| w.id == id)
                .and_then(|w| w.parent)
                .filter(|p| self.windows.iter().any(|w| w.id == *p))
            {
                Some(parent) => id = parent,
                None => break,
            }
        }
        id
    }

    /// `root` の上に重ねて映すダイアログ（`root` を親にたどれるウィンドウ。開いた順）と、`root` の範囲の左上からの
    /// 位置。ダイアログは `root` の範囲の中央に置く（Wayland のアプリは自分の位置を決められない）。
    fn dialogs(&self, root: u64) -> Vec<(Window, Point<i32, Logical>)> {
        let Some(size) = self
            .windows
            .iter()
            .find(|w| w.id == root)
            .map(|w| w.window.geometry().size)
        else {
            return Vec::new();
        };
        self.windows
            .iter()
            .filter(|w| w.id != root && w.parent.is_some() && self.root_of(w.id) == root)
            .filter(|w| w.window.toplevel().is_some_and(|t| mapped(t.wl_surface())))
            .map(|w| {
                let own = w.window.geometry().size;
                let at = Point::from(((size.w - own.w) / 2, (size.h - own.h) / 2));
                (w.window.clone(), at)
            })
            .collect()
    }

    /// `root` を操作するときに入力を受けるウィンドウ（いちばん手前のダイアログ。無ければ `root`）。
    fn front(&self, root: u64) -> u64 {
        self.windows
            .iter()
            .rev()
            .find(|w| {
                w.id != root
                    && w.parent.is_some()
                    && self.root_of(w.id) == root
                    && w.window.toplevel().is_some_and(|t| mapped(t.wl_surface()))
            })
            .map_or(root, |w| w.id)
    }

    /// 最小化を頼んだウィンドウを戻す。xdg-shell には最小化の状態が無いので、アプリは自分で最小化したつもりのまま
    /// 描画を止めていることがある（Qt）。configure を送ると、アプリは送った状態（最小化を含まない）に合わせ直す。
    fn restore(&mut self, id: u64) {
        let Some(w) = self.window(id) else {
            return;
        };
        if let Some(toplevel) = w.window.toplevel()
            && toplevel.is_initial_configure_sent()
        {
            toplevel.send_configure();
        }
    }

    /// 文字入力欄（text-input-v3）を有効にしている、キーボードのフォーカスのあるウィンドウを、配信が読めるように
    /// する（仮想キーボードを出す）。
    fn update_typing(&self) {
        let surface = self.keyboard.current_focus().filter(|focus| {
            self.text_fields
                .iter()
                .any(|(field, _, on)| *on && field.id().same_client_as(&focus.id()))
        });
        let id = surface
            .map(|s| {
                let mut root = s;
                while let Some(parent) = get_parent(&root) {
                    root = parent;
                }
                root
            })
            .and_then(|root| {
                self.windows
                    .iter()
                    .find(|w| w.window.toplevel().is_some_and(|t| *t.wl_surface() == root))
            })
            .map_or(0, |w| self.root_of(w.id));
        self.shared.typing.store(id, Ordering::Release);
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Subscribe { window, id, wake } => {
                if let Some(w) = self.window(window) {
                    w.subscribers.push((id, wake));
                    w.dirty = true;
                }
                self.present(window);
            }
            Command::Unsubscribe { window, id } => {
                if let Some(w) = self.window(window) {
                    w.subscribers.retain(|(s, _)| *s != id);
                }
            }
            Command::Presented { window } => self.present(window),
            Command::Pointer { window, event } => self.pointer(window, event),
            Command::Focus { window } => self.focus(Some(self.front(window))),
            Command::Restore { window } => self.restore(window),
            Command::Blur => self.focus(None),
            Command::Close { window } => {
                if let Some(toplevel) = self
                    .window(window)
                    .and_then(|w| w.window.toplevel().cloned())
                {
                    toplevel.send_close();
                }
            }
            Command::Resize {
                window,
                width,
                height,
            } => {
                if let Some(toplevel) = self
                    .window(window)
                    .and_then(|w| w.window.toplevel().cloned())
                {
                    // アプリが申告した範囲に収める（範囲の外の大きさを伝えても、アプリはその大きさにしない）。
                    let limits = size_limits(toplevel.wl_surface());
                    let fit = |v: i32, lo: u32, hi: u32| {
                        let v = v.max(lo as i32);
                        if hi > 0 { v.min(hi as i32) } else { v }
                    };
                    let (width, height) = (
                        fit(width, limits.min.0, limits.max.0),
                        fit(height, limits.min.1, limits.max.1),
                    );
                    toplevel.with_pending_state(|s| s.size = Some((width, height).into()));
                    if toplevel.is_initial_configure_sent() {
                        toplevel.send_pending_configure();
                    }
                }
            }
            Command::Keys(keys) => self.keys(&keys),
            Command::Text(text) => self.text(&text),
            Command::CopyToHost(n) => self.copy_to_host(n),
            Command::OfferHost(n) => {
                if self.selections.load(Ordering::Acquire) == n {
                    self.offer_host();
                }
            }
            Command::AddInputMethod(stream) => {
                let client = Arc::new(ClientState {
                    ime: true,
                    ..ClientState::default()
                });
                if let Err(error) = self.display.insert_client(stream, client) {
                    logger::warn!("cannot connect the input method", error = error.to_string());
                }
            }
        }
    }

    /// 貼り付けをホストのクリップボードから読むようにする（[`SelectionHandler::send_selection`]）。
    fn offer_host(&self) {
        if self.host_clipboard {
            let types = TEXT_TYPES.map(String::from).to_vec();
            set_data_device_selection(&self.display, &self.seat, types, ());
        }
    }

    /// アプリがコピーしたテキストを読んでホストに置き、以後の貼り付けをホストから読むようにする。テキストの無い
    /// コピー（画像など）はホストへ渡さず、nyaw の中のアプリの間でだけ貼り付けられる。
    fn copy_to_host(&self, n: u64) {
        let Ok((mut reader, writer)) = std::io::pipe() else {
            return;
        };
        let sent = TEXT_TYPES.iter().any(|mime| {
            let Ok(fd) = writer.try_clone() else {
                return false;
            };
            request_data_device_client_selection(&self.seat, (*mime).into(), fd.into()).is_ok()
        });
        drop(writer);
        if !sent {
            return;
        }
        let selections = self.selections.clone();
        let commands = self.commands.clone();
        let _ = thread::Builder::new()
            .name("clipboard-copy".into())
            .spawn(move || {
                let read = read_with_deadline(&mut reader, COPY_TIMEOUT, 16 << 20);
                if let Some(text) = read
                    && selections.load(Ordering::Acquire) == n
                {
                    super::clipboard::write(&text);
                    let _ = commands.send(Command::OfferHost(n));
                }
            });
    }

    /// 文字列を、IME が受け持っている文字入力欄（text-input-v3）へ確定した文字列として送る。欄が無ければ `false`。
    /// IME が無いときは、アプリが欄を有効にしてもコンポジタには伝わらない（smithay は IME へ中継するだけ）ので、
    /// キーで送る。
    fn commit_text(&mut self, text: &str) -> bool {
        // IME が変換中なら、IME より先に文字列が届いて順が入れ替わらないよう、キーで送って IME に順に処理させる
        // （IME は変換中の文字列を確定してから、IME を切っていればキーをそのままアプリへ返す）。
        if self.preedit.0 {
            return false;
        }
        let input = self.seat.text_input().clone();
        let mut sent = false;
        input.with_active_text_input(|t, _| {
            t.commit_string(Some(text.into()));
            sent = true;
        });
        if sent {
            input.done(false);
        }
        sent
    }

    /// IME の変換候補の窓を出している、フォーカスのあるウィンドウを描き直す。
    fn redraw_ime_parent(&mut self, popup: &ImePopup) {
        let Some(parent) = popup.get_parent() else {
            return;
        };
        let mut root = parent.surface.clone();
        while let Some(p) = get_parent(&root) {
            root = p;
        }
        if let Some(id) = self.managed_by_surface(&root) {
            self.redrawn(id);
        }
    }

    /// 最上位の面が `root` のウィンドウ。
    fn managed_by_surface(&self, root: &WlSurface) -> Option<u64> {
        self.windows
            .iter()
            .find(|w| w.window.toplevel().is_some_and(|t| t.wl_surface() == root))
            .map(|w| w.id)
    }

    /// 配信が画像を取り込んだ（か、配信が始まった）。描き直しがあれば画像にし、アプリに次の描画を許す（重ねて
    /// 映すダイアログにも）。
    fn present(&mut self, id: u64) {
        let time = Duration::from_millis(self.time().into());
        let output = self.output.clone();
        let dialogs = self.dialogs(id);
        let ime = self.ime_popup.clone();
        let Some(w) = self.windows.iter_mut().find(|w| w.id == id) else {
            return;
        };
        if w.dirty && !w.subscribers.is_empty() {
            w.dirty = false;
            w.publish_frame(&dialogs, ime.as_ref());
        }
        send_frames(&w.window, &dialogs, &output, time);
    }

    /// 描き直した `id` のウィンドウ（ダイアログなら、重ねて映す親）。配信が画像を待っていれば（前の画像を取り込み
    /// 済みなら）すぐ画像にする。
    fn redrawn(&mut self, id: u64) {
        let time = Duration::from_millis(self.time().into());
        let output = self.output.clone();
        let id = self.root_of(id);
        let dialogs = self.dialogs(id);
        let ime = self.ime_popup.clone();
        let Some(w) = self.windows.iter_mut().find(|w| w.id == id) else {
            return;
        };
        w.dirty = true;
        if w.subscribers.is_empty() {
            return;
        }
        // メニューは小さいので、映像の取り込みを待たずに描き直す。
        *w.view.popups.lock().unwrap() = render_popups(&w.window, &dialogs, ime.as_ref());
        if w.view.frame.lock().unwrap().is_some() {
            return;
        }
        w.dirty = false;
        if !w.publish_frame(&dialogs, ime.as_ref()) {
            // 画像にできなければ、配信が画像を取り込む通知（`Presented`）は来ない。アプリの描画の許可を止めない。
            send_frames(&w.window, &dialogs, &output, time);
        }
    }

    /// 配信の `id` のウィンドウの、範囲の左上からの位置 `at` にある面。手前のダイアログから順に探す。返すのは、面を
    /// 持つウィンドウ、面とその左上の位置（`id` の面の座標）、面がメニュー（xdg_popup）か。
    fn surface_at(
        &self,
        id: u64,
        at: Point<f64, Logical>,
    ) -> Option<(u64, WlSurface, Point<f64, Logical>, bool)> {
        let root = self.windows.iter().find(|w| w.id == id)?;
        let origin = root.window.geometry().loc;
        let dialogs = self.dialogs(id);
        let layers = dialogs
            .iter()
            .rev()
            .map(|(d, offset)| (d, origin + *offset - d.geometry().loc))
            .chain(std::iter::once((&root.window, Point::from((0, 0)))));
        for (window, base) in layers {
            let local = at + origin.to_f64() - base.to_f64();
            if let Some((surface, place)) = window.surface_under(local, WindowSurfaceType::ALL) {
                let owner = window
                    .toplevel()
                    .and_then(|t| self.managed_by_surface(t.wl_surface()))
                    .unwrap_or(id);
                let mut top = surface.clone();
                while let Some(parent) = get_parent(&top) {
                    top = parent;
                }
                let menu = get_role(&top) == Some(smithay::wayland::shell::xdg::XDG_POPUP_ROLE);
                return Some((owner, surface, (base + place).to_f64(), menu));
            }
        }
        None
    }

    fn pointer(&mut self, id: u64, event: PointerEvent) {
        let Some(w) = self.windows.iter().find(|w| w.id == id) else {
            return;
        };
        let window = w.window.clone();
        let serial = SERIAL_COUNTER.next_serial();
        let time = self.time();
        let pointer = self.pointer.clone();
        match event {
            PointerEvent::Motion(x, y) => {
                self.shared.pointed.store(id, Ordering::Release);
                self.pointer_window = Some(id);
                self.last_motion.insert(id, (x, y));
                let geometry = window.geometry();
                let at = Point::<f64, Logical>::from((
                    position(x, geometry.size.w),
                    position(y, geometry.size.h),
                ));
                let location = geometry.loc.to_f64() + at;
                let under = self.surface_at(id, at);
                self.pointed = under.as_ref().map(|(owner, _, _, menu)| (*owner, *menu));
                let focus = under.map(|(_, surface, place, _)| (surface, place));
                pointer.motion(
                    self,
                    focus,
                    &MotionEvent {
                        location,
                        serial,
                        time,
                    },
                );
            }
            PointerEvent::Press(button, down) => {
                // シートのポインタは一つなので、別の手が別のウィンドウの上で動かしたあとは、そのウィンドウを指して
                // いる。押す手のウィンドウへ戻してから押す（戻さないと、他方のウィンドウが押される）。
                if self.pointer_window != Some(id)
                    && let Some((x, y)) = self.last_motion.get(&id).copied()
                {
                    self.pointer(id, PointerEvent::Motion(x, y));
                }
                // 押した所のウィンドウ（ダイアログを含む）にフォーカスを移す。メニューを押したときは移さない
                // （メニューのフォーカスを外すと、アプリはメニューを閉じることがある）。
                match self.pointed {
                    Some((_, true)) => {}
                    Some((owner, false)) if down => self.focus(Some(owner)),
                    _ if down => self.focus(Some(self.front(id))),
                    _ => {}
                }
                pointer.button(
                    self,
                    &ButtonEvent {
                        serial,
                        time,
                        button: match button {
                            Button::Left => 0x110,
                            Button::Right => 0x111,
                            Button::Middle => 0x112,
                        },
                        state: if down {
                            smithay::backend::input::ButtonState::Pressed
                        } else {
                            smithay::backend::input::ButtonState::Released
                        },
                    },
                );
            }
            PointerEvent::Wheel(vertical, horizontal) => {
                use smithay::backend::input::{Axis, AxisSource};
                // 上・右が正の値を、Wayland の軸（下・右が正、1 ノッチは 15）にする。
                let mut frame = AxisFrame::new(time).source(AxisSource::Wheel);
                if vertical != 0 {
                    frame = frame
                        .value(Axis::Vertical, f64::from(-vertical) * 15.0)
                        .v120(Axis::Vertical, -vertical * 120);
                }
                if horizontal != 0 {
                    frame = frame
                        .value(Axis::Horizontal, f64::from(horizontal) * 15.0)
                        .v120(Axis::Horizontal, horizontal * 120);
                }
                pointer.axis(self, frame);
            }
        }
        pointer.frame(self);
    }

    /// キーボードのフォーカスを `id` のウィンドウに移す（`None` で外す）。フォーカスのあるウィンドウを前面にする
    /// （xdg_toplevel の activated）。
    /// ダイアログにフォーカスがある間も、OS キーボードの入力先としては親（配信しているウィンドウ）を報告する。
    fn focus(&mut self, id: Option<u64>) {
        let surface = id
            .and_then(|id| self.windows.iter().find(|w| w.id == id))
            .and_then(|w| w.window.toplevel().map(|t| t.wl_surface().clone()));
        let id = surface.as_ref().and(id);
        self.shared
            .focused
            .store(id.map_or(0, |id| self.root_of(id)), Ordering::Release);
        for w in &self.windows {
            if let Some(toplevel) = w.window.toplevel() {
                let active = Some(w.id) == id;
                let changed = toplevel.with_pending_state(|s| {
                    let was = s.states.contains(xdg_toplevel::State::Activated);
                    if active {
                        s.states.set(xdg_toplevel::State::Activated);
                    } else {
                        s.states.unset(xdg_toplevel::State::Activated);
                    }
                    was != active
                });
                if changed && toplevel.is_initial_configure_sent() {
                    toplevel.send_pending_configure();
                }
            }
        }
        let keyboard = self.keyboard.clone();
        keyboard.set_focus(self, surface, SERIAL_COUNTER.next_serial());
    }

    fn key(&mut self, code: u16, down: bool) {
        let keyboard = self.keyboard.clone();
        let time = self.time();
        keyboard.input::<(), _>(
            self,
            Keycode::new(u32::from(code) + 8),
            if down {
                smithay::backend::input::KeyState::Pressed
            } else {
                smithay::backend::input::KeyState::Released
            },
            SERIAL_COUNTER.next_serial(),
            time,
            |_, _, _| FilterResult::Forward,
        );
    }

    fn keys(&mut self, keys: &[KeyEvent]) {
        for key in keys {
            self.key(key.code, key.down);
        }
    }

    /// 文字列を送る。フォーカスのあるアプリに有効な文字入力欄（text-input-v3）があれば、確定した文字列として送る。
    /// 無ければキーで送る。今の配列に無い文字は、配列の空いたキーに足してから、そのキーで送る。足した文字は配列に
    /// 残す。送った直後に配列を戻すと、X11 のアプリ（Xwayland）はキーを戻した後の配列で読んで別の文字にするため。
    fn text(&mut self, text: &str) {
        if self.commit_text(text) {
            return;
        }
        let keyboard = self.keyboard.clone();
        let current = keyboard.with_xkb_state(self, |context| {
            let xkb = context.xkb().lock().unwrap();
            // SAFETY: 配列を文字列にするだけで、参照を残さない。
            unsafe { xkb.keymap() }.get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1)
        });
        let base = self
            .base_keymap
            .get_or_insert_with(|| current.clone())
            .clone();
        let Some(mut layout) = super::keyboard::Layout::parse(&current) else {
            return;
        };
        let mut missing: Vec<char> = Vec::new();
        for c in text.chars() {
            if layout.find(super::keyboard::keysym(c)).is_none() && !missing.contains(&c) {
                missing.push(c);
            }
        }
        if !missing.is_empty() {
            let mut extra = [self.extra_chars.as_slice(), &missing].concat();
            let keymap = super::keyboard::extend_keymap(&base, &extra).or_else(|| {
                extra = missing.clone();
                super::keyboard::extend_keymap(&base, &extra)
            });
            let Some(keymap) = keymap else {
                // 空いたキーより文字の種類が多い。半分ずつ送る。
                // ponytail: 足した文字を入れ替えるので、X11 のアプリは前半の文字を入れ替えた後の配列で読むことがある。
                let chars: Vec<char> = text.chars().collect();
                if chars.len() > 1 {
                    let (head, tail) = chars.split_at(chars.len() / 2);
                    self.text(&head.iter().collect::<String>());
                    self.text(&tail.iter().collect::<String>());
                } else {
                    logger::warn!("cannot send text to an embedded window: no spare key");
                }
                return;
            };
            if let Err(error) = keyboard.set_keymap_from_string(self, keymap.clone()) {
                logger::warn!(
                    "cannot send text to an embedded window",
                    error = error.to_string()
                );
                return;
            }
            self.extra_chars = extra;
            let Some(extended) = super::keyboard::Layout::parse(&keymap) else {
                return;
            };
            layout = extended;
        }
        let taps: Vec<KeyEvent> = text
            .chars()
            .filter_map(|c| {
                let (code, level) = layout.find(super::keyboard::keysym(c))?;
                Some(super::keyboard::level_tap(code, level))
            })
            .flatten()
            .collect();
        self.keys(&taps);
    }

    /// 配信に渡すカーソルを、アプリの指定に合わせる。名前で指定したカーソル（cursor-shape）は提供していないので、
    /// 届くのは画像か、隠す指定だけである。
    fn update_cursor(&self) {
        let cursor = match &self.cursor {
            CursorImageStatus::Surface(surface) => render_cursor(surface).map(Arc::new),
            CursorImageStatus::Hidden | CursorImageStatus::Named(_) => None,
        };
        let mut shared = self.shared.cursor.lock().unwrap();
        // 変わっていなければ同じ Arc のまま残す（配信のワーカーは変化を比べて伝える）。
        if shared.as_deref() != cursor.as_deref() {
            *shared = cursor;
        }
    }

    /// ウィンドウの一覧を、配信と取得元の一覧が読む形にする。ダイアログ（親のあるウィンドウ）は親の配信に重ねて
    /// 映すので、載せない。
    fn publish(&self) {
        let listed: Vec<Listed> = self
            .windows
            .iter()
            .filter(|w| self.root_of(w.id) == w.id)
            .filter_map(|w| {
                let (title, app_id) = w.listed.clone()?;
                Some(Listed {
                    id: w.id,
                    title,
                    app_id,
                    view: w.view.clone(),
                })
            })
            .collect();
        let mut shared = self.shared.windows.lock().unwrap();
        let same = shared.len() == listed.len()
            && shared
                .iter()
                .zip(&listed)
                .all(|(a, b)| a.id == b.id && a.title == b.title && a.app_id == b.app_id);
        *shared = listed;
        if !same {
            self.shared.generation.fetch_add(1, Ordering::AcqRel);
        }
    }
}

/// 一覧に載せるタイトルと app_id。まだ何も描いていないウィンドウは、配信できないので載せない（`None`）。
fn listing(window: &Window) -> Option<(String, String)> {
    let surface = window.toplevel()?.wl_surface();
    if !mapped(surface) {
        return None;
    }
    Some(with_states(surface, |states| {
        states
            .data_map
            .get::<XdgToplevelSurfaceData>()
            .map(|d| {
                let d = d.lock().unwrap();
                (
                    d.title.clone().unwrap_or_default(),
                    d.app_id.clone().unwrap_or_default(),
                )
            })
            .unwrap_or_default()
    }))
}

/// 0〜1 の座標を、`size` 画素の範囲の位置にする。1 は範囲の最後の画素の中に置く（範囲の外へ出てポインタが離れない
/// ように）。範囲の外（取得元の外へはみ出したメニューを指す値）は、そのまま外の位置にする。
fn position(v: f32, size: i32) -> f64 {
    let at = f64::from(v) * f64::from(size);
    if (0.0..=1.0).contains(&v) {
        at.min(f64::from(size) - 0.5).max(0.0)
    } else {
        at
    }
}

/// アプリが申告した大きさの範囲（xdg_toplevel.set_min_size・set_max_size。0 は制限が無い）。
fn size_limits(surface: &WlSurface) -> SizeLimits {
    with_states(surface, |states| {
        let mut cached = states.cached_state.get::<SurfaceCachedState>();
        let current = cached.current();
        let px = |v: i32| v.max(0) as u32;
        SizeLimits {
            min: (px(current.min_size.w), px(current.min_size.h)),
            max: (px(current.max_size.w), px(current.max_size.h)),
        }
    })
}

/// `surface` に画像が付いている。
fn mapped(surface: &WlSurface) -> bool {
    with_renderer_surface_state(surface, |s| s.buffer().is_some()).unwrap_or(false)
}

impl Managed {
    /// 画像を作って配信に渡す。`dialogs` は重ねて映すダイアログ（[`State::dialogs`]）。
    /// 画像にして配信へ渡す。画像にできなければ（範囲が空か大きすぎる）、何もせず偽を返す。
    fn publish_frame(
        &self,
        dialogs: &[(Window, Point<i32, Logical>)],
        ime: Option<&ImePopup>,
    ) -> bool {
        let Some(frame) = render(&self.window) else {
            return false;
        };
        *self.view.frame.lock().unwrap() = Some(frame);
        *self.view.popups.lock().unwrap() = render_popups(&self.window, dialogs, ime);
        for (_, wake) in &self.subscribers {
            wake.wake();
        }
        true
    }
}

/// ウィンドウと重ねて映すダイアログのアプリに、次の描画を許す（フレームコールバックを返す）。
fn send_frames(
    window: &Window,
    dialogs: &[(Window, Point<i32, Logical>)],
    output: &Output,
    time: Duration,
) {
    for window in std::iter::once(window).chain(dialogs.iter().map(|(d, _)| d)) {
        window.send_frame(output, time, Some(Duration::ZERO), |_, _| {
            Some(output.clone())
        });
    }
}

/// ウィンドウを、ウィンドウの範囲（xdg の window geometry）の RGBA の画像にする。メニューは含めない（[`render_popups`]）。
// ponytail: 共有メモリの画像を CPU で重ねる。DMA-BUF の画像は扱わない（GPU で描くアプリは linux-dmabuf で対応する）。
fn render(window: &Window) -> Option<Frame> {
    let canvas = draw(window.toplevel()?.wl_surface(), window.geometry())?;
    Frame::new(canvas.width, canvas.height, canvas.rgba).ok()
}

/// 重ねて映す面と、その範囲（面の座標）を置く位置（ウィンドウの範囲の左上から）。
type Part = (WlSurface, Point<i32, Logical>, Rectangle<i32, Logical>);

/// ウィンドウの手前に出ているメニュー（xdg_popup）、ダイアログ（`dialogs`。[`State::dialogs`]）とそのメニュー、
/// IME の変換候補の窓を、1 つずつ画像にする（手前のものから順に）。位置と大きさは、ウィンドウの範囲の幅・高さを 1 と
/// した値。
fn render_popups(
    window: &Window,
    dialogs: &[(Window, Point<i32, Logical>)],
    ime: Option<&ImePopup>,
) -> Vec<Popup> {
    let Some(root) = window.toplevel().map(|t| t.wl_surface().clone()) else {
        return Vec::new();
    };
    let size = window.geometry().size;
    if size.w <= 0 || size.h <= 0 {
        return Vec::new();
    }
    // 重ねる面: ウィンドウ自身（左上は範囲の左上）と、ダイアログ（範囲の中の位置）。奥から順に。
    let layers: Vec<(&Window, WlSurface, Point<i32, Logical>)> =
        std::iter::once((window, root, Point::from((0, 0))))
            .chain(
                dialogs
                    .iter()
                    .filter_map(|(d, at)| Some((d, d.toplevel()?.wl_surface().clone(), *at))),
            )
            .collect();
    let mut parts: Vec<Part> = Vec::new();
    for (i, (layer, surface, at)) in layers.iter().enumerate() {
        if i > 0 {
            // ダイアログ自身。範囲（window geometry）を描く。
            parts.push((surface.clone(), *at, layer.geometry()));
        }
        parts.extend(
            PopupManager::popups_for_surface(surface)
                .filter(|(popup, _)| popup.alive() && mapped(popup.wl_surface()))
                .map(|(popup, location)| {
                    // window geometry を指定しないメニューは、サーフェスの外接矩形をメニューの範囲とする。
                    let geometry = Some(popup.geometry())
                        .filter(|g| !g.is_empty())
                        .unwrap_or_else(|| bbox_from_surface_tree(popup.wl_surface(), (0, 0)));
                    (popup.wl_surface().clone(), *at + location, geometry)
                }),
        );
    }
    // 変換候補の窓は、文字のカーソル（アプリが伝えた矩形）の真下に出す。
    // ponytail: 文字入力欄がサブサーフェスにある場合、その位置のずれは足さない（GTK、Qt、ブラウザーは最上位の面に描く）。
    if let Some(p) = ime.filter(|p| p.alive() && mapped(p.wl_surface()))
        && let Some(parent) = p.get_parent()
        && let Some((layer, _, at)) = layers.iter().find(|(_, s, _)| *s == parent.surface)
    {
        let rect = p.text_input_rectangle();
        let place = *at + rect.loc + Point::from((0, rect.size.h)) - layer.geometry().loc;
        let geometry = bbox_from_surface_tree(p.wl_surface(), (0, 0));
        parts.push((p.wl_surface().clone(), place, geometry));
    }
    let mut popups: Vec<Popup> = parts
        .into_iter()
        .filter_map(|(surface, location, geometry)| {
            let canvas = draw(&surface, geometry)?;
            let (w, h) = (f64::from(size.w), f64::from(size.h));
            Some(Popup {
                id: popup_id(&surface),
                area: [
                    (f64::from(location.x) / w) as f32,
                    (f64::from(location.y) / h) as f32,
                    (f64::from(geometry.size.w) / w) as f32,
                    (f64::from(geometry.size.h) / h) as f32,
                ],
                image: Icon {
                    width: canvas.width,
                    height: canvas.height,
                    rgba: canvas.rgba.into(),
                },
            })
        })
        .collect();
    popups.reverse();
    popups
}

/// アプリがコピーしたテキストを読み終える（書き込み側を閉じる）までの待ちの上限。閉じないアプリのために、読む
/// スレッドが残り続けないようにする。
const COPY_TIMEOUT: Duration = Duration::from_secs(10);

/// `reader` を、書き込み側が閉じるまで UTF-8 の文字列として読む。`limit` バイトを超えるか、`timeout` までに閉じない
/// か、UTF-8 でなければ `None`。
fn read_with_deadline(
    reader: &mut std::io::PipeReader,
    timeout: Duration,
    limit: usize,
) -> Option<String> {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use std::io::Read;
    let deadline = Instant::now() + timeout;
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let left = deadline.checked_duration_since(Instant::now())?;
        let wait = Timespec {
            tv_sec: left.as_secs() as _,
            tv_nsec: left.subsec_nanos().into(),
        };
        let mut fds = [PollFd::new(&*reader, PollFlags::IN)];
        if poll(&mut fds, Some(&wait)).ok()? == 0 {
            return None;
        }
        // 読める（か書き込み側が閉じた）ので、読みは待たずに戻る。
        let n = reader.read(&mut chunk).ok()?;
        if n == 0 {
            return String::from_utf8(bytes).ok();
        }
        bytes.extend_from_slice(&chunk[..n]);
        if bytes.len() > limit {
            return None;
        }
    }
}

/// ポップアップの識別子。プロトコルの ID（`protocol_id`）はクライアントごとにしか一意でなく、変換候補の窓（IME の
/// クライアント）とアプリのメニューが同じ値を持ちうる。クライアントも含むオブジェクトの ID から作る。
fn popup_id(surface: &WlSurface) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    surface.id().hash(&mut hasher);
    hasher.finish()
}

/// `surface` とその子を、`area`（`surface` の座標）の範囲の画像にする。
fn draw(surface: &WlSurface, area: Rectangle<i32, Logical>) -> Option<Canvas> {
    let (width, height) = (area.size.w, area.size.h);
    // 配信の画像の上限（`Frame::new` の 256MB）を超える大きさは描かない。
    if width <= 0 || height <= 0 || i64::from(width) * i64::from(height) > 64 << 20 {
        return None;
    }
    let mut canvas = Canvas {
        width: width as u32,
        height: height as u32,
        rgba: vec![0; width as usize * height as usize * 4],
    };
    draw_tree(&mut canvas, surface, (-area.loc.x, -area.loc.y).into());
    Some(canvas)
}

/// カーソルの画像（ストレートアルファ）とホットスポット。
fn render_cursor(surface: &WlSurface) -> Option<Cursor> {
    let size = with_renderer_surface_state(surface, |s| s.surface_size())??;
    let canvas = draw(surface, Rectangle::from_size(size))?;
    let hotspot = with_states(surface, |states| {
        states
            .data_map
            .get::<CursorImageSurfaceData>()
            .map(|d| d.lock().unwrap().hotspot)
    })
    .unwrap_or_default();
    let argb = canvas.rgba.as_chunks::<4>().0.iter().map(|p| {
        u32::from(p[3]) << 24 | u32::from(p[0]) << 16 | u32::from(p[1]) << 8 | u32::from(p[2])
    });
    Some(Cursor {
        image: super::unpremultiply_argb(canvas.width, canvas.height, argb),
        hotspot: (hotspot.x.max(0) as u32, hotspot.y.max(0) as u32),
    })
}

/// 事前乗算済みの RGBA の画像。
struct Canvas {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

/// `surface` とその子（サブサーフェス）を、下から順に `origin` の位置へ重ねる。
fn draw_tree(canvas: &mut Canvas, surface: &WlSurface, origin: Point<i32, Logical>) {
    with_surface_tree_downward(
        surface,
        origin,
        |_, states, location| {
            let view = states
                .data_map
                .get::<RendererSurfaceStateUserData>()
                .and_then(|d| d.lock().unwrap().view());
            match view {
                Some(view) => TraversalAction::DoChildren(*location + view.offset),
                None => TraversalAction::SkipChildren,
            }
        },
        |_, states, location| {
            let Some(data) = states.data_map.get::<RendererSurfaceStateUserData>() else {
                return;
            };
            let data = data.lock().unwrap();
            let (Some(view), Some(buffer)) = (data.view(), data.buffer()) else {
                return;
            };
            let at = *location + view.offset;
            let _ = shm::with_buffer_contents(buffer, |ptr, len, info| {
                // SAFETY: smithay が `len` バイトの共有メモリを、この呼び出しの間だけ写像している。
                let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
                blend(canvas, bytes, info, at);
            });
        },
        |_, _, _| true,
    );
}

/// 共有メモリの画像を `at` の位置に重ねる（source over）。対応する形式は ARGB8888 と XRGB8888。
fn blend(canvas: &mut Canvas, bytes: &[u8], info: shm::BufferData, at: Point<i32, Logical>) {
    let opaque = match info.format {
        wl_shm::Format::Argb8888 => false,
        wl_shm::Format::Xrgb8888 => true,
        _ => return,
    };
    let (width, height, stride, offset) = (
        info.width.max(0) as i64,
        info.height.max(0) as i64,
        info.stride.max(0) as i64,
        info.offset.max(0) as i64,
    );
    for y in 0..height {
        let cy = i64::from(at.y) + y;
        if cy < 0 || cy >= i64::from(canvas.height) {
            continue;
        }
        let row = offset + y * stride;
        for x in 0..width {
            let cx = i64::from(at.x) + x;
            if cx < 0 || cx >= i64::from(canvas.width) {
                continue;
            }
            let src = (row + x * 4) as usize;
            let Some(&[b, g, r, a]) = bytes
                .get(src..src + 4)
                .map(|s| <&[u8; 4]>::try_from(s).unwrap())
            else {
                return;
            };
            let a = if opaque { 255 } else { a };
            let dst = ((cy * i64::from(canvas.width) + cx) * 4) as usize;
            let d = &mut canvas.rgba[dst..dst + 4];
            if a == 255 {
                d.copy_from_slice(&[r, g, b, 255]);
            } else if a != 0 {
                let keep = u16::from(255 - a);
                let over =
                    |s: u8, d: u8| s.saturating_add(((u16::from(d) * keep + 127) / 255) as u8);
                d.copy_from_slice(&[over(r, d[0]), over(g, d[1]), over(b, d[2]), over(a, d[3])]);
            }
        }
    }
}

impl CompositorHandler for State {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        &client.get_data::<ClientState>().unwrap().compositor
    }

    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<Self>(surface);
        if get_role(surface) == Some(smithay::wayland::seat::CURSOR_IMAGE_ROLE) {
            self.update_cursor();
            return;
        }
        if get_role(surface) == Some(INPUT_POPUP_SURFACE_ROLE) {
            if let Some(popup) = self.ime_popup.clone() {
                self.redraw_ime_parent(&popup);
            }
            return;
        }
        self.popups.commit(surface);
        let mut root = surface.clone();
        while let Some(parent) = get_parent(&root) {
            root = parent;
        }
        if let Some(PopupKind::Xdg(popup)) = self.popups.find_popup(surface) {
            if !popup.is_initial_configure_sent() {
                let _ = popup.send_configure();
            }
            if let Ok(owner) = find_popup_root_surface(&PopupKind::Xdg(popup)) {
                root = owner;
            }
        }
        let Some(w) = self
            .windows
            .iter()
            .find(|w| w.window.toplevel().is_some_and(|t| *t.wl_surface() == root))
        else {
            return;
        };
        let (id, window) = (w.id, w.window.clone());
        if let Some(toplevel) = window.toplevel() {
            *w.view.limits.lock().unwrap() = size_limits(toplevel.wl_surface());
        }
        window.on_commit();
        if let Some(toplevel) = window.toplevel()
            && !toplevel.is_initial_configure_sent()
        {
            toplevel.send_configure();
        }
        // 一覧に載せる内容（描いたか、タイトル、app_id）が変わったときだけ、一覧を作り直す。
        let listed = listing(&window);
        let focused = self.shared.focused.load(Ordering::Acquire);
        if let Some(w) = self.window(id)
            && w.listed != listed
        {
            let shown = w.listed.is_none() && listed.is_some();
            let dialog = w.parent.is_some();
            w.listed = listed;
            self.publish();
            // 出たダイアログには、親にフォーカスがあればフォーカスを移す（デスクトップと同じく、すぐ操作できる）。
            if shown && dialog && focused != 0 && self.root_of(id) == focused {
                self.focus(Some(id));
            }
        }
        self.redrawn(id);
    }
}

impl XdgShellHandler for State {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg_shell
    }

    /// 新しいウィンドウは、配信の大きさの既定（[`DEFAULT_SIZE`]）で最大化した状態にする。ダイアログ（親を
    /// 指定したウィンドウ）は、アプリが決めた大きさのままにする（[`Self::parent_changed`]）。
    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        surface.with_pending_state(|state| {
            state.size = Some(DEFAULT_SIZE.into());
            state.states.set(xdg_toplevel::State::Maximized);
            // 装飾は nyaw のナビゲーションバーが担う（[`XdgDecorationHandler`]）。
            state.decoration_mode = Some(DecorationMode::ServerSide);
        });
        self.output.enter(surface.wl_surface());
        let id = self.next_id;
        self.next_id += 1;
        self.windows.push(Managed {
            id,
            window: Window::new_wayland_window(surface),
            view: Arc::default(),
            subscribers: Vec::new(),
            dirty: false,
            listed: None,
            parent: None,
        });
    }

    /// ダイアログ（親のあるウィンドウ）は一覧から外し、親の配信に重ねて映す。最大化をやめ、アプリが決めた大きさに
    /// させる。親を外したウィンドウは、一覧に戻して最大化する。
    fn parent_changed(&mut self, surface: ToplevelSurface) {
        let parent = surface.parent().and_then(|p| self.managed_by_surface(&p));
        let Some(id) = self.managed_by_surface(surface.wl_surface()) else {
            return;
        };
        let old = self
            .window(id)
            .map(|w| std::mem::replace(&mut w.parent, parent));
        if old == Some(parent) {
            return;
        }
        surface.with_pending_state(|state| {
            if parent.is_some() {
                state.size = None;
                state.states.unset(xdg_toplevel::State::Maximized);
            } else {
                state.size = Some(DEFAULT_SIZE.into());
                state.states.set(xdg_toplevel::State::Maximized);
            }
        });
        if surface.is_initial_configure_sent() {
            surface.send_pending_configure();
        }
        self.publish();
        for id in [old.flatten(), parent, Some(id)].into_iter().flatten() {
            self.redrawn(id);
        }
    }

    /// 最小化は nyaw が担う。配信に伝え（[`Session::minimized`]）、上位層がパネルをしまう。ダイアログの最小化は、
    /// 重ねて映している親の最小化にする。
    fn minimize_request(&mut self, surface: ToplevelSurface) {
        let Some(id) = self.managed_by_surface(surface.wl_surface()) else {
            return;
        };
        let root = self.root_of(id);
        if let Some(w) = self.windows.iter().find(|w| w.id == root) {
            w.view.minimized.store(true, Ordering::Release);
            for (_, wake) in &w.subscribers {
                wake.wake();
            }
        }
    }

    /// ウィンドウの大きさはパネルの大きさで決める（最大化のまま）。configure で今の状態を伝え直す。
    fn maximize_request(&mut self, surface: ToplevelSurface) {
        if surface.is_initial_configure_sent() {
            surface.send_configure();
        }
    }

    fn unmaximize_request(&mut self, surface: ToplevelSurface) {
        if surface.is_initial_configure_sent() {
            surface.send_configure();
        }
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        let gone = |w: &Managed| w.window.toplevel().is_some_and(|t| t == &surface);
        // 閉じたダイアログの親（重ねて映していたもの）。
        let owner = self
            .windows
            .iter()
            .find(|w| gone(w))
            .filter(|w| w.parent.is_some())
            .map(|w| self.root_of(w.id));
        for w in self.windows.iter().filter(|w| gone(w)) {
            w.view.closed.store(true, Ordering::Release);
            for (_, wake) in &w.subscribers {
                wake.wake();
            }
        }
        let closed: Vec<u64> = self
            .windows
            .iter()
            .filter(|w| gone(w))
            .map(|w| w.id)
            .collect();
        self.windows.retain(|w| !gone(w));
        if closed.contains(&self.shared.focused.load(Ordering::Acquire)) {
            self.focus(None);
        }
        if let Some(owner) = owner {
            // ダイアログを閉じたら、親（か、残っている手前のダイアログ）にフォーカスを戻す。
            if self.shared.focused.load(Ordering::Acquire) == owner {
                self.focus(Some(self.front(owner)));
            }
            self.redrawn(owner);
        }
        self.publish();
    }

    fn new_popup(&mut self, surface: PopupSurface, positioner: PositionerState) {
        surface.with_pending_state(|state| {
            state.geometry = positioner.get_geometry();
        });
        self.output.enter(surface.wl_surface());
        if let Err(error) = self.popups.track_popup(PopupKind::Xdg(surface)) {
            logger::warn!("cannot track a popup", error = format!("{error:?}"));
        }
    }

    fn popup_destroyed(&mut self, surface: PopupSurface) {
        // 消えたポップアップを画像から除くため、持ち主のウィンドウを描き直す。
        if let Ok(root) = find_popup_root_surface(&PopupKind::Xdg(surface))
            && let Some(id) = self.managed_by_surface(&root)
        {
            self.redrawn(id);
        }
    }

    /// メニューの外を押したら閉じるよう、メニューにポインタとキーボードを預ける（xdg_popup.grab）。メニューを開いた
    /// 押下（`serial`）でポインタを押さえていなければ断る。キーボードは、IME が押さえていれば（文字入力欄に
    /// フォーカスがある間、fcitx5 はキーボードを押さえ続ける）フォーカスだけをメニューへ移す。IME の grab は
    /// フォーカスの移動を通すので、キーはメニューへ届く。IME の grab を置き換えると、IME にキーが届かなくなる。
    /// それ以外の grab は置き換える。キーボードの grab が残っていることを理由に断ると、IME が押さえている間は
    /// メニューを開けない（Kate や cmake-gui で、2 回目からメニューが出なかった）。
    fn grab(&mut self, surface: PopupSurface, _seat: wl_seat::WlSeat, serial: Serial) {
        let kind = PopupKind::Xdg(surface);
        let Ok(root) = find_popup_root_surface(&kind) else {
            return;
        };
        let seat = self.seat.clone();
        let Ok(mut grab) = self.popups.grab_popup(root, kind, &seat, serial) else {
            return;
        };
        let keyboard = self.keyboard.clone();
        let pointer = self.pointer.clone();
        let previous = grab.previous_serial().unwrap_or(serial);
        if pointer.is_grabbed() && !(pointer.has_grab(serial) || pointer.has_grab(previous)) {
            grab.ungrab(PopupUngrabStrategy::All);
            return;
        }
        keyboard.set_focus(self, grab.current_grab(), serial);
        if !self.seat.input_method().keyboard_grabbed() {
            keyboard.set_grab(self, PopupKeyboardGrab::new(&grab), serial);
        }
        pointer.set_grab(self, PopupPointerGrab::new(&grab), serial, Focus::Keep);
    }

    fn reposition_request(
        &mut self,
        surface: PopupSurface,
        positioner: PositionerState,
        token: u32,
    ) {
        surface.with_pending_state(|state| {
            state.geometry = positioner.get_geometry();
            state.positioner = positioner;
        });
        surface.send_repositioned(token);
    }
}

/// 装飾（タイトルバーと、閉じる・最小化のボタン）は nyaw のナビゲーションバーが担うので、アプリには描かせない
/// （xdg-decoration のサーバー側）。対応していないアプリ（GTK 4 など）は、これまでどおり自分で描く。そのボタンの
/// 閉じる・最小化も、nyaw のパネルに反映する（[`XdgShellHandler::minimize_request`]）。
impl XdgDecorationHandler for State {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        server_side(&toplevel);
    }

    fn request_mode(&mut self, toplevel: ToplevelSurface, _mode: DecorationMode) {
        server_side(&toplevel);
    }

    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        server_side(&toplevel);
    }
}

fn server_side(toplevel: &ToplevelSurface) {
    toplevel.with_pending_state(|s| s.decoration_mode = Some(DecorationMode::ServerSide));
    if toplevel.is_initial_configure_sent() {
        toplevel.send_pending_configure();
    }
}

impl SeatHandler for State {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<State> {
        &mut self.seat_state
    }

    fn focus_changed(&mut self, seat: &Seat<Self>, focused: Option<&WlSurface>) {
        let client = focused.and_then(|s| self.display.get_client(s.id()).ok());
        set_data_device_focus(&self.display, seat, client);
    }

    fn cursor_image(&mut self, _seat: &Seat<Self>, image: CursorImageStatus) {
        self.cursor = image;
        self.update_cursor();
    }
}

impl BufferHandler for State {
    fn buffer_destroyed(&mut self, _buffer: &wl_buffer::WlBuffer) {}
}

impl ShmHandler for State {
    fn shm_state(&self) -> &ShmState {
        &self.shm
    }
}

impl OutputHandler for State {}

impl SelectionHandler for State {
    type SelectionUserData = ();

    /// アプリがコピーした。選択が切り替わった後に、中身を読んでホストに置く（[`Command::CopyToHost`]）。
    /// 選択を消したら、ホストのクリップボードに戻す。
    fn new_selection(
        &mut self,
        target: SelectionTarget,
        source: Option<SelectionSource>,
        _seat: Seat<Self>,
    ) {
        if target != SelectionTarget::Clipboard || !self.host_clipboard {
            return;
        }
        let n = self.selections.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = self.commands.send(match source {
            Some(_) => Command::CopyToHost(n),
            None => Command::OfferHost(n),
        });
    }

    /// アプリが貼り付ける。ホストのクリップボードのテキストを渡す（読むのに時間がかかることがあるので別のスレッドで）。
    fn send_selection(
        &mut self,
        _target: SelectionTarget,
        _mime_type: String,
        fd: OwnedFd,
        _seat: Seat<Self>,
        _user_data: &(),
    ) {
        let _ = thread::Builder::new()
            .name("clipboard-paste".into())
            .spawn(move || {
                use std::io::Write;
                let _ = std::fs::File::from(fd).write_all(super::clipboard::read().as_bytes());
            });
    }
}

impl InputMethodHandler for State {
    fn new_popup(&mut self, surface: ImePopup) {
        self.ime_popup = Some(surface.clone());
        self.redraw_ime_parent(&surface);
    }

    fn dismiss_popup(&mut self, surface: ImePopup) {
        self.ime_popup = None;
        self.redraw_ime_parent(&surface);
    }

    fn popup_repositioned(&mut self, surface: ImePopup) {
        self.ime_popup = Some(surface.clone());
        self.redraw_ime_parent(&surface);
    }

    /// 変換候補の窓の位置は、描くときにウィンドウの範囲から求める（[`render_popups`]）。
    fn parent_geometry(&self, parent: &WlSurface) -> Rectangle<i32, Logical> {
        self.windows
            .iter()
            .find(|w| {
                w.window
                    .toplevel()
                    .is_some_and(|t| t.wl_surface() == parent)
            })
            .map(|w| w.window.geometry())
            .unwrap_or_default()
    }
}

impl DataDeviceHandler for State {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data_device
    }
}

impl ClientDndGrabHandler for State {}
impl ServerDndGrabHandler for State {
    fn send(&mut self, _mime_type: String, _fd: OwnedFd, _seat: Seat<Self>) {}
}

#[derive(Default)]
struct ClientState {
    compositor: CompositorClientState,
    /// nyaw がつないだ IME。input-method と仮想キーボードを使える。
    ime: bool,
}

impl ClientData for ClientState {
    fn initialized(&self, _client_id: ClientId) {}
    /// プロトコルの誤りで切ったアプリは、ウィンドウが突然消える。原因を追えるよう記録する。
    fn disconnected(&self, client_id: ClientId, reason: DisconnectReason) {
        match reason {
            DisconnectReason::ProtocolError(error) => logger::warn!(
                "disconnected a Wayland client for a protocol error",
                client = ?client_id,
                interface = error.object_interface,
                object = error.object_id,
                code = error.code,
                message = error.message
            ),
            DisconnectReason::ConnectionClosed => {
                logger::info!("a Wayland client disconnected", client = ?client_id)
            }
        }
    }
}

delegate_compositor!(State);
delegate_xdg_shell!(State);
delegate_xdg_decoration!(State);
delegate_shm!(State);
delegate_seat!(State);
delegate_data_device!(State);
delegate_output!(State);
delegate_viewporter!(State);
// 文字入力欄（text-input-v3）は smithay に任せ、有効・無効だけを自前でも記録する（[`Dispatch<ZwpTextInputV3>`]）。
delegate_global_dispatch!(State: [ZwpTextInputManagerV3: ()] => TextInputManagerState);
delegate_dispatch!(State: [ZwpTextInputManagerV3: ()] => TextInputManagerState);
// IME（input-method-v2）は smithay に任せ、確定（commit）だけを自前で扱う（[`Dispatch<ZwpInputMethodV2>`]）。
delegate_global_dispatch!(State: [ZwpInputMethodManagerV2: InputMethodManagerGlobalData] => InputMethodManagerState);
delegate_dispatch!(State: [ZwpInputMethodManagerV2: ()] => InputMethodManagerState);
delegate_dispatch!(State: [ZwpInputMethodKeyboardGrabV2: InputMethodKeyboardUserData<State>] => InputMethodManagerState);
delegate_dispatch!(State: [ZwpInputPopupSurfaceV2: InputMethodPopupSurfaceUserData] => InputMethodManagerState);

/// IME の確定（commit）では、アプリの文字入力欄に今の serial の done を送る。smithay は、IME の commit の serial が
/// IME へ送った done の数と違うと done(0) を送るが、foot などはそれを古い状態とみなして、確定した文字列を捨てる。
/// アプリが変換中にカーソルの位置を伝えるたびに IME へ done が送られるので、serial はすぐにずれる（韓国語の入力では、
/// 次の音節を打つと前の音節が確定するため、前の音節が消えていた）。sway も IME の serial を見ずに done を送る。
impl Dispatch<ZwpInputMethodV2, InputMethodUserData<State>> for State {
    fn request(
        state: &mut Self,
        client: &Client,
        resource: &ZwpInputMethodV2,
        request: zwp_input_method_v2::Request,
        data: &InputMethodUserData<State>,
        dh: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        match &request {
            zwp_input_method_v2::Request::Commit { .. } => {
                // 確定までに変換中の文字列が送られなければ、変換中の文字列は消える（input-method-v2 の決まり）。
                state.preedit = (state.preedit.1.take().unwrap_or(false), None);
                state.seat.text_input().done(false);
                return;
            }
            zwp_input_method_v2::Request::SetPreeditString { text, .. } => {
                state.preedit.1 = Some(!text.is_empty());
            }
            _ => {}
        }
        <InputMethodManagerState as Dispatch<
            ZwpInputMethodV2,
            InputMethodUserData<State>,
            State,
        >>::request(state, client, resource, request, data, dh, init);
    }

    fn destroyed(
        state: &mut Self,
        client: ClientId,
        resource: &ZwpInputMethodV2,
        data: &InputMethodUserData<State>,
    ) {
        state.preedit = (false, None);
        <InputMethodManagerState as Dispatch<
            ZwpInputMethodV2,
            InputMethodUserData<State>,
            State,
        >>::destroyed(state, client, resource, data);
    }
}
delegate_virtual_keyboard_manager!(State);

/// 文字入力欄の有効・無効を記録してから、smithay に渡す（[`State::text_fields`]）。
impl Dispatch<ZwpTextInputV3, TextInputUserData> for State {
    fn request(
        state: &mut Self,
        client: &Client,
        resource: &ZwpTextInputV3,
        request: zwp_text_input_v3::Request,
        data: &TextInputUserData,
        dh: &DisplayHandle,
        init: &mut DataInit<'_, Self>,
    ) {
        let at = match state.text_fields.iter().position(|(f, _, _)| f == resource) {
            Some(at) => at,
            None => {
                state.text_fields.push((resource.clone(), None, false));
                state.text_fields.len() - 1
            }
        };
        let field = &mut state.text_fields[at];
        match &request {
            zwp_text_input_v3::Request::Enable => field.1 = Some(true),
            zwp_text_input_v3::Request::Disable => field.1 = Some(false),
            zwp_text_input_v3::Request::Commit => {
                if let Some(on) = field.1.take() {
                    field.2 = on;
                }
            }
            _ => {}
        }
        <TextInputManagerState as Dispatch<ZwpTextInputV3, TextInputUserData, State>>::request(
            state, client, resource, request, data, dh, init,
        );
    }

    fn destroyed(
        state: &mut Self,
        client: ClientId,
        resource: &ZwpTextInputV3,
        data: &TextInputUserData,
    ) {
        state.text_fields.retain(|(f, _, _)| f != resource);
        <TextInputManagerState as Dispatch<ZwpTextInputV3, TextInputUserData, State>>::destroyed(
            state, client, resource, data,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canvas(width: u32, height: u32) -> Canvas {
        Canvas {
            width,
            height,
            rgba: vec![0; (width * height * 4) as usize],
        }
    }

    fn info(width: i32, height: i32, format: wl_shm::Format) -> shm::BufferData {
        shm::BufferData {
            offset: 0,
            width,
            height,
            stride: width * 4,
            format,
        }
    }

    /// 共有メモリの BGRA を RGBA にし、範囲の外は切り落とす。透明度の無い形式は不透明にする。
    #[test]
    fn buffers_are_placed_and_clipped() {
        let mut c = canvas(2, 2);
        // 1×2 の画像を (1, 1) に置くと、下の画素ははみ出す。
        let bytes = [1, 2, 3, 0, 9, 9, 9, 9];
        blend(
            &mut c,
            &bytes,
            info(1, 2, wl_shm::Format::Xrgb8888),
            (1, 1).into(),
        );
        assert_eq!(c.rgba[12..16], [3, 2, 1, 255]);
        assert_eq!(c.rgba[..12], [0; 12]);
    }

    #[test]
    fn positions_stay_inside_the_window_unless_they_point_outside() {
        assert_eq!(position(0.0, 64), 0.0);
        assert_eq!(position(0.5, 64), 32.0);
        assert_eq!(position(1.0, 64), 63.5);
        assert_eq!(position(1.5, 64), 96.0);
        assert_eq!(position(-0.25, 64), -16.0);
    }

    /// 事前乗算の画像を source over で重ねる。
    #[test]
    fn translucent_pixels_are_blended_over() {
        let mut c = canvas(1, 1);
        blend(
            &mut c,
            &[0, 0, 200, 255],
            info(1, 1, wl_shm::Format::Argb8888),
            (0, 0).into(),
        );
        blend(
            &mut c,
            &[64, 0, 0, 128],
            info(1, 1, wl_shm::Format::Argb8888),
            (0, 0).into(),
        );
        assert_eq!(c.rgba, [100, 0, 64, 255]);
        // 対応しない形式は描かない。
        blend(
            &mut c,
            &[1, 1, 1, 1],
            info(1, 1, wl_shm::Format::Rgb565),
            (0, 0).into(),
        );
        assert_eq!(c.rgba, [100, 0, 64, 255]);
    }

    #[test]
    fn a_copy_is_read_until_the_writer_closes() {
        use std::io::Write;
        let (mut reader, mut writer) = std::io::pipe().unwrap();
        writer.write_all("こんにちは".as_bytes()).unwrap();
        drop(writer);
        assert_eq!(
            read_with_deadline(&mut reader, Duration::from_secs(5), 1 << 10).as_deref(),
            Some("こんにちは")
        );
    }

    #[test]
    fn a_copy_that_never_closes_is_given_up_on() {
        use std::io::Write;
        let (mut reader, mut writer) = std::io::pipe().unwrap();
        writer.write_all(b"partial").unwrap();
        let started = Instant::now();
        // 書き込み側を開いたままにする。
        assert_eq!(
            read_with_deadline(&mut reader, Duration::from_millis(200), 1 << 10),
            None
        );
        assert!(started.elapsed() < Duration::from_secs(5));
        drop(writer);
    }

    #[test]
    fn a_copy_over_the_limit_is_rejected() {
        use std::io::Write;
        let (mut reader, mut writer) = std::io::pipe().unwrap();
        writer.write_all(&[b'a'; 64]).unwrap();
        drop(writer);
        assert_eq!(
            read_with_deadline(&mut reader, Duration::from_secs(5), 16),
            None
        );
    }
}
