//! xdg-desktop-portal（KDE Plasma、GNOME など）: ScreenCast と RemoteDesktop を 1 つのセッションで開き、確認画面で
//! 選ばれたモニターを PipeWire で受け取る。入力は RemoteDesktop の `ConnectToEIS` で得た接続に libei で送る
//! （[`eis`](super::eis)）。接続できないポータルでは、RemoteDesktop の Notify* で送る。
//! セッションはプロセスで 1 つを共有し、全モニターを一度に選ばせる（確認画面はモニターの数ではなく 1 回だけ出る）。
//! 選択は復元用のトークンで保存し、次回からは確認画面を出さずに同じモニターを共有する。

use std::{
    os::fd::OwnedFd,
    path::PathBuf,
    sync::{
        Arc, Mutex, TryLockError, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use ashpd::desktop::{
    PersistMode, Session,
    remote_desktop::{Axis, DeviceType, KeyState, RemoteDesktop, SelectDevicesOptions},
    screencast::{
        CursorMode, Screencast, SelectSourcesOptions, SourceType, StartCastOptions,
        Stream as PortalStream,
    },
};
use reis::event::DeviceCapability;

use super::{
    Button, Error, Frame, ImportFormats, Inject, Pointer, Source, Touch, Wake,
    eis::{self, Eis},
    pipewire, wayland,
};

impl From<ashpd::Error> for Error {
    fn from(e: ashpd::Error) -> Self {
        match e {
            ashpd::Error::Response(_) => Self(crate::failure::DENIED.into()),
            e => Self(format!("xdg-desktop-portal: {e}")),
        }
    }
}

/// ポータルのセッション。RemoteDesktop が無いポータル（xdg-desktop-portal-wlr など）では ScreenCast だけを開き、
/// 入力は送らない。
enum Kind {
    Remote {
        portal: RemoteDesktop,
        session: Session<RemoteDesktop>,
        /// ポインタの操作が許可された。
        pointer: bool,
        /// キーボードの操作が許可された（OS キーボード。[`Portal::send_keys`]）。
        keyboard: bool,
        /// 入力を送る libei の接続。`None` なら Notify* で送る。
        eis: Option<Eis>,
    },
    Cast(Session<Screencast>),
}

pub(super) struct Portal {
    screencast: Screencast,
    kind: Kind,
    streams: Vec<PortalStream>,
}

/// 開始の要求がこの時間で返らなければ、OS の確認画面が出ているとみなす（保存した選択で復元できれば数十 ms で返る）。
const DIALOG_AFTER: Duration = Duration::from_millis(400);

/// 確認画面の応答を待っている（同じセッションを待つ他の配信も許可待ちを知らせる）。
static ASKING: AtomicBool = AtomicBool::new(false);

/// 最後に失敗した要求の時刻とエラー。
type Failure = Option<(Instant, Error)>;

/// 共有中のセッションと、最後に失敗した要求（同時に待っていた他の配信が確認画面を出し直さないため）。
static SHARED: Mutex<(Weak<Portal>, Failure)> = Mutex::new((Weak::new(), None));

/// 共有中のセッション。無ければ開く（確認画面が閉じられるまで待つ）。画面の配信と OS キーボードが共有する。
pub(super) fn shared(wake: Option<&Wake>) -> Result<Arc<Portal>, Error> {
    let asked = Instant::now();
    let mut guard = loop {
        match SHARED.try_lock() {
            Ok(guard) => break guard,
            Err(TryLockError::Poisoned(e)) => break e.into_inner(),
            // 他の配信が開いている間に確認画面が出れば、こちらも許可待ちを知らせる。
            Err(TryLockError::WouldBlock) => {
                if ASKING.load(Ordering::Acquire)
                    && let Some(wake) = wake
                {
                    wake.ask();
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    };
    if let Some(portal) = guard.0.upgrade() {
        return Ok(portal);
    }
    // 待っている間に終わった要求が失敗していれば、同じ結果を返す。
    if let Some((at, error)) = &guard.1
        && *at >= asked
    {
        return Err(error.clone());
    }
    let done = Arc::new(AtomicBool::new(false));
    {
        let (done, wake) = (done.clone(), wake.cloned());
        std::thread::spawn(move || {
            std::thread::sleep(DIALOG_AFTER);
            if !done.load(Ordering::Acquire) {
                ASKING.store(true, Ordering::Release);
                if let Some(wake) = wake {
                    wake.ask();
                }
            }
        });
    }
    let opened = pollster::block_on(Portal::open());
    done.store(true, Ordering::Release);
    ASKING.store(false, Ordering::Release);
    match opened {
        Ok(portal) => {
            let portal = Arc::new(portal);
            *guard = (Arc::downgrade(&portal), None);
            Ok(portal)
        }
        Err(error) => {
            guard.1 = Some((Instant::now(), error.clone()));
            Err(error)
        }
    }
}

/// 共有中のセッション。開いていなければ（開いている途中も含む） `None` で、確認画面は表示しない。
pub(super) fn current() -> Option<Arc<Portal>> {
    SHARED.try_lock().ok()?.0.upgrade()
}

/// 確認画面の選択を復元するトークンの保存先。
fn token_path() -> Option<PathBuf> {
    Some(os::data_dir()?.join("screencast-token"))
}

fn load_token() -> Option<String> {
    let token = std::fs::read_to_string(token_path()?).ok()?;
    Some(token.trim().to_owned()).filter(|t| !t.is_empty())
}

fn save_token(token: Option<&str>) {
    let (Some(path), Some(token)) = (token_path(), token) else {
        return;
    };
    if let Err(error) = os::write_file(&path, token) {
        logger::warn!("cannot save the screen sharing choice", error = error);
    }
}

impl Portal {
    async fn open() -> Result<Self, Error> {
        Self::open_on(Screencast::new().await?).await
    }

    /// `screencast` の接続先のポータルで、セッションを開く。
    async fn open_on(screencast: Screencast) -> Result<Self, Error> {
        let modes = screencast
            .available_cursor_modes()
            .await
            .unwrap_or_default();
        // カーソルは映像に含めず、画像と位置をメタデータで受け取る（VR のポインタの代わりに描く）。
        // メタデータが無ければ隠し、隠せなければ焼き込む。
        let cursor = [CursorMode::METADATA, CursorMode::HIDDEN]
            .into_iter()
            .find(|m| modes.contains(*m))
            .unwrap_or(CursorMode::EMBEDDED);
        let sources = SelectSourcesOptions::default()
            .set_sources(SourceType::MONITOR)
            .set_multiple(true)
            .set_cursor_mode(cursor);
        let token = load_token();
        let remote = match RemoteDesktop::with_connection(screencast.connection().clone()).await {
            Ok(remote) if remote.version() >= 2 => Some(remote),
            Ok(_) | Err(ashpd::Error::PortalNotFound(_)) => None,
            Err(e) => return Err(e.into()),
        };
        let (kind, streams) = match remote {
            Some(portal) => {
                let session = portal.create_session(Default::default()).await?;
                screencast.select_sources(&session, sources).await?;
                let devices = SelectDevicesOptions::default()
                    .set_devices(DeviceType::POINTER | DeviceType::KEYBOARD)
                    .set_persist_mode(PersistMode::ExplicitlyRevoked)
                    .set_restore_token(token.as_deref());
                portal.select_devices(&session, devices).await?;
                let selected = portal
                    .start(&session, None, Default::default())
                    .await?
                    .response()?;
                save_token(selected.restore_token());
                let pointer = selected.devices().contains(DeviceType::POINTER);
                let keyboard = selected.devices().contains(DeviceType::KEYBOARD);
                let streams = selected.streams().to_vec();
                let eis = connect_eis(&portal, &session, pointer, keyboard).await;
                (
                    Kind::Remote {
                        portal,
                        session,
                        pointer,
                        keyboard,
                        eis,
                    },
                    streams,
                )
            }
            None => {
                logger::warn!("the desktop portal has no RemoteDesktop; screens are view-only");
                let session = screencast.create_session(Default::default()).await?;
                let sources = sources
                    .set_persist_mode(PersistMode::ExplicitlyRevoked)
                    .set_restore_token(token.as_deref());
                screencast.select_sources(&session, sources).await?;
                let started = screencast
                    .start(&session, None, StartCastOptions::default())
                    .await?
                    .response()?;
                save_token(started.restore_token());
                (Kind::Cast(session), started.streams().to_vec())
            }
        };
        if streams.is_empty() {
            return Err(Error(crate::failure::DENIED.into()));
        }
        logger::info!(
            "screen sharing started",
            streams = streams.len(),
            pointer = matches!(kind, Kind::Remote { pointer: true, .. }),
            keyboard = matches!(kind, Kind::Remote { keyboard: true, .. })
        );
        Ok(Self {
            screencast,
            kind,
            streams,
        })
    }

    async fn remote(&self) -> Result<OwnedFd, Error> {
        let options = Default::default();
        Ok(match &self.kind {
            Kind::Remote { session, .. } => {
                self.screencast
                    .open_pipe_wire_remote(session, options)
                    .await?
            }
            Kind::Cast(session) => {
                self.screencast
                    .open_pipe_wire_remote(session, options)
                    .await?
            }
        })
    }

    /// `output` を映しているストリーム。位置で照合し、出力もストリームも 1 つだけならそれを使う。
    fn stream(&self, output: &wayland::Output, outputs: usize) -> Option<&PortalStream> {
        let monitors: Vec<&PortalStream> = self
            .streams
            .iter()
            .filter(|s| s.source_type().is_none_or(|t| t == SourceType::MONITOR))
            .collect();
        monitors
            .iter()
            .find(|s| s.position() == Some((output.logical.0, output.logical.1)))
            .or_else(|| (monitors.len() == 1 && outputs == 1).then(|| &monitors[0]))
            .copied()
    }
}

impl Portal {
    /// OS キーボードを許可された。
    pub fn keyboard(&self) -> bool {
        matches!(self.kind, Kind::Remote { keyboard: true, .. })
    }

    /// キーを evdev のキーコードで送る（コンポジタの配列で解釈される）。
    pub fn keys(&self, keys: &[os::keyboard::KeyEvent]) -> std::io::Result<()> {
        let (portal, session, eis) = self.keyboard_session()?;
        for key in keys {
            match eis {
                Some(eis) => eis
                    .key(key.code.into(), key.down)
                    .map_err(|e| std::io::Error::other(e.to_string()))?,
                None => pollster::block_on(portal.notify_keyboard_keycode(
                    session,
                    key.code.into(),
                    key_state(key.down),
                    Default::default(),
                ))
                .map_err(|e| std::io::Error::other(e.to_string()))?,
            }
        }
        Ok(())
    }

    /// 配列に無い文字を keysym で送る（コンポジタが配列から探す。見つからなければ何も入力されない）。
    /// libei には keysym を送る手段が無いため、libei で接続している場合は送らない。
    pub fn keysym(&self, keysym: u32) -> std::io::Result<()> {
        let (portal, session, eis) = self.keyboard_session()?;
        if eis.is_some() {
            logger::warn!("a character is not on the keyboard layout and was not typed");
            return Ok(());
        }
        for down in [true, false] {
            pollster::block_on(portal.notify_keyboard_keysym(
                session,
                keysym as i32,
                key_state(down),
                Default::default(),
            ))
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        }
        Ok(())
    }

    /// コンポジタの配列で `Ctrl+V` を出す `codes` を、押して `hold` の間押したままにして送る。
    /// 途中で送信が失敗しても、解放を試みてからエラーを返す。
    fn send_chord(&self, codes: [u16; 2], hold: Duration) -> Result<(), super::paste::SendError> {
        use super::paste::SendError;
        let chord = |down: bool| codes.map(|code| os::keyboard::KeyEvent { code, down });
        let [ctrl, v] = chord(true);
        let ctrl = self.keys(&[ctrl]);
        let pressed = ctrl.is_ok().then(|| self.keys(&[v]));
        if matches!(pressed, Some(Ok(()))) {
            std::thread::sleep(hold);
        }
        let mut released = Ok(());
        for key in chord(false) {
            let result = self.keys(&[key]);
            if let Err(error) = &result {
                logger::warn!(
                    "cannot release a paste shortcut key",
                    code = key.code,
                    error = error
                );
            }
            released = released.and(result);
        }
        ctrl?;
        pressed
            .unwrap_or(Ok(()))
            .and(released)
            .map_err(SendError::possibly_sent)
    }

    /// `codes` の `Ctrl+V` をフォーカスのある所へ送る。
    pub(super) fn ctrl_v_with(&self, codes: [u16; 2], hold: Duration) -> super::paste::SendResult {
        if !self.keyboard() {
            return Err(
                std::io::Error::other("the desktop portal did not allow the keyboard").into(),
            );
        }
        self.send_chord(codes, hold)?;
        Ok(true)
    }

    fn keyboard_session(
        &self,
    ) -> std::io::Result<(&RemoteDesktop, &Session<RemoteDesktop>, Option<&Eis>)> {
        match &self.kind {
            Kind::Remote {
                portal,
                session,
                keyboard: true,
                eis,
                ..
            } => Ok((portal, session, eis.as_ref())),
            _ => Err(std::io::Error::other(
                "the desktop portal did not allow the keyboard",
            )),
        }
    }
}

/// portal のキーボードの許可を先に確認し、セッションと `Ctrl+V` のキーコードを返す
/// （セッションが無ければ開く。確認画面が出ることがある）。
/// クリップボードを借りる前に呼び、許可されなければ借りずに失敗させる。
/// キーコードもここで引く。フォーカスを確認してから引くと、その間にフォーカスが移る可能性があるため。
/// 返したセッションとコードは、貼り付けの間保持して使う。
pub(super) fn prepare_keys() -> std::io::Result<(Arc<Portal>, [u16; 2])> {
    let portal = shared(None).map_err(std::io::Error::other)?;
    if !portal.keyboard() {
        return Err(std::io::Error::other(
            "the desktop portal did not allow the keyboard",
        ));
    }
    let Some(codes) = super::keyboard::compositor_ctrl_v_codes() else {
        return Err(std::io::Error::other("the keyboard has no Ctrl+V"));
    };
    Ok((portal, codes))
}

/// 許可された操作の libei の接続。接続できなければ `None`（Notify* で送る）。
async fn connect_eis(
    portal: &RemoteDesktop,
    session: &Session<RemoteDesktop>,
    pointer: bool,
    keyboard: bool,
) -> Option<Eis> {
    let mut wanted = Vec::new();
    if pointer {
        wanted.extend([
            DeviceCapability::PointerAbsolute,
            DeviceCapability::Button,
            DeviceCapability::Scroll,
        ]);
    }
    if keyboard {
        wanted.push(DeviceCapability::Keyboard);
    }
    if wanted.is_empty() {
        return None;
    }
    let connected = match portal.connect_to_eis(session, Default::default()).await {
        Ok(fd) => Eis::connect(fd, &wanted),
        Err(e) => Err(e.into()),
    };
    connected
        .inspect_err(|error| {
            logger::warn!(
                "cannot connect to libei; input is sent through the portal",
                error = error
            )
        })
        .ok()
}

fn key_state(down: bool) -> KeyState {
    if down {
        KeyState::Pressed
    } else {
        KeyState::Released
    }
}

impl Drop for Portal {
    fn drop(&mut self) {
        let closed = match &self.kind {
            Kind::Remote { session, .. } => pollster::block_on(session.close()),
            Kind::Cast(session) => pollster::block_on(session.close()),
        };
        if let Err(error) = closed {
            logger::debug!("cannot close the screen sharing session", error = error);
        }
    }
}

pub(super) struct Capture {
    portal: Arc<Portal>,
    node: u32,
    /// ストリームと libei の領域を対応付ける ID。
    mapping_id: Option<String>,
    /// モニターの左上の位置（論理座標）。
    origin: (i32, i32),
    /// ストリームの論理座標系での大きさ（入力の座標の範囲）。
    size: Option<(i32, i32)>,
    stream: pipewire::Stream,
    pointer: Pointer,
}

impl Capture {
    pub fn new(source: Source, wake: Wake, import: Option<ImportFormats>) -> Result<Self, Error> {
        let (outputs, _) = wayland::outputs()?;
        let output = outputs
            .iter()
            .find(|o| o.global as isize == source.target)
            .ok_or_else(|| Error(crate::failure::NO_PIXELS.into()))?;
        let portal = shared(Some(&wake))?;
        let stream = portal
            .stream(output, outputs.len())
            .ok_or_else(|| Error(crate::failure::NOT_SHARED.into()))?;
        let node = stream.pipe_wire_node_id();
        let size = stream.size();
        let mapping_id = stream.mapping_id().map(str::to_owned);
        let fd = pollster::block_on(portal.remote())?;
        let stream = pipewire::Stream::open(fd, node, wake, import)?;
        Ok(Self {
            portal,
            node,
            mapping_id,
            origin: (output.logical.0, output.logical.1),
            size,
            stream,
            pointer: Pointer::default(),
        })
    }

    fn inject(&self) -> Option<Box<dyn Inject + '_>> {
        let Kind::Remote {
            portal,
            session,
            pointer: true,
            eis,
            ..
        } = &self.portal.kind
        else {
            return None;
        };
        let size = self
            .size
            .or_else(|| self.stream.size().map(|(w, h)| (w as i32, h as i32)))?;
        Some(match eis {
            Some(eis) => Box::new(Libei {
                eis,
                target: eis::Target {
                    mapping_id: self.mapping_id.as_deref(),
                    origin: self.origin,
                },
                size,
            }),
            None => Box::new(Notify {
                portal,
                session,
                node: self.node,
                size,
            }),
        })
    }
}

impl super::Session for Capture {
    fn frame(&mut self) -> Result<Option<Frame>, Error> {
        self.stream.frame()
    }

    fn closed(&self) -> bool {
        self.stream.closed()
    }

    fn cursor(&mut self) -> Option<Arc<crate::Cursor>> {
        self.stream.cursor()
    }

    fn pointer(&mut self) -> Option<(f32, f32)> {
        self.stream.pointer()
    }

    fn touch(&mut self, touch: Touch) -> Result<(), Error> {
        self.button(touch, Button::Left)
    }

    fn button(&mut self, touch: Touch, button: Button) -> Result<(), Error> {
        let mut pointer = std::mem::take(&mut self.pointer);
        let result = match self.inject() {
            Some(mut out) => pointer.send(out.as_mut(), touch, button),
            None => Ok(()),
        };
        self.pointer = pointer;
        result
    }

    fn scroll(&mut self, x: f32, y: f32, dx: f32, dy: f32) -> Result<(), Error> {
        let mut pointer = std::mem::take(&mut self.pointer);
        let result = match self.inject() {
            Some(mut out) => pointer.scroll(out.as_mut(), x, y, dx, dy),
            None => Ok(()),
        };
        self.pointer = pointer;
        result
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let mut pointer = std::mem::take(&mut self.pointer);
        if let Some(mut out) = self.inject() {
            pointer.release(out.as_mut());
        }
    }
}

/// libei で送る。
struct Libei<'a> {
    eis: &'a Eis,
    target: eis::Target<'a>,
    size: (i32, i32),
}

impl Inject for Libei<'_> {
    fn motion(&mut self, x: f32, y: f32) -> Result<(), Error> {
        let (x, y) = logical_pixel(x, y, self.size);
        self.eis.motion(&self.target, x, y)
    }

    fn press(&mut self, button: Button, down: bool) -> Result<(), Error> {
        self.eis.button(button, down)
    }

    fn wheel(&mut self, vertical: i32, horizontal: i32) -> Result<(), Error> {
        self.eis.wheel(vertical, horizontal)
    }
}

/// 0〜1 の座標を、ストリームの論理座標の画素の位置にする。他の表示サーバーと同じく画素に丸める
/// （小数のまま送ると KWin が切り捨て、1 画素手前に置く）。
fn logical_pixel(x: f32, y: f32, (w, h): (i32, i32)) -> (f32, f32) {
    (
        super::pixel(x, w.max(0) as u32) as f32,
        super::pixel(y, h.max(0) as u32) as f32,
    )
}

/// RemoteDesktop の Notify* で送る。座標はストリームの論理座標系（左上原点）。
struct Notify<'a> {
    portal: &'a RemoteDesktop,
    session: &'a Session<RemoteDesktop>,
    node: u32,
    size: (i32, i32),
}

/// ノッチ数（上・右が正）を、ポータルの軸ごとのステップ数にする。ポータルの軸は下・右が正。
fn axis_steps(vertical: i32, horizontal: i32) -> [(Axis, i32); 2] {
    [(Axis::Vertical, -vertical), (Axis::Horizontal, horizontal)]
}

/// evdev のボタン番号（linux/input-event-codes.h）。
pub(super) fn evdev_button(button: Button) -> i32 {
    match button {
        Button::Left => 0x110,
        Button::Right => 0x111,
        Button::Middle => 0x112,
    }
}

impl Inject for Notify<'_> {
    fn motion(&mut self, x: f32, y: f32) -> Result<(), Error> {
        let (px, py) = logical_pixel(x, y, self.size);
        pollster::block_on(self.portal.notify_pointer_motion_absolute(
            self.session,
            self.node,
            px.into(),
            py.into(),
            Default::default(),
        ))?;
        Ok(())
    }

    fn press(&mut self, button: Button, down: bool) -> Result<(), Error> {
        let state = if down {
            KeyState::Pressed
        } else {
            KeyState::Released
        };
        pollster::block_on(self.portal.notify_pointer_button(
            self.session,
            evdev_button(button),
            state,
            Default::default(),
        ))?;
        Ok(())
    }

    fn wheel(&mut self, vertical: i32, horizontal: i32) -> Result<(), Error> {
        for (axis, steps) in axis_steps(vertical, horizontal) {
            if steps != 0 {
                pollster::block_on(self.portal.notify_pointer_axis_discrete(
                    self.session,
                    axis,
                    steps,
                    Default::default(),
                ))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
