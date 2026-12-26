//! このプロセスの中で動く Wayland コンポジター。ランチャーから起動したアプリはここへ接続し、ウィンドウを画面に出さずに
//! ミラーリングのキャプチャー元にする（`desktop` が [`Capture`] をミラーリングのセッションとして包む）。画像はミラーリングが取得するたびにアプリへ次の描画を許可し（フレーム
//! コールバック）、ポインターとキー入力は `wl_seat` から直接送信する。表示サーバー（X11、Wayland）の種類によらず動く。
//!
//! コンポジターはプロセスに1つで、最初に使うときに専用のスレッドで起動する。このプロセスは終了する前に、接続しているアプリを
//! 終了させる（[`shutdown`]）。

#![cfg(target_os = "linux")]

mod capture;
mod clipboard;
mod fcitx;
mod ime;
mod launch;
mod lock;
mod pointer;
mod process;
mod render;
mod selection;
mod shell;
mod types;
mod xwayland;

pub use capture::{
    Capture, blur, close, drag_icon, drag_types, focused, generation, primary_selection, read_drag,
    running_displays, send_keys, windows, x11_display,
};
pub use clipboard::release as release_host_clipboard;
pub use process::{Process, launched, shutdown, spawn, terminate};
pub use types::{Button, Cursor, Error, Frame, Host, Image, Popup, SizeLimits, Wake, WindowInfo};

use std::{
    collections::HashMap,
    os::{
        fd::{AsFd, OwnedFd},
        unix::net::UnixStream,
    },
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use os::keyboard::{KeyEvent, Output as KeyOutput, xkb as xkbmap};
use smithay::{
    backend::renderer::utils::{
        RendererSurfaceStateUserData, on_commit_buffer_handler, with_renderer_surface_state,
    },
    delegate_compositor, delegate_data_device, delegate_output, delegate_primary_selection,
    delegate_seat, delegate_shm, delegate_viewporter, delegate_virtual_keyboard_manager,
    delegate_xdg_decoration, delegate_xdg_shell,
    desktop::{
        PopupKeyboardGrab, PopupKind, PopupManager, PopupPointerGrab, PopupUngrabStrategy, Window,
        WindowSurfaceType, find_popup_root_surface, utils::bbox_from_surface_tree,
    },
    input::{
        Seat, SeatHandler, SeatState,
        keyboard::{FilterResult, KeyboardHandle, Keycode, XkbConfig, xkb},
        pointer::{
            AxisFrame, ButtonEvent, CursorImageStatus, CursorImageSurfaceData, Focus, MotionEvent,
            PointerHandle, RelativeMotionEvent,
        },
    },
    output::{Mode, Output, PhysicalProperties, Scale, Subpixel},
    reexports::{
        calloop::{EventLoop, Interest, Mode as IoMode, PostAction, channel, generic::Generic},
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
            protocol::{
                wl_buffer, wl_data_source::WlDataSource, wl_seat, wl_shm, wl_surface::WlSurface,
            },
        },
    },
    utils::{IsAlive, Logical, Point, Rectangle, SERIAL_COUNTER, Serial, Transform},
    wayland::{
        buffer::BufferHandler,
        compositor::{
            CompositorClientState, CompositorHandler, CompositorState, TraversalAction, get_parent,
            get_role, with_states, with_surface_tree_upward,
        },
        dmabuf::{DmabufGlobal, DmabufState},
        input_method::{
            INPUT_POPUP_SURFACE_ROLE, InputMethodHandler, InputMethodKeyboardUserData,
            InputMethodManagerGlobalData, InputMethodManagerState, InputMethodPopupSurfaceUserData,
            InputMethodSeat, InputMethodUserData, PopupSurface as ImePopup,
        },
        output::{OutputHandler, OutputManagerState},
        pointer_constraints::PointerConstraintsState,
        relative_pointer::RelativePointerManagerState,
        selection::{
            SelectionHandler, SelectionSource, SelectionTarget,
            data_device::{
                ClientDndGrabHandler, DataDeviceHandler, DataDeviceState, ServerDndGrabHandler,
                request_data_device_client_selection, set_data_device_focus,
                set_data_device_selection,
            },
            primary_selection::{
                PrimarySelectionHandler, PrimarySelectionState, request_primary_client_selection,
                set_primary_focus,
            },
        },
        shell::xdg::{
            PopupSurface, PositionerState, SurfaceCachedState, ToplevelSurface, XdgShellHandler,
            XdgShellState, XdgToplevelSurfaceData,
            decoration::{XdgDecorationHandler, XdgDecorationState},
        },
        shm::{self, ShmHandler, ShmState},
        socket::ListeningSocketSource,
        text_input::{TextInputManagerState, TextInputSeat},
        viewporter::ViewporterState,
        virtual_keyboard::VirtualKeyboardManagerState,
    },
};

