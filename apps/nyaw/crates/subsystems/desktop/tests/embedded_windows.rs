//! 実際のアプリのウィンドウの扱い（メニュー、ダイアログ、最小化、閉じる、大きさ）を、nyaw の中のコンポジタで確かめる
//! スモークテスト。アプリが導入された Linux で
//! `cargo test -p desktop --test embedded_windows -- --ignored --test-threads=1` を実行する。導入されていないアプリは
//! 飛ばす。`NYAW_SMOKE_SHOTS` のディレクトリには、確かめた時点の画像を残す。
#![cfg(target_os = "linux")]

mod common;

use std::{
    process::Command,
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

/// デスクトップで動いているアプリは「nyaw の外で動いている」に入り、nyaw の中で起動したものだけなら入らない
/// （ランチャーはデスクトップで動いているアプリを押せなくする）。xterm をホストの表示サーバーと nyaw の中で起動して
/// 確かめる。ホストの表示サーバーが要る。
#[test]
#[ignore = "starts real apps"]
fn apps_running_on_the_desktop_are_found() {
    let id = "xterm";
    let Some(app) = desktop::installed_app(id) else {
        eprintln!("skip {id}: not installed");
        return;
    };
    if std::env::var_os("DISPLAY").is_none() {
        eprintln!("skip: no host X display");
        return;
    }
    assert!(
        Command::new("pgrep")
            .args(["-x", "xterm"])
            .status()
            .is_ok_and(|s| !s.success()),
        "xterm is not running yet"
    );
    let outside =
        |app: &desktop::InstalledApp| desktop::apps_running_outside(std::slice::from_ref(app));
    // nyaw の中で起動したものは数えない。
    let source = launch(&app, &windows());
    assert!(outside(&app).is_empty(), "the xterm in nyaw is not outside");
    // ホストで起動したものは数える。
    let mut host = Command::new("xterm")
        .env_remove("WAYLAND_DISPLAY")
        .spawn()
        .unwrap();
    wait("the host xterm", Duration::from_secs(10), || {
        outside(&app).contains(id).then_some(())
    });
    let _ = host.kill();
    let _ = host.wait();
    wait("the host xterm to exit", Duration::from_secs(10), || {
        outside(&app).is_empty().then_some(())
    });
    assert!(windows().iter().any(|s| s.same_target(&source)));
    kill(id);
}

/// 閉じるよう頼んでも（ナビゲーションバーの閉じるボタン）、未保存の内容があるアプリは保存の確認のダイアログを出して
/// 閉じない。ダイアログは配信に重なり、取り消せばウィンドウは残る。Kate で確かめる。
#[test]
#[ignore = "starts real apps"]
fn closing_an_app_with_unsaved_changes_asks_first() {
    const KEY_N: u16 = 49;
    const ESC: u16 = 1;
    let id = "org.kde.kate";
    let Some(app) = desktop::installed_app(id) else {
        eprintln!("skip {id}: not installed");
        return;
    };
    let keyboard = desktop::os_keyboard();
    let source = launch(&app, &windows());
    let stream = Stream::start(source.clone()).unwrap();
    next_frame(&stream, "the first frame");
    thread::sleep(Duration::from_secs(2));
    // 新しい文書に打って、未保存にする。
    type_into(&keyboard, &stream, "", &[]);
    press(&keyboard, &stream, &[CTRL], KEY_N);
    thread::sleep(Duration::from_secs(1));
    type_into(&keyboard, &stream, "unsaved", &[]);
    thread::sleep(Duration::from_secs(1));
    stream.close().unwrap();
    let shown = popups(&stream, "the dialog asking to save");
    let dialog = shown
        .iter()
        .max_by(|a, b| (a.area[2] * a.area[3]).total_cmp(&(b.area[2] * b.area[3])))
        .unwrap();
    shot(
        "kate-save-dialog",
        dialog.image.width,
        dialog.image.height,
        &dialog.image.rgba,
    );
    // 取り消すと、ダイアログは消え、ウィンドウは残る。
    press(&keyboard, &stream, &[], ESC);
    no_popups(&stream, "the dialog to close");
    thread::sleep(Duration::from_secs(1));
    while let Some(update) = stream.poll() {
        assert!(
            !matches!(update.status, Status::Closed | Status::Failed(_)),
            "the window closed: {:?}",
            update.status
        );
    }
    assert!(
        windows().iter().any(|s| s.same_target(&source)),
        "the window is still open"
    );
    drop(stream);
    kill(id);
}

/// GTK のアプリは、IM モジュールを指定しなくても（ホストから引き継いだ指定は消す）、Wayland では text-input-v3 を
/// 使う（仮想キーボードと IME に要る）。文字入力欄だけの GTK 3 と GTK 4 のアプリ（`tests/data/gtk_entry.py`。
/// Python の GTK のバインディングが要る）を、一時的な `.desktop` から起動して確かめる。
#[test]
#[ignore = "starts real apps"]
fn gtk_apps_use_the_text_input() {
    let data = std::env::temp_dir().join(format!("nyaw-gtk-{}", std::process::id()));
    let apps = data.join("applications");
    std::fs::create_dir_all(&apps).unwrap();
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/gtk_entry.py");
    // `.desktop` を探す場所の先頭に置く。テストのプロセスはほかに XDG_DATA_HOME を使わない。
    // SAFETY: 他のスレッドが環境変数を読む前（コンポジタを始める前）に設定する。
    unsafe { std::env::set_var("XDG_DATA_HOME", &data) };
    // ホストの指定を引き継がないことも確かめる。
    unsafe { std::env::set_var("GTK_IM_MODULE", "fcitx") };
    for version in ["3", "4"] {
        let id = format!("nyaw-gtk{version}-entry");
        std::fs::write(
            apps.join(format!("{id}.desktop")),
            format!(
                "[Desktop Entry]\nType=Application\nName=GTK {version} entry\nExec=python3 -I {} {version}\n",
                script.display()
            ),
        )
        .unwrap();
        let app = desktop::installed_app(&id).expect("the test app");
        desktop::launch(&app.id).unwrap();
        let source = wait(
            &format!("the GTK {version} window"),
            Duration::from_secs(30),
            || windows().into_iter().find(|s| s.name == "GTK entry"),
        );
        let stream = Stream::start(source).unwrap();
        next_frame(&stream, "the first frame");
        stream.focus().unwrap();
        tap(&stream, 0.5, 0.5);
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(10) && !stream.typing() {
            let _ = stream.poll();
            thread::sleep(Duration::from_millis(20));
        }
        let typing = stream.typing();
        drop(stream);
        // テストのアプリだけを終わらせる（コマンドラインの先頭で照合し、同じ文字列を含む別のコマンドは終わらせない）。
        let _ = Command::new("pkill")
            .args(["-f", "^python3 -I [^ ]*/tests/data/gtk_entry[.]py"])
            .status();
        wait("the window to close", Duration::from_secs(10), || {
            (!windows().iter().any(|s| s.name == "GTK entry")).then_some(())
        });
        assert!(typing, "GTK {version} does not use text-input-v3");
    }
    let _ = std::fs::remove_dir_all(&data);
}

/// VR での使い方をなぞっても、アプリのウィンドウが閉じない（落ちない）。パネルが見えない間の一時停止、バーにしまって
/// 配信を止める、始め直す、ポインタを動かしてスクロールする、右クリックのメニューを出す（項目は押さない）。
/// 対象は `NYAW_SMOKE_APP`（既定は spotify-launcher。Spotify は X11 で動き、右クリックで落ちていた）。
/// `NYAW_SMOKE_SIMPLE` を指定すると、一時停止と停止を飛ばして、すぐ右クリックする。
#[test]
#[ignore = "starts real apps"]
fn an_app_survives_vr_use() {
    let id = std::env::var("NYAW_SMOKE_APP").unwrap_or_else(|_| "spotify-launcher".into());
    let Some(app) = desktop::installed_app(&id) else {
        eprintln!("skip {id}: not installed");
        return;
    };
    let simple = std::env::var_os("NYAW_SMOKE_SIMPLE").is_some();
    let source = launch(&app, &windows());
    eprintln!("window: {:?} {:?}", source.name, source.app);
    let mut stream = Some(Stream::start(source.clone()).unwrap());
    let started = Instant::now();
    // 秒ごとの段階: 一時停止（パネルが見えない）、停止（バーにしまう）、右クリック。
    let (pause, stop, menus) = if simple {
        (0..0, 0..0, 10..40)
    } else {
        (20..50, 50..65, 70..100)
    };
    while started.elapsed() < Duration::from_secs(menus.end) {
        let secs = started.elapsed().as_secs();
        if stop.contains(&secs) {
            if stream.take().is_some() {
                eprintln!("{:?}: stop streaming", started.elapsed());
            }
            thread::sleep(Duration::from_millis(100));
            continue;
        }
        let stream = stream.get_or_insert_with(|| {
            eprintln!("{:?}: start streaming", started.elapsed());
            Stream::start(source.clone()).unwrap()
        });
        stream.set_paused(pause.contains(&secs));
        if let Some(update) = stream.poll() {
            assert!(
                !matches!(update.status, Status::Closed | Status::Failed(_)),
                "{id}: the window closed after {:?} ({:?})",
                started.elapsed(),
                update.status
            );
        }
        let t = started.elapsed().as_secs_f32();
        let (x, y) = ((t * 0.37).sin() * 0.3 + 0.5, (t * 0.23).cos() * 0.3 + 0.5);
        if menus.contains(&secs) && started.elapsed().as_millis() % 3000 < 60 {
            for phase in [TouchPhase::Move, TouchPhase::Down, TouchPhase::Up] {
                stream
                    .button(Touch { id: 0, phase, x, y }, desktop::Button::Right)
                    .unwrap();
            }
            thread::sleep(Duration::from_millis(100));
            continue;
        }
        // クリックはせず、ポインタを動かして（ツールチップなどが出る）スクロールする。
        let _ = stream.touch(Touch {
            id: 0,
            phase: TouchPhase::Move,
            x,
            y,
        });
        if started.elapsed().as_millis() % 2000 < 60 {
            let _ = stream.scroll(x, y, 0.0, if t as u32 % 4 < 2 { -1.0 } else { 1.0 });
        }
        thread::sleep(Duration::from_millis(50));
    }
    drop(stream);
    assert!(
        windows().iter().any(|s| app.owns(s)),
        "{id}: the window is gone"
    );
    kill(&id);
    if id == "spotify-launcher" {
        kill("spotify");
    }
}
