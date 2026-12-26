//! KWin（KDE Plasma の Wayland）。ウィンドウの一覧と前面化は、KWin の D-Bus（`org.kde.KWin` の `/Scripting`）で
//! スクリプトを注入して要求する。スクリプトは KWin の中で動き、一覧を `callDBus` で、このプロセスの D-Bus オブジェクトへ送り返す。
//! キーは `org_kde_kwin_fake_input` で送る（portal と違い、許可の確認画面が出ない。KWin 6.8で確認済み）。

use std::{
    collections::HashMap,
    io::Write as _,
    sync::{
        Arc, Condvar, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

use wayland_client::{
    Connection as Wayland, Dispatch, QueueHandle,
    globals::{GlobalList, GlobalListContents, registry_queue_init},
    protocol::{wl_callback, wl_output::WlOutput, wl_registry},
};
use wayland_protocols_plasma::fake_input::client::org_kde_kwin_fake_input::OrgKdeKwinFakeInput;
use wayland_protocols_plasma::screencast::v1::client::{
    zkde_screencast_stream_unstable_v1::{self as cast_stream, ZkdeScreencastStreamUnstableV1},
    zkde_screencast_unstable_v1::ZkdeScreencastUnstableV1,
};
use zbus::blocking::Connection;

use crate::{Rect, Window};

/// スクリプトの応答を待つ上限。
const WAIT: Duration = Duration::from_secs(2);
/// スクリプトが一覧を送り返す先。
const REPLY_PATH: &str = "/libpanther/KWinReply";
const REPLY_INTERFACE: &str = "libpanther.KWinReply";

/// 一時ファイルの名前に付ける連番。呼び出しごとに別名にする。
static NEXT: AtomicU32 = AtomicU32::new(0);

/// KWin に登録するスクリプトの名前は、用途ごとにプロセスによらず固定にする（`<アプリの識別子>-<用途>`）。解除できなかったものを、
/// 次の呼び出しが（別のプロセスのものも）名前で解除できるようにするためである。同じ名前は同時に登録できないので、
/// 呼び出しは直列にする。
static BUSY: Mutex<()> = Mutex::new(());

/// 待っている呼び出しの番号と、スクリプトから届いた一覧。待っていない番号の応答（期限の後に届いたもの）は
/// 受け取らず、溜めない。
#[derive(Default)]
struct Replies {
    received: Mutex<HashMap<String, Option<String>>>,
    arrived: Condvar,
}

fn replies() -> &'static Replies {
    static REPLIES: OnceLock<Replies> = OnceLock::new();
    REPLIES.get_or_init(Replies::default)
}

/// スクリプトの送信先のオブジェクト。
struct Receiver;

#[zbus::interface(name = "libpanther.KWinReply")]
impl Receiver {
    fn windows(&self, call: String, json: String) {
        let replies = replies();
        let mut received = replies.received.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(slot) = received.get_mut(&call) {
            *slot = Some(json);
            replies.arrived.notify_all();
        }
    }
}

/// セッションバスの接続。スクリプトの送信先のオブジェクトを公開している。
fn bus() -> Option<&'static Connection> {
    static BUS: OnceLock<Option<Connection>> = OnceLock::new();
    BUS.get_or_init(|| {
        zbus::blocking::connection::Builder::session()
            .and_then(|b| b.serve_at(REPLY_PATH, Receiver))
            .and_then(|b| b.method_timeout(WAIT).build())
            .map_err(|e| logger::warn!("cannot open the session bus for KWin", error = e))
            .ok()
    })
    .as_ref()
}

pub(super) fn windows() -> Option<Vec<Window>> {
    let bus = bus()?;
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let call = format!("{}-{n}", std::process::id());
    let sender = bus.unique_name()?.to_string();
    let replies = replies();
    let lock = || replies.received.lock().unwrap_or_else(|e| e.into_inner());
    lock().insert(call.clone(), None);
    let json = if inject(bus, &windows_script(&sender, &call), "windows", n, None) {
        wait_reply(replies, &call)
    } else {
        None
    };
    lock().remove(&call);
    parse(&json?)
}

