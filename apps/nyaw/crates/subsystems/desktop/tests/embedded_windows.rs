//! 実際のアプリのウィンドウの扱い（メニュー、ダイアログ、最小化、閉じる、大きさ）を、nyaw の中のコンポジタで確かめる
//! スモークテスト。アプリが導入された Linux で
//! `cargo test -p desktop --test embedded_windows -- --ignored --test-threads=1` を実行する。導入されていないアプリは
//! 飛ばす。`NYAW_SMOKE_SHOTS` のディレクトリには、確かめた時点の画像を残す。
#![cfg(target_os = "linux")]

mod common;

use std::{
    thread,
    time::{Duration, Instant},
};

use common::*;
use desktop::{Popup, Status, Stream, Touch, TouchPhase};

fn tap(stream: &Stream, x: f32, y: f32) {
    for phase in [TouchPhase::Move, TouchPhase::Down, TouchPhase::Up] {
        stream.touch(Touch { id: 0, phase, x, y }).unwrap();
        thread::sleep(Duration::from_millis(30));
    }
}

/// 画像を `NYAW_SMOKE_SHOTS` に残す（指定が無ければ何もしない）。
fn shot(name: &str, w: u32, h: u32, rgba: &[u8]) {
    let Some(dir) = std::env::var_os("NYAW_SMOKE_SHOTS") else {
        return;
    };
    let path = std::path::Path::new(&dir).join(format!("{name}.png"));
    image::save_buffer(&path, rgba, w, h, image::ExtendedColorType::Rgba8).unwrap();
}

/// メニューが出るまで待つ。
fn popups(stream: &Stream, what: &str) -> Vec<Popup> {
    wait(what, Duration::from_secs(10), || {
        let _ = stream.poll();
        let popups = stream.popups();
        (!popups.is_empty()).then(|| popups.to_vec())
    })
}

/// メニューが消えるまで待つ。
fn no_popups(stream: &Stream, what: &str) {
    wait(what, Duration::from_secs(10), || {
        let _ = stream.poll();
        stream.popups().is_empty().then_some(())
    });
}

/// メニューバーのメニューは、何度開いても出る（Qt のアプリで、2 回目から出なくなっていた）。開いたメニューは、
/// 外を押すか項目を選ぶと閉じる。
#[test]
#[ignore = "starts real apps"]
fn menus_open_every_time() {
    for (id, menu) in [
        // メニューバーの最初のメニュー（「File」）。タイトルバーは nyaw が担うので、ウィンドウの上端にある。
        ("cmake-gui", (0.016, 0.0175)),
        ("org.kde.kate", (0.016, 0.0175)),
    ] {
        let Some(app) = desktop::installed_app(id) else {
            eprintln!("skip {id}: not installed");
            continue;
        };
        let source = launch(&app, &windows());
        let stream = Stream::start(source).unwrap();
        let (w, h, rgba) = next_frame(&stream, &format!("the first frame of {id}"));
        shot(&format!("{id}-window"), w, h, &rgba);
        // 描き終わるのを待つ。
        let settle = Instant::now();
        while settle.elapsed() < Duration::from_secs(2) {
            let _ = stream.poll();
            thread::sleep(Duration::from_millis(50));
        }
        for round in 0..4 {
            tap(&stream, menu.0, menu.1);
            let shown = popups(&stream, &format!("{id}: the menu (round {round})"));
            let p = &shown[0];
            shot(
                &format!("{id}-menu-{round}"),
                p.image.width,
                p.image.height,
                &p.image.rgba,
            );
            eprintln!("{id}: round {round}: {:?}", p.area);
            // メニューの外（ウィンドウの右下）を押して閉じる。
            tap(&stream, 0.9, 0.9);
            no_popups(&stream, &format!("{id}: the menu to close (round {round})"));
        }
        drop(stream);
        kill(id);
    }
}

