//! 実際のアプリを使うスモークテスト（`embedded_apps.rs`、`embedded_ime.rs`）に共通する道具。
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

/// ホストのクリップボードのテキスト（ホストの表示サーバーが無ければ `None`）。
pub fn host_clipboard() -> Option<String> {
    let output = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        Command::new("wl-paste").arg("--no-newline").output()
    } else if std::env::var_os("DISPLAY").is_some() {
        Command::new("xclip")
            .args(["-o", "-selection", "clipboard"])
            .output()
    } else {
        return None;
    };
    let output = output.expect("xclip or wl-clipboard is installed");
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn set_host_clipboard(text: &str) {
    let mut command = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        Command::new("wl-copy")
    } else {
        let mut c = Command::new("xclip");
        c.args(["-i", "-selection", "clipboard"]);
        c
    };
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    // どちらも、クリップボードを持ち続けるプロセスを残して終わる。
    child.wait().unwrap();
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
                .find(|s| app.owns(s) && !known.iter().any(|k| k.same_target(s)))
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
        other => other,
    };
    // プロセス名（15 文字までに切られる）で完全一致させる。コマンドラインで照合すると、名前を含む別のコマンドも終わる。
    let name: String = name.chars().take(15).collect();
    let _ = Command::new("pkill").args(["-KILL", "-x", &name]).status();
}