/// 呼び出し `call` の応答を `WAIT` まで待つ。
fn wait_reply(replies: &Replies, call: &str) -> Option<String> {
    let deadline = Instant::now() + WAIT;
    let mut received = replies.received.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if let Some(json) = received.get_mut(call).and_then(Option::take) {
            return Some(json);
        }
        let left = deadline.checked_duration_since(Instant::now())?;
        received = replies
            .arrived
            .wait_timeout(received, left)
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
}

/// 今の仮想デスクトップの見えている通常のウィンドウとダイアログを、手前から順に送り返すスクリプト。
fn windows_script(sender: &str, call: &str) -> String {
    format!(
        "(function () {{\n\
         const out = [];\n\
         const order = workspace.stackingOrder;\n\
         for (let i = order.length - 1; i >= 0; i--) {{\n\
         \tconst w = order[i];\n\
         \tif (!(w.normalWindow || w.dialog) || w.minimized || w.hidden) continue;\n\
         \tif (!w.onAllDesktops && !w.desktops.some(d => d.id === workspace.currentDesktop.id)) continue;\n\
         \tconst g = w.frameGeometry;\n\
         \tout.push([w.pid, g.x, g.y, g.width, g.height, workspace.activeWindow === w]);\n\
         }}\n\
         callDBus({sender:?}, {REPLY_PATH:?}, {REPLY_INTERFACE:?}, \"Windows\", {call:?}, JSON.stringify(out));\n\
         }})();\n"
    )
}

/// スクリプトが送り返した一覧（`[pid, x, y, width, height, focused]` の配列）を読む。
fn parse(json: &str) -> Option<Vec<Window>> {
    let rows: Vec<(u32, f64, f64, f64, f64, bool)> = serde_json::from_str(json).ok()?;
    Some(
        rows.into_iter()
            .filter(|(pid, ..)| *pid != 0)
            .map(|(pid, x, y, width, height, focused)| Window {
                pid,
                // KWin の枠は小数のことがある（倍率のある出力）。ピクセルに丸める。
                rect: Rect {
                    x: x.round() as i32,
                    y: y.round() as i32,
                    width: width.round() as i32,
                    height: height.round() as i32,
                },
                focused,
            })
            .collect(),
    )
}

/// プロセス `pid` の通常のウィンドウのうち最も大きいものを前面にして、フォーカスを移すよう KWin に要求する。
/// 要求できたかを返す（移ったかは、呼び出し側が一覧で確認する）。
pub(super) fn focus(pid: u32, deadline: Instant) -> bool {
    let Some(bus) = bus() else {
        return false;
    };
    inject(
        bus,
        &focus_script(pid),
        "focus",
        NEXT.fetch_add(1, Ordering::Relaxed),
        Some(deadline),
    )
}

fn focus_script(pid: u32) -> String {
    format!(
        "let best = null;\n\
         for (const w of workspace.windowList()) {{\n\
         \tif (w.pid === {pid} && w.normalWindow && (!best || w.width * w.height > best.width * best.height)) best = w;\n\
         }}\n\
         if (best) workspace.activeWindow = best;\n"
    )
}

/// スクリプトを KWin に読み込ませて実行し、登録を解除する。実行まで頼めたかを返す。
fn inject(bus: &Connection, script: &str, what: &str, n: u32, deadline: Option<Instant>) -> bool {
    let expired = || deadline.is_some_and(|at| Instant::now() >= at);
    let _busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    if expired() {
        return false;
    }
    // 実行時ディレクトリー（ユーザー専用）を優先し、排他作成でシンボリックリンクをたどらないようにする。
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let path = dir.join(format!(
        "{}-kwin-{what}-{}-{n}.js",
        os::app().id,
        std::process::id()
    ));
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .and_then(|mut file| file.write_all(script.as_bytes()));
    if written.is_err() {
        return false;
    }
    let name = script_name(what);
    // 前回（前のプロセスを含む）の解除が届かなかったスクリプトがあれば、先に解除する。
    unload(bus, &name);
    let ok = !expired() && run(bus, &path, &name, expired);
    // 読み込めたが実行の応答が届かなかった場合にも、名前で解除する。
    unload(bus, &name);
    let _ = std::fs::remove_file(&path);
    ok
}

