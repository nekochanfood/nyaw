use super::*;
use std::{
    process::{Child, Command as Process},
    time::{Duration, Instant},
};

use super::super::{Command, Desktop};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

fn segment(text: &str, focused: bool) -> Segment {
    Segment {
        text: text.into(),
        focused,
    }
}

/// 長さとカーソルは、UTF-16 で数える（BMP の外の字は 2 つ）。
#[test]
fn the_preedit_is_measured_in_utf16() {
    let segments = [segment("𠮷野", true), segment("家", false)];
    let bytes = encode(&segments, Some("𠮷".len()));
    let numbers: Vec<u32> = bytes[..24]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| u32::from_ne_bytes(*b))
        .collect();
    assert_eq!(numbers, [2, 2, 3, 1, 1, 0]);
    assert_eq!(bytes[24..], utf16("𠮷野家"));
    // 文字の途中や範囲の外を指すカーソルは、終わりに置く。
    for cursor in [None, Some(1), Some(99)] {
        assert_eq!(encode(&segments, cursor)[..4], 4u32.to_ne_bytes());
    }
}

fn field(present: u32, secret: u32, number: u32, token: u8) -> Vec<u8> {
    let mut bytes = [present, secret, number].map(u32::to_ne_bytes).concat();
    bytes.extend([token; TOKEN]);
    bytes
}

/// 前の入力欄が後から「離れた」「取り消した」と知らせても、今の入力欄には影響しない。今の入力欄を名乗っても、合言葉が違えば
/// 影響しない。
#[test]
fn only_the_current_field_can_leave_or_cancel() {
    let (events, received) = mpsc::channel();
    let shared = Shared::new(events, |_| true);
    assert!(shared.receive(5, FIELD, &field(1, 0, 3, 1)));
    assert!(shared.receive(6, FIELD, &field(1, 1, 1, 2)));
    assert!(shared.receive(5, CANCELLED, &[1; TOKEN]));
    assert!(shared.receive(5, FIELD, &field(0, 0, 3, 1)));
    // 今の入力欄を名乗っても、合言葉が違う。
    assert!(shared.receive(6, CANCELLED, &[1; TOKEN]));
    assert!(shared.receive(6, FIELD, &field(0, 0, 1, 1)));
    assert!(shared.receive(6, CANCELLED, &[2; TOKEN]));
    assert!(shared.receive(6, FIELD, &field(0, 0, 1, 2)));
    assert!(!shared.receive(6, FIELD, &[1, 2]));
    assert!(!shared.receive(6, FIELD, &field(1, 0, 1, 2)[..20]));
    let target = |id, secret| Event::Field(Some(Field { id, secret }));
    let expected = [
        target(5 << 32 | 3, false),
        target(6 << 32 | 1, true),
        Event::Cancelled,
        Event::Field(None),
    ];
    assert_eq!(received.try_iter().collect::<Vec<_>>(), expected);
}

/// 前面のアプリのサービスでないウィンドウが入力欄を名乗っても、入れる先にしない（文字列を渡さない）。
#[test]
fn fields_not_in_front_are_refused() {
    let (events, received) = mpsc::channel();
    let shared = Shared::new(events, |window| window == 5);
    assert!(!shared.receive(7, FIELD, &field(1, 0, 3, 1)));
    assert_eq!(shared.field.load(Ordering::Acquire), 0);
    assert!(shared.receive(5, FIELD, &field(1, 0, 3, 1)));
    assert!(!shared.receive(7, FIELD, &field(1, 0, 4, 9)));
    assert_eq!(shared.field.load(Ordering::Acquire), 5);
    assert_eq!(*shared.changing.lock().unwrap(), [1; TOKEN]);
    assert_eq!(received.try_iter().count(), 1);
}

/// 前の入力欄へ送れなかったことで、同じウィンドウの新しい入力欄を消さない。
#[test]
fn a_failure_on_an_old_field_keeps_the_new_one() {
    let (events, received) = mpsc::channel();
    let shared = Shared::new(events, |_| true);
    for number in [3, 4] {
        assert!(shared.receive(5, FIELD, &field(1, 0, number, 1)));
    }
    assert!(!shared.leave(5 << 32 | 3));
    assert_eq!(shared.id.load(Ordering::Acquire), 5 << 32 | 4);
    assert!(shared.leave(5 << 32 | 4));
    assert!(!shared.leave(0));
    assert_eq!(received.try_iter().last(), Some(Event::Field(None)));
}

/// 確定は、今の入れる先のサービスが書き終えたと知らせるまで待つ。ほかから届いた知らせでは終えない。
#[test]
fn commits_wait_until_the_service_has_written_them() {
    let (events, _received) = mpsc::channel();
    let shared = Shared::new(events, |_| true);
    assert!(shared.receive(5, FIELD, &field(1, 0, 3, 1)));
    let done = |token: u8, serial: u32| {
        let mut bytes = vec![token; TOKEN];
        bytes.extend(serial.to_ne_bytes());
        bytes
    };
    assert!(shared.receive(5, DONE, &done(2, 1)));
    assert!(shared.receive(6, DONE, &done(1, 1)));
    assert_eq!(*shared.done.lock().unwrap(), 0);
    // 知らせが来なければ、上限まで待って戻る。
    let started = Instant::now();
    shared.wait(5, 1);
    assert!(started.elapsed() >= COMMIT_WAIT);
    assert!(shared.receive(5, DONE, &done(1, 1)));
    assert_eq!(*shared.done.lock().unwrap(), 1);
    shared.wait(5, 1);
    let started = Instant::now();
    shared.wait(5, 2);
    assert!(started.elapsed() >= COMMIT_WAIT);
}