/// ウィンドウの最初の大きさ（論理ピクセル）。
pub const DEFAULT_SIZE: (i32, i32) = (1280, 800);
/// ウィンドウの ID の始まり。OS キーボードの入力先（`keyboard::FOCUSED` など小さな値）と重ならないようにする。
const FIRST_ID: u64 = 1 << 32;
/// ウィンドウ ID の採番。再起動をまたいで一意にする（旧セッションの ID と衝突させない）。
static NEXT_WINDOW_ID: AtomicU64 = AtomicU64::new(FIRST_ID);
/// コンポジターの起動世代。再起動のたびに増え、世代番号と合わせて一覧の変更を表す。
static NEXT_EPOCH: AtomicU64 = AtomicU64::new(1);
/// アプリへ送るキーの繰り返しの遅延と速さ。キーは押下と解放を続けて送るので、繰り返しは起きない。
const REPEAT: (i32, i32) = (600, 25);

/// コンポジターへの要求。ミラーリングのワーカー、OS キーボード、起動処理から送る。
enum Command {
    /// `window` の画像を受け取る。受け取った時点の画像も再描画して渡す。
    Subscribe {
        window: u64,
        id: u64,
        wake: Wake,
    },
    Unsubscribe {
        window: u64,
        id: u64,
    },
    /// ミラーリングが画像を取得した。アプリに次の描画を許可する。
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
    /// 親のある `window` はダイアログではないため、独立したウィンドウにする（[`State::float`]）。
    Float {
        window: u64,
    },
    /// 最小化を要求した `window` を戻す（[`State::restore`]）。
    Restore {
        window: u64,
    },
    /// `window` を閉じるようアプリに要求する（`xdg_toplevel.close`）。保存の確認などで閉じないこともある。
    Close {
        window: u64,
    },
    /// `window` の大きさ（論理ピクセル）を変えるようアプリに要求する。
    Resize {
        window: u64,
        width: i32,
        height: i32,
    },
    Keys(Vec<KeyEvent>),
    Text(String),
    /// アプリがコピーした（`n` 回目の選択）。内容を読んでホストのクリップボードに置く。
    CopyToHost(u64),
    /// `n` 回目の選択の内容をホストに置いた。以後の貼り付けはホストのクリップボードから読む。
    OfferHost(u64),
    /// IME（input-method と仮想キーボードを使えるクライアント）をつなぐ。
    AddInputMethod(UnixStream),
    /// `window` のアプリが選択している文字（primary selection）を返す。
    PrimarySelection {
        window: u64,
        reply: mpsc::Sender<Option<String>>,
    },
    /// ドラッグ中のアプリから、`mime` の内容を読んで返す。
    ReadDrag {
        mime: String,
        reply: mpsc::Sender<Option<Vec<u8>>>,
    },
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

/// ウィンドウの一覧（キャプチャー元の一覧に使う）と、ミラーリングのワーカーが読む画像。
struct Shared {
    windows: Mutex<Vec<Listed>>,
    focused: AtomicU64,
    /// ドラッグ＆ドロップ中のアプリの画像（[`drag_icon`]）。
    drag_icon: Mutex<Option<Image>>,
    /// ドラッグ＆ドロップ中のアプリが渡せる形式（[`drag_types`]）。
    drag_types: Mutex<Vec<String>>,
    pending_blurs: AtomicU64,
    /// ポインターが最後に指したウィンドウ。マウスカーソルはこのウィンドウのミラーリングにだけ渡す。
    pointed: AtomicU64,
    /// アプリが指定したマウスカーソル（隠していれば `None`）。
    cursor: Mutex<Option<Arc<Cursor>>>,
    /// キャプチャー元の一覧が変わった回数（[`generation`]）。
    generation: AtomicU64,
    /// このコンポジターの起動世代（再起動をまたぐ比較に使う）。
    epoch: u64,
    /// イベントループが終了した。`true` の間は死んだコンポジターとして扱い、次に使うときに再生成する。
    stopped: AtomicBool,
}

#[derive(Clone)]
struct Listed {
    id: u64,
    title: String,
    app_id: String,
    process: Option<Process>,
    dialogs: usize,
    floating: bool,
    view: Arc<View>,
}

/// ミラーリングのワーカーとコンポジターのスレッドが共有する、1つのウィンドウの状態。
#[derive(Default)]
struct View {
    /// まだ取得されていない最新のフレーム。
    frame: Mutex<Option<Frame>>,
    /// 手前に出ているメニュー（手前のものから順に）。
    popups: Mutex<Vec<Popup>>,
    closed: AtomicBool,
    /// アプリが最小化を要求した（`xdg_toplevel.set_minimized`）。ミラーリングを再開すると戻す。
    minimized: AtomicBool,
    /// アプリが申告した大きさの範囲（xdg_toplevel.set_min_size・set_max_size）。
    limits: Mutex<SizeLimits>,
}

pub struct Handle {
    socket: String,
    /// X11 アプリが接続する、`xwayland-satellite` の X ディスプレイ（`:10` など）。
    x11: Option<String>,
    /// fcitx5 をつないだ（アプリには、ホストの IME へ直接つながず、コンポジターを通して使わせる）。
    fcitx: bool,
    /// X11 アプリ向けに、fcitx5 が `xwayland-satellite` の X ディスプレイに開いた XIM のサーバー名。
    xim: Option<String>,
    commands: channel::Sender<Command>,
    shared: Arc<Shared>,
    subscribers: AtomicU64,
}

/// 起動しているコンポジター。起動に失敗したときは保持せず、次に使うときに再試行する（一時的な失敗、たとえば
/// `XDG_RUNTIME_DIR` がまだ使えない場合に、プロセスを再起動するまで使えなくならないようにする）。
/// イベントループが終了したら取り除き、次に使うときに再生成する（プロセスの再起動を待たない）。
static HANDLE: Mutex<Option<Arc<Handle>>> = Mutex::new(None);
/// 起動中だけ保持する（コンポジターを2つ起動しない）。起動済みかどうかの確認（[`running`]）は、これを待たない。
static STARTING: Mutex<()> = Mutex::new(());

/// コンポジター（無ければ起動する）。`host` は起動するときだけ使う。
pub fn shared(host: Host) -> Result<Arc<Handle>, Error> {
    if let Some(handle) = running() {
        return Ok(handle);
    }
    let _starting = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    // 待っている間に、ほかの呼び出しが始めた。
    if let Some(handle) = running() {
        return Ok(handle);
    }
    let started = start(host)
        .map_err(|e| Error::Failed(format!("cannot start the embedded Wayland compositor: {e}")))?;
    let handle = Arc::new(started);
    *HANDLE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&handle));
    Ok(handle)
}

