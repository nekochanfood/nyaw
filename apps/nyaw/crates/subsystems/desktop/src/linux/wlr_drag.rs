//! ホストの Wayland のドラッグ＆ドロップ。ドラッグはポインタの下の自分の面からしか始められず、
//! ドラッグ中の中身も自分の面の上でしか分からないので、出力を覆う透明な layer-shell の面を、その間だけ出す。
//! ポインタは、wlroots 系では仮想ポインタ、KDE と GNOME では wm のポインタ（コンポジタに頼んで動かす）を使う。

use std::{
    io::Read as _,
    os::fd::AsFd,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::{Duration, Instant},
};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, event_created_child,
    protocol::{
        wl_buffer, wl_compositor, wl_data_device, wl_data_device_manager, wl_data_offer,
        wl_data_source, wl_pointer, wl_region, wl_registry, wl_seat, wl_shm, wl_shm_pool,
        wl_surface,
    },
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};
use wayland_protocols_wlr::{
    layer_shell::v1::client::{zwlr_layer_shell_v1 as shell, zwlr_layer_surface_v1 as layer},
    virtual_pointer::v1::client::{
        zwlr_virtual_pointer_manager_v1 as pointers, zwlr_virtual_pointer_v1 as virtual_pointer,
    },
};

use super::{Error, wayland};

/// コンポジタやドロップ先の応答を待つ時間。
const REPLY_WAIT: Duration = Duration::from_secs(2);
/// ドロップ先がドラッグの通知を処理するのを待つ時間。
const SETTLE: Duration = Duration::from_millis(100);
const BTN_LEFT: u32 = 0x110;
/// 同時に走らせる送信スレッドの上限と、1 回の送信を待つ上限。受け手が読まなければ、期限で打ち切る。
const MAX_SENDS: usize = 4;
const SEND_WAIT: Duration = Duration::from_secs(10);

/// 走っている送信スレッドの数。
static SENDS: AtomicUsize = AtomicUsize::new(0);

struct SendSlot;

impl Drop for SendSlot {
    fn drop(&mut self) {
        SENDS.fetch_sub(1, Ordering::AcqRel);
    }
}

/// ドラッグの中身を、受け手が読むのを待ちながら書き切る。期限を過ぎたら打ち切る。
fn write_payload(file: std::fs::File, data: &[u8]) {
    write_payload_until(file, data, Instant::now() + SEND_WAIT);
}

/// `file` を非ブロッキングにして、`deadline` までに書き切る。ブロッキングのままでは、書く量が
/// パイプの空き容量を超えたところで止まり、期限が効かない。
fn write_payload_until<W: std::io::Write + AsFd>(mut file: W, data: &[u8], deadline: Instant) {
    use std::os::fd::AsRawFd as _;
    // SAFETY: 自分のファイル記述子にフラグを読む・付けるだけである。
    let flags = unsafe { libc::fcntl(file.as_fd().as_raw_fd(), libc::F_GETFL) };
    if flags < 0
        || unsafe {
            libc::fcntl(
                file.as_fd().as_raw_fd(),
                libc::F_SETFL,
                flags | libc::O_NONBLOCK,
            )
        } < 0
    {
        return;
    }
    let mut sent = 0;
    while sent < data.len() {
        let remain = deadline.saturating_duration_since(Instant::now());
        if remain.is_zero() {
            return;
        }
        let wait = remain.min(Duration::from_millis(50));
        let step = Timespec {
            tv_sec: wait.as_secs() as i64,
            tv_nsec: wait.subsec_nanos() as i64,
        };
        if poll(&mut [PollFd::new(&file, PollFlags::OUT)], Some(&step)).unwrap_or(0) == 0 {
            continue;
        }
        match file.write(&data[sent..]) {
            Ok(0) => continue,
            Ok(written) => sent += written,
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            Err(_) => return,
        }
    }
}

/// 出力を覆う面の役割。
enum Cover {
    Layer(layer::ZwlrLayerSurfaceV1),
    Toplevel(xdg_surface::XdgSurface, xdg_toplevel::XdgToplevel),
}

impl Cover {
    fn destroy(&self) {
        match self {
            Self::Layer(layer) => layer.destroy(),
            Self::Toplevel(window, toplevel) => {
                toplevel.destroy();
                window.destroy();
            }
        }
    }
}

/// ドラッグに使うポインタ。
enum Pointer {
    /// 出力に結び付けない仮想ポインタ（wlroots 系）。
    Virtual(virtual_pointer::ZwlrVirtualPointerV1),
    /// コンポジタに頼んで動かすポインタ（KDE と GNOME）。
    Host(wm::Pointer),
    Capture,
}

