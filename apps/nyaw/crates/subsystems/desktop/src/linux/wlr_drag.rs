//! wlroots 系のホストの Wayland のドラッグ＆ドロップ。ドラッグはポインタの下の自分の面からしか始められず、
//! ドラッグ中の中身も自分の面の上でしか分からないので、出力を覆う透明な layer-shell の面を、その間だけ出す。

use std::{
    io::Read as _,
    os::fd::AsFd,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::{Duration, Instant},
};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use wayland_client::{
    Connection, Dispatch, EventQueue, QueueHandle, WEnum, event_created_child,
    protocol::{
        wl_buffer, wl_compositor, wl_data_device, wl_data_device_manager, wl_data_offer,
        wl_data_source, wl_pointer, wl_region, wl_registry, wl_seat, wl_shm, wl_shm_pool,
        wl_surface,
    },
};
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

/// 出力の配置の論理座標で指すポインタ（出力に結び付けない仮想ポインタ）。
pub(super) struct Roam {
    conn: Connection,
    queue: EventQueue<State>,
    state: State,
    pointer: virtual_pointer::ZwlrVirtualPointerV1,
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
    data: Option<wl_data_device_manager::WlDataDeviceManager>,
    shell: Option<shell::ZwlrLayerShellV1>,
    pointers: Option<pointers::ZwlrVirtualPointerManagerV1>,
    /// 配置の順に束縛した出力（グローバル名, 出力）。
    outputs: Vec<(u32, wayland_client::protocol::wl_output::WlOutput)>,
    configured: Option<(u32, u32)>,
    /// 左ボタンを押したときの番号（ドラッグを始めるのに要る）。
    pressed: Option<u32>,
    /// ほかのアプリのドラッグが面に入ったときの番号と中身、その形式。
    entered: Option<(u32, wl_data_offer::WlDataOffer)>,
    offered: Vec<String>,
    dropped: bool,
    /// 自分が始めたドラッグの中身と、終わったか。送信スレッドと共有するため `Arc` で持つ。
    payload: std::sync::Arc<[u8]>,
    done: Option<bool>,
}

impl Roam {
    pub(super) fn new() -> Result<Self, Error> {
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
        let manager = state
            .pointers
            .as_ref()
            .ok_or_else(|| Error("this compositor has no virtual pointer".into()))?;
        let pointer = manager.create_virtual_pointer(state.seat.as_ref(), &qh, ());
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
            self.pointer.motion_absolute(
                self.time(),
                (x - left + dx).clamp(0, w - 1) as u32,
                (y - top).clamp(0, h - 1) as u32,
                w as u32,
                h as u32,
            );
            self.pointer.frame();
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
        self.pointer.button(self.time(), BTN_LEFT, state);
        self.pointer.frame();
        self.queue.roundtrip(&mut self.state)?;
        Ok(())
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

    /// `at` のある出力を覆う透明な面を出す。返した面・レイヤー・バッファは、使い終わったら破棄する
    /// （バッファは代理オブジェクトを落とすだけでは破棄要求が送られない）。
    fn cover(
        &mut self,
        (x, y): (i32, i32),
    ) -> Result<
        (
            wl_surface::WlSurface,
            layer::ZwlrLayerSurfaceV1,
            wl_buffer::WlBuffer,
        ),
        Error,
    > {
        let missing = || Error("this compositor cannot start a drag".into());
        let global = self
            .outputs
            .iter()
            .find(|o| {
                let (left, top, w, h) = o.logical;
                (left..left + w).contains(&x) && (top..top + h).contains(&y)
            })
            .map(|o| o.global)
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
        let Some(shell) = self.state.shell.clone() else {
            return Err(missing());
        };
        let surface = compositor.create_surface(&qh, ());
        let layer = shell.get_layer_surface(
            &surface,
            output.as_ref(),
            shell::Layer::Overlay,
            "nyaw-drag".into(),
            &qh,
            (),
        );
        // 途中で失敗しても、作った面とレイヤーは必ず破棄する。
        let setup = (|| {
            layer.set_anchor(layer::Anchor::all());
            layer.set_exclusive_zone(-1);
            self.state.configured = None;
            surface.commit();
            self.dispatch(REPLY_WAIT, |s| s.configured.is_some())?;
            let (w, h) = self.state.configured.ok_or_else(missing)?;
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
        match setup.and_then(|buffer| {
            self.queue
                .roundtrip(&mut self.state)
                .map(|_| buffer)
                .map_err(Error::from)
        }) {
            Ok(buffer) => Ok((surface, layer, buffer)),
            Err(error) => {
                layer.destroy();
                surface.destroy();
                Err(error)
            }
        }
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
        let (surface, layer, buffer) = self.cover(at)?;
        let probed = (|| -> Result<Option<(u32, wl_data_offer::WlDataOffer)>, Error> {
            self.motion(at)?;
            self.dispatch(SETTLE, |s| s.entered.is_some())?;
            Ok(self.state.entered.take())
        })();
        layer.destroy();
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
    pub(super) fn take<T>(
        &mut self,
        at: (i32, i32),
        release: impl FnOnce(),
        read: impl FnOnce(&[String], &dyn Fn(&str) -> Option<Vec<u8>>) -> T,
    ) -> Result<Option<T>, Error> {
        let qh = self.queue.handle();
        let (Some(data), Some(seat)) = (&self.state.data, &self.state.seat) else {
            release();
            return Ok(None);
        };
        let device = data.get_data_device(seat, &qh, ());
        self.state.entered = None;
        self.state.offered.clear();
        self.state.dropped = false;
        let (surface, layer, buffer) = self.cover(at)?;
        // 失敗しても、面・レイヤー・バッファ・装置は必ず破棄し、`release` は必ず呼ぶ。
        let mut entered = None;
        let step = (|| {
            self.motion(at)?;
            self.dispatch(SETTLE, |s| s.entered.is_some())?;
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
        release();
        let mut result = None;
        let mut dispatch_error = None;
        if step.is_ok()
            && let Some((_, offer)) = &entered
        {
            // 送信の失敗を「届いていない」として握りつぶさず、後始末のあとで呼び出し側へ返す。
            match self.dispatch(REPLY_WAIT, |s| s.dropped) {
                Ok(true) => {
                    let conn = &self.conn;
                    result = Some(read(&self.state.offered, &|mime| {
                        receive(conn, offer, mime)
                    }));
                    offer.finish();
                }
                Ok(false) => {}
                Err(error) => dispatch_error = Some(error),
            }
        }
        if let Some((_, offer)) = entered {
            offer.destroy();
        }
        layer.destroy();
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
        let pointer = seat.get_pointer(&qh, ());
        let (surface, layer, buffer) = self.cover(at)?;
        // 失敗しても、面・レイヤー・バッファ・ポインタ・装置は必ず破棄し、ボタンは必ず離す。
        let result = (|| {
            self.motion(at)?;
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
            surface.commit();
            region.destroy();
            let outcome = (|| {
                self.motion(at)?;
                self.dispatch(SETTLE, |_| false)?;
                self.motion(at)?;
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
        layer.destroy();
        surface.destroy();
        buffer.destroy();
        pointer.release();
        device.release();
        let _ = self.queue.roundtrip(&mut self.state);
        result
    }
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
        self.pointer.destroy();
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

impl Dispatch<wl_pointer::WlPointer, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_pointer::Event::Button {
            serial,
            state: WEnum::Value(wl_pointer::ButtonState::Pressed),
            ..
        } = event
        {
            state.pressed = Some(serial);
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
                id: Some(offer),
                ..
            } => state.entered = Some((serial, offer)),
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
    wl_seat::WlSeat,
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
