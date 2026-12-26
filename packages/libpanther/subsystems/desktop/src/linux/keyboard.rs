//! OS キーボード（仮想キーボードから OS の入力先へのキー・文字列の送信）。表示サーバーごとに、X11 は XTest、
//! wlroots は仮想キーボード（`zwp_virtual_keyboard_v1`）、その他の Wayland は `portal` の `RemoteDesktop` で送る。
//! 配列は、Wayland ではキーコードを解釈するコンポジターの配列、X11 では `os::keyboard::detect_layout` から得る。

use std::{
    collections::HashMap,
    io::{self, Write as _},
    os::fd::AsFd,
    sync::Arc,
    time::{Duration, Instant},
};

use os::keyboard::{
    KeyEvent, Output, Settings,
    xkb::{Layout, compile, keysym, level_tap, us_keymap},
};
use rustix::{fs, mm};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum,
    protocol::{wl_keyboard, wl_registry, wl_seat},
};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1 as manager, zwp_virtual_keyboard_v1 as virtual_keyboard,
};
use x11rb::{
    connection::Connection as _,
    protocol::{
        xproto::{self, AtomEnum, ConnectionExt as _},
        xtest::ConnectionExt as _,
    },
    rust_connection::RustConnection,
};

use super::{Backend, portal};

/// OS キーボードの送信先。最初の [`os::keyboard::Host::settings`]（キーボードの監視スレッド）で表示サーバーに接続する。
pub(crate) struct Keyboard {
    /// 接続する表示サーバーの方式。最初の使用で決める。
    backend: Option<Result<Backend, String>>,
    /// 配列（名前, バリアント）。最初の使用で一度だけ検出する。
    layout: Option<Option<(String, String)>>,
    link: Link<Sender>,
}

enum Sender {
    X11(Box<X11>),
    Wlr(Box<Wlr>),
    Portal(Arc<portal::Portal>),
    /// KDE と GNOME で、確認画面を出さずに送る（[`wm::Keyboard`]）。
    Wm(wm::Keyboard),
}

/// 入力先を特定できない表示サーバー（Wayland）で入力先として報告する値（0は「送信不可」）。
const FOCUSED: u64 = 1;

/// X11 と wlroots の接続に失敗してから、接続し直すまでの間隔。
const RETRY: Duration = Duration::from_secs(5);

/// 送信先の接続と、最後の失敗。
struct Link<T> {
    open: Option<T>,
    failed: Option<(Instant, String)>,
}

impl<T> Default for Link<T> {
    fn default() -> Self {
        Self {
            open: None,
            failed: None,
        }
    }
}

impl<T> Link<T> {
    /// 接続を返す。無ければ `connect` に直前の失敗からの経過時間（初回は `None`）を渡して接続する。`connect` が
    /// `None` を返せば、今は接続し直さず、直前のエラーを返す。
    fn get(
        &mut self,
        now: Instant,
        connect: impl FnOnce(Option<Duration>) -> Option<Result<T, String>>,
    ) -> Result<&mut T, String> {
        if self.open.is_none() {
            let since = self
                .failed
                .as_ref()
                .map(|(at, _)| now.saturating_duration_since(*at));
            match connect(since) {
                Some(Ok(open)) => {
                    self.open = Some(open);
                    self.failed = None;
                }
                Some(Err(error)) => {
                    // 接続し直すたびに同じ内容を記録しない。
                    if self.failed.as_ref().is_none_or(|(_, last)| *last != error) {
                        logger::warn!("cannot send keys to the OS", error = error);
                    }
                    self.failed = Some((now, error));
                }
                None => {}
            }
        }
        let failed = &self.failed;
        self.open
            .as_mut()
            .ok_or_else(|| failed.as_ref().map_or_else(String::new, |(_, e)| e.clone()))
    }
}

/// `backend` の接続を試みる。直前の失敗から `since` が経過している（初回は `None`）。
fn connect(backend: Backend, since: Option<Duration>) -> Option<Result<Sender, String>> {
    let due = since.is_none_or(|s| s >= RETRY);
    match backend {
        Backend::X11 => due.then(|| X11::new().map(|x| Sender::X11(Box::new(x)))),
        Backend::Wlr => due.then(|| Wlr::new().map(|w| Sender::Wlr(Box::new(w)))),
        // 確認画面を出さない手段があれば使う。
        Backend::Portal
            if let Some(keyboard) = due.then(|| wm::Keyboard::new(os::app().name)).flatten() =>
        {
            Some(keyboard.map(Sender::Wm).map_err(|e| e.to_string()))
        }
        // 確認画面を繰り返し表示しないよう、セッションを開くのは初回のみとする。失敗後は画面ミラーリングが
        // 開いたセッションがあれば再利用する。
        Backend::Portal => match since {
            None => Some(
                portal::shared(None)
                    .map_err(|e| e.to_string())
                    .and_then(permitted),
            ),
            Some(_) => portal::current().map(permitted),
        },
    }
}

fn permitted(portal: Arc<portal::Portal>) -> Result<Sender, String> {
    if portal.keyboard() {
        Ok(Sender::Portal(portal))
    } else {
        Err(NOT_ALLOWED.into())
    }
}

/// `portal` がキーボードを許可しなかったときのエラー。
const NOT_ALLOWED: &str = "the desktop portal did not allow the keyboard";

/// キーコードを解釈する側の配列。Wayland ではコンポジターの配列を使い、読めなければシステム設定を使う。
fn detect_layout(backend: Option<Backend>) -> Option<(String, String)> {
    match backend {
        Some(Backend::Wlr | Backend::Portal) => {
            compositor_layout().or_else(os::keyboard::detect_layout)
        }
        Some(Backend::X11) | None => os::keyboard::detect_layout(),
    }
}