/// [`Roam::discard`] の失敗。
pub(super) enum Discard {
    /// 面を出せたが、ドラッグの受信も通常のポインタ入力も確かめられなかった（ドラッグが続いているかもしれない）。
    Unconfirmed,
    /// 面を出せないなど、頼み直しても成り立たない。
    Failed(Error),
}

impl From<Error> for Discard {
    fn from(error: Error) -> Self {
        Self::Failed(error)
    }
}

/// 出力の配置の論理座標で指すポインタ。
pub(super) struct Roam {
    conn: Connection,
    queue: EventQueue<State>,
    state: State,
    pointer: Pointer,
    /// 配置全体の左上と大きさ。
    layout: (i32, i32, i32, i32),
    outputs: Vec<wayland::Output>,
    started: Instant,
}

#[derive(Default)]
struct State {
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    seat: Option<wl_seat::WlSeat>,
    has_pointer: bool,
    data: Option<wl_data_device_manager::WlDataDeviceManager>,
    shell: Option<shell::ZwlrLayerShellV1>,
    /// layer-shell の無いコンポジタ（GNOME）で、覆う面に使う。
    xdg: Option<xdg_wm_base::XdgWmBase>,
    pointers: Option<pointers::ZwlrVirtualPointerManagerV1>,
    /// 配置の順に束縛した出力（グローバル名, 出力）。
    outputs: Vec<(u32, wayland_client::protocol::wl_output::WlOutput)>,
    configured: Option<(u32, u32)>,
    /// xdg_toplevel の configure で届いた大きさ（xdg_surface の configure で確定する）。
    toplevel_size: Option<(u32, u32)>,
    /// 通常のポインタ入力を受け取っている面。
    pointer_surface: Option<wl_surface::WlSurface>,
    /// 自分のドラッグを、ポインタの下の受信先が受け取ると答えたか。
    accepted: bool,
    /// 左ボタンを押したときの番号（ドラッグを始めるのに要る）。
    pressed: Option<u32>,
    /// ほかのアプリのドラッグが面に入ったときの番号と中身、その形式。
    entered: Option<(u32, wl_data_offer::WlDataOffer)>,
    drag_surface: Option<wl_surface::WlSurface>,
    offered: Vec<String>,
    dropped: bool,
    /// 自分が始めたドラッグの中身と、終わったか。送信スレッドと共有するため `Arc` で持つ。
    payload: std::sync::Arc<[u8]>,
    done: Option<bool>,
}

impl Roam {
    pub(super) fn new() -> Result<Self, Error> {
        Self::connect(false)
    }

    fn connect(capture_pointer: bool) -> Result<Self, Error> {
        let outputs = wayland::outputs()?.0;
        let (mut left, mut top, mut right, mut bottom) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for o in &outputs {
            let (x, y, w, h) = o.logical;
            (left, top) = (left.min(x), top.min(y));
            (right, bottom) = (right.max(x + w), bottom.max(y + h));
        }
        if outputs.is_empty() {
            return Err(Error("Wayland: no output".into()));
        }
        let conn = Connection::connect_to_env()?;
        let mut queue = conn.new_event_queue();
        let qh = queue.handle();
        conn.display().get_registry(&qh, ());
        let mut state = State::default();
        queue.roundtrip(&mut state)?;
        let pointer = match &state.pointers {
            _ if capture_pointer => Pointer::Capture,
            Some(manager) => {
                Pointer::Virtual(manager.create_virtual_pointer(state.seat.as_ref(), &qh, ()))
            }
            None => Pointer::Host(
                wm::Pointer::new(os::app().name)
                    .ok_or_else(|| Error("this compositor has no virtual pointer".into()))?,
            ),
        };
        Ok(Self {
            conn,
            queue,
            state,
            pointer,
            layout: (left, top, right - left, bottom - top),
            outputs,
            started: Instant::now(),
        })
    }

    /// 出力 `global` の上の位置（0〜1）の、配置の座標。
    pub(super) fn point_on(&self, global: u32, x: f32, y: f32) -> Option<(i32, i32)> {
        let (left, top, w, h) = self.outputs.iter().find(|o| o.global == global)?.logical;
        Some((
            left + super::pixel(x, w as u32),
            top + super::pixel(y, h as u32),
        ))
    }

    fn time(&self) -> u32 {
        self.started.elapsed().as_millis() as u32
    }

