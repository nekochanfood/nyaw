//! `xdg-desktop-portal`（KDE Plasma、GNOME など）: `ScreenCast` と `RemoteDesktop` を1つのセッションで開き、確認画面で
//! 選ばれたモニターを PipeWire で受け取る。入力は `RemoteDesktop` の `ConnectToEIS` で得た接続に `libei` で送る
//! （[`eis`](super::eis)）。接続できないポータルでは `RemoteDesktop` の `Notify*` で送る。
//! セッションはプロセスで1つを共有し、全モニターを一度に選ばせる（確認画面はモニターの数ではなく1回だけ出る）。
//! 選択は復元用トークンで保存し、次回からは確認画面を出さずに同じモニターを共有する。
//! 復元した選択に必要なモニターや操作許可が足りない場合は、トークンを使わず確認画面を再表示する。
//! 操作許可のないセッションのトークンは保存しない（次回も確認画面なしで操作不能な状態が続くため）。
//! 差し替えたセッションが求めるモニターを含まないか映像に接続できない場合は、共有にもトークンにも反映しない。
//! キャプチャーが閉じられたら、待機していた確認画面の後に次の確認画面を出さない。

use std::{
    cell::RefCell,
    os::fd::OwnedFd,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, TryLockError, Weak,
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

/// ポータルのセッション。`RemoteDesktop` がないポータル（`xdg-desktop-portal-wlr` など）では `ScreenCast` のみを開き、
/// 入力は送らない。
enum Kind {
    Remote {
        portal: RemoteDesktop,
        session: Session<RemoteDesktop>,
        /// ポインター操作が許可された。
        pointer: bool,
        /// キーボード操作が許可された（OS キーボード。[`Portal::send_keys`]）。
        keyboard: bool,
        /// 入力を送る `libei` 接続。`None` なら `Notify*` で送る。
        eis: Option<Eis>,
    },
    Cast(Session<Screencast>),
}

pub(crate) struct Portal {
    screencast: Screencast,
    kind: Kind,
    streams: Vec<PortalStream>,
    /// 保存した選択の復元で開いた（確認画面なし）。
    restored: bool,
    /// 復元で更新されたトークン。復元に使ったトークンは二度使えないため、このセッションを使わなくても保存する。
    /// 出し直したセッションは、先に復元したものを引き継ぐ。
    refreshed_token: Option<String>,
    /// 次回に選択を復元するトークン（[`Self::save`] で保存する）。
    restore_token: Option<String>,
    /// トークンを保存してよい（操作を許可された選択）。
    keep_token: bool,
}

/// 開始の要求がこの時間で返らなければ、OS の確認画面が出ているとみなす（保存した選択で復元できれば数十 ms で返る）。
const DIALOG_AFTER: Duration = Duration::from_millis(400);

/// 確認画面の応答待ち（同じセッションを待つ他のミラーリングも許可待ちを通知する）。
static ASKING: AtomicBool = AtomicBool::new(false);

/// 最後に失敗した要求の時刻とエラー。モニターを添えたものは、そのモニターを求める要求にだけ返す
/// （差し替えが別のモニターを含まなかっただけで、他のモニターの要求は選び直せるため）。
type Failure = Option<(Instant, Error, Option<isize>)>;

/// 取り込みが閉じられたため、確認画面を出さずに終える。
fn closed() -> Error {
    Error("the capture was closed".into())
}

/// 共有中のセッションの状態。
struct State {
    portal: Weak<Portal>,
    /// 同時に待っていた他のミラーリングが確認画面を再表示しないよう、最後に失敗した要求を保持する。
    failure: Failure,
    /// 保存に失敗した選択（`Some(None)` は、消せなかった）。この起動中は、保存した選択の代わりに使う。
    unsaved: Option<Option<String>>,
}

struct Shared {
    /// すぐに終わる読み書きの間だけ保持する。
    state: Mutex<State>,
    /// セッションを開いている間（確認画面を待つ間も）保持する。
    opening: Mutex<()>,
}

impl Shared {
    const fn new() -> Self {
        Self {
            state: Mutex::new(State {
                portal: Weak::new(),
                failure: None,
                unsaved: None,
            }),
            opening: Mutex::new(()),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

static SHARED: Shared = Shared::new();

/// 画面ミラーリングからの要求。OS キーボードからの要求にはない。
#[derive(Clone, Copy)]
pub(super) struct Screen<'a> {
    wake: &'a Wake,
    /// 求めるモニターを含むか。
    wanted: &'a dyn Fn(&Portal) -> bool,
}

/// 共有中のセッション。なければ開く（確認画面が閉じられるまで待つ）。画面ミラーリングと OS キーボード（`screen` は `None`）が
/// 共有する。
pub(super) fn shared(screen: Option<Screen<'_>>) -> Result<Arc<Portal>, Error> {
    open_in(
        &SHARED,
        screen.map(|s| s.wake),
        Instant::now(),
        None,
        &token_path(),
        |token| pollster::block_on(Portal::open(token, screen)),
    )
}

/// 差し替える共有中のセッションと、差し替えたセッションが満たすべき条件。
struct Replace<'a> {
    stale: &'a Arc<Portal>,
    /// 求めるモニターを含むか。
    wanted: &'a dyn Fn(&Portal) -> bool,
    /// 求めるモニター。
    monitor: isize,
    /// 求めるモニターの映像に接続する。失敗すれば差し替えない。
    connect: &'a dyn Fn(&Portal) -> Result<(), Error>,
}

/// `stale` を共有から外して開き直す（復元した選択に求めるモニターがなかったとき）。
/// 他のミラーリングが保持する `stale` 自体は閉じない。
/// `asked` はミラーリングが共有を求め始めた時刻で、それ以降に差し替えが失敗していれば確認画面を再表示せずその失敗を返す。
/// ただし、別のモニターを含まなかっただけの失敗は、`monitor` が同じ要求にだけ返す。
/// 開き直したセッションが `wanted` を満たさないか `connect` に失敗すれば、共有にも保存した選択にも反映せず、
/// `NOT_SHARED` か接続のエラーを返す。
/// 待っている間に別の差し替えが共有を置き換えていても、`wanted` を満たさなければもう一度開き直す。
fn shared_replacing(
    wake: &Wake,
    asked: Instant,
    replace: Replace<'_>,
) -> Result<Arc<Portal>, Error> {
    let wanted = replace.wanted;
    open_in(
        &SHARED,
        Some(wake),
        asked,
        Some(replace),
        &token_path(),
        |_| pollster::block_on(Portal::open(None, Some(Screen { wake, wanted }))),
    )
}

/// `shared` の共有中のセッションを返す。無ければ（`replace` なら一致するものを外して） `open` で開く。
/// 共有中のセッションを使える要求は、他のミラーリングが差し替えの確認画面を出していても待たない。
/// 待っている間に取り込みが閉じられたら、確認画面を出さずに終える。
fn open_in(
    shared: &Shared,
    wake: Option<&Wake>,
    asked: Instant,
    replace: Option<Replace<'_>>,
    token_file: &Option<PathBuf>,
    open: impl FnOnce(Option<String>) -> Result<Portal, Error>,
) -> Result<Arc<Portal>, Error> {
    let stopped = || wake.is_some_and(Wake::stopped);
    let settled = || {
        let state = shared.state();
        if let Some(portal) = state.portal.upgrade() {
            // 差し替えの指定が無く、既に開かれていればそれを使う。
            // 差し替えの指定があり、なお共有中のものと一致するか、求めるものを含まなければ開き直す。
            let replacing = replace
                .as_ref()
                .is_some_and(|r| Arc::ptr_eq(r.stale, &portal) || !(r.wanted)(&portal));
            if !replacing {
                return Some(Ok(portal));
            }
        }
        // 待っている間に終わった要求が失敗していれば、差し替えでも同じ結果を返す。
        match &state.failure {
            Some((at, error, only))
                if *at >= asked
                    && only.is_none_or(|m| replace.as_ref().is_some_and(|r| r.monitor == m)) =>
            {
                Some(Err(error.clone()))
            }
            _ => None,
        }
    };
    let _opening = loop {
        if let Some(settled) = settled() {
            return settled;
        }
        match shared.opening.try_lock() {
            Ok(guard) => break guard,
            Err(TryLockError::Poisoned(e)) => break e.into_inner(),
            // 他のミラーリングが開いている間に確認画面が出れば、こちらも許可待ちを通知する。
            Err(TryLockError::WouldBlock) => {
                if stopped() {
                    return Err(closed());
                }
                if ASKING.load(Ordering::Acquire)
                    && let Some(wake) = wake
                {
                    wake.ask();
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    };
    // 確認してから開く順番が来るまでの間に、他の要求が終わっていることがある。
    if let Some(settled) = settled() {
        return settled;
    }
    if stopped() {
        return Err(closed());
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
    // 差し替えのときは保存した選択を使わず、確認画面を出し直す。
    let token = if replace.is_some() {
        None
    } else {
        let unsaved = shared.state().unsaved.clone();
        unsaved.unwrap_or_else(|| load_token(token_file))
    };
    let opened = open(token);
    done.store(true, Ordering::Release);
    ASKING.store(false, Ordering::Release);
    let refreshed = opened.as_ref().ok().and_then(|p| p.refreshed_token.clone());
    // 差し替えが求めるものを満たさなければ、共有中のセッションも保存した選択もそのままにする。
    let mut unmet = None;
    let opened = opened.and_then(|portal| {
        if let Some(r) = &replace {
            let met = if (r.wanted)(&portal) {
                (r.connect)(&portal)
            } else {
                Err(Error(crate::failure::NOT_SHARED.into()))
            };
            if let Err(error) = met {
                unmet = Some(r.monitor);
                return Err(error);
            }
        }
        Ok(portal)
    });
    let publish = || {
        let mut state = shared.state();
        match opened {
            Ok(portal) => {
                state.unsaved = portal.save(token_file);
                let portal = Arc::new(portal);
                state.portal = Arc::downgrade(&portal);
                state.failure = None;
                Ok(portal)
            }
            Err(error) => {
                state.failure = Some((Instant::now(), error.clone(), unmet));
                Err(error)
            }
        }
    };
    let published = match wake {
        Some(wake) => wake.unless_stopped(publish),
        None => Some(publish()),
    };
    // 待機中に閉じられていれば、結果を共有にも保存した選択にも反映しない
    // （別のミラーリングが確認画面を含めて開き直せるようにする。この失敗は保持しない）。
    // ただし、復元に使ったトークンはもう使えないため、更新されたものは保存する。
    published.unwrap_or_else(|| {
        if let Some(token) = refreshed {
            shared.state().unsaved = store_token(token_file, Some(&token));
        }
        Err(closed())
    })
}

/// 共有中のセッション。開いていなければ `None` で、確認画面は表示しない。
pub(super) fn current() -> Option<Arc<Portal>> {
    SHARED.state().portal.upgrade()
}

/// 確認画面の選択を復元するトークンの保存先。
fn token_path() -> Option<PathBuf> {
    Some(os::data_dir()?.join("screencast-token"))
}

fn load_token(path: &Option<PathBuf>) -> Option<String> {
    let token = std::fs::read_to_string(path.as_ref()?).ok()?;
    Some(token.trim().to_owned()).filter(|t| !t.is_empty())
}

/// 復元用のトークンを保存する。`None` なら保存した選択を消す。
/// 失敗すれば、保存するはずだった選択を返す（[`State::unsaved`]）。
fn store_token(path: &Option<PathBuf>, token: Option<&str>) -> Option<Option<String>> {
    let path = path.as_ref()?;
    let stored = match token {
        Some(token) => os::write_file(path, token),
        None => match std::fs::remove_file(path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                // 消せなければ空にする（空なら、保存した選択は無いものとして読む）。
                std::fs::write(path, "")
            }
            _ => Ok(()),
        },
    };
    let error = stored.err()?;
    logger::warn!("cannot save the screen sharing choice", error = error);
    Some(token.map(str::to_owned))
}

impl Portal {
    async fn open(token: Option<String>, screen: Option<Screen<'_>>) -> Result<Self, Error> {
        Self::open_on(Screencast::new().await?, token, screen).await
    }

    /// `screencast` の接続先のポータルで、セッションを開く。
    /// 復元した選択で操作の許可が足りなければ、トークンを使わず確認画面を出し直す（OS キーボードの要求では、
    /// キーボードの許可だけを見る）。出し直した確認画面が閉じられるか、復元した選択にある求めるモニターが選ばれ
    /// なかったときは、復元した選択をそのまま使う（許可された操作だけ使える）。
    /// 復元を待つ間に取り込みが閉じられていれば、出し直さない。
    async fn open_on(
        screencast: Screencast,
        token: Option<String>,
        screen: Option<Screen<'_>>,
    ) -> Result<Self, Error> {
        let wake = screen.map(|s| s.wake);
        let connection = screencast.connection().clone();
        let portal = Self::open_once(screencast, token, wake).await?;
        let lacks = match screen {
            Some(_) => portal.lacks_permissions(),
            None => !portal.keyboard() && matches!(portal.kind, Kind::Remote { .. }),
        };
        if portal.restored && lacks && !wake.is_some_and(Wake::stopped) {
            logger::info!("the restored screen sharing does not allow all input; asking again");
            let again = async {
                let screencast = Screencast::with_connection(connection).await?;
                Self::open_once(screencast, None, wake).await
            };
            match again.await {
                Ok(again) if screen.is_some_and(|s| (s.wanted)(&portal) && !(s.wanted)(&again)) => {
                    logger::info!(
                        "the new choice lacks the wanted screen; keeping the restored one"
                    );
                }
                Ok(mut again) => {
                    again.refreshed_token = portal.refreshed_token.clone();
                    return Ok(again);
                }
                Err(error) => logger::info!(
                    "the screen sharing was not asked again; keeping the restored one",
                    error = error
                ),
            }
        }
        Ok(portal)
    }

    /// 確認画面の選択を保存する。操作を許可されなかった選択は保存せず、保存済みの選択も消す
    /// （復元で確認画面なしのまま操作できないため）。開いただけでは保存しない（使われなかった選択を残さないため）。
    /// 失敗すれば、保存するはずだった選択を返す。
    fn save(&self, token_file: &Option<PathBuf>) -> Option<Option<String>> {
        let token = self.restore_token.as_deref().filter(|_| self.keep_token);
        store_token(token_file, token)
    }

    /// `closing` の取り込みが、確認画面を出す開始の要求の前に閉じられていれば、開始せずに終える。
    async fn open_once(
        screencast: Screencast,
        token: Option<String>,
        closing: Option<&Wake>,
    ) -> Result<Self, Error> {
        let restored = token.is_some();
        let modes = screencast
            .available_cursor_modes()
            .await
            .unwrap_or_default();
        // カーソルは映像に含めず、画像と位置をメタデータで受け取る（VR のポインターの代わりに描く）。
        // メタデータが無ければ隠し、隠せなければ焼き込む。
        let cursor = [CursorMode::METADATA, CursorMode::HIDDEN]
            .into_iter()
            .find(|m| modes.contains(*m))
            .unwrap_or(CursorMode::EMBEDDED);
        let sources = SelectSourcesOptions::default()
            .set_sources(SourceType::MONITOR)
            .set_multiple(true)
            .set_cursor_mode(cursor);
        let remote = match RemoteDesktop::with_connection(screencast.connection().clone()).await {
            Ok(remote) if remote.version() >= 2 => Some(remote),
            Ok(_) | Err(ashpd::Error::PortalNotFound(_)) => None,
            Err(e) => return Err(e.into()),
        };
        let (kind, streams, restore_token, keep_token) = match remote {
            Some(portal) => {
                let session = portal.create_session(Default::default()).await?;
                let devices = SelectDevicesOptions::default()
                    .set_devices(DeviceType::POINTER | DeviceType::KEYBOARD)
                    .set_persist_mode(PersistMode::ExplicitlyRevoked)
                    .set_restore_token(token.as_deref());
                portal.select_devices(&session, devices).await?;
                screencast.select_sources(&session, sources).await?;
                if closing.is_some_and(Wake::stopped) {
                    let _ = session.close().await;
                    return Err(closed());
                }
                let selected = portal
                    .start(&session, None, Default::default())
                    .await?
                    .response()?;
                let pointer = selected.devices().contains(DeviceType::POINTER);
                let keyboard = selected.devices().contains(DeviceType::KEYBOARD);
                let streams = selected.streams().to_vec();
                let restore_token = selected.restore_token().map(str::to_owned);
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
                    restore_token,
                    pointer,
                )
            }
            None => {
                logger::warn!("the desktop portal has no RemoteDesktop; screens are view-only");
                let session = screencast.create_session(Default::default()).await?;
                let sources = sources
                    .set_persist_mode(PersistMode::ExplicitlyRevoked)
                    .set_restore_token(token.as_deref());
                screencast.select_sources(&session, sources).await?;
                if closing.is_some_and(Wake::stopped) {
                    let _ = session.close().await;
                    return Err(closed());
                }
                let started = screencast
                    .start(&session, None, StartCastOptions::default())
                    .await?
                    .response()?;
                let restore_token = started.restore_token().map(str::to_owned);
                (
                    Kind::Cast(session),
                    started.streams().to_vec(),
                    restore_token,
                    true,
                )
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
            restored,
            refreshed_token: restore_token.clone().filter(|_| restored && keep_token),
            restore_token,
            keep_token,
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

    /// `output` を映しているストリーム。位置で照合し、出力もストリームも1つだけならそれを使う。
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

    /// `RemoteDesktop` なのに、ポインターかキーボードのどちらかが許可されていない。
    fn lacks_permissions(&self) -> bool {
        matches!(&self.kind, Kind::Remote { pointer, keyboard, .. } if !(*pointer && *keyboard))
    }

    /// キーを evdev のキーコードで送る（コンポジターの配列で解釈される）。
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

    /// 配列にない文字を keysym で送る（コンポジターが配列から探す。見つからなければ何も入力されない）。
    /// `libei` には keysym を送る手段がないため、`libei` 接続時は送らない。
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

    /// コンポジターの配列で `Ctrl+V` を出す `codes` を押し、`hold` の間保持して送る。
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

/// 選択されたモニターの映像への接続。
struct Link {
    node: u32,
    mapping_id: Option<String>,
    size: Option<(i32, i32)>,
    stream: pipewire::Stream,
}

impl Capture {
    /// `chosen` はこのミラーリングが前に使っていたセッション（まだ開いていれば再利用する）。使用したもので更新する。
    pub fn new(
        source: Source,
        wake: Wake,
        import: Option<ImportFormats>,
        chosen: &mut Weak<Portal>,
    ) -> Result<Self, Error> {
        let (outputs, _) = wayland::outputs()?;
        let output = outputs
            .iter()
            .find(|o| o.global as isize == source.target)
            .ok_or_else(|| Error(crate::failure::NO_PIXELS.into()))?;
        let asked = Instant::now();
        let wanted = |p: &Portal| p.stream(output, outputs.len()).is_some();
        let connect = |portal: &Portal| {
            let stream = portal
                .stream(output, outputs.len())
                .ok_or_else(|| Error(crate::failure::NOT_SHARED.into()))?;
            let node = stream.pipe_wire_node_id();
            let fd = pollster::block_on(portal.remote())?;
            Ok::<_, Error>(Link {
                node,
                mapping_id: stream.mapping_id().map(str::to_owned),
                size: stream.size(),
                stream: pipewire::Stream::open(fd, node, wake.clone(), import.clone())?,
            })
        };
        let linked = RefCell::new(None);
        // 形式のみを変更して開き直すときは、共有が別セッションに替わっていてもミラーリング中のものを使う。
        let portal = match chosen.upgrade().filter(|p| wanted(p)) {
            Some(portal) => portal,
            None => {
                let portal = shared(Some(Screen {
                    wake: &wake,
                    wanted: &wanted,
                }))?;
                if wanted(&portal) {
                    portal
                } else {
                    // 共有中の選択（復元したものを含む）にこのモニターが無い。
                    // 確認画面を出し直して選び直してもらう。
                    let replace = Replace {
                        stale: &portal,
                        wanted: &wanted,
                        monitor: output.global as isize,
                        connect: &|p| {
                            *linked.borrow_mut() = Some(connect(p)?);
                            Ok(())
                        },
                    };
                    shared_replacing(&wake, asked, replace)?
                }
            }
        };
        let link = match linked.into_inner() {
            Some(link) => link,
            None => connect(&portal)?,
        };
        *chosen = Arc::downgrade(&portal);
        Ok(Self {
            portal,
            node: link.node,
            mapping_id: link.mapping_id,
            origin: (output.logical.0, output.logical.1),
            size: link.size,
            stream: link.stream,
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

/// 0〜1の座標をストリームの論理座標のピクセル位置に変換する。他の表示サーバーと同じくピクセルに丸める
/// （小数のまま送ると KWin が切り捨て、1ピクセル手前に置く）。
pub(super) fn logical_pixel(x: f32, y: f32, (w, h): (i32, i32)) -> (f32, f32) {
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