/// 起動していれば、そのコンポジター。イベントループが終了したものは取り除いて `None` として返す。
fn running() -> Option<Arc<Handle>> {
    running_slot().clone()
}

/// 終了済みを退役させ、コンポジターの入れ替えを防ぐためのロックを返す。
fn running_slot() -> std::sync::MutexGuard<'static, Option<Arc<Handle>>> {
    let mut slot = HANDLE.lock().unwrap_or_else(|e| e.into_inner());
    if slot
        .as_ref()
        .is_some_and(|h| h.shared.stopped.load(Ordering::Acquire))
    {
        let old = slot.take().expect("stopped handle is present");
        process::retire(&old);
    }
    slot
}

impl Handle {
    /// アプリの `WAYLAND_DISPLAY` に渡すソケットの名前。
    pub fn socket(&self) -> &str {
        &self.socket
    }

    fn send(&self, command: Command) -> Result<(), Error> {
        self.commands
            .send(command)
            .map_err(|_| Error::Failed("the embedded Wayland compositor stopped".into()))
    }
}

/// コンポジターのスレッドを起動し、ソケットができるまで待つ。
fn start(host: Host) -> Result<Handle, String> {
    let (ready, started) = mpsc::sync_channel(1);
    let shared = Arc::new(Shared {
        windows: Mutex::new(Vec::new()),
        focused: AtomicU64::new(0),
        drag_icon: Mutex::default(),
        drag_types: Mutex::default(),
        pending_blurs: AtomicU64::new(0),
        pointed: AtomicU64::new(0),
        cursor: Mutex::new(None),
        generation: AtomicU64::new(0),
        epoch: NEXT_EPOCH.fetch_add(1, Ordering::Relaxed),
        stopped: AtomicBool::new(false),
    });
    let state_shared = shared.clone();
    let mark_stopped = Arc::clone(&state_shared);
    thread::Builder::new()
        .name("wayland-compositor".into())
        .spawn(move || {
            let mut event_loop = match setup(state_shared, host) {
                Ok((event_loop, state, socket, commands)) => {
                    // 待つ側が時間切れで離れていたら、誰にも使われないコンポジターを動かし続けない。
                    if ready.send(Ok((socket, commands))).is_err() {
                        mark_stopped.stopped.store(true, Ordering::Release);
                        return;
                    }
                    (event_loop, state)
                }
                Err(error) => {
                    let _ = ready.send(Err(error));
                    mark_stopped.stopped.store(true, Ordering::Release);
                    return;
                }
            };
            let (event_loop, state) = &mut event_loop;
            let result = event_loop.run(None, state, |state| {
                state.popups.cleanup();
                let _ = state.display.flush_clients();
            });
            if let Err(error) = result {
                logger::warn!(
                    "the embedded Wayland compositor stopped",
                    error = error.to_string()
                );
            }
            mark_stopped.stopped.store(true, Ordering::Release);
        })
        .map_err(|e| e.to_string())?;
    let (socket, commands) = started
        .recv_timeout(Duration::from_secs(15))
        .map_err(|e| e.to_string())??;
    let x11 = xwayland::start_xwayland(&socket);
    let (fcitx, xim) = match fcitx::connect_fcitx(&commands, x11.as_deref()) {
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
    })
}

/// IME をつなぐ接続を作る。片方の端をコンポジターのクライアント（`input-method` と仮想キーボードを使える）にし、もう
/// 片方を返す。
fn input_method_stream(commands: &channel::Sender<Command>) -> Result<UnixStream, Error> {
    let (ours, theirs) = UnixStream::pair().map_err(|e| Error::Failed(e.to_string()))?;
    commands
        .send(Command::AddInputMethod(ours))
        .map_err(|_| Error::Failed("the embedded Wayland compositor stopped".into()))?;
    Ok(theirs)
}