    /// `at` へ動かす。直前に 1 画素ずれた所を通り、下の面に出入りが届くようにする。
    pub(super) fn motion(&mut self, (x, y): (i32, i32)) -> Result<(), Error> {
        let (left, top, w, h) = self.layout;
        if w <= 0 || h <= 0 {
            return Err(Error("Wayland: no output to point at".into()));
        }
        for dx in [1, 0] {
            let (x, y) = ((x - left + dx).clamp(0, w - 1), (y - top).clamp(0, h - 1));
            let time = self.time();
            match &mut self.pointer {
                Pointer::Capture => return Err(Error("use the capture pointer".into())),
                Pointer::Virtual(pointer) => {
                    pointer.motion_absolute(time, x as u32, y as u32, w as u32, h as u32);
                    pointer.frame();
                }
                Pointer::Host(pointer) => pointer
                    .motion((left + x, top + y))
                    .map_err(|e| Error(format!("pointer: {e}")))?,
            }
        }
        self.queue.roundtrip(&mut self.state)?;
        Ok(())
    }

    fn button(&mut self, down: bool) -> Result<(), Error> {
        let state = if down {
            wl_pointer::ButtonState::Pressed
        } else {
            wl_pointer::ButtonState::Released
        };
        let time = self.time();
        match &mut self.pointer {
            Pointer::Capture => return Err(Error("use the capture pointer".into())),
            Pointer::Virtual(pointer) => {
                pointer.button(time, BTN_LEFT, state);
                pointer.frame();
            }
            Pointer::Host(pointer) => pointer
                .button(down)
                .map_err(|e| Error(format!("pointer: {e}")))?,
        }
        self.queue.roundtrip(&mut self.state)?;
        Ok(())
    }

    /// `until` が真になるまで、`at` の上でポインタを少しずつ動かしながら待つ。コンポジタは、ポインタが
    /// 動いたときに下の面を選び直す。
    fn nudge(&mut self, at: (i32, i32), until: impl Fn(&State) -> bool) -> Result<bool, Error> {
        let deadline = Instant::now() + REPLY_WAIT;
        loop {
            self.motion(at)?;
            if self.dispatch(SETTLE, &until)? {
                return Ok(true);
            }
            if Instant::now() >= deadline {
                return Ok(false);
            }
        }
    }

    /// `until` が真になるまで、イベントを `wait` まで処理する。
    fn dispatch(&mut self, wait: Duration, until: impl Fn(&State) -> bool) -> Result<bool, Error> {
        let deadline = Instant::now() + wait;
        let step = Timespec {
            tv_sec: 0,
            tv_nsec: 5_000_000,
        };
        loop {
            self.queue.dispatch_pending(&mut self.state)?;
            if until(&self.state) {
                return Ok(true);
            }
            if Instant::now() >= deadline {
                return Ok(false);
            }
            self.conn
                .flush()
                .map_err(|e| Error(format!("Wayland: {e}")))?;
            let Some(guard) = self.queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            if poll(&mut [PollFd::new(&fd, PollFlags::IN)], Some(&step)).unwrap_or(0) > 0 {
                let _ = guard.read();
            }
        }
    }