/// OS キーボードとして報告する配列（内蔵コンポジターもこの配列でキーコードを解釈する）。
pub(super) fn system_layout() -> Option<(String, String)> {
    detect_layout(super::backend().ok())
}

/// コンポジターの最初の配列名とバリアント。配列データベースの読み込みを待つ。
fn compositor_layout() -> Option<(String, String)> {
    let description = group_name(&compositor_keymap(SeatKeyboard::Required).ok()?)?;
    let database = keyboard::shared().as_ref().ok()?;
    find_layout(&database.layouts, &description)
}

/// XKB の配列（テキスト）の、最初の配列の表示名（"Japanese" など）。
fn group_name(keymap: &str) -> Option<String> {
    let keymap = compile(keymap)?;
    (keymap.num_layouts() > 0)
        .then(|| keymap.layout_get_name(0).to_owned())
        .filter(|name| !name.is_empty())
}

/// 表示名が `description` の配列。配列データの表示名は、コンポジターが通知する配列名と同じ `xkeyboard-config` の値。
fn find_layout(layouts: &[keyboard::Layout], description: &str) -> Option<(String, String)> {
    layouts
        .iter()
        .find(|l| l.description == description)
        .map(|l| (l.name.clone(), l.variant.clone()))
}

impl Keyboard {
    pub fn new() -> Self {
        Self {
            backend: None,
            layout: None,
            link: Link::default(),
        }
    }

    fn backend(&mut self) -> Result<Backend, String> {
        self.backend
            .get_or_insert_with(|| super::backend().map_err(|e| e.to_string()))
            .clone()
    }

    fn sender(&mut self) -> Result<&mut Sender, String> {
        let backend = self.backend()?;
        self.link
            .get(Instant::now(), |since| connect(backend, since))
    }

    fn layout(&mut self) -> Option<(String, String)> {
        let backend = self.backend().ok();
        self.layout
            .get_or_insert_with(|| detect_layout(backend))
            .clone()
    }
}

impl os::keyboard::Host for Keyboard {
    fn settings(&mut self) -> Settings {
        let layout = self.layout();
        let base = Settings {
            input_method: match &layout {
                Some((name, variant)) if variant.is_empty() => format!("XKB {name}"),
                Some((name, variant)) => format!("XKB {name}({variant})"),
                None => "XKB unknown".into(),
            },
            layout,
            ..Settings::default()
        };
        // 内蔵コンポジターのウィンドウにフォーカスがあればそこが入力先になる（ホストの表示サーバーには接続しない）。
        if let Some(window) = super::focus::target() {
            return Settings {
                foreground: window,
                ..base
            };
        }
        // `portal` はセッションを開くと確認画面を出し、応答まで戻らない。ここ（監視スレッド）で開くとその間は
        // 内蔵コンポジターのウィンドウへの入力も止まるため、OS へ最初に送る時点（`send`）まで開かない。
        if matches!(self.backend(), Ok(Backend::Portal))
            && self.link.open.is_none()
            && self.link.failed.is_none()
        {
            return Settings {
                foreground: FOCUSED,
                ..base
            };
        }
        let state = self.sender().map(|sender| match sender {
            Sender::X11(x) => x.state(),
            Sender::Wlr(_) | Sender::Portal(_) | Sender::Wm(_) => Focus {
                window: FOCUSED,
                own_process: false,
                caps_lock: false,
                num_lock: false,
            },
        });
        match state {
            Ok(focus) => Settings {
                foreground: focus.window,
                own_process: focus.own_process,
                caps_lock: focus.caps_lock,
                num_lock: focus.num_lock,
                ..base
            },
            // 入力先は0（送信不可）のままにする。ユーザーが許可しなかった場合はその旨を通知する（変換した文字も出さない）。
            Err(error) => Settings {
                denied: error == NOT_ALLOWED || error == crate::failure::DENIED,
                error: Some(error),
                ..base
            },
        }
    }

    fn send(&mut self, output: Output) -> io::Result<()> {
        if super::focus::target().is_some() {
            return super::focus::send(output);
        }
        let sender = self.sender().map_err(io::Error::other)?;
        match sender {
            Sender::X11(x) => x.send(output),
            Sender::Wlr(w) => w.send(output),
            Sender::Portal(p) => match output {
                Output::Keys(keys) => p.keys(&keys),
                Output::Text(text) => {
                    typed(compositor_xkb().as_ref(), &text).try_for_each(|step| match step {
                        Ok(keys) => p.keys(&keys),
                        Err(c) => p.keysym(keysym(c)),
                    })
                }
            },
            Sender::Wm(w) => {
                let keys = match output {
                    Output::Keys(keys) => keys,
                    Output::Text(text) => {
                        let layout = compositor_xkb();
                        let codes = layout.as_ref().and_then(ctrl_v_codes);
                        // 貼り付けの `Ctrl+V` も同じ `wm` のキーボードで送る（GNOME の拡張がなくても送れる）。
                        // 配列から Ctrl と V を引けなければコンポジターの手段に要求する。
                        let ctrl_v = |w: &mut wm::Keyboard| match codes {
                            Some([ctrl, v]) => wm_ctrl_v(w, ctrl, v),
                            None => host_ctrl_v(PASTE_HOLD, || true).unwrap_or_else(|| {
                                Err(io::Error::other("the compositor cannot send keys").into())
                            }),
                        };
                        return match typed(layout.as_ref(), &text).collect::<Result<Vec<_>, _>>() {
                            Ok(steps) => steps.iter().try_for_each(|keys| wm_keys(w, keys)),
                            Err(_) => paste_unsent(&text, || ctrl_v(w)),
                        };
                    }
                };
                wm_keys(w, &keys)
            }
        }
    }
}