fn script_name(what: &str) -> String {
    format!("{}-{what}", os::app().id)
}

fn scripting<B>(
    bus: &Connection,
    path: &str,
    interface: &str,
    method: &str,
    body: &B,
) -> zbus::Result<zbus::message::Message>
where
    B: zbus::export::serde::ser::Serialize + zbus::zvariant::DynamicType,
{
    bus.call_method(Some("org.kde.KWin"), path, Some(interface), method, body)
}

/// 登録したスクリプトを解除する。存在しないときも解除済みとする。
fn unload(bus: &Connection, name: &str) -> bool {
    scripting(
        bus,
        "/Scripting",
        "org.kde.kwin.Scripting",
        "unloadScript",
        &(name,),
    )
    .and_then(|reply| reply.body().deserialize::<bool>())
    .is_ok()
}

fn run(bus: &Connection, path: &std::path::Path, name: &str, expired: impl Fn() -> bool) -> bool {
    let id = scripting(
        bus,
        "/Scripting",
        "org.kde.kwin.Scripting",
        "loadScript",
        &(path.to_string_lossy().as_ref(), name),
    )
    .and_then(|reply| reply.body().deserialize::<i32>());
    // 読み込めなかった場合は負の値が返る。
    let Ok(id @ 0..) = id else {
        return false;
    };
    if expired() {
        return false;
    }
    scripting(
        bus,
        &format!("/Scripting/Script{id}"),
        "org.kde.kwin.Script",
        "run",
        &(),
    )
    .is_ok()
}

/// フレーム処理で入力確認を待つ上限。
const INPUT_WAIT: Duration = Duration::from_millis(100);

/// fake_input と取り込みのストリームのイベントの受け取り先。
#[derive(Default)]
struct State {
    /// 取り込みのストリームの PipeWire のノード（失敗なら理由）。
    cast: Option<Result<u32, String>>,
}