    /// `at` のある出力を覆う透明な面を出す。返した面・覆い・バッファは、使い終わったら破棄する
    /// （バッファは代理オブジェクトを落とすだけでは破棄要求が送られない）。
    fn cover(
        &mut self,
        (x, y): (i32, i32),
    ) -> Result<(wl_surface::WlSurface, Cover, wl_buffer::WlBuffer), Error> {
        let missing = || Error("this compositor cannot start a drag".into());
        let (global, size) = self
            .outputs
            .iter()
            .find(|o| {
                let (left, top, w, h) = o.logical;
                (left..left + w).contains(&x) && (top..top + h).contains(&y)
            })
            .map(|o| (o.global, (o.logical.2, o.logical.3)))
            .ok_or_else(missing)?;
        let qh = self.queue.handle();
        let output = self
            .state
            .outputs
            .iter()
            .find(|(g, _)| *g == global)
            .map(|(_, o)| o.clone());
        let Some(compositor) = self.state.compositor.clone() else {
            return Err(missing());
        };
        let surface = compositor.create_surface(&qh, ());
        let cover = if let Some(shell) = self.state.shell.clone() {
            let layer = shell.get_layer_surface(
                &surface,
                output.as_ref(),
                shell::Layer::Overlay,
                "nyaw-drag".into(),
                &qh,
                (),
            );
            layer.set_anchor(layer::Anchor::all());
            layer.set_exclusive_zone(-1);
            Cover::Layer(layer)
        } else if let Some(xdg) = self.state.xdg.clone() {
            // layer-shell が無ければ、出力の全画面のウィンドウにして、wm に前面へ出してもらう。
            let window = xdg.get_xdg_surface(&surface, &qh, ());
            let toplevel = window.get_toplevel(&qh, ());
            toplevel.set_title("nyaw-drag".into());
            toplevel.set_fullscreen(output.as_ref());
            Cover::Toplevel(window, toplevel)
        } else {
            surface.destroy();
            return Err(missing());
        };
        // 途中で失敗しても、作った面と覆いは必ず破棄する。
        let setup = (|| {
            self.state.configured = None;
            surface.commit();
            self.dispatch(REPLY_WAIT, |s| s.configured.is_some())?;
            let (w, h) = match self.state.configured.ok_or_else(missing)? {
                // 大きさを決めないコンポジタには、出力の大きさで出す。
                (0, 0) => (size.0 as u32, size.1 as u32),
                size => size,
            };
            let size = w as usize * h as usize * 4;
            let fd = rustix::fs::memfd_create(c"nyaw-drag", rustix::fs::MemfdFlags::CLOEXEC)
                .and_then(|fd| rustix::fs::ftruncate(&fd, size as u64).map(|()| fd))
                .map_err(|e| Error(e.to_string()))?;
            let shm = self.state.shm.clone().ok_or_else(missing)?;
            let pool = shm.create_pool(fd.as_fd(), size as i32, &qh, ());
            let buffer = pool.create_buffer(
                0,
                w as i32,
                h as i32,
                w as i32 * 4,
                wl_shm::Format::Argb8888,
                &qh,
                (),
            );
            pool.destroy();
            surface.attach(Some(&buffer), 0, 0);
            surface.commit();
            Ok(buffer)
        })();
        let shown = setup.and_then(|buffer| {
            self.queue.roundtrip(&mut self.state).map_err(Error::from)?;
            // ウィンドウは、手前に出てポインタの下に来るまで、押してもドラッグを始められない。
            if matches!(cover, Cover::Toplevel(..))
                && !matches!(self.pointer, Pointer::Capture)
                && !wm::focus(std::process::id(), REPLY_WAIT)
            {
                buffer.destroy();
                return Err(Error("cannot raise the drag surface".into()));
            }
            Ok(buffer)
        });
        match shown {
            Ok(buffer) => Ok((surface, cover, buffer)),
            Err(error) => {
                cover.destroy();
                surface.destroy();
                Err(error)
            }
        }
    }

    /// 中身を受け取らない自分の面の上でドラッグを終える。通常のポインタ入力が面に戻っていれば、押下だけを終える。
    /// ポインタは取り込み元で動かすので、別の画面へ動かせるエージェントがなくても中止できる。
    pub(super) fn discard(
        output: u32,
        x: f32,
        y: f32,
        mut input: impl FnMut(bool) -> Result<(), Error>,
    ) -> Result<(), Discard> {
        let mut roam = Self::connect(true)?;
        let at = roam
            .point_on(output, x, y)
            .ok_or_else(|| Error("drag output disappeared".into()))?;
        // 席を束縛した後の capabilities を受け取ってからポインタを作る。
        roam.queue.roundtrip(&mut roam.state).map_err(Error::from)?;
        let qh = roam.queue.handle();
        let (Some(data), Some(seat)) = (&roam.state.data, &roam.state.seat) else {
            return Err(Error("cannot confirm drag receiver".into()).into());
        };
        let device = data.get_data_device(seat, &qh, ());
        let pointer = roam.state.has_pointer.then(|| seat.get_pointer(&qh, ()));
        let result = roam
            .cover(at)
            .map_err(Discard::from)
            .and_then(|(surface, cover, buffer)| {
                let result = (|| {
                    input(false)?;
                    let drag_here = |s: &State| s.drag_surface.as_ref() == Some(&surface);
                    let ordinary_here = |s: &State| {
                        s.drag_surface.is_none() && s.pointer_surface.as_ref() == Some(&surface)
                    };
                    if !roam.dispatch(SETTLE, |s| drag_here(s) || ordinary_here(s))? {
                        // Enter が無いだけでは、ドラッグが終わったとは判断できない。
                        return Err(Discard::Unconfirmed);
                    }
                    input(true)?;
                    if drag_here(&roam.state) {
                        // ボタンは別の接続から離すので、その解放が届くまで面を残す。
                        roam.dispatch(REPLY_WAIT, |s| s.dropped || s.drag_surface.is_none())?;
                    }
                    Ok(())
                })();
                cover.destroy();
                surface.destroy();
                buffer.destroy();
                result
            });
        if let Some(pointer) = pointer
            && pointer.version() >= 3
        {
            pointer.release();
        }
        device.release();
        let _ = roam.conn.flush();
        result
    }