/// IME をコンポジターにつなぐ接続（テストの IME が使う）。
pub fn connect_input_method(host: Host) -> Result<UnixStream, Error> {
    input_method_stream(&shared(host)?.commands)
}

type Setup = (
    EventLoop<'static, State>,
    State,
    String,
    channel::Sender<Command>,
);

fn setup(shared: Arc<Shared>, host: Host) -> Result<Setup, String> {
    let err = |e: &dyn std::fmt::Display| e.to_string();
    let event_loop: EventLoop<State> = EventLoop::try_new().map_err(|e| err(&e))?;
    let display: Display<State> = Display::new().map_err(|e| err(&e))?;
    let dh = display.handle();
    let handle = event_loop.handle();

    let listener = ListeningSocketSource::new_auto().map_err(|e| err(&e))?;
    let socket = listener.socket_name().to_string_lossy().into_owned();
    handle
        .insert_source(listener, |stream, _, state| {
            let client = ClientState {
                pidfd: process::peer_pidfd(&stream).map(Arc::new),
                ..ClientState::default()
            };
            if let Err(error) = state.display.insert_client(stream, Arc::new(client)) {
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
    let mut seat = seat_state.new_wl_seat(&dh, os::app().id);
    let pointer = seat.add_pointer();
    let keyboard = add_keyboard(&mut seat, host)?;
    let output = Output::new(
        os::app().id.into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: os::app().name.into(),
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
    // IME の入力を受け取り、キーを送れるので、このプロセスがつないだ IME（[`connect_input_method`]）だけに見せる。
    let ime = |client: &Client| client.get_data::<ClientState>().is_some_and(|c| c.ime);

    let state = State {
        compositor: CompositorState::new::<State>(&dh),
        xdg_shell: XdgShellState::new::<State>(&dh),
        _decoration: XdgDecorationState::new::<State>(&dh),
        shm: ShmState::new::<State>(&dh, vec![]),
        dmabuf: render::dmabuf_state(&dh),
        _outputs: OutputManagerState::new_with_xdg_output::<State>(&dh),
        _viewporter: ViewporterState::new::<State>(&dh),
        _relative_pointer: RelativePointerManagerState::new::<State>(&dh),
        _pointer_constraints: PointerConstraintsState::new::<State>(&dh),
        pointing: pointer::Pointing::default(),
        data_device: DataDeviceState::new::<State>(&dh),
        primary_selection: PrimarySelectionState::new::<State>(&dh),
        primary_owner: None,
        drag_surface: None,
        drag_frame_timer: false,
        loop_handle: handle,
        drag_source: None,
        seat_state,
        seat,
        pointer,
        keyboard,
        output,
        cursor: CursorImageStatus::default_named(),
        popups: PopupManager::default(),
        windows: Vec::new(),
        shared,
        display: dh.clone(),
        started: Instant::now(),
        _text_input: TextInputManagerState::new::<State>(&dh),
        _input_method: InputMethodManagerState::new::<State, _>(&dh, ime),
        _virtual_keyboard: VirtualKeyboardManagerState::new::<State, _>(&dh, ime),
        ime_popup: None,
        preedit: (false, None),
        base_keymap: None,
        extra_chars: Vec::new(),
        host_clipboard: clipboard::available(),
        selections: Arc::new(AtomicU64::new(0)),
        commands: commands.clone(),
    };
    state.offer_host();
    Ok((event_loop, state, socket, commands))
}

/// キーボードを、OS キーボードとして報告する配列（`keyboard::detect_layout`）で作る。
fn add_keyboard(seat: &mut Seat<State>, host: Host) -> Result<KeyboardHandle<State>, String> {
    let layout = (host.system_layout)();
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

/// コンポジターのウィンドウ。
struct Managed {
    id: u64,
    window: Window,
    view: Arc<View>,
    /// 画像を受け取るミラーリング（[`Command::Subscribe`] の ID と起こし方）。
    subscribers: Vec<(u64, Wake)>,
    /// アプリが再描画した後、まだ画像にしていない。
    dirty: bool,
    /// キャプチャー元の一覧に載せたタイトルと `app_id`（[`listing`]）。
    listed: Option<(String, String)>,
    /// 親のウィンドウ（`xdg_toplevel.set_parent`。ダイアログなど）。親のあるウィンドウは一覧に載せず、親のミラーリングに
    /// メニューと同じく重ねて表示する（[`State::dialogs`]）。
    parent: Option<u64>,
    /// 親があるが、独立したウィンドウとして一覧に載せた（[`State::float`]）。
    floating: bool,
    /// アプリのプロセス（[`WindowInfo::process`]）。
    process: Option<Process>,
    /// 出力に入ったことを伝えた（`wl_surface.enter`）。最初のバッファーが付いて、画面に出るときに伝える。
    entered: bool,
}

struct State {
    compositor: CompositorState,
    xdg_shell: XdgShellState,
    _decoration: XdgDecorationState,
    shm: ShmState,
    /// `zwp_linux_dmabuf_v1`（[`render::dmabuf_state`]）。GPU で描くアプリは、これが無いと表示先の形式を得られず
    /// 起動できない。
    dmabuf: Option<(DmabufState, DmabufGlobal)>,
    _outputs: OutputManagerState,
    /// xwayland-satellite が要る。
    // ponytail: 画像を重ねるときに、`viewport` による拡大縮小と切り抜きは反映しない（倍率1の出力では使われない）。
    _viewporter: ViewporterState,
    data_device: DataDeviceState,
    primary_selection: PrimarySelectionState,
    /// 最後に文字を選択（primary selection）したウィンドウの ID。
    primary_owner: Option<u64>,
    /// ドラッグ＆ドロップ中のアプリが指定した画像のサーフェス。
    drag_surface: Option<WlSurface>,
    drag_frame_timer: bool,
    loop_handle: smithay::reexports::calloop::LoopHandle<'static, State>,
    /// ドラッグ＆ドロップ中のアプリのデータの送り元。
    drag_source: Option<WlDataSource>,
    /// `zwp_relative_pointer_manager_v1` と `zwp_pointer_constraints_v1`（[`lock`]）。
    _relative_pointer: RelativePointerManagerState,
    _pointer_constraints: PointerConstraintsState,
    pointing: pointer::Pointing,
    seat_state: SeatState<State>,
    seat: Seat<State>,
    pointer: PointerHandle<State>,
    keyboard: KeyboardHandle<State>,
    output: Output,
    /// アプリが指定したカーソル。
    cursor: CursorImageStatus,
    popups: PopupManager,
    windows: Vec<Managed>,
    shared: Arc<Shared>,
    display: DisplayHandle,
    started: Instant,
    _text_input: TextInputManagerState,
    _input_method: InputMethodManagerState,
    /// IME が、処理しなかったキーをアプリへ返すのに使う。
    _virtual_keyboard: VirtualKeyboardManagerState,
    /// IME の変換候補ウィンドウ。フォーカスのあるウィンドウのメニューとしてミラーリングに渡す。
    ime_popup: Option<ImePopup>,
    /// IME が変換中の文字列を出している（確定済みの値と、次の確定で反映する値）。
    preedit: (bool, Option<bool>),
    /// 文字を足す前の配列（最初に文字列を送るときに保持する）。
    base_keymap: Option<String>,
    /// 配列の空いたキーに足した文字（[`os::keyboard::xkb::extend_keymap`]）。
    extra_chars: Vec<char>,
    /// ホストのクリップボードと結ぶ（ホストの表示サーバーがある）。
    host_clipboard: bool,
    /// アプリがコピーした回数。古いコピーの内容で、新しいコピーを上書きしないようにする。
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
        // 親子関係が循環していても止まるよう、ウィンドウの数だけたどる。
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

    /// 最小化を要求したウィンドウを戻す。`xdg-shell` には最小化の状態が無いため、アプリは自分で最小化したつもりのまま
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

    /// 親のあるウィンドウを一覧に載せ、親のミラーリングに重ねるのをやめる。大きさはアプリが決めたままにする。
    fn float(&mut self, id: u64) {
        let Some(w) = self.window(id) else {
            return;
        };
        let Some(old) = w.parent.take() else {
            return;
        };
        w.floating = true;
        self.publish();
        self.redrawn(self.root_of(old));
        self.redrawn(id);
    }

    /// 出たダイアログが `xwayland-satellite` を通した X11 のウィンドウなら、独立したウィンドウかを別のスレッドで
    /// 確認する（X サーバーの応答をコンポジターのスレッドで待つと、Xwayland と待ち合いになりうる）。
    fn check_independent(&self, id: u64, window: &Window, title: String) {
        let satellite = process::SATELLITE.load(Ordering::Relaxed);
        let from_satellite = window
            .toplevel()
            .and_then(|t| t.wl_surface().client())
            .and_then(|c| c.get_credentials(&self.display).ok())
            .is_some_and(|c| u32::try_from(c.pid) == Ok(satellite));
        let Some(handle) = running().filter(|_| from_satellite) else {
            return;
        };
        let Some(display) = handle.x11.clone() else {
            return;
        };
        let _ = thread::Builder::new()
            .name("x11-window-type".into())
            .spawn(move || {
                if xwayland::is_independent(&display, &title) {
                    let _ = handle.send(Command::Float { window: id });
                }
            });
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
            Command::Blur => {
                self.focus(None);
                self.shared.pending_blurs.fetch_sub(1, Ordering::AcqRel);
            }
            Command::Float { window } => self.float(window),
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
            Command::CopyToHost(n) => {
                if self.selections.load(Ordering::Acquire) == n {
                    self.copy_to_host(n);
                }
            }
            Command::OfferHost(n) => {
                if self.selections.load(Ordering::Acquire) == n {
                    self.offer_host();
                }
            }
            Command::PrimarySelection { window, reply } => self.read_primary(window, reply),
            Command::ReadDrag { mime, reply } => self.read_drag(mime, reply),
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
    /// コピー（画像など）はホストへ渡さず、内蔵コンポジターのアプリの間でだけ貼り付けられる。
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
                if let Some(text) = read.and_then(|b| String::from_utf8(b).ok())
                    && clipboard::write_if_current(&text, &selections, n)
                {
                    let _ = commands.send(Command::OfferHost(n));
                }
            });
    }

    /// `window` のアプリが最後に選択した文字を読んで返す。ほかのウィンドウの選択や、読めなければ `None`。
    fn read_primary(&self, window: u64, reply: mpsc::Sender<Option<String>>) {
        let Ok((mut reader, writer)) = std::io::pipe() else {
            return;
        };
        let mime = if self
            .primary_owner
            .is_some_and(|owner| self.root_of(owner) == self.root_of(window))
        {
            TEXT_TYPES.into_iter().find(|&mime| {
                let Ok(fd) = writer.try_clone() else {
                    return false;
                };
                request_primary_client_selection(&self.seat, mime.into(), fd.into()).is_ok()
            })
        } else {
            None
        };
        drop(writer);
        let Some(mime) = mime else {
            let _ = reply.send(None);
            return;
        };
        let _ = thread::Builder::new()
            .name("selection-read".into())
            .spawn(move || {
                // 受け側（`primary_selection`）の待ち時間に合わせる。
                let read = read_with_deadline(&mut reader, Duration::from_secs(2), 16 << 20);
                let _ = reply.send(read.and_then(|bytes| match mime {
                    "STRING" => Some(bytes.into_iter().map(char::from).collect()),
                    _ => String::from_utf8(bytes).ok(),
                }));
            });
    }

    fn read_drag(&mut self, mime: String, reply: mpsc::Sender<Option<Vec<u8>>>) {
        let (Some(source), Ok((mut reader, writer))) = (&self.drag_source, std::io::pipe()) else {
            return;
        };
        // 送り元には複製が届くので、こちらの書き込み側は閉じる（閉じないと、読み終わりが分からない）。
        source.send(mime, writer.as_fd());
        drop(writer);
        let _ = thread::Builder::new()
            .name("drag-read".into())
            .spawn(move || {
                // 受け側（`read_drag`）の待ち時間に合わせる。
                let _ = reply.send(read_with_deadline(
                    &mut reader,
                    Duration::from_secs(5),
                    256 << 20,
                ));
            });
    }

    /// 文字列を、IME が受け持っている文字入力欄（text-input-v3）へ確定した文字列として送る。欄が無ければ `false`。
    /// IME が無いときは、アプリが欄を有効にしてもコンポジターには伝わらない（`smithay` は IME へ中継するだけ）ため、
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

    /// IME の変換候補ウィンドウを出している、フォーカスのあるウィンドウを再描画する。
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

    /// キーボードのフォーカスを持つウィンドウ。ポップアップなら、そのウィンドウを返す。
    fn focused_window(&self) -> Option<u64> {
        let surface = self.keyboard.current_focus()?;
        let root = self
            .popups
            .find_popup(&surface)
            .and_then(|popup| find_popup_root_surface(&popup).ok())
            .unwrap_or(surface);
        self.managed_by_surface(&root)
    }

    /// 最上位の面が `root` のウィンドウ。
    fn managed_by_surface(&self, root: &WlSurface) -> Option<u64> {
        self.windows
            .iter()
            .find(|w| w.window.toplevel().is_some_and(|t| t.wl_surface() == root))
            .map(|w| w.id)
    }

    /// ミラーリングが画像を取得した（またはミラーリングが始まった）。再描画があれば画像にし、アプリに次の描画を許可する（重ねて
    /// 表示するダイアログにも）。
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

    /// 再描画した `id` のウィンドウ（ダイアログなら、重ねて表示する親）。ミラーリングが画像を待っていれば（前の画像を取得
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
        let frame_waiting = w.view.frame.lock().unwrap().is_some();
        if frame_waiting {
            // 映像の取得を待つ間も、メニューは再描画する。
            *w.view.popups.lock().unwrap() =
                render::render_popups(&w.window, &dialogs, ime.as_ref());
            return;
        }
        w.dirty = false;
        if !w.publish_frame(&dialogs, ime.as_ref()) {
            // 映像を作れなくても、メニューは更新する。
            *w.view.popups.lock().unwrap() =
                render::render_popups(&w.window, &dialogs, ime.as_ref());
            // 画像にできなければ、ミラーリングが画像を取得する通知（`Presented`）は来ない。アプリの描画の許可を止めない。
            send_frames(&w.window, &dialogs, &output, time);
        }
    }

    /// ミラーリングの `id` のウィンドウの、範囲の左上からの位置 `at` にあるサーフェス。手前のダイアログから順に探す。返すのは、サーフェスを
    /// 持つウィンドウ、サーフェスとその左上の位置（`id` のサーフェスの座標）、サーフェスがメニュー（`xdg_popup`）かどうか。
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

    /// キーボードのフォーカスを `id` のウィンドウに移す（`None` で外す）。フォーカスのあるウィンドウを前面にする
    /// （xdg_toplevel の activated）。
    /// ダイアログにフォーカスがある間も、OS キーボードの入力先としては親（ミラーリングしているウィンドウ）を報告する。
    fn focus(&mut self, id: Option<u64>) {
        let surface = id
            .and_then(|id| self.windows.iter().find(|w| w.id == id))
            .and_then(|w| w.window.toplevel())
            .map(ToplevelSurface::wl_surface)
            .filter(|surface| mapped(surface))
            .cloned();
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
        let Some(mut layout) = xkbmap::Layout::parse(&current) else {
            return;
        };
        let mut missing: Vec<char> = Vec::new();
        for c in text.chars() {
            if layout.find(xkbmap::keysym(c)).is_none() && !missing.contains(&c) {
                missing.push(c);
            }
        }
        if !missing.is_empty() {
            let mut extra = [self.extra_chars.as_slice(), &missing].concat();
            let keymap = xkbmap::extend_keymap(&base, &extra).or_else(|| {
                extra = missing.clone();
                xkbmap::extend_keymap(&base, &extra)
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
            let Some(extended) = xkbmap::Layout::parse(&keymap) else {
                return;
            };
            layout = extended;
        }
        let taps: Vec<KeyEvent> = text
            .chars()
            .filter_map(|c| {
                let (code, level) = layout.find(xkbmap::keysym(c))?;
                Some(xkbmap::level_tap(code, level))
            })
            .flatten()
            .collect();
        self.keys(&taps);
    }

    /// ミラーリングに渡すマウスカーソルを、アプリの指定に合わせる。名前で指定したカーソル（`cursor-shape`）は提供していないため、
    /// 届くのは画像か、隠す指定だけである。
    fn update_drag_icon(&self) {
        let image = self
            .drag_surface
            .as_ref()
            .and_then(render::render_cursor)
            .map(|cursor| cursor.image);
        *self.shared.drag_icon.lock().unwrap() = image;
    }

    /// 開始時に静止画の通知を届け、その後は出力の表示周期で通知する。
    fn start_drag_frames(&mut self) {
        use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
        let Some(mode) = self.output.current_mode() else {
            return;
        };
        let interval = Duration::from_nanos(1_000_000_000_000 / mode.refresh as u64);
        self.send_drag_frame(interval);
        if self.drag_surface.is_none() || self.drag_frame_timer {
            return;
        }
        self.drag_frame_timer = self
            .loop_handle
            .insert_source(Timer::from_duration(interval), move |_, _, state| {
                if state.drag_surface.is_none() {
                    state.drag_frame_timer = false;
                    return TimeoutAction::Drop;
                }
                state.send_drag_frame(interval);
                TimeoutAction::ToDuration(interval)
            })
            .is_ok();
    }

    fn send_drag_frame(&self, interval: Duration) {
        if let Some(surface) = &self.drag_surface {
            smithay::desktop::utils::send_frames_surface_tree(
                surface,
                &self.output,
                self.started.elapsed(),
                Some(interval),
                |_, _| Some(self.output.clone()),
            );
        }
    }

    fn update_cursor(&self) {
        let cursor = match &self.cursor {
            CursorImageStatus::Surface(surface) => render::render_cursor(surface).map(Arc::new),
            CursorImageStatus::Hidden | CursorImageStatus::Named(_) => None,
        };
        let mut shared = self.shared.cursor.lock().unwrap();
        // 変わっていなければ同じ `Arc` のまま残す（ミラーリングのワーカーは変化を比較して伝える）。
        if shared.as_deref() != cursor.as_deref() {
            *shared = cursor;
        }
    }

    /// ウィンドウの一覧を、ミラーリングとキャプチャー元の一覧が読む形にする。ダイアログ（親のあるウィンドウ）は親のミラーリングに重ねて
    /// 表示するため、載せない。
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
                    process: w.process.clone(),
                    floating: w.floating,
                    dialogs: self
                        .windows
                        .iter()
                        .filter(|d| {
                            d.id != w.id && d.listed.is_some() && self.root_of(d.id) == w.id
                        })
                        .count(),
                    view: w.view.clone(),
                })
            })
            .collect();
        let mut shared = self.shared.windows.lock().unwrap();
        let same = shared.len() == listed.len()
            && shared.iter().zip(&listed).all(|(a, b)| {
                a.id == b.id && a.title == b.title && a.app_id == b.app_id && a.dialogs == b.dialogs
            });
        *shared = listed;
        if !same {
            self.shared.generation.fetch_add(1, Ordering::AcqRel);
        }
    }
}