struct App {
    process: Child,
    out: std::path::PathBuf,
}

impl App {
    /// 入力欄 `kind` を出す。`system` は PowerShell のある `System32`（64 ビット）か `SysWOW64`（32 ビット）。
    fn start(system: &str, kind: &str) -> Self {
        let dir = std::env::temp_dir();
        let (script, out) = (dir.join("panther-field.ps1"), dir.join("panther-field.txt"));
        // PowerShell 5.1 は、BOM が無ければシステムの文字コードで読む。
        std::fs::write(&script, format!("\u{feff}{}", include_str!("field.ps1"))).unwrap();
        let _ = std::fs::remove_file(&out);
        let windows = std::env::var("SystemRoot").unwrap();
        let process = Process::new(format!(
            r"{windows}\{system}\WindowsPowerShell\v1.0\powershell.exe"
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

/// 入力欄のあるプロセス。
fn process_of(field: &Field) -> u32 {
    let mut id = 0;
    unsafe { GetWindowThreadProcessId(hwnd((field.id >> 32) as isize), Some(&mut id)) };
    id
}

/// このスレッドで選択しているキーボード。
fn active() -> TF_INPUTPROCESSORPROFILE {
    pump(Duration::ZERO);
    current(&profiles().unwrap()).unwrap()
}

/// 登録し、別のプロセスの入力欄に変換中の文字列と確定した文字列を出し、登録を解く。PC の設定を変えるので、
/// `PANTHER_TEST_TSF` のある、使い捨ての環境（CI、Windows Sandbox）の管理者だけで行う。
#[test]
#[ignore = "registers the text service on this PC (set PANTHER_TEST_TSF in a disposable one)"]
fn the_text_service_writes_into_other_apps() {
    if std::env::var_os("PANTHER_TEST_TSF").is_none() {
        eprintln!("skipped: PANTHER_TEST_TSF is not set");
        return;
    }
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    registration::run(true).unwrap();
    assert!(supported());
    let before = active();

    // 機能を無効にしていても、実際の部品で確かめる。
    let desktop = Desktop::with_host(supported, open);
    let mut events = Vec::new();
    let mut field = |what: &str, desktop: &Desktop, wanted: &dyn Fn(&Event) -> bool| {
        until(what, || {
            events.extend(
                desktop
                    .take_events()
                    .into_iter()
                    .inspect(|e| println!("{e:?}")),
            );
            let at = events.iter().position(wanted)?;
            events.drain(..=at).next_back()
        })
    };
    desktop.send(Command::Connect);
    field("connected", &desktop, &|e| *e == Event::Connected(true));
    // 登録してから数秒後に、Windows がキーボードの一覧を更新し、そのときに変換中の文字列を打ち切る。
    thread::sleep(Duration::from_secs(10));
    for (system, kind) in [
        ("System32", "plain"),
        ("System32", "rich"),
        ("SysWOW64", "plain"),
        ("System32", "scoped"),
    ] {
        let name = format!("{system} {kind}");
        println!("{name}");
        let app = App::start(system, kind);
        // ほかの入力欄（デスクトップなど）の知らせは飛ばす。
        let shown = field(
            &name,
            &desktop,
            &|e| matches!(e, Event::Field(Some(field)) if process_of(field) == app.process.id()),
        );
        let Event::Field(Some(shown)) = shown else {
            unreachable!()
        };
        assert_eq!(shown.secret, kind == "scoped", "{name}");
        // タスクバーの字は、入力欄のプロセスの中で描き直される。
        desktop.send(Command::Label("한".into()));
        desktop.send(Command::Preedit {
            segments: vec![segment("きょうは", true), segment("はれ", false)],
            cursor: Some("きょうは".len()),
        });
        if let Some(dir) = std::env::var_os("PANTHER_TEST_PAUSE") {
            // 変換中の見た目を、外から撮れるように待つ。
            std::fs::write(std::path::Path::new(&dir).join(format!("{name}.shown")), "").unwrap();
            thread::sleep(Duration::from_secs(3));
        }
        // 別の入力欄宛ての確定は入れない。
        for (text, field) in [
            ("違う欄", shown.id ^ 1),
            ("今日は晴れ", shown.id),
            ("。𠮷", shown.id),
        ] {
            desktop.send(Command::Commit {
                text: text.into(),
                field,
            });
        }
        let end = Instant::now() + Duration::from_secs(5);
        while app.text() != "今日は晴れ。𠮷" && Instant::now() < end {
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(app.text(), "今日は晴れ。𠮷", "{name}");
    }
    // パスワードの欄では Windows が IME を止めるので、入力欄として知らせない（打ったキーがそのまま届く）。
    let app = App::start("System32", "secret");
    until("the secret field", || {
        let mut id = 0;
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut id)) };
        (id == app.process.id()).then_some(())
    });
    thread::sleep(Duration::from_secs(3));
    for event in desktop.take_events() {
        if let Event::Field(Some(field)) = event {
            assert!(field.secret || process_of(&field) != app.process.id());
        }
    }
    drop(app);
    desktop.send(Command::Disconnect);
    until("the previous keyboard", || {
        (active().clsid == before.clsid && active().hkl == before.hkl).then_some(())
    });
    drop(desktop);
    registration::run(false).unwrap();
    assert!(!supported());
}