    /// `at` の上でドラッグ中の、ホストのアプリの中身の形式。ドラッグしていなければ空。
    pub(super) fn offered(&mut self, at: (i32, i32)) -> Result<Vec<String>, Error> {
        let qh = self.queue.handle();
        let (Some(data), Some(seat)) = (&self.state.data, &self.state.seat) else {
            return Ok(Vec::new());
        };
        let device = data.get_data_device(seat, &qh, ());
        self.state.entered = None;
        self.state.offered.clear();
        let (surface, cover, buffer) = self.cover(at).inspect_err(|_| device.release())?;
        let probed = (|| -> Result<Option<(u32, wl_data_offer::WlDataOffer)>, Error> {
            self.motion(at)?;
            self.dispatch(SETTLE, |s| s.entered.is_some())?;
            Ok(self.state.entered.take())
        })();
        cover.destroy();
        surface.destroy();
        buffer.destroy();
        device.release();
        // 下の面に、ドラッグが戻ったことを届ける。
        let _ = self.motion(at);
        let entered = probed?;
        // 面を出たことが届く前に受け取りの口を捨てると、ドラッグが取り消される。
        Ok(match entered {
            Some((_, offer)) => {
                offer.destroy();
                std::mem::take(&mut self.state.offered)
            }
            None => Vec::new(),
        })
    }

    /// `at` の上でドラッグ中の、ホストのアプリの中身を受け取る。`release` でボタンを離すと自分の面に落ちるので、
    /// `read` に形式の一覧と、形式ごとの中身を読む関数を渡す。ドラッグしていなければ `release` だけを呼んで `None`。
    /// `release` には、ドラッグが自分の面に入ったことを確認できたかを渡す（`false` なら、ポインターは別の
    /// アプリの上に残っているかもしれない）。
    pub(super) fn take<T>(
        &mut self,
        at: (i32, i32),
        release: impl FnOnce(bool),
        read: impl FnOnce(&[String], &dyn Fn(&str) -> Option<Vec<u8>>) -> T,
    ) -> Result<Option<T>, Error> {
        let qh = self.queue.handle();
        let (Some(data), Some(seat)) = (&self.state.data, &self.state.seat) else {
            release(false);
            return Ok(None);
        };
        let device = data.get_data_device(seat, &qh, ());
        self.state.entered = None;
        self.state.offered.clear();
        self.state.dropped = false;
        self.state.drag_surface = None;
        let (surface, cover, buffer) = self.cover(at).inspect_err(|_| device.release())?;
        // 失敗しても、面・レイヤー・バッファ・装置は必ず破棄し、`release` は必ず呼ぶ。
        let mut entered = None;
        let step = (|| {
            self.motion(at)?;
            self.dispatch(SETTLE, |s| s.drag_surface.as_ref() == Some(&surface))?;
            entered = self.state.entered.take();
            if let Some((serial, offer)) = &entered {
                for mime in &self.state.offered {
                    offer.accept(*serial, Some(mime.clone()));
                }
                let copy = wl_data_device_manager::DndAction::Copy;
                offer.set_actions(copy, copy);
                self.motion(at)?;
            }
            Ok::<(), Error>(())
        })();
        let confirmed = step.is_ok() && self.state.drag_surface.as_ref() == Some(&surface);
        release(confirmed);
        let mut result = None;
        let mut dispatch_error = None;
        if confirmed {
            // 送信の失敗を「届いていない」として握りつぶさず、後始末のあとで呼び出し側へ返す。
            match self.dispatch(REPLY_WAIT, |s| s.dropped || s.drag_surface.is_none()) {
                Ok(true)
                    if self.state.dropped
                        && let Some((_, offer)) = &entered =>
                {
                    let conn = &self.conn;
                    result = Some(read(&self.state.offered, &|mime| {
                        receive(conn, offer, mime)
                    }));
                    offer.finish();
                }
                Ok(_) => {}
                Err(error) => dispatch_error = Some(error),
            }
        }
        if let Some((_, offer)) = entered {
            offer.destroy();
        }
        cover.destroy();
        surface.destroy();
        buffer.destroy();
        device.release();
        self.queue.roundtrip(&mut self.state)?;
        match (step, dispatch_error) {
            (_, Some(error)) => Err(error),
            (step, None) => step.map(|()| result),
        }
    }