/// 配列にない文字を含む `text` をクリップボード経由で貼り付ける。KWin の `fake_input` は keysym を送れず、
/// Mutter の `NotifyKeyboardKeysym` は配列にない keysym を成功を返したまま入力しない（GNOME 51で確認）。
/// `ctrl_v` は接続中のキーボードで `Ctrl+V` を押す。
fn paste_unsent(text: &str, ctrl_v: impl FnOnce() -> super::paste::SendResult) -> io::Result<()> {
    if text.is_empty() {
        return Ok(());
    }
    super::paste::paste(text, ctrl_v).map_err(|e| io::Error::other(e.to_string()))
}

/// [`wm::Keyboard`] で、キーコード `ctrl` と `v` の `Ctrl+V` を押す。
fn wm_ctrl_v(w: &mut wm::Keyboard, ctrl: u16, v: u16) -> super::paste::SendResult {
    use super::paste::SendError;
    let mut pressed = w.key(ctrl, true);
    if pressed.is_ok() {
        std::thread::sleep(MODIFIER_SETTLE);
        pressed = w.key(v, true);
    }
    if pressed.is_ok() {
        std::thread::sleep(PASTE_HOLD);
    }
    // 押したキーは途中で失敗しても離す。要求は応答遅延だけで KWin に届いている可能性があるため、
    // 押下側が失敗しても両方の解放を送り、1つ目の解放が失敗しても2つ目を送る。
    let released_v = w.key(v, false);
    let released = released_v.and(w.key(ctrl, false));
    pressed.and(released).map_err(SendError::possibly_sent)?;
    Ok(true)
}

/// 貼り付けの `Ctrl+V` を押したままにする間（ゲームはフレームごとにキーを読む）。
const PASTE_HOLD: Duration = Duration::from_millis(60);

/// 修飾キーの後に置く待機時間。KWin は修飾キー直後のキーを前の修飾状態のまま Wayland アプリへ送ることがある
/// （「!」の後の「42」が「$@」になった。10回に3回）。
const MODIFIER_SETTLE: Duration = Duration::from_millis(5);

/// [`wm::Keyboard`] で `keys` を送る。
fn wm_keys(w: &mut wm::Keyboard, keys: &[os::keyboard::KeyEvent]) -> io::Result<()> {
    let mut down = Vec::new();
    let sent: io::Result<()> = keys.iter().try_for_each(|k| {
        // 失敗した要求も KWin に届いていることがある（応答が遅れただけ）ので、送る前に記録する。
        if k.down {
            down.push(k.code);
        } else {
            down.retain(|&c| c != k.code);
        }
        w.key(k.code, k.down)?;
        if MODIFIERS.iter().any(|(m, _)| *m == k.code) {
            std::thread::sleep(MODIFIER_SETTLE);
        }
        Ok(())
    });
    if sent.is_err() {
        // 途中で失敗しても、押したままのキーを残さない（接続は保持され、以後の入力に影響する）。
        for code in down.into_iter().rev() {
            let _ = w.key(code, false);
        }
    }
    sent
}

/// コンポジターの配列。
fn compositor_xkb() -> Option<Layout> {
    compositor_keymap(SeatKeyboard::Required)
        .ok()
        .and_then(|k| Layout::parse(&k))
}

/// `text` を打つ手順。`layout` でキーと段を引けた文字はキーの列（`Ok`）、配列に無い文字はその文字（`Err`）。
/// keysym の送信は Shift などの段を付けない（KDE の portal で「H」が「h」になった）ため、配列にある文字には使わない。
fn typed<'a>(
    layout: Option<&'a Layout>,
    text: &'a str,
) -> impl Iterator<Item = Result<Vec<os::keyboard::KeyEvent>, char>> + 'a {
    text.chars()
        .map(move |c| match layout.and_then(|l| l.find(keysym(c))) {
            Some((code, level)) => Ok(level_tap(code, level)),
            None => Err(c),
        })
}

/// OS の入力先と、ロックキーの状態。
struct Focus {
    window: u64,
    own_process: bool,
    caps_lock: bool,
    num_lock: bool,
}

/// [`compositor_keymap`] がシート（`wl_seat`）にキーボードの存在を要求するか。
#[derive(Clone, Copy, PartialEq, Eq)]
enum SeatKeyboard {
    /// シート（`wl_seat`）がキーボードを持たなければ `wl_keyboard` を作らず失敗する。配列が不要な箇所（配列名の検出、
    /// `portal` での文字列送信）で使う。GNOME 51の Mutter は、キーボードのないシート（`wl_seat`）で `wl_keyboard` を作ると配列を
    /// 送ろうとしてクラッシュする。
    Required,
    /// シート（`wl_seat`）がキーボードを持たなくても `wl_keyboard` を作って配列を読む。wlroots の仮想キーボードは配列が必要で、
    /// wlroots はキーボードのないシート（`wl_seat`）でも配列を送る。
    Optional,
}

/// コンポジターの配列（`wl_keyboard.keymap`）。フォーカスがなくても `wl_keyboard` を作ると届く。シート（`wl_seat`）がキーボードを持たない
/// 場合の扱いは `keyboard`（[`SeatKeyboard`]）で決める。
fn compositor_keymap(keyboard: SeatKeyboard) -> Result<String, String> {
    let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let mut state = WlrState::default();
    queue.roundtrip(&mut state).map_err(|e| e.to_string())?;
    let seat = state.seat.clone().ok_or("the compositor has no seat")?;
    // シート（`wl_seat`）をバインドした後のラウンドトリップで能力が届く。
    if state.seat_keyboard.is_none() {
        queue.roundtrip(&mut state).map_err(|e| e.to_string())?;
    }
    if keyboard == SeatKeyboard::Required && state.seat_keyboard == Some(false) {
        return Err("the compositor's seat has no keyboard".into());
    }
    let keyboard = seat.get_keyboard(&qh, ());
    queue.roundtrip(&mut state).map_err(|e| e.to_string())?;
    keyboard.release();
    let _ = conn.flush();
    state
        .keymap
        .take()
        .ok_or_else(|| "the compositor sent no keymap".to_string())
}

