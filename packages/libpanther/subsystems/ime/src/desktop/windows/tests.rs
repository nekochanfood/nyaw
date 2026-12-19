use super::*;
use std::{
    process::{Child, Command as Process},
    time::Instant,
};

use super::super::{Command, Desktop};

/// 打つ先が変わるたびに新しい番号を付け、変わらなければ知らせない。打つ先が無くなれば `None` を知らせる。
#[test]
fn each_new_place_gets_a_new_number() {
    let place = |window, focus, secret| Place {
        window,
        focus,
        secret,
    };
    let mut current = Current::default();
    let field = |id, secret| Some(Event::Field(Some(Field { id, secret })));
    assert_eq!(current.observe(Some(place(1, 2, false))), field(1, false));
    assert_eq!(current.observe(Some(place(1, 2, false))), None);
    // 同じウィンドウの中で、フォーカスが別の欄へ移った。
    assert_eq!(current.observe(Some(place(1, 3, true))), field(2, true));
    assert_eq!(current.observe(None), Some(Event::Field(None)));
    assert_eq!(current.observe(None), None);
    // 前と同じ所に戻っても、前の番号は使わない（前の欄宛ての確定を入れない）。
    assert_eq!(current.observe(Some(place(1, 2, false))), field(3, false));
}

/// 確定した文字列は、UTF-16 の単位ごとに押して離すキーになる（BMP の外の字は 2 つの単位）。
#[test]
fn commits_are_typed_in_utf16_units() {
    let typed = inputs("𠮷a");
    assert_eq!(typed.len(), 6);
    let keys: Vec<(u16, bool)> = typed
        .iter()
        .map(|input| {
            assert_eq!(input.r#type, INPUT_KEYBOARD);
            let key = unsafe { input.Anonymous.ki };
            assert!(key.dwFlags.contains(KEYEVENTF_UNICODE));
            assert_eq!(key.wVk, VIRTUAL_KEY(0));
            (key.wScan, key.dwFlags.contains(KEYEVENTF_KEYUP))
        })
        .collect();
    let units: Vec<u16> = "𠮷a".encode_utf16().collect();
    let expected: Vec<(u16, bool)> = units
        .iter()
        .flat_map(|&u| [(u, false), (u, true)])
        .collect();
    assert_eq!(keys, expected);
    assert!(inputs("").is_empty());
}

struct App {
    process: Child,
    out: std::path::PathBuf,
}

impl App {
    /// 入力欄 `kind` を出す。
    fn start(kind: &str) -> Self {
        let dir = std::env::temp_dir();
        let (script, out) = (dir.join("panther-field.ps1"), dir.join("panther-field.txt"));
        // PowerShell 5.1 は、BOM が無ければシステムの文字コードで読む。
        std::fs::write(&script, format!("\u{feff}{}", include_str!("field.ps1"))).unwrap();
        for old in ["txt", "txt.keys", "txt.next"] {
            let _ = std::fs::remove_file(out.with_extension(old));
        }
        let windows = std::env::var("SystemRoot").unwrap();
        let process = Process::new(format!(
            r"{windows}\System32\WindowsPowerShell\v1.0\powershell.exe"
        ))
        .args(["-NoProfile", "-STA", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(script)
        .arg(kind)
        .arg(&out)
        .spawn()
        .unwrap();
        Self { process, out }
    }

    fn text(&self) -> String {
        self.read("txt")
    }

    fn read(&self, extension: &str) -> String {
        std::fs::read_to_string(self.out.with_extension(extension)).unwrap_or_default()
    }

    /// 前面のウィンドウが、このアプリのものか。
    fn in_front(&self) -> bool {
        let mut id = 0;
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut id)) };
        id == self.process.id()
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

fn until<T>(what: &str, mut ready: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(value) = ready() {
            return value;
        }
        assert!(Instant::now() < deadline, "timed out: {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

/// 別のプロセスの入力欄に、確定した文字列を打つ。別の入力欄宛ての確定は打たない。パスワードの欄は、伏せる欄として知らせる。
/// 前面のウィンドウに打つので、使い捨ての環境（CI）で行う。
#[test]
#[ignore = "types into the foreground window"]
fn commits_are_typed_into_another_app() {
    let desktop = Desktop::start();
    desktop.send(Command::Connect);
    let mut events = Vec::new();
    let mut latest = |desktop: &Desktop, app: &App| -> Field {
        until("the app in front", || app.in_front().then_some(()));
        // 前面が変わったことに気づくまで待つ。
        thread::sleep(WATCH * 5);
        events.extend(desktop.take_events());
        let field = events.iter().rev().find_map(|e| match e {
            Event::Field(field) => Some(*field),
            _ => None,
        });
        field.flatten().expect("the field of the app")
    };
    let app = App::start("plain");
    let field = latest(&desktop, &app);
    assert!(!field.secret);
    for (text, id) in [
        ("違う欄", field.id ^ 1),
        ("今日は晴れ", field.id),
        ("。𠮷", field.id),
    ] {
        desktop.send(Command::Commit {
            text: text.into(),
            field: id,
        });
    }
    let end = Instant::now() + Duration::from_secs(5);
    while app.text() != "今日は晴れ。𠮷" && Instant::now() < end {
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(app.text(), "今日は晴れ。𠮷");
    drop(app);

    let app = App::start("secret");
    let field = latest(&desktop, &app);
    assert!(field.secret);
}

/// 確定した文字列を打つ合間に、ショートカット、編集と移動のキー、ファンクションキーを打っても、別のプロセスの入力欄で
/// 働き、打った順に届く。カーネルと同じく、片方を送り終えてから、もう片方を送る。打ち終えたら、修飾キーは離れている。
/// 前面のウィンドウに打つので、使い捨ての環境（CI）で行う。
#[test]
#[ignore = "types into the foreground window"]
fn shortcuts_and_editing_keys_work_between_commits() {
    use os::keyboard::{Output, Watcher, chord};
    // evdev のキーコード。
    const ESC: u16 = 1;
    const BACK_SPACE: u16 = 14;
    const TAB: u16 = 15;
    const W: u16 = 17;
    const ENTER: u16 = 28;
    const CONTROL: u16 = 29;
    const SHIFT: u16 = 42;
    const ALT: u16 = 56;
    const A: u16 = 30;
    const S: u16 = 31;
    const D: u16 = 32;
    const Z: u16 = 44;
    const X: u16 = 45;
    const C: u16 = 46;
    const V: u16 = 47;
    const SPACE: u16 = 57;
    const F5: u16 = 63;
    const HOME: u16 = 102;
    const LEFT: u16 = 105;
    const RIGHT: u16 = 106;
    const END: u16 = 107;
    const DELETE: u16 = 111;

    let desktop = Desktop::start();
    desktop.send(Command::Connect);
    let keys = Watcher::new();
    let app = App::start("two");
    until("the app in front", || app.in_front().then_some(()));
    let window = until("the watcher", || {
        let window = keys.settings().foreground;
        (window == unsafe { GetForegroundWindow() }.0 as u64).then_some(window)
    });
    let press = |held: &[u16], key: u16| {
        keys.send(window, Output::Keys(chord(held, key))).unwrap();
        until("the keys", || (!keys.busy()).then_some(()));
        assert_eq!(keys.settings().error, None);
    };
    let mut field = None;
    let mut commit = |text: &str| {
        // 入力欄を移ったことに気づくまで待つ。
        thread::sleep(WATCH * 3);
        for event in desktop.take_events() {
            if let Event::Field(now) = event {
                field = now;
            }
        }
        desktop.send(Command::Commit {
            text: text.into(),
            field: field.expect("the field of the app").id,
        });
        until("the text", || (!desktop.busy()).then_some(()));
    };
    let shows = |extension: &str, text: &str| {
        let end = Instant::now() + Duration::from_secs(5);
        while app.read(extension) != text && Instant::now() < end {
            thread::sleep(Duration::from_millis(20));
        }
        let log = app.read("txt.keys");
        assert_eq!(app.read(extension), text, "{log}");
    };

    commit("今日は晴れ");
    press(&[SHIFT], LEFT);
    press(&[SHIFT], LEFT);
    press(&[CONTROL], C);
    press(&[], RIGHT);
    press(&[CONTROL], V);
    shows("txt", "今日は晴れ晴れ");
    // 選んだ範囲を、確定した文字列で置き換える。
    press(&[SHIFT], LEFT);
    press(&[SHIFT], LEFT);
    commit("雨だ");
    shows("txt", "今日は晴れ雨だ");
    press(&[], BACK_SPACE);
    press(&[], HOME);
    press(&[], DELETE);
    commit("明");
    press(&[], END);
    commit("。");
    shows("txt", "明日は晴れ雨。");
    press(&[CONTROL], A);
    press(&[CONTROL], X);
    shows("txt", "");
    press(&[CONTROL], Z);
    shows("txt", "明日は晴れ雨。");
    press(&[], END);
    for (held, key) in [
        (&[][..], F5),
        (&[CONTROL, SHIFT], S),
        (&[ALT], D),
        (&[], ENTER),
        (&[], ESC),
    ] {
        press(held, key);
    }
    press(&[], TAB);
    commit("次");
    shows("txt.next", "次");
    press(&[SHIFT], TAB);
    commit("終");
    shows("txt", "明日は晴れ雨。\n終");

    let log = app.read("txt.keys");
    for key in ["F5", "S, Shift, Control", "D, Alt", "Return", "Escape"] {
        assert!(log.lines().any(|l| l == key), "{key}: {log}");
    }
    for key in [0x10, 0x11, 0x12, 0x5b, 0x5c] {
        let state = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(key) };
        assert!(state >= 0, "{key:x} was left pressed");
    }

    // 文字のキーは、確定として打つと、どのキーかがアプリに伝わらない。キーとして打てば伝わる（呼び出し側は、IME がオフなら
    // キーとして打つ）。
    assert!(keys.settings().plain_keys, "the IME of the app is off");
    let before = app.read("txt.keys").len();
    commit(" w");
    shows("txt", "明日は晴れ雨。\n終 w");
    press(&[], SPACE);
    press(&[], W);
    shows("txt", "明日は晴れ雨。\n終 w w");
    assert_eq!(
        app.read("txt.keys")[before..],
        *"Packet\nPacket\nSpace\nW\n"
    );
}