    /// `at` へ、`data` を `types` の形式のドラッグ＆ドロップとして渡す。ボタンを離す直前に `still` を呼び、
    /// 偽なら渡さずに取り消す（照会の後に別のウィンドウが `at` を覆った場合に、そちらへ届くのを防ぐ）。
    pub(super) fn drop_data(
        &mut self,
        at: (i32, i32),
        types: &[&str],
        data: &[u8],
        still: &dyn Fn() -> bool,
    ) -> Result<(), Error> {
        let qh = self.queue.handle();
        let missing = || Error("this compositor cannot start a drag".into());
        let manager = self.state.data.clone().ok_or_else(missing)?;
        let seat = self.state.seat.clone().ok_or_else(missing)?;
        let device = manager.get_data_device(&seat, &qh, ());
        // 前のポインタの出入りは数えない（覆いを出すとすぐに入ることがあるので、出す前に戻す）。
        self.state.pointer_surface = None;
        let pointer = seat.get_pointer(&qh, ());
        let (surface, cover, buffer) = self.cover(at)?;
        // 失敗しても、面・レイヤー・バッファ・ポインタ・装置は必ず破棄し、ボタンは必ず離す。
        let result = (|| {
            // 覆いがポインタの下に来る前に押すと、下のウィンドウをクリックしてしまう。
            if !self.nudge(at, |s| s.pointer_surface.as_ref() == Some(&surface))? {
                return Err(Error(
                    "the drag surface did not come under the pointer".into(),
                ));
            }
            self.state.pressed = None;
            self.button(true)?;
            self.dispatch(REPLY_WAIT, |s| s.pressed.is_some())?;
            let serial = self.state.pressed.ok_or_else(missing)?;
            let source = manager.create_data_source(&qh, ());
            for mime in types {
                source.offer((*mime).into());
            }
            source.set_actions(wl_data_device_manager::DndAction::Copy);
            self.state.payload = std::sync::Arc::from(data);
            self.state.done = None;
            device.start_drag(Some(&source), &surface, None, serial);
            // ドロップが下のウィンドウに届くように、面は入力を受けないようにする（消すとドラッグが終わる）。
            let region = self
                .state
                .compositor
                .clone()
                .ok_or_else(missing)?
                .create_region(&qh, ());
            surface.set_input_region(Some(&region));
            // Mutter は、ドラッグ中に入力の範囲を変えても下のウィンドウへ移さないので、ウィンドウを隠す
            // （面は残すので、ドラッグは続く）。
            if matches!(cover, Cover::Toplevel(..)) {
                surface.attach(None, 0, 0);
            }
            surface.commit();
            region.destroy();
            let outcome = (|| {
                // 受信先が受け取ると答えるまで待つ（Mutter は、ドラッグ先を移すのに時間がかかる）。答えなくても、
                // 離して受信先に任せる。
                self.state.accepted = false;
                self.nudge(at, |s| s.accepted)?;
                // 離す直前に受信先がまだ `at` を受け取れるか確かめる。変わっていたら、取り消して渡さない
                // （呼び出し側の後始末が送信元を破棄してドラッグを取り消し、その後にボタンを離す）。
                if !still() {
                    return Err(Error("the drop target changed".into()));
                }
                self.button(false)?;
                self.dispatch(REPLY_WAIT, |s| s.done.is_some())?;
                Ok::<(), Error>(())
            })();
            source.destroy();
            outcome?;
            if self.state.done == Some(true) {
                Ok(())
            } else {
                Err(Error("nothing there accepted the drop".into()))
            }
        })();
        if result.is_err() {
            let _ = self.button(false);
        }
        cover.destroy();
        surface.destroy();
        buffer.destroy();
        pointer.release();
        device.release();
        let _ = self.queue.roundtrip(&mut self.state);
        result
    }
}

/// ホストのドラッグから受け取った中身。
enum Dropped {
    Link(String),
    Files(Vec<String>),
}