// ---- X11 ----

const SHIFT_L: u32 = 0xffe1;
pub(super) const CONTROL_L: u32 = 0xffe3;

pub(super) struct X11 {
    conn: RustConnection,
    root: xproto::Window,
    min: u8,
    max: u8,
    per: u8,
    keysyms: Vec<u32>,
    /// 配列にない文字を割り当てた空きのキーコード（割り当ては残し、同じ文字に再利用する）。
    assigned: HashMap<u32, u8>,
    spare: Vec<u8>,
    active: xproto::Atom,
    pid: xproto::Atom,
}

impl X11 {
    pub(super) fn new() -> Result<Self, String> {
        let (conn, screen) = x11rb::connect(None).map_err(|e| e.to_string())?;
        let root = conn.setup().roots[screen].root;
        conn.xtest_get_version(2, 2)
            .map_err(|e| e.to_string())?
            .reply()
            .map_err(|_| "X11: XTEST is unavailable".to_string())?;
        let atom = |name: &[u8]| -> Result<xproto::Atom, String> {
            Ok(conn
                .intern_atom(false, name)
                .map_err(|e| e.to_string())?
                .reply()
                .map_err(|e| e.to_string())?
                .atom)
        };
        let (active, pid) = (atom(b"_NET_ACTIVE_WINDOW")?, atom(b"_NET_WM_PID")?);
        let (min, max) = (conn.setup().min_keycode, conn.setup().max_keycode);
        let mut x11 = Self {
            conn,
            root,
            min,
            max,
            per: 0,
            keysyms: Vec::new(),
            assigned: HashMap::new(),
            spare: Vec::new(),
            active,
            pid,
        };
        x11.read_mapping()?;
        // 何も割り当てられていないキーコードを、配列に無い文字に使う（大きい番号から）。
        x11.spare = (x11.min..=x11.max)
            .rev()
            .filter(|&k| x11.syms(k).iter().all(|&s| s == 0))
            .collect();
        Ok(x11)
    }

    fn read_mapping(&mut self) -> Result<(), String> {
        let count = self.max - self.min + 1;
        let reply = self
            .conn
            .get_keyboard_mapping(self.min, count)
            .map_err(|e| e.to_string())?
            .reply()
            .map_err(|e| e.to_string())?;
        self.per = reply.keysyms_per_keycode;
        self.keysyms = reply.keysyms;
        Ok(())
    }

    fn syms(&self, keycode: u8) -> &[u32] {
        let per = self.per as usize;
        let i = (keycode - self.min) as usize * per;
        self.keysyms.get(i..i + per).unwrap_or(&[])
    }

    /// `keysym` を出すキーコードと、Shift が要るか。
    fn find(&self, keysym: u32) -> Option<(u8, bool)> {
        (self.min..=self.max).find_map(|k| match self.syms(k) {
            [plain, ..] if *plain == keysym => Some((k, false)),
            [_, shifted, ..] if *shifted == keysym => Some((k, true)),
            _ => None,
        })
    }

    fn state(&mut self) -> Focus {
        let window = self
            .conn
            .get_property(false, self.root, self.active, AtomEnum::WINDOW, 0, 1)
            .ok()
            .and_then(|c| c.reply().ok())
            .and_then(|r| r.value32().and_then(|mut v| v.next()))
            .filter(|&w| w != 0)
            .or_else(|| {
                // ウィンドウマネージャーがなければ入力フォーカスを入力先とする。
                let focus = self.conn.get_input_focus().ok()?.reply().ok()?.focus;
                (focus > 1).then_some(focus)
            })
            .unwrap_or(FOCUSED as u32);
        let own_process = self
            .conn
            .get_property(false, window, self.pid, AtomEnum::CARDINAL, 0, 1)
            .ok()
            .and_then(|c| c.reply().ok())
            .and_then(|r| r.value32().and_then(|mut v| v.next()))
            .is_some_and(|pid| pid == std::process::id());
        let mask = self
            .conn
            .query_pointer(self.root)
            .ok()
            .and_then(|c| c.reply().ok())
            .map_or(0, |r| u16::from(r.mask));
        Focus {
            window: window.into(),
            own_process,
            caps_lock: mask & u16::from(xproto::KeyButMask::LOCK) != 0,
            num_lock: mask & u16::from(xproto::KeyButMask::MOD2) != 0,
        }
    }

    fn key(&self, keycode: u8, down: bool) -> io::Result<()> {
        let kind = if down {
            xproto::KEY_PRESS_EVENT
        } else {
            xproto::KEY_RELEASE_EVENT
        };
        self.conn
            .xtest_fake_input(kind, keycode, x11rb::CURRENT_TIME, self.root, 0, 0, 0)
            .map_err(io::Error::other)?;
        Ok(())
    }

    /// 配列にない文字を空きのキーコードに割り当てる（空きが尽きたら最も古い割り当てを再利用する）。
    fn assign(&mut self, keysym: u32) -> io::Result<u8> {
        if let Some(&k) = self.assigned.get(&keysym) {
            return Ok(k);
        }
        let Some(keycode) = self.spare.pop() else {
            return Err(io::Error::other("X11: no free keycode for the character"));
        };
        // 使い終えた番号は先頭へ戻し、尽きたら最も古いものから再利用する。
        self.spare.insert(0, keycode);
        self.assigned.retain(|_, k| *k != keycode);
        let syms = vec![keysym; self.per.max(1) as usize];
        self.conn
            .change_keyboard_mapping(1, keycode, self.per.max(1), &syms)
            .map_err(io::Error::other)?;
        self.assigned.insert(keysym, keycode);
        Ok(keycode)
    }

