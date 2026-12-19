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
        let _ = std::fs::remove_file(&out);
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
        std::fs::read_to_string(&self.out).unwrap_or_default()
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
