//! 実際のアプリを使うスモークテスト（`embedded_apps.rs`、`embedded_ime.rs`）に共通するツール。
#![allow(dead_code)]

use std::{
    io::Write,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use desktop::{InstalledApp, Pixels, Source, SourceKind, Sources, Status, Stream};
use os::keyboard::{Output, Watcher, chord};

// evdev のキーコード。
pub const ENTER: u16 = 28;
pub const CTRL: u16 = 29;
pub const SHIFT: u16 = 42;
pub const KEY_A: u16 = 30;
pub const KEY_C: u16 = 46;
pub const KEY_L: u16 = 38;
pub const KEY_V: u16 = 47;

/// ホストのクリップボードを読み書きするツールの候補（先に試すものから）。Wayland のデスクトップでは `wl-clipboard`
/// （`data-control`）を使い、使えなければ（GNOME）Xwayland の X11 クリップボードを `xclip` で使う。KDE Plasma は
/// Wayland のクリップボードを Xwayland へすぐには写さないので、Wayland を先に試す。`data-control` の無い GNOME では
/// `wl-clipboard` が戻らないので、タイムアウトを設ける。
fn clipboard_tools(write: bool) -> Vec<Command> {
    let mut tools = Vec::new();
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        let mut c = Command::new("timeout");
        c.arg("3");
        if write {
            c.arg("wl-copy");
        } else {
            c.args(["wl-paste", "--no-newline"]);
        }
        tools.push(c);
    }
    if std::env::var_os("DISPLAY").is_some() {
        let mut c = Command::new("xclip");
        c.args([if write { "-i" } else { "-o" }, "-selection", "clipboard"]);
        tools.push(c);
    }
    tools
}

/// ツール（`wl-clipboard`、`xclip`）が導入されていないときに使う、このプロセスのクリップボード（`arboard`）。Linux では、
/// 置いた文字列はクリップボードを解放するまでしか残らないので、プロセス終了まで保持する。
fn arboard() -> Option<std::sync::MutexGuard<'static, arboard::Clipboard>> {
    static CLIPBOARD: std::sync::OnceLock<Option<std::sync::Mutex<arboard::Clipboard>>> =
        std::sync::OnceLock::new();
    CLIPBOARD
        .get_or_init(|| arboard::Clipboard::new().ok().map(std::sync::Mutex::new))
        .as_ref()
        .map(|c| c.lock().unwrap())
}

/// `PANTHER_SMOKE_CLIPBOARD` に指定した、ホストのクリップボードを読み書きするコマンド。`<コマンド> read` は
/// テキストを標準出力に書き、`<コマンド> write <テキスト>` はテキストを置いて、置いたままにする（終わらなくてよい）。
/// ホストの Wayland のアプリとして読み書きしたいとき（GNOME など data-control の無いデスクトップ）に使う。
fn custom_tool() -> Option<String> {
    std::env::var("PANTHER_SMOKE_CLIPBOARD").ok()
}