    /// 修飾キー `modifier` を押したまま `key`（どちらも keysym）を `hold` のあいだ押して離し、送り終えるまで待つ。配列に
    /// 無いキーがあれば、何も送らず `false`。
    pub(super) fn chord(
        &mut self,
        modifier: u32,
        key: u32,
        hold: Duration,
        focused: impl FnOnce() -> io::Result<bool>,
    ) -> super::paste::SendResult {
        use super::paste::SendError;

        self.read_mapping().map_err(io::Error::other)?;
        let plain =
            |keysym| (self.min..=self.max).find(|&code| self.syms(code).first() == Some(&keysym));
        let (Some(modifier), Some(key)) = (plain(modifier), plain(key)) else {
            return Ok(false);
        };
        if !focused()? {
            return Err(io::Error::other("the game window lost the focus").into());
        }
        self.key(modifier, true)?;
        let pressed = self
            .key(key, true)
            .and_then(|()| self.conn.flush().map_err(io::Error::other));
        if pressed.is_ok() {
            std::thread::sleep(hold);
        }
        let released = self.key(key, false);
        let modifier_released = self.key(modifier, false);
        let synced = self.sync();
        pressed
            .and(released)
            .and(modifier_released)
            .and(synced)
            .map_err(SendError::possibly_sent)?;
        Ok(true)
    }

    /// 送り終えるまで待ち、続く操作（次のフレームの判定）が送った後の状態を見るようにする。
    fn sync(&self) -> io::Result<()> {
        self.conn
            .get_input_focus()
            .map_err(io::Error::other)?
            .reply()
            .map_err(io::Error::other)?;
        Ok(())
    }

    pub(super) fn send(&mut self, output: Output) -> io::Result<()> {
        match output {
            Output::Keys(keys) => {
                for KeyEvent { code, down } in keys {
                    let keycode = u8::try_from(code + 8)
                        .map_err(|_| io::Error::other(format!("unsupported evdev key {code}")))?;
                    self.key(keycode, down)?;
                }
            }
            Output::Text(text) => {
                self.read_mapping().map_err(io::Error::other)?;
                let shift = self.find(SHIFT_L).map(|(k, _)| k);
                for c in text.chars() {
                    let sym = keysym(c);
                    let (keycode, shifted) = match self.find(sym) {
                        Some(found) => found,
                        None => (self.assign(sym)?, false),
                    };
                    let shift = shifted.then_some(shift).flatten();
                    if let Some(s) = shift {
                        self.key(s, true)?;
                    }
                    self.key(keycode, true)?;
                    self.key(keycode, false)?;
                    if let Some(s) = shift {
                        self.key(s, false)?;
                    }
                }
            }
        }
        self.sync()
    }
}

impl Drop for X11 {
    fn drop(&mut self) {
        // 割り当てた文字を外す。
        let empty = vec![0u32; self.per.max(1) as usize];
        for &keycode in self.assigned.values() {
            let _ = self
                .conn
                .change_keyboard_mapping(1, keycode, self.per.max(1), &empty);
        }
        let _ = self.conn.flush();
    }
}

// ---- wlroots ----

/// 修飾キー（evdev）と、標準の XKB の配列での修飾子のビット。
const MODIFIERS: [(u16, u32); 9] = [
    (42, 1 << 0),  // Shift_L
    (54, 1 << 0),  // Shift_R
    (29, 1 << 2),  // Control_L
    (97, 1 << 2),  // Control_R
    (56, 1 << 3),  // Alt_L
    (125, 1 << 6), // Super_L
    (126, 1 << 6), // Super_R
    (100, 1 << 7), // ISO_Level3_Shift（AltGr）
    (184, 1 << 7), // ISO_Level3_Shift
];
const CAPS_LOCK: (u16, u32) = (58, 1 << 1);

#[derive(Default)]
struct WlrState {
    seat: Option<wl_seat::WlSeat>,
    /// シート（`wl_seat`）がキーボードを持つ（`wl_seat.capabilities`。届くまでは `None`）。
    seat_keyboard: Option<bool>,
    manager: Option<manager::ZwpVirtualKeyboardManagerV1>,
    /// コンポジターの配列（`wl_keyboard.keymap`）。
    keymap: Option<String>,
}

/// 配列で `Ctrl+V` を出すキーコード（evdev、左 Ctrl と `v`、段なし）のペア。どちらかが段なしで出せなければ `None`。
/// 左 Ctrl は evdev 29のキーにあり、`v` は Caps Lock や修飾キーの位置にないものに限る
/// （別のキーに割り当てられた Ctrl や修飾キー位置の `v` では、送信側の修飾子の扱いと合わないため）。
pub(super) fn ctrl_v_codes(layout: &Layout) -> Option<[u16; 2]> {
    let (Some((ctrl @ 29, 0)), Some((v, 0))) =
        (layout.find(CONTROL_L), layout.find(u32::from('v')))
    else {
        return None;
    };
    if v == CAPS_LOCK.0 || MODIFIERS.iter().any(|(key, _)| *key == v) {
        return None;
    }
    Some([ctrl, v])
}

/// コンポジターの配列（`wl_keyboard.keymap`）から `Ctrl+V` のキーコードを得る。配列が読めなければ `None`。
pub(super) fn compositor_ctrl_v_codes() -> Option<[u16; 2]> {
    let layout = Layout::parse(&compositor_keymap(SeatKeyboard::Required).ok()?)?;
    ctrl_v_codes(&layout)
}