/// ホストのアプリが始めたドラッグを `at`（プロセス `pid` のウィンドウの中央）で受け取り、ゲームへ渡す。ボタンは
/// `lift` で必ず離す。nyaw の面の上で受け取ったときは `lift(true)`、受け取れなかったときは `lift(false)` を呼ぶ
/// （呼び出し側は、ポインターの残る位置の別のアプリへ落ちないよう、受け取らない面の上で離す）。ブラウザーは画像をファイルの一覧として渡さないので、
/// ファイルにしてから落とす。リンクは、URL を文字として入力する。Xwayland のウィンドウへは届かないアプリがあるので
/// （GTK で確認）、X11 のウィンドウへは XDND で渡す。
pub(super) fn take_into(
    roam: &mut Roam,
    pid: u32,
    at: (i32, i32),
    lift: &mut dyn FnMut(bool),
) -> Result<(), Error> {
    fn dropped(types: &[String], read: &dyn Fn(&str) -> Option<Vec<u8>>) -> Dropped {
        match super::text::link_of(types, read) {
            Some(url) => Dropped::Link(url),
            None => Dropped::Files(super::text::uris_of(types, read)),
        }
    }
    // Xwayland のアプリのドラッグは、XdndSelection から読む（KWin は、Wayland のドラッグへ移す途中で中身を落とすことが
    // ある）。どちらでも、ドラッグは nyaw の面の上で離して終える（ポインターの残る位置で離すと、そこにある別の
    // アプリ（ほかの画面のファイルマネージャーなど）が受け取ってしまう）。
    let x11 = super::text::host_x11_dragged(dropped)
        .filter(|data| !matches!(data, Dropped::Files(files) if files.is_empty()));
    let mut confirmed = false;
    let taken = roam.take(
        at,
        |on_cover| {
            confirmed = on_cover;
            if on_cover {
                lift(true);
            }
        },
        dropped,
    );
    if !confirmed {
        lift(false);
        return taken.map(drop);
    }
    let taken = x11.map_or(taken, |data| Ok(Some(data)));
    taken.and_then(|dropped| match dropped {
        Some(Dropped::Link(url)) => super::text::type_text(pid, &url),
        Some(Dropped::Files(uris)) if !uris.is_empty() => {
            if super::text::has_x11_window(pid) {
                super::text::drop_uris(pid, &uris)
            } else {
                let list = super::text::uri_list(&uris);
                // 中心が別のウィンドウに覆われていないか、離す直前にも確かめる。
                roam.drop_data(at, &[super::xdnd::URI_LIST], &list, &move || {
                    wm::drop_point(pid) == Some(at)
                })
            }
        }
        _ => Ok(()),
    })
}

/// ドラッグの中身を `mime` の形式で読む。応答が無ければ `None`。
fn receive(conn: &Connection, offer: &wl_data_offer::WlDataOffer, mime: &str) -> Option<Vec<u8>> {
    let (read, write) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC).ok()?;
    offer.receive(mime.into(), write.as_fd());
    conn.flush().ok()?;
    drop(write);
    let step = Timespec {
        tv_sec: 0,
        tv_nsec: 50_000_000,
    };
    let deadline = Instant::now() + REPLY_WAIT;
    let mut file = std::fs::File::from(read);
    let (mut data, mut chunk) = (Vec::new(), vec![0; 1 << 16]);
    while Instant::now() < deadline && data.len() <= 256 << 20 {
        if poll(&mut [PollFd::new(&file, PollFlags::IN)], Some(&step)).unwrap_or(0) == 0 {
            continue;
        }
        match file.read(&mut chunk).ok()? {
            0 => return Some(data),
            n => data.extend_from_slice(&chunk[..n]),
        }
    }
    None
}

impl Drop for Roam {
    fn drop(&mut self) {
        if let Pointer::Virtual(pointer) = &self.pointer {
            pointer.destroy();
        }
        let _ = self.conn.flush();
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        else {
            return;
        };
        match interface.as_str() {
            "wl_compositor" => state.compositor = Some(registry.bind(name, version.min(4), qh, ())),
            "wl_shm" => state.shm = Some(registry.bind(name, 1, qh, ())),
            "wl_seat" if state.seat.is_none() => {
                state.seat = Some(registry.bind(name, version.min(7), qh, ()))
            }
            "wl_output" => state.outputs.push((name, registry.bind(name, 1, qh, ()))),
            "wl_data_device_manager" if version >= 3 => {
                state.data = Some(registry.bind(name, 3, qh, ()))
            }
            "zwlr_layer_shell_v1" => state.shell = Some(registry.bind(name, 1, qh, ())),
            "xdg_wm_base" => state.xdg = Some(registry.bind(name, 1, qh, ())),
            "zwlr_virtual_pointer_manager_v1" => {
                state.pointers = Some(registry.bind(name, 1, qh, ()))
            }
            _ => {}
        }
    }
}