/// ホストのクリップボードのテキスト（ホストの表示サーバーが無ければ `None`）。読めなければ空にする。
pub fn host_clipboard() -> Option<String> {
    if let Some(tool) = custom_tool() {
        let out = Command::new("sh")
            .args(["-c", &format!("{tool} read")])
            .stderr(Stdio::null())
            .output()
            .ok()?;
        return Some(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let mut tools = clipboard_tools(false);
    if tools.is_empty() {
        return None;
    }
    let text = tools
        .iter_mut()
        .filter_map(|c| c.stderr(Stdio::null()).output().ok())
        .find(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .or_else(|| arboard()?.get_text().ok());
    Some(text.unwrap_or_default())
}

pub fn set_host_clipboard(text: &str) {
    if let Some(tool) = custom_tool() {
        let mut child = Command::new("sh")
            .args(["-c", &format!("{tool} write \"$0\""), text])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        // 置いたまま残るので、終わるのを別のスレッドで待つ。
        thread::spawn(move || child.wait());
        wait("the host clipboard", Duration::from_secs(15), || {
            (host_clipboard().as_deref() == Some(text)).then_some(())
        });
        return;
    }
    let mut written = false;
    // 書き込めたツールで止める（`data-control` の無い Wayland では `wl-copy` が失敗する）。
    for mut command in clipboard_tools(true) {
        let Ok(mut child) = command
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            continue;
        };
        child
            .stdin
            .take()
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
        // どちらも、クリップボードを持ち続けるプロセスを残して終わる。
        if child.wait().is_ok_and(|s| s.success()) {
            written = true;
            break;
        }
    }
    if !written && let Some(mut clipboard) = arboard() {
        clipboard.set_text(text).unwrap();
    }
    wait("the host clipboard", Duration::from_secs(5), || {
        (host_clipboard().as_deref() == Some(text)).then_some(())
    });
}

pub fn press(keyboard: &Watcher, stream: &Stream, held: &[u16], key: u16) {
    keyboard
        .send(stream.window().unwrap(), Output::Keys(chord(held, key)))
        .unwrap();
}

pub fn wait<T>(what: &str, timeout: Duration, mut f: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

pub fn windows() -> Vec<Source> {
    let pending = Sources::refresh().unwrap();
    let list = wait("sources", Duration::from_secs(10), || pending.poll());
    list.unwrap_or_default()
        .into_iter()
        .filter(|s| s.kind == SourceKind::Window)
        .collect()
}

/// `app` を起動し、新しく出たウィンドウを返す。
pub fn launch(app: &InstalledApp, known: &[Source]) -> Source {
    desktop::launch(&app.id).unwrap();
    wait(
        &format!("a window of {}", app.id),
        Duration::from_secs(60),
        || {
            windows()
                .into_iter()
                .find(|s| s.owned_by(app) && !known.iter().any(|k| k.same_target(s)))
        },
    )
}

/// 次に届く画像（RGBA）と、その中の色の数。
pub fn next_frame(stream: &Stream, what: &str) -> (u32, u32, Vec<u8>) {
    wait(what, Duration::from_secs(30), || {
        let update = stream.poll()?;
        if let Status::Failed(e) = &update.status {
            panic!("{what}: {e}");
        }
        assert_ne!(update.status, Status::Closed, "{what}: the window closed");
        let frame = update.frame?;
        let Pixels::Rgba(rgba) = &frame.pixels else {
            panic!("windows are sent as RGBA")
        };
        Some((frame.width, frame.height, rgba.clone()))
    })
}

/// `stream` のウィンドウにフォーカスを移し、OS キーボードの入力先になるのを待って文字列とキーを送る。
pub fn type_into(keyboard: &Watcher, stream: &Stream, text: &str, keys: &[u16]) {
    let id = stream.window().unwrap();
    stream.focus().unwrap();
    wait(
        "the window to take the keyboard",
        Duration::from_secs(5),
        || (keyboard.settings().foreground == id).then_some(()),
    );
    keyboard.send(id, Output::Text(text.into())).unwrap();
    for &key in keys {
        keyboard.send(id, Output::Keys(chord(&[], key))).unwrap();
    }
}

/// `id` のアプリ（`.desktop` の Exec の最初の語のプロセス）を終了させる。
pub fn kill(id: &str) {
    let name = match id {
        "org.gnome.Calculator" => "gnome-calculator",
        "org.gnome.TextEditor" => "gnome-text-editor",
        "org.xfce.mousepad" => "mousepad",
        "org.kde.kcalc" => "kcalc",
        "org.kde.kate" => "kate",
        "org.kde.kwrite" => "kwrite",
        "org.kde.konsole" => "konsole",
        other => other,
    };
    // プロセス名（15文字までに切られる）で完全一致させる。コマンドラインで照合すると、名前を含む別のコマンドも終了する。
    let name: String = name.chars().take(15).collect();
    let _ = Command::new("pkill").args(["-KILL", "-x", &name]).status();
}