/// `Ctrl+V` だけを持つ最小の配列。標準の US 配列が作れないときの最後の手段として上げる。
const CHORD_KEYMAP: &str = "xkb_keymap {\n\
xkb_keycodes \"(unnamed)\" {\n\
minimum = 8;\n\
maximum = 255;\n\
<LCTL> = 37;\n\
<AB08> = 55;\n\
};\n\
xkb_types \"(unnamed)\" { include \"complete\" };\n\
xkb_compatibility \"(unnamed)\" { include \"complete\" };\n\
xkb_symbols \"(unnamed)\" {\n\
key <LCTL> {[ Control_L ]};\n\
key <AB08> {[ v ]};\n\
};\n\
};\n";

/// ホストのフォーカスがある先へ `Ctrl+V` を `hold` の間押す。コンポジターが許可の確認なしで送れる場合
/// （[`wm::chord`]。GNOME の拡張、KWin の `fake_input`）はそれを使い、wlroots 系では仮想キーボードで送る。
/// どちらもなければ `None`（呼び出し側が XTest か `portal` で送る）。送る直前に `focused` を確認する。
pub(super) fn host_ctrl_v(
    hold: Duration,
    focused: impl FnOnce() -> bool,
) -> Option<super::paste::SendResult> {
    use super::paste::SendError;

    let codes = || compositor_ctrl_v_codes().map(Vec::from);
    let chord = wm::Chord {
        keysyms: &[CONTROL_L, u32::from('v')],
        codes: &codes,
    };
    match wm::backend()? {
        "sway" | "hyprland" => Some(ctrl_v_wayland(hold, focused)),
        _ if !focused() => Some(Err(
            io::Error::other("the game window lost the focus").into()
        )),
        _ => wm::chord(os::app().name, chord, hold)
            .map(|sent| sent.map(|()| true).map_err(SendError::possibly_sent)),
    }
}

/// wlroots 系の仮想キーボードで、フォーカスがある先へ `Ctrl+V` を `hold` の間押す。コンポジターの配列に
/// （修飾キーなしで）出せる `Ctrl` と `v` があればそのキーを使い、なければ標準の US 配列に切り替えて
/// そのキーを送り、完了後に元の配列へ戻す。
pub(super) fn ctrl_v_wayland(
    hold: Duration,
    focused: impl FnOnce() -> bool,
) -> super::paste::SendResult {
    let mut wlr = Wlr::new().map_err(io::Error::other)?;
    let codes = Layout::parse(&wlr.system).as_ref().and_then(ctrl_v_codes);
    wlr.ctrl_v(codes, hold, focused)
}

struct Wlr {
    conn: Connection,
    queue: EventQueue<WlrState>,
    keyboard: virtual_keyboard::ZwpVirtualKeyboardV1,
    /// コンポジターの配列（キーはこの配列で送る）。
    system: String,
    /// 押している修飾キー（evdev）と、Caps Lock の状態。
    held: Vec<u16>,
    locked: u32,
    started: Instant,
}