impl Dispatch<layer::ZwlrLayerSurfaceV1, ()> for State {
    fn event(
        state: &mut Self,
        proxy: &layer::ZwlrLayerSurfaceV1,
        event: layer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let layer::Event::Configure {
            serial,
            width,
            height,
        } = event
        {
            proxy.ack_configure(serial);
            state.configured = Some((width, height));
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for State {
    fn event(
        _: &mut Self,
        base: &xdg_wm_base::XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            base.pong(serial);
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ()> for State {
    fn event(
        state: &mut Self,
        window: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            window.ack_configure(serial);
            state.configured = Some(state.toplevel_size.take().unwrap_or((0, 0)));
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for State {
    fn event(
        state: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_toplevel::Event::Configure { width, height, .. } = event {
            state.toplevel_size = Some((width.max(0) as u32, height.max(0) as u32));
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities { capabilities } = event {
            state.has_pointer =
                matches!(capabilities, WEnum::Value(c) if c.contains(wl_seat::Capability::Pointer));
            if !state.has_pointer {
                state.pointer_surface = None;
            }
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter { surface, .. } => state.pointer_surface = Some(surface),
            wl_pointer::Event::Leave { .. } => state.pointer_surface = None,
            wl_pointer::Event::Button {
                serial,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                ..
            } => state.pressed = Some(serial),
            _ => {}
        }
    }
}

impl Dispatch<wl_data_device::WlDataDevice, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::Enter {
                serial,
                surface,
                id,
                ..
            } => {
                state.pointer_surface = None;
                state.drag_surface = Some(surface);
                state.entered = id.map(|offer| (serial, offer));
            }
            wl_data_device::Event::Leave => state.drag_surface = None,
            wl_data_device::Event::Drop => state.dropped = true,
            _ => {}
        }
    }

    event_created_child!(State, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, ()),
    ]);
}

impl Dispatch<wl_data_offer::WlDataOffer, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_data_offer::WlDataOffer,
        event: wl_data_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            state.offered.push(mime_type);
        }
    }
}

impl Dispatch<wl_data_source::WlDataSource, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_data_source::WlDataSource,
        event: wl_data_source::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_source::Event::Send { fd, .. } => {
                // 受け手が読むのが遅くても、イベントの処理を止めない。スレッドの数と待ち時間には上限を付ける。
                if SENDS.fetch_add(1, Ordering::AcqRel) >= MAX_SENDS {
                    SENDS.fetch_sub(1, Ordering::AcqRel);
                    drop(fd);
                } else {
                    let data = state.payload.clone();
                    if let Err(error) =
                        thread::Builder::new()
                            .name("drag-send".into())
                            .spawn(move || {
                                let _slot = SendSlot;
                                write_payload(std::fs::File::from(fd), &data);
                            })
                    {
                        SENDS.fetch_sub(1, Ordering::AcqRel);
                        logger::debug!("cannot start the drag sender", error = error.to_string());
                    }
                }
            }
            // KWin は、受け取らないときに空の形式を送る。
            wl_data_source::Event::Target { mime_type } => {
                state.accepted = mime_type.is_some_and(|m| !m.is_empty())
            }
            wl_data_source::Event::DndFinished => state.done = Some(true),
            // 完了の後にも届くコンポジタがある。
            wl_data_source::Event::Cancelled => {
                state.done.get_or_insert(false);
            }
            _ => {}
        }
    }
}

macro_rules! ignore_events {
    ($($proxy:ty),* $(,)?) => {$(
        impl Dispatch<$proxy, ()> for State {
            fn event(_: &mut Self, _: &$proxy, _: <$proxy as wayland_client::Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        }
    )*};
}
ignore_events!(
    wl_compositor::WlCompositor,
    wl_surface::WlSurface,
    wl_region::WlRegion,
    wl_shm::WlShm,
    wl_shm_pool::WlShmPool,
    wl_buffer::WlBuffer,
    wayland_client::protocol::wl_output::WlOutput,
    wl_data_device_manager::WlDataDeviceManager,
    shell::ZwlrLayerShellV1,
    pointers::ZwlrVirtualPointerManagerV1,
    virtual_pointer::ZwlrVirtualPointerV1,
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_payload_is_written_completely_to_a_reading_receiver() {
        let (read, write) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC).unwrap();
        let reader = thread::spawn(move || {
            let mut got = Vec::new();
            std::fs::File::from(read).read_to_end(&mut got).unwrap();
            got
        });
        let data: Vec<u8> = (0..=255u8).cycle().take(1 << 20).collect();
        write_payload_until(
            std::fs::File::from(write),
            &data,
            Instant::now() + Duration::from_secs(5),
        );
        assert_eq!(reader.join().unwrap(), data);
    }

    /// 受け手が読まないパイプへの書き込みは、期限で打ち切られ、滞留しない。
    #[test]
    fn a_payload_to_a_receiver_that_never_reads_is_cut_off_at_the_deadline() {
        let (read, write) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC).unwrap();
        let data = vec![7u8; 1 << 20];
        let since = Instant::now();
        write_payload_until(
            std::fs::File::from(write),
            &data,
            Instant::now() + Duration::from_millis(300),
        );
        assert!(
            since.elapsed() < Duration::from_secs(2),
            "書き込みが期限を過ぎても戻らない: {:?}",
            since.elapsed()
        );
        drop(read);
    }
}