impl Dispatch<wl_callback::WlCallback, Arc<AtomicBool>> for State {
    fn event(
        _: &mut Self,
        _: &wl_callback::WlCallback,
        _: wl_callback::Event,
        done: &Arc<AtomicBool>,
        _: &Wayland,
        _: &QueueHandle<Self>,
    ) {
        done.store(true, Ordering::Relaxed);
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Wayland,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<OrgKdeKwinFakeInput, ()> for State {
    fn event(
        _: &mut Self,
        _: &OrgKdeKwinFakeInput,
        _: <OrgKdeKwinFakeInput as wayland_client::Proxy>::Event,
        _: &(),
        _: &Wayland,
        _: &QueueHandle<Self>,
    ) {
    }
}

/// KWin が `fake_input`（キーはバージョン4から）を公開しているか。
pub(super) fn fake_input_available() -> bool {
    connect().is_some_and(|(_, globals, _)| {
        globals.contents().with_list(|list| {
            list.iter()
                .any(|g| g.interface == "org_kde_kwin_fake_input" && g.version >= 4)
        })
    })
}

/// つないでグローバルの一覧を受け取る。応答しない KWin でも `CAST_WAIT` で諦める（待つスレッドは、KWin が
/// 応答するか接続が切れるまで残る）。
fn connect() -> Option<(Wayland, GlobalList, wayland_client::EventQueue<State>)> {
    super::within(Instant::now() + CAST_WAIT, || {
        let wayland = Wayland::connect_to_env().ok()?;
        let (globals, queue) = registry_queue_init::<State>(&wayland).ok()?;
        Some((wayland, globals, queue))
    })?
}

/// 束縛した `fake_input`。キーはバージョン4から、ポインターの絶対位置はバージョン2から使える。
pub(crate) struct FakeInput {
    wayland: Wayland,
    globals: GlobalList,
    queue: wayland_client::EventQueue<State>,
    state: State,
    fake: OrgKdeKwinFakeInput,
}

impl FakeInput {
    /// `fake_input`（バージョン4）が無い KWin では `None`。
    pub(super) fn new(app: &str, reason: &str) -> Option<Self> {
        let (wayland, globals, queue) = connect()?;
        let fake: OrgKdeKwinFakeInput = globals.bind(&queue.handle(), 4..=5, ()).ok()?;
        fake.authenticate(app.into(), reason.into());
        Some(Self {
            wayland,
            globals,
            queue,
            state: State::default(),
            fake,
        })
    }

    fn flush(&mut self) -> std::io::Result<()> {
        sync_input(
            &self.wayland,
            &mut self.queue,
            &mut self.state,
            Instant::now() + INPUT_WAIT,
        )
    }

    /// evdev のキーコード `code` を押すか離す（KWin の配列で解釈される）。
    pub(super) fn key(&mut self, code: u16, down: bool) -> std::io::Result<()> {
        self.fake.keyboard_key(code.into(), down.into());
        self.flush()
    }

    /// デスクトップの配置の論理座標へ動かす。
    pub(super) fn motion(&mut self, x: f64, y: f64) -> std::io::Result<()> {
        self.fake.pointer_motion_absolute(x, y);
        self.flush()
    }

    /// ホイールのノッチ数（上・右が正）。`wl_pointer` と同じく下・右が正で、1ノッチは15。
    pub(super) fn scroll(&mut self, vertical: i32, horizontal: i32) -> std::io::Result<()> {
        for (axis, steps) in [(0, -vertical), (1, horizontal)] {
            if steps != 0 {
                self.fake.axis(axis, f64::from(steps) * 15.0);
            }
        }
        self.flush()
    }

    /// evdev のボタンの番号 `button` を押すか離す。
    pub(super) fn button(&mut self, button: u32, down: bool) -> std::io::Result<()> {
        self.fake.button(button, down.into());
        self.flush()
    }
}

fn sync_input(
    wayland: &Wayland,
    queue: &mut wayland_client::EventQueue<State>,
    state: &mut State,
    deadline: Instant,
) -> std::io::Result<()> {
    let done = Arc::new(AtomicBool::new(false));
    wayland.display().sync(&queue.handle(), done.clone());
    while !done.load(Ordering::Relaxed) {
        if Instant::now() >= deadline {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "KWin did not acknowledge input",
            ));
        }
        dispatch_until(queue, state, deadline)?;
    }
    Ok(())
}

/// 送った要求を届け、`deadline` まで KWin からの出来事を待って処理する。応答しない KWin でも、期限で戻る。
fn dispatch_until(
    queue: &mut wayland_client::EventQueue<State>,
    state: &mut State,
    deadline: Instant,
) -> std::io::Result<()> {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    queue.flush().map_err(std::io::Error::other)?;
    if queue
        .dispatch_pending(state)
        .map_err(std::io::Error::other)?
        != 0
    {
        return Ok(());
    }
    if let Some(guard) = queue.prepare_read() {
        let left = deadline.saturating_duration_since(Instant::now());
        let timeout = Timespec {
            tv_sec: left.as_secs() as i64,
            tv_nsec: i64::from(left.subsec_nanos()),
        };
        let fd = guard.connection_fd();
        let mut fds = [PollFd::new(&fd, PollFlags::IN)];
        if poll(&mut fds, Some(&timeout))? > 0 {
            guard.read().map_err(std::io::Error::other)?;
        }
    }
    queue
        .dispatch_pending(state)
        .map(drop)
        .map_err(std::io::Error::other)
}