impl Dispatch<wl_registry::WlRegistry, ()> for WlrState {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            match interface.as_str() {
                "wl_seat" if state.seat.is_none() => {
                    state.seat = Some(registry.bind(name, version.min(7), qh, ()));
                }
                "zwp_virtual_keyboard_manager_v1" => {
                    state.manager = Some(registry.bind(name, 1, qh, ()));
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for WlrState {
    fn event(
        state: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_keyboard::Event::Keymap {
            format: WEnum::Value(wl_keyboard::KeymapFormat::XkbV1),
            fd,
            size,
        } = event
        {
            let len = size as usize;
            let Ok(ptr) = (unsafe {
                mm::mmap(
                    std::ptr::null_mut(),
                    len,
                    mm::ProtFlags::READ,
                    mm::MapFlags::PRIVATE,
                    &fd,
                    0,
                )
            }) else {
                return;
            };
            let bytes = unsafe { std::slice::from_raw_parts(ptr as *const u8, len) };
            let text = bytes.split(|&b| b == 0).next().unwrap_or(&[]);
            state.keymap = Some(String::from_utf8_lossy(text).into_owned());
            let _ = unsafe { mm::munmap(ptr, len) };
        }
    }
}

macro_rules! no_events {
    ($($proxy:ty),*) => {$(
        impl Dispatch<$proxy, ()> for WlrState {
            fn event(_: &mut Self, _: &$proxy, _: <$proxy as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        }
    )*};
}
impl Dispatch<wl_seat::WlSeat, ()> for WlrState {
    fn event(
        state: &mut Self,
        _: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: wayland_client::WEnum::Value(caps),
        } = event
        {
            state.seat_keyboard = Some(caps.contains(wl_seat::Capability::Keyboard));
        }
    }
}

no_events!(
    manager::ZwpVirtualKeyboardManagerV1,
    virtual_keyboard::ZwpVirtualKeyboardV1
);

/// 配列文字列をコンポジターへ渡す `memfd` にする（NUL 終端）。
fn keymap_fd(keymap: &str) -> io::Result<(std::os::fd::OwnedFd, u32)> {
    let fd = fs::memfd_create(c"keymap", fs::MemfdFlags::CLOEXEC)?;
    let mut file = std::fs::File::from(fd);
    file.write_all(keymap.as_bytes())?;
    file.write_all(&[0])?;
    Ok((file.into(), keymap.len() as u32 + 1))
}

impl Wlr {
    fn new() -> Result<Self, String> {
        let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
        let mut queue = conn.new_event_queue();
        let qh = queue.handle();
        conn.display().get_registry(&qh, ());
        let mut state = WlrState::default();
        queue.roundtrip(&mut state).map_err(|e| e.to_string())?;
        let (Some(seat), Some(manager)) = (state.seat.clone(), state.manager.clone()) else {
            return Err("this compositor has no virtual keyboard".into());
        };
        let seated = compositor_keymap(SeatKeyboard::Optional).and_then(|map| {
            compile(&map)
                .map(|_| map)
                .ok_or_else(|| "invalid compositor keymap".to_owned())
        });
        let system = seated.or_else(|error| us_keymap().ok_or(error))?;
        let virtual_keyboard = manager.create_virtual_keyboard(&seat, &qh, ());
        let wlr = Self {
            conn,
            queue,
            keyboard: virtual_keyboard,
            system,
            held: Vec::new(),
            locked: 0,
            started: Instant::now(),
        };
        wlr.upload(&wlr.system.clone()).map_err(|e| e.to_string())?;
        wlr.conn.flush().map_err(|e| e.to_string())?;
        Ok(wlr)
    }

    fn upload(&self, keymap: &str) -> io::Result<()> {
        let (fd, size) = keymap_fd(keymap)?;
        self.keyboard
            .keymap(wl_keyboard::KeymapFormat::XkbV1.into(), fd.as_fd(), size);
        Ok(())
    }

    fn time(&self) -> u32 {
        self.started.elapsed().as_millis() as u32
    }

    fn key(&self, code: u16, down: bool) {
        let state = if down {
            wl_keyboard::KeyState::Pressed
        } else {
            wl_keyboard::KeyState::Released
        };
        self.keyboard.key(self.time(), code.into(), state.into());
    }

    /// 仮想キーボードは修飾キーを押しても修飾子が変わらないため、押している修飾キーから送る。
    fn modifiers(&self) {
        let depressed = self
            .held
            .iter()
            .filter_map(|k| MODIFIERS.iter().find(|(m, _)| m == k).map(|(_, bit)| bit))
            .fold(0, |mods, bit| mods | bit);
        self.keyboard.modifiers(depressed, 0, self.locked, 0);
    }

    fn keys(&mut self, keys: Vec<KeyEvent>) {
        for KeyEvent { code, down } in keys {
            self.key(code, down);
            if MODIFIERS.iter().any(|(m, _)| *m == code) {
                self.held.retain(|k| *k != code);
                if down {
                    self.held.push(code);
                }
                self.modifiers();
            } else if code == CAPS_LOCK.0 && down {
                self.locked ^= CAPS_LOCK.1;
                self.modifiers();
            }
        }
    }

    fn send(&mut self, output: Output) -> io::Result<()> {
        match output {
            Output::Keys(keys) => self.keys(keys),
            // 全文を配列のキーで打てないときは、全文を一度で貼り付ける。配列を切り替えて打つと、Xwayland のアプリには
            // 切り替えが間に合わず、文字の無いキーが届く（sway で確認）。
            Output::Text(text) => {
                let layout = Layout::parse(&self.system);
                let codes = layout.as_ref().and_then(ctrl_v_codes);
                // 文字は Caps Lock に関わらずその文字にする（Caps Lock の間は「a」が「A」になる）。
                let locked = std::mem::take(&mut self.locked);
                self.modifiers();
                let typed = match typed(layout.as_ref(), &text).collect::<Result<Vec<_>, _>>() {
                    Ok(steps) => steps.into_iter().try_for_each(|keys| {
                        self.keys(keys);
                        self.flush_keys()
                    }),
                    Err(_) => paste_unsent(&text, || self.ctrl_v(codes, PASTE_HOLD, || true)),
                };
                self.locked = locked;
                self.modifiers();
                return typed.and(self.flush_keys());
            }
        }
        self.flush_keys()
    }

    /// この仮想キーボードで、配列のキーコード `chord`（Ctrl と V）の `Ctrl+V` を押す。
    fn ctrl_v(
        &mut self,
        chord: Option<[u16; 2]>,
        hold: Duration,
        focused: impl FnOnce() -> bool,
    ) -> super::paste::SendResult {
        use super::paste::SendError;
        // 配列にないときは evdev の29（左 Ctrl）と47（`v` のキー）を出す配列に切り替える。
        // キーが数個だけの配列では GTK の入力欄が `Ctrl+V` を認識できないことがあるため、標準の US 配列を使う。
        let (ctrl, v) = match chord {
            Some([ctrl, v]) => (ctrl, v),
            None => {
                let keymap = us_keymap().unwrap_or_else(|| CHORD_KEYMAP.to_owned());
                self.upload(&keymap)?;
                (29, 47)
            }
        };

        let sent = if focused() {
            let keys = |down| [ctrl, v].map(|code| KeyEvent { code, down });
            let pressed = self.send(Output::Keys(keys(true).into()));
            if pressed.is_ok() {
                std::thread::sleep(hold);
            }
            let released = self.send(Output::Keys(keys(false).into()));
            pressed
                .and(released)
                .map(|()| true)
                .map_err(SendError::possibly_sent)
        } else {
            Err(io::Error::other("the game window lost the focus").into())
        };
        if chord.is_none() {
            let restored = self
                .upload(&self.system)
                .and_then(|()| self.conn.flush().map_err(io::Error::other))
                .map_err(SendError::possibly_sent);
            return sent.and_then(|sent| restored.map(|()| sent));
        }
        sent
    }

    /// 送ったキーをコンポジターへ送信し、処理完了を待つ。
    fn flush_keys(&mut self) -> io::Result<()> {
        self.conn.flush().map_err(io::Error::other)?;
        self.queue
            .roundtrip(&mut WlrState::default())
            .map_err(io::Error::other)?;
        Ok(())
    }
}

impl Drop for Wlr {
    fn drop(&mut self) {
        for code in std::mem::take(&mut self.held) {
            self.key(code, false);
        }
        self.keyboard.destroy();
        let _ = self.conn.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 接続に失敗した後は、`connect` が許すときだけ接続し直し、それまでは直前のエラーを返す。
    #[test]
    fn a_failed_link_is_retried_only_when_allowed() {
        let mut link = Link::<u32>::default();
        let start = Instant::now();
        let error = link.get(start, |since| {
            assert_eq!(since, None);
            Some(Err("denied".into()))
        });
        assert_eq!(error.unwrap_err(), "denied");
        let waited = link.get(start + RETRY, |since| {
            assert_eq!(since, Some(RETRY));
            None
        });
        assert_eq!(waited.unwrap_err(), "denied");
        assert_eq!(*link.get(start + RETRY * 2, |_| Some(Ok(7))).unwrap(), 7);
        // 接続した後は、接続し直さない。
        assert_eq!(*link.get(start + RETRY * 3, |_| unreachable!()).unwrap(), 7);
    }

    /// X11 と wlroots は、間隔を空けて接続し直す。
    #[test]
    fn display_servers_without_dialogs_wait_before_reconnecting() {
        for backend in [Backend::X11, Backend::Wlr] {
            assert!(connect(backend, Some(RETRY - Duration::from_millis(1))).is_none());
        }
    }

    #[test]
    fn the_compositor_layout_is_looked_up_by_its_name() {
        let keymap = r#"xkb_keymap {
            xkb_keycodes "t" { minimum = 8; maximum = 255; <AC01> = 38; };
            xkb_types "t" { type "ONE_LEVEL" { modifiers = none; level_name[Level1] = "Any"; }; };
            xkb_compatibility "t" { };
            xkb_symbols "t" { name[Group1] = "Japanese"; key <AC01> { [ a ] }; };
        };"#;
        assert_eq!(group_name(keymap).as_deref(), Some("Japanese"));
        assert_eq!(group_name("not a keymap"), None);
        let layouts = [("us", "", "English (US)"), ("jp", "", "Japanese")].map(|(n, v, d)| {
            keyboard::Layout {
                description: d.into(),
                ..keyboard::Layout::new(n, v)
            }
        });
        assert_eq!(
            find_layout(&layouts, "Japanese"),
            Some(("jp".into(), String::new()))
        );
        assert_eq!(find_layout(&layouts, "Klingon"), None);
    }

    /// 貼り付け用の配列には、左 Ctrl と v が修飾キー無しで出せる位置にある。
    #[test]
    fn the_chord_keymap_puts_ctrl_and_v_at_level_zero() {
        let layout = Layout::parse(CHORD_KEYMAP).expect("a valid keymap");
        assert_eq!(layout.find(CONTROL_L), Some((29, 0)));
        assert_eq!(layout.find(u32::from('v')), Some((47, 0)));
    }

    /// 表示サーバーに接続できないときも配列表示は出し、送信先は0（送信不可）にして原因を伝える。
    #[test]
    fn settings_report_the_layout_and_the_reason_input_is_unavailable() {
        use os::keyboard::Host as _;
        let settings = |layout: Option<(&str, &str)>| {
            let mut keyboard = Keyboard {
                backend: Some(Err("no display server".into())),
                layout: Some(layout.map(|(n, v)| (n.to_owned(), v.to_owned()))),
                link: Link::default(),
            };
            keyboard.settings()
        };
        let plain = settings(Some(("us", "")));
        assert_eq!(plain.input_method, "XKB us");
        assert_eq!(plain.layout, Some(("us".into(), String::new())));
        assert_eq!(plain.foreground, 0);
        assert_eq!(plain.error.as_deref(), Some("no display server"));
        assert_eq!(
            settings(Some(("jp", "OADG109A"))).input_method,
            "XKB jp(OADG109A)"
        );
        let unknown = settings(None);
        assert_eq!(unknown.input_method, "XKB unknown");
        assert_eq!(unknown.layout, None);
    }

    /// Ctrl+V のコードは配列から引く。v の位置が配列で変われば、コードも変わる。
    #[test]
    fn ctrl_v_codes_come_from_the_layout() {
        let keymap = |symbols: &str| {
            format!(
                r#"xkb_keymap {{
                    xkb_keycodes "t" {{ minimum = 8; maximum = 255; <LCTL> = 37; <AB01> = 52; <AB04> = 55; <RCTL> = 105; }};
                    xkb_types "t" {{ type "ONE_LEVEL" {{ modifiers = none; level_name[Level1] = "Any"; }}; }};
                    xkb_compatibility "t" {{ }};
                    xkb_symbols "t" {{ {symbols} }};
                }};"#
            )
        };
        let layout = |symbols: &str| Layout::parse(&keymap(symbols)).unwrap();
        // 標準の配列（evdev の左 Ctrl は29、`v` の位置は47）。
        assert_eq!(
            ctrl_v_codes(&layout(
                "key <LCTL> { [ Control_L ] }; key <AB04> { [ v ] };"
            )),
            Some([29, 47])
        );
        // v が別の位置にある配列では、その位置のコードになる。
        assert_eq!(
            ctrl_v_codes(&layout(
                "key <LCTL> { [ Control_L ] }; key <AB01> { [ v ] };"
            )),
            Some([29, 44])
        );
        // 段なしで出せない v (大文字だけ) や、v が無い配列では送れない。
        assert_eq!(
            ctrl_v_codes(&layout(
                "key <LCTL> { [ Control_L ] }; key <AB04> { [ V ] };"
            )),
            None
        );
        assert_eq!(
            ctrl_v_codes(&layout(
                "key <LCTL> { [ Control_L ] }; key <AB04> { [ x ] };"
            )),
            None
        );
        // v が修飾キーの位置にある配列では使わない。
        assert_eq!(
            ctrl_v_codes(&layout(
                "key <LCTL> { [ Control_L ] }; key <RCTL> { [ v ] };"
            )),
            None
        );
    }
}
