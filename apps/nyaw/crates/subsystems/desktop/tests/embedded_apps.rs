//! 実際のアプリを nyaw の中のコンポジタで起動し、利用の流れどおりに使えることを確かめるスモークテスト。
//! アプリが導入された Linux で `cargo test -p desktop --test embedded_apps -- --ignored --test-threads=1` を実行する
//! （ホストの表示サーバーは要らない）。対象のアプリは `NYAW_SMOKE_APPS`（`.desktop` のファイル名をカンマで区切る）で
//! 変えられる。導入されていないアプリは飛ばす。
#![cfg(target_os = "linux")]

use std::{
    collections::HashSet,
    process::Command,
    thread,
    time::{Duration, Instant},
};

use desktop::{
    InstalledApp, Pixels, Source, SourceKind, Sources, Status, Stream, Touch, TouchPhase,
};
use os::keyboard::{Output, Watcher, chord};

/// 既定の対象。端末、GTK 4、GTK 3、Qt、ブラウザー 2 つ、X11 専用の端末（xwayland-satellite を通す）。
const APPS: &str = "foot,org.gnome.Calculator,org.gnome.TextEditor,org.xfce.mousepad,org.kde.kcalc,firefox,chromium,xterm";

fn wait<T>(what: &str, timeout: Duration, mut f: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

fn windows() -> Vec<Source> {
    let pending = Sources::refresh().unwrap();
    let list = wait("sources", Duration::from_secs(10), || pending.poll());
    list.unwrap_or_default()
        .into_iter()
        .filter(|s| s.kind == SourceKind::Window)
        .collect()
}

/// 導入されている対象のアプリ。
fn apps() -> Vec<InstalledApp> {
    std::env::var("NYAW_SMOKE_APPS")
        .unwrap_or_else(|_| APPS.into())
        .split(',')
        .filter_map(|id| {
            let app = desktop::installed_app(id.trim());
            if app.is_none() {
                eprintln!("skip {id}: not installed");
            }
            app
        })
        .collect()
}

/// `app` を起動し、新しく出たウィンドウを返す。
fn launch(app: &InstalledApp, known: &[Source]) -> Source {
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
fn next_frame(stream: &Stream, what: &str) -> (u32, u32, Vec<u8>) {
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

fn colors(rgba: &[u8]) -> usize {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .step_by(7)
        .map(|p| u32::from_le_bytes(*p))
        .collect::<HashSet<_>>()
        .len()
}

fn tap(stream: &Stream, x: f32, y: f32) {
    for phase in [TouchPhase::Move, TouchPhase::Down, TouchPhase::Up] {
        stream.touch(Touch { id: 0, phase, x, y }).unwrap();
    }
}

/// `stream` のウィンドウにフォーカスを移し、OS キーボードの入力先になるのを待って文字列とキーを送る。
fn type_into(keyboard: &Watcher, stream: &Stream, text: &str, keys: &[u16]) {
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

/// 対象のアプリをすべて起動して同時に開いたまま、それぞれを配信し、押す・スクロールする・文字を打つ。
/// 端末では打ったコマンドが実行されること（ファイルができること）まで確かめる。
#[test]
#[ignore = "starts real apps"]
fn real_apps_can_be_used_side_by_side() {
    let apps = apps();
    assert!(!apps.is_empty(), "no app to test");
    let keyboard = desktop::os_keyboard();
    let mut known = windows();
    let mut open = Vec::new();
    for app in &apps {
        let started = Instant::now();
        let source = launch(app, &known);
        known.push(source.clone());
        let stream = Stream::start(source.clone()).unwrap();
        let (w, h, rgba) = next_frame(&stream, &format!("the first frame of {}", app.id));
        eprintln!(
            "{}: {}x{} with {} colors after {:?} ({:?})",
            app.id,
            w,
            h,
            colors(&rgba),
            started.elapsed(),
            source.name
        );
        assert!(w >= 100 && h >= 100, "{}: {w}x{h}", app.id);
        open.push((app, source, stream));
    }

    // すべてを開いたまま、順に操作する。操作すると描き直された画像が届く。
    for (app, _, stream) in &open {
        tap(stream, 0.5, 0.5);
        stream.scroll(0.5, 0.5, 0.0, -6.0).unwrap();
        next_frame(stream, &format!("a frame of {} after the pointer", app.id));
    }
    let marker = std::env::temp_dir().join(format!("nyaw-smoke-{}", std::process::id()));
    let _ = std::fs::remove_file(&marker);
    for (app, _, stream) in &open {
        if app.id == "foot" || app.id == "xterm" {
            type_into(
                &keyboard,
                stream,
                &format!("echo typed > {}", marker.display()),
                &[28],
            );
            wait(
                "the command typed into the terminal",
                Duration::from_secs(10),
                || {
                    std::fs::read_to_string(&marker)
                        .ok()
                        .filter(|t| t == "typed\n")
                },
            );
        } else {
            type_into(&keyboard, stream, "nyaw 123", &[]);
            next_frame(stream, &format!("a frame of {} after typing", app.id));
        }
    }
    let _ = std::fs::remove_file(&marker);

    // ほかのウィンドウを操作している間も、それぞれの配信は続く。
    for (app, _, stream) in &open {
        tap(stream, 0.3, 0.3);
        next_frame(stream, &format!("a frame of {} at the end", app.id));
    }
    for (app, _, _) in &open {
        kill(&app.id);
    }
}

/// アプリを短時間に大量に起動し、すべてを配信してから強制終了する。コンポジタが止まらず、その後も起動できること。
#[test]
#[ignore = "starts real apps"]
fn many_launches_and_kills_do_not_break_the_compositor() {
    let count: usize = std::env::var("NYAW_SMOKE_COUNT")
        .ok()
        .and_then(|c| c.parse().ok())
        .unwrap_or(30);
    let foot = desktop::installed_app("foot").expect("foot is installed");
    let before = windows().len();
    for _ in 0..count {
        desktop::launch(&foot.id).unwrap();
    }
    let all = wait("all the windows", Duration::from_secs(120), || {
        let list: Vec<_> = windows().into_iter().filter(|s| foot.owns(s)).collect();
        (list.len() >= count).then_some(list)
    });
    let streams: Vec<_> = all
        .iter()
        .map(|s| Stream::start(s.clone()).unwrap())
        .collect();
    for (i, stream) in streams.iter().enumerate() {
        next_frame(stream, &format!("a frame of window {i}"));
        tap(stream, 0.5, 0.5);
    }
    // 配信中に強制終了する（アプリが異常終了した場合と同じ）。
    kill("foot");
    for (i, stream) in streams.iter().enumerate() {
        wait(
            &format!("window {i} to close"),
            Duration::from_secs(30),
            || {
                let update = stream.poll()?;
                (update.status == Status::Closed).then_some(())
            },
        );
    }
    wait(
        "the closed windows to leave the list",
        Duration::from_secs(30),
        || (windows().len() <= before).then_some(()),
    );
    drop(streams);
    // その後も起動して配信できる。
    let source = launch(&foot, &[]);
    let stream = Stream::start(source).unwrap();
    next_frame(&stream, "a frame after the kills");
    kill("foot");
}

/// 起動中のブラウザーをもう一度起動すると、デスクトップと同じく、起動中のブラウザーが新しいウィンドウを開く。
/// そのウィンドウも nyaw の中に出て、どちらのウィンドウも配信できる。
#[test]
#[ignore = "starts real apps"]
fn launching_a_running_browser_opens_another_window() {
    for app in apps()
        .into_iter()
        .filter(|a| ["firefox", "chromium"].contains(&a.id.as_str()))
    {
        let first = launch(&app, &windows());
        let second = launch(&app, &windows());
        assert!(!first.same_target(&second));
        let both: Vec<_> = windows().into_iter().filter(|s| app.owns(s)).collect();
        eprintln!(
            "{}: {:?}",
            app.id,
            both.iter().map(|s| &s.name).collect::<Vec<_>>()
        );
        assert_eq!(both.len(), 2, "{}", app.id);
        for source in [first, second] {
            let stream = Stream::start(source).unwrap();
            next_frame(&stream, &format!("a frame of a {} window", app.id));
        }
        kill(&app.id);
        wait("the browser to exit", Duration::from_secs(30), || {
            (!windows().iter().any(|s| app.owns(s))).then_some(())
        });
    }
}

/// `id` のアプリ（`.desktop` の Exec の最初の語のプロセス）を終了させる。
fn kill(id: &str) {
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