impl Drop for FakeInput {
    fn drop(&mut self) {
        // `destroy` はバージョン5から。バージョン4では、接続を閉じれば KWin がクリーンアップする。
        if wayland_client::Proxy::version(&self.fake) >= 5 {
            self.fake.destroy();
            let _ = self.wayland.flush();
        }
    }
}

/// KWin の `zkde_screencast` での1つの出力の取り込みと、`fake_input` での入力。KWin は、この2つを確認画面なしで
/// クライアントに公開している（KWin 6.8で確認済み）。落とすと終える。
pub(crate) struct Cast {
    input: FakeInput,
    screencast: ZkdeScreencastUnstableV1,
    stream: ZkdeScreencastStreamUnstableV1,
    node: u32,
    /// 出力の左上の論理座標（fake_input の座標はデスクトップの配置全体のもの）。
    origin: (i32, i32),
}

/// ストリームのノードが届くのを待つ上限。
const CAST_WAIT: Duration = Duration::from_secs(5);
/// カーソルを画像に描かず、PipeWire のメタデータで送る。
const CURSOR_METADATA: u32 = 4;

impl Cast {
    /// グローバルの名前が `global` の出力を取り込む。zkde_screencast か fake_input が無い KWin では `None`。
    pub(super) fn new(app: &str, global: u32, origin: (i32, i32)) -> Option<std::io::Result<Self>> {
        let mut input = FakeInput::new(app, "control the mirrored screen")?;
        let qh = input.queue.handle();
        let screencast: ZkdeScreencastUnstableV1 = input.globals.bind(&qh, 1..=1, ()).ok()?;
        let output: WlOutput = input.globals.registry().bind(global, 1, &qh, ());
        let stream = screencast.stream_output(&output, CURSOR_METADATA, &qh, ());
        let deadline = Instant::now() + CAST_WAIT;
        let node = loop {
            if let Err(error) = dispatch_until(&mut input.queue, &mut input.state, deadline) {
                break Err(error);
            }
            match input.state.cast.take() {
                Some(Ok(node)) => break Ok(node),
                Some(Err(reason)) => break Err(std::io::Error::other(reason)),
                None if Instant::now() >= deadline => {
                    break Err(std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        "KWin did not start the stream",
                    ));
                }
                None => {}
            }
        };
        // `wl_output` の `release` はバージョン3から。バージョン1で束縛したので、接続を閉じるまで残す。
        Some(node.map(|node| Self {
            input,
            screencast,
            stream,
            node,
            origin,
        }))
    }

    pub(super) fn node(&self) -> u32 {
        self.node
    }

    /// 出力の左上からの論理座標へ動かす。
    pub(super) fn motion(&mut self, x: f64, y: f64) -> std::io::Result<()> {
        self.input
            .motion(f64::from(self.origin.0) + x, f64::from(self.origin.1) + y)
    }

    pub(super) fn button(&mut self, button: u32, down: bool) -> std::io::Result<()> {
        self.input.button(button, down)
    }

    pub(super) fn scroll(&mut self, vertical: i32, horizontal: i32) -> std::io::Result<()> {
        self.input.scroll(vertical, horizontal)
    }
}

impl Drop for Cast {
    fn drop(&mut self) {
        self.stream.close();
        self.screencast.destroy();
        // 送るだけにする（応答を待つと、応答しない KWin で止まる）。
        let _ = self.input.wayland.flush();
    }
}

impl Dispatch<ZkdeScreencastUnstableV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ZkdeScreencastUnstableV1,
        _: <ZkdeScreencastUnstableV1 as wayland_client::Proxy>::Event,
        _: &(),
        _: &Wayland,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlOutput, ()> for State {
    fn event(
        _: &mut Self,
        _: &WlOutput,
        _: <WlOutput as wayland_client::Proxy>::Event,
        _: &(),
        _: &Wayland,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZkdeScreencastStreamUnstableV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ZkdeScreencastStreamUnstableV1,
        event: cast_stream::Event,
        _: &(),
        _: &Wayland,
        _: &QueueHandle<Self>,
    ) {
        match event {
            cast_stream::Event::Created { node } => state.cast = Some(Ok(node)),
            cast_stream::Event::Failed { error } => state.cast = Some(Err(error)),
            cast_stream::Event::Closed => state.cast = Some(Err("KWin closed the stream".into())),
            _ => {}
        }
    }
}

