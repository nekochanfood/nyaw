//! KWin（KDE Plasma の Wayland）。ウィンドウの一覧と前面化は、KWin の D-Bus（`org.kde.KWin` の `/Scripting`）で
//! スクリプトを注入して頼む。スクリプトは KWin の中で動き、一覧を `callDBus` で nyaw の D-Bus オブジェクトへ送り返す。
//! キーは org_kde_kwin_fake_input で送る（portal と違い、許可の確認画面が出ない。KWin 6.8 で確かめた）。

use std::{
    collections::HashMap,
    io::Write as _,
    sync::{
        Condvar, Mutex, OnceLock,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

use wayland_client::{
    Connection as Wayland, Dispatch, QueueHandle,
    globals::{GlobalListContents, registry_queue_init},
    protocol::wl_registry,
};
use wayland_protocols_plasma::fake_input::client::org_kde_kwin_fake_input::OrgKdeKwinFakeInput;
use zbus::blocking::Connection;

use crate::{Rect, Window};

/// スクリプトの応答を待つ上限。
const WAIT: Duration = Duration::from_secs(2);
/// スクリプトが一覧を送り返す先。
const REPLY_PATH: &str = "/io/github/nekochanfood/Nyaw/KWinReply";
const REPLY_INTERFACE: &str = "io.github.nekochanfood.Nyaw.KWinReply";

/// 一時ファイルの名前に付ける連番。呼び出しごとに別名にする。
static NEXT: AtomicU32 = AtomicU32::new(0);

/// KWin に登録するスクリプトの名前は、用途ごとにプロセスによらず固定にする（`nyaw-<用途>`）。解除できなかったものを、
/// 次の呼び出しが（別のプロセスのものも）名前で解除できるようにするためである。同じ名前は同時に登録できないので、
/// 呼び出しは直列にする。
static BUSY: Mutex<()> = Mutex::new(());

/// スクリプトから届いた一覧（呼び出しの番号ごと）。
#[derive(Default)]
struct Replies {
    received: Mutex<HashMap<String, String>>,
    arrived: Condvar,
}

fn replies() -> &'static Replies {
    static REPLIES: OnceLock<Replies> = OnceLock::new();
    REPLIES.get_or_init(Replies::default)
}

/// スクリプトの送り先のオブジェクト。
struct Receiver;

#[zbus::interface(name = "io.github.nekochanfood.Nyaw.KWinReply")]
impl Receiver {
    fn windows(&self, call: String, json: String) {
        let replies = replies();
        replies
            .received
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(call, json);
        replies.arrived.notify_all();
    }
}

/// セッションバスの接続。スクリプトの送り先のオブジェクトを公開している。
fn bus() -> Option<&'static Connection> {
    static BUS: OnceLock<Option<Connection>> = OnceLock::new();
    BUS.get_or_init(|| {
        zbus::blocking::connection::Builder::session()
            .and_then(|b| b.serve_at(REPLY_PATH, Receiver))
            .and_then(|b| b.build())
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
    if !inject(bus, &windows_script(&sender, &call), "windows", n) {
        return None;
    }
    let replies = replies();
    let deadline = Instant::now() + WAIT;
    let mut received = replies.received.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if let Some(json) = received.remove(&call) {
            return parse(&json);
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
                // KWin の枠は小数のことがある（倍率のある出力）。画素に丸める。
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

/// プロセス `pid` の通常のウィンドウのうち最も大きいものを前面にして、フォーカスを移すよう KWin に頼む。
/// 頼めたかを返す（移ったかは、呼び出し側が一覧で確かめる）。
pub(super) fn focus(pid: u32) -> bool {
    let Some(bus) = bus() else {
        return false;
    };
    inject(
        bus,
        &focus_script(pid),
        "focus",
        NEXT.fetch_add(1, Ordering::Relaxed),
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
fn inject(bus: &Connection, script: &str, what: &str, n: u32) -> bool {
    // 実行時ディレクトリ（利用者専用）を優先し、排他作成でシンボリックリンクをたどらないようにする。
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let path = dir.join(format!("nyaw-kwin-{what}-{}-{n}.js", std::process::id()));
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .and_then(|mut file| file.write_all(script.as_bytes()));
    if written.is_err() {
        return false;
    }
    let name = script_name(what);
    let _busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    // 前回（前のプロセスを含む）の解除が届かなかったスクリプトがあれば、先に解除する。
    unload(bus, &name);
    let ok = run(bus, &path, &name);
    // 読み込めたが実行の応答が届かなかった場合にも、名前で解除する。
    unload(bus, &name);
    let _ = std::fs::remove_file(&path);
    ok
}

fn script_name(what: &str) -> String {
    format!("nyaw-{what}")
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

fn run(bus: &Connection, path: &std::path::Path, name: &str) -> bool {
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
    scripting(
        bus,
        &format!("/Scripting/Script{id}"),
        "org.kde.kwin.Script",
        "run",
        &(),
    )
    .is_ok()
}

struct State;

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

/// KWin が fake_input（キーは版 4 から）を公開しているか。
pub(super) fn fake_input_available() -> bool {
    let Ok(wayland) = Wayland::connect_to_env() else {
        return false;
    };
    registry_queue_init::<State>(&wayland).is_ok_and(|(globals, _)| {
        globals.contents().with_list(|list| {
            list.iter()
                .any(|g| g.interface == "org_kde_kwin_fake_input" && g.version >= 4)
        })
    })
}

/// 束縛した fake_input。キーは版 4 から、ポインタの絶対位置は版 2 から使える。
pub(crate) struct FakeInput {
    wayland: Wayland,
    queue: wayland_client::EventQueue<State>,
    fake: OrgKdeKwinFakeInput,
}

impl FakeInput {
    /// fake_input（版 4）が無い KWin では `None`。
    pub(super) fn new(reason: &str) -> Option<Self> {
        let wayland = Wayland::connect_to_env().ok()?;
        let (globals, queue) = registry_queue_init::<State>(&wayland).ok()?;
        let fake: OrgKdeKwinFakeInput = globals.bind(&queue.handle(), 4..=4, ()).ok()?;
        fake.authenticate("nyaw".into(), reason.into());
        Some(Self {
            wayland,
            queue,
            fake,
        })
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.queue
            .roundtrip(&mut State)
            .map(drop)
            .map_err(std::io::Error::other)
    }

    pub(super) fn motion(&mut self, x: i32, y: i32) -> std::io::Result<()> {
        self.fake.pointer_motion_absolute(x.into(), y.into());
        self.flush()
    }

    /// evdev のボタンの番号 `button` を押すか離す。
    pub(super) fn button(&mut self, button: u32, down: bool) -> std::io::Result<()> {
        self.fake.button(button, down.into());
        self.flush()
    }
}

impl Drop for FakeInput {
    fn drop(&mut self) {
        self.fake.destroy();
        let _ = self.wayland.flush();
    }
}

/// フォーカスのある所へ、evdev のキーコード `codes` を順に押し、`hold` の後に逆順に離す。
/// fake_input（キーは版 4 から）が無い KWin では `None`。
pub(super) fn chord(codes: &[u16], hold: Duration) -> Option<std::io::Result<()>> {
    let mut input = FakeInput::new("paste text into a game")?;
    let mut send = || -> std::io::Result<()> {
        for &code in codes {
            input.fake.keyboard_key(code.into(), 1);
        }
        input.flush()?;
        std::thread::sleep(hold);
        for &code in codes.iter().rev() {
            input.fake.keyboard_key(code.into(), 0);
        }
        input.flush()
    };
    Some(send())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_windows_script_replies_to_the_caller_with_the_visible_windows() {
        let s = windows_script(":1.42", "7-3");
        assert!(s.contains(r#"callDBus(":1.42", "/io/github/nekochanfood/Nyaw/KWinReply""#));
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