/// 一覧に載せるタイトルと `app_id`。まだ何も描画していないウィンドウは、ミラーリングできないため載せない（`None`）。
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

/// アプリが申告した大きさの範囲（`xdg_toplevel.set_min_size`・`set_max_size`。0は制限なし）。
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

impl CompositorHandler for State {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        &client.get_data::<ClientState>().unwrap().compositor
    }

    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<Self>(surface);
        let mut root = surface.clone();
        while let Some(parent) = get_parent(&root) {
            root = parent;
        }
        if self.drag_surface.as_ref() == Some(&root) {
            self.update_drag_icon();
            return;
        }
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
        if let Some(PopupKind::Xdg(popup)) = self.popups.find_popup(&root) {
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
        if let Some(toplevel) = window.toplevel()
            && mapped(toplevel.wl_surface())
            && let Some(w) = self.windows.iter_mut().find(|w| w.id == id)
            && !w.entered
        {
            w.entered = true;
            self.output.enter(toplevel.wl_surface());
        }
        // 一覧に載せる内容（描画済みか、タイトル、`app_id`）が変わったときだけ、一覧を再生成する。
        let listed = listing(&window);
        if listed.is_none() && self.window(id).is_some_and(|w| w.listed.is_some()) {
            self.remove_from_scene(id, false);
            return;
        }
        let focused = self.shared.focused.load(Ordering::Acquire);
        if let Some(w) = self.window(id)
            && w.listed != listed
        {
            let shown = w.listed.is_none() && listed.is_some();
            let dialog = w.parent.is_some();
            let title = listed.as_ref().map(|l| l.0.clone()).unwrap_or_default();
            w.listed = listed;
            self.publish();
            // 出たダイアログには、親にフォーカスがあればフォーカスを移す（デスクトップと同じく、すぐ操作できる）。
            if shown && dialog && focused != 0 && self.root_of(id) == focused {
                self.focus(Some(id));
            }
            if shown && dialog {
                self.check_independent(id, &window, title);
            }
        }
        self.redrawn(id);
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
        set_data_device_focus(&self.display, seat, client.clone());
        set_primary_focus(&self.display, seat, client);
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

#[derive(Default)]
struct ClientState {
    pidfd: Option<Arc<OwnedFd>>,
    compositor: CompositorClientState,
    /// このプロセスがつないだ IME。input-method と仮想キーボードを使える。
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

/// アプリがコピーしたテキストを読み終える（書き込み側を閉じる）までの待ちの上限。閉じないアプリのために、読む
/// スレッドが残り続けないようにする。
const COPY_TIMEOUT: Duration = Duration::from_secs(10);

/// `reader` を、書き込み側が閉じるまで UTF-8 の文字列として読む。`limit` バイトを超えるか、`timeout` までに閉じない
/// か、UTF-8 でなければ `None`。
fn read_with_deadline(
    reader: &mut std::io::PipeReader,
    timeout: Duration,
    limit: usize,
) -> Option<Vec<u8>> {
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
            return Some(bytes);
        }
        bytes.extend_from_slice(&chunk[..n]);
        if bytes.len() > limit {
            return None;
        }
    }
}