/// フォーカスのある所へ、evdev のキーコード `codes` を順に押し、`hold` の後に逆順に離す。
/// `fake_input`（キーはバージョン4から）が無い KWin では `None`。
/// 修飾キーの後に置く間。
const MODIFIER_SETTLE: Duration = Duration::from_millis(5);

pub(super) fn chord(app: &str, codes: &[u16], hold: Duration) -> Option<std::io::Result<()>> {
    let mut input = FakeInput::new(app, "paste text into a game")?;
    let mut send = || -> std::io::Result<()> {
        // 1つずつ届け、間を置く。KWin は、修飾キーの直後のキーを、前の修飾子の状態のままアプリへ送ることがある
        // （desktop の VR のキーボードと同じ扱い）。
        let mut pressed = 0;
        let mut result = Ok(());
        for (i, &code) in codes.iter().enumerate() {
            if i > 0 {
                std::thread::sleep(MODIFIER_SETTLE);
            }
            input.fake.keyboard_key(code.into(), 1);
            // 応答が遅れて失敗しても、要求は KWin に届いていることがあるので、押したことにする。
            pressed = i + 1;
            result = input.flush();
            if result.is_err() {
                break;
            }
        }
        if result.is_ok() {
            std::thread::sleep(hold);
        }
        // 途中で失敗しても、押したキーは離す。
        for &code in codes[..pressed].iter().rev() {
            input.fake.keyboard_key(code.into(), 0);
        }
        result.and(input.flush())
    };
    Some(send())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_sync_times_out_when_the_wayland_peer_stays_silent() {
        use std::os::unix::net::UnixStream;

        let (client, _silent_peer) = UnixStream::pair().unwrap();
        let wayland = Wayland::from_socket(client).unwrap();
        let err = sync_input(
            &wayland,
            &mut wayland.new_event_queue(),
            &mut State::default(),
            Instant::now() + Duration::from_millis(20),
        )
        .unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
    }

    #[test]
    fn the_windows_script_replies_to_the_caller_with_the_visible_windows() {
        let s = windows_script(":1.42", "7-3");
        assert!(s.contains(r#"callDBus(":1.42", "/libpanther/KWinReply""#));
        assert!(s.contains(r#""Windows", "7-3""#));
        assert!(s.contains("w.minimized"));
        assert!(s.contains("workspace.stackingOrder"));
    }

    #[test]
    fn the_focus_script_activates_only_the_normal_windows_of_the_process() {
        let s = focus_script(42);
        assert!(s.contains("w.pid === 42"));
        assert!(s.contains("w.normalWindow"));
    }

    /// 名前がプロセスごとに変わると、終了したプロセスが残した登録を、次のプロセスが解除できない。
    #[test]
    fn the_script_name_does_not_depend_on_the_process() {
        assert!(!script_name("focus").contains(&std::process::id().to_string()));
    }

    #[test]
    fn a_reply_becomes_windows_in_the_same_order() {
        let windows = parse(
            "[[42, 10.4, 20, 300, 200, true], [0, 0, 0, 1, 1, false], [7, 0, 0, 800, 600, false]]",
        )
        .unwrap();
        assert_eq!(windows.iter().map(|w| w.pid).collect::<Vec<_>>(), [42, 7]);
        assert_eq!(
            windows[0].rect,
            Rect {
                x: 10,
                y: 20,
                width: 300,
                height: 200
            }
        );
        assert!(windows[0].focused && !windows[1].focused);
        assert!(parse("garbage").is_none());
    }
}