/// ダイアログ（親を指定したウィンドウ）は、新しいパネルにならず（取得元の一覧に出ず）、親の配信の中央に重なって映る。
/// キーも届き、Esc で閉じると重ならなくなる。
#[test]
#[ignore = "starts real apps"]
fn dialogs_show_over_their_window() {
    const ESC: u16 = 1;
    let id = "cmake-gui";
    let Some(app) = desktop::installed_app(id) else {
        eprintln!("skip {id}: not installed");
        return;
    };
    let keyboard = desktop::os_keyboard();
    let source = launch(&app, &windows());
    let stream = Stream::start(source.clone()).unwrap();
    next_frame(&stream, "the first frame");
    let settle = Instant::now();
    while settle.elapsed() < Duration::from_secs(2) {
        let _ = stream.poll();
        thread::sleep(Duration::from_millis(50));
    }
    // 「Browse Source...」はファイルを選ぶダイアログを開く。
    tap(&stream, 0.945, 0.066);
    let shown = popups(&stream, "the file dialog");
    let dialog = shown
        .iter()
        .max_by(|a, b| (a.area[2] * a.area[3]).total_cmp(&(b.area[2] * b.area[3])))
        .unwrap();
    eprintln!("the dialog: {:?}", dialog.area);
    shot(
        "cmake-gui-dialog",
        dialog.image.width,
        dialog.image.height,
        &dialog.image.rgba,
    );
    // 中央に置く。
    let [x, y, w, h] = dialog.area;
    assert!((x + w / 2.0 - 0.5).abs() < 0.01 && (y + h / 2.0 - 0.5).abs() < 0.01);
    assert!(w > 0.2 && h > 0.2, "{:?}", dialog.area);
    assert_eq!(
        windows().iter().filter(|s| app.owns(s)).count(),
        1,
        "the dialog is not a window of its own"
    );
    // 出たダイアログにはフォーカスがあり、Esc で閉じる。
    press(&keyboard, &stream, &[], ESC);
    no_popups(&stream, "the dialog to close");
    let status = stream.poll().map(|u| u.status);
    assert!(!matches!(status, Some(Status::Closed | Status::Failed(_))));
    drop(stream);
    kill(id);
}

/// 文字を入力する欄にフォーカスが来ると、配信がそれを伝える（nyaw は仮想キーボードを出す）。Kate で新しい文書を
/// 開き（Ctrl+N）、エディターで確かめる（起動した直後はウェルカム画面で、文字を入力する欄が無い）。
#[test]
#[ignore = "starts real apps"]
fn text_fields_are_detected() {
    const KEY_N: u16 = 49;
    let id = "org.kde.kate";
    let Some(app) = desktop::installed_app(id) else {
        eprintln!("skip {id}: not installed");
        return;
    };
    let keyboard = desktop::os_keyboard();
    let source = launch(&app, &windows());
    let stream = Stream::start(source).unwrap();
    next_frame(&stream, "the first frame");
    let settle = Instant::now();
    while settle.elapsed() < Duration::from_secs(2) {
        let _ = stream.poll();
        thread::sleep(Duration::from_millis(50));
    }
    assert!(!stream.typing(), "the welcome screen has no text field");
    type_into(&keyboard, &stream, "", &[]);
    press(&keyboard, &stream, &[CTRL], KEY_N);
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(10) && !stream.typing() {
        let _ = stream.poll();
        thread::sleep(Duration::from_millis(20));
    }
    let typing = stream.typing();
    drop(stream);
    kill(id);
    assert!(typing, "the editor's text field was not detected");
}

/// 調査用: `NYAW_SMOKE_APP` のアプリを起動して配信し続け、状態の変化を記録する。
#[test]
#[ignore = "investigation"]
fn watch_an_app() {
    let id = std::env::var("NYAW_SMOKE_APP").unwrap_or_else(|_| "spotify-launcher".into());
    let app = desktop::installed_app(&id).expect("installed");
    let source = launch(&app, &windows());
    eprintln!("window: {:?} {:?}", source.name, source.app);
    let mut stream = Stream::start(source.clone()).unwrap();
    let started = Instant::now();
    let mut frames = 0;
    while started.elapsed() < Duration::from_secs(90) {
        if let Some(update) = stream.poll() {
            if update.frame.is_some() {
                frames += 1;
            }
            if update.status != Status::Streaming {
                eprintln!(
                    "{:?}: {:?} (frames {frames})",
                    started.elapsed(),
                    update.status
                );
            }
            if matches!(update.status, Status::Closed | Status::Failed(_)) {
                let list: Vec<_> = windows().into_iter().filter(|s| app.owns(s)).collect();
                eprintln!(
                    "windows now: {:?}",
                    list.iter().map(|s| (&s.name, &s.app)).collect::<Vec<_>>()
                );
                match list.into_iter().next() {
                    Some(next) => stream = Stream::start(next).unwrap(),
                    None => thread::sleep(Duration::from_secs(1)),
                }
            }
        }
        // クリックはせず、ポインタを動かして（ツールチップなどが出る）スクロールする。
        let t = started.elapsed().as_secs_f32();
        let (x, y) = ((t * 0.37).sin() * 0.45 + 0.5, (t * 0.23).cos() * 0.45 + 0.5);
        let _ = stream.touch(Touch {
            id: 0,
            phase: TouchPhase::Move,
            x,
            y,
        });
        if started.elapsed().as_millis() % 2000 < 100 {
            let _ = stream.scroll(x, y, 0.0, if t as u32 % 4 < 2 { -1.0 } else { 1.0 });
        }
        if !stream.popups().is_empty() && frames % 50 == 0 {
            eprintln!(
                "{:?}: popups {:?}",
                started.elapsed(),
                stream.popups().iter().map(|p| p.area).collect::<Vec<_>>()
            );
        }
        thread::sleep(Duration::from_millis(50));
    }
    eprintln!("frames: {frames}");
}