delegate_compositor!(State);
delegate_shm!(State);
delegate_seat!(State);
delegate_output!(State);
delegate_viewporter!(State);
delegate_primary_selection!(State);
#[cfg(test)]
mod tests {
    use super::*;

    /// イベントループの終了後も、ウィンドウを出していたクライアントを終了させる。
    #[test]
    fn a_stopped_compositor_is_forgotten_but_its_client_is_terminated() {
        use std::os::unix::process::ExitStatusExt;

        // spawn の起動記録を持たないクライアントを再現する。
        let mut client = std::process::Command::new("sleep")
            .arg("10")
            .spawn()
            .unwrap();
        let fd = rustix::process::pidfd_open(
            rustix::process::Pid::from_raw(client.id().try_into().unwrap()).unwrap(),
            rustix::process::PidfdFlags::empty(),
        )
        .unwrap();
        let client_process = Process::from_peer(client.id(), Arc::new(fd));
        let (tx, _rx) = channel::channel::<Command>();
        let handle = Arc::new(Handle {
            socket: "compositor-test-retired".into(),
            x11: None,
            fcitx: false,
            xim: None,
            commands: tx,
            shared: Arc::new(Shared {
                windows: Mutex::new(vec![Listed {
                    id: 1,
                    title: String::new(),
                    app_id: String::new(),
                    process: Some(client_process),
                    dialogs: 0,
                    floating: false,
                    view: Arc::default(),
                }]),
                focused: AtomicU64::new(0),
                drag_icon: Mutex::default(),
                drag_types: Mutex::default(),
                pending_blurs: AtomicU64::new(0),
                pointed: AtomicU64::new(0),
                cursor: Mutex::new(None),
                generation: AtomicU64::new(3),
                epoch: 7,
                stopped: AtomicBool::new(false),
            }),
            subscribers: AtomicU64::new(0),
        });
        *HANDLE.lock().unwrap() = Some(Arc::clone(&handle));
        // 一覧の変更番号は起動世代と組み合わせるため、再起動後の新しい世代と衝突しない。
        assert_eq!(generation(), (7 << 32) | 3);
        handle.shared.stopped.store(true, Ordering::Release);
        assert!(running().is_none());
        assert!(HANDLE.lock().unwrap().is_none());
        drop(handle);

        process::shutdown(Duration::ZERO, Duration::from_secs(2));
        if client.try_wait().unwrap().is_none() {
            let _ = client.kill();
        }
        assert_eq!(client.wait().unwrap().signal(), Some(libc::SIGTERM));
    }

    #[test]
    fn a_copy_is_read_until_the_writer_closes() {
        use std::io::Write;
        let (mut reader, mut writer) = std::io::pipe().unwrap();
        writer.write_all("こんにちは".as_bytes()).unwrap();
        drop(writer);
        assert_eq!(
            read_with_deadline(&mut reader, Duration::from_secs(5), 1 << 10).as_deref(),
            Some("こんにちは".as_bytes())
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
