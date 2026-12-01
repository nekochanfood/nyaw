//! 実際のアプリを nyaw の中のコンポジタで起動し、利用の流れどおりに使えることを確かめるスモークテスト。
//! アプリが導入された Linux で `cargo test -p desktop --test embedded_apps -- --ignored --test-threads=1` を実行する。
//! 対象のアプリは `NYAW_SMOKE_APPS`（`.desktop` のファイル名をカンマで区切る）で変えられる。導入されていないアプリは
//! 飛ばす。ホストの表示サーバーは要らないが、あれば（Xvfb、ヘッドレスの sway など）ホストとのクリップボードの共有も
//! 確かめる（xclip か wl-clipboard が要る）。端末に打つ文字列を確かめるので、UTF-8 のロケール（`LANG=C.UTF-8` など）で
//! 実行する。
#![cfg(target_os = "linux")]

use std::{
    collections::HashSet,
    io::Write,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use desktop::{
    InstalledApp, Pixels, Source, SourceKind, Sources, Status, Stream, Touch, TouchPhase,
};
use os::keyboard::{Output, Watcher, chord};

/// 既定の対象。端末、GTK 4、GTK 3、Qt 6（電卓とエディター）、ブラウザー 2 つ、X11 専用の端末（xwayland-satellite を
/// 通す）。
const APPS: &str = "foot,org.gnome.Calculator,org.gnome.TextEditor,org.xfce.mousepad,org.kde.kcalc,featherpad,firefox,chromium,xterm";

/// 打つ文字列。US 配列に無い文字（é）、日本語、絵文字（4 バイト）を含む。
const TEXT: &str = "nyaw é日本語😀";

/// 文字を入力する欄があり、全選択（Ctrl+A）とコピー（Ctrl+C）で打った文字列を取り出せるアプリ。
const EDITORS: [&str; 5] = [
    "org.gnome.TextEditor",
    "org.xfce.mousepad",
    "featherpad",
    "firefox",
    "chromium",
];

// evdev のキーコード。
const ENTER: u16 = 28;
const CTRL: u16 = 29;
const SHIFT: u16 = 42;
const KEY_A: u16 = 30;
const KEY_C: u16 = 46;
const KEY_L: u16 = 38;
const KEY_V: u16 = 47;

/// ホストのクリップボードのテキスト（ホストの表示サーバーが無ければ `None`）。
fn host_clipboard() -> Option<String> {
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

fn set_host_clipboard(text: &str) {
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

fn press(keyboard: &Watcher, stream: &Stream, held: &[u16], key: u16) {
    keyboard
        .send(stream.window().unwrap(), Output::Keys(chord(held, key)))
        .unwrap();
}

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
    // 打った文字列（日本語と絵文字を含む）がそのまま届く。端末では打ったコマンドの出力を、エディターではコピーした
    // 文字列（ホストのクリップボードがあるとき）を確かめる。
    let marker = std::env::temp_dir().join(format!("nyaw-smoke-{}", std::process::id()));
    let _ = std::fs::remove_file(&marker);
    let host = host_clipboard().is_some();
    // エディターは前回の内容を後から読み込むことがあるので、今回打った文字列が末尾にあることを確かめる。
    let typed = format!("{TEXT} {}", std::process::id());
    for (app, _, stream) in &open {
        if app.id == "foot" || app.id == "xterm" {
            type_into(
                &keyboard,
                stream,
                &format!("echo {TEXT} > {}", marker.display()),
                &[ENTER],
            );
            let expected = format!("{TEXT}\n");
            wait(
                &format!("the command typed into {}", app.id),
                Duration::from_secs(10),
                || {
                    std::fs::read_to_string(&marker)
                        .ok()
                        .filter(|t| *t == expected)
                },
            );
            let _ = std::fs::remove_file(&marker);
        } else if EDITORS.contains(&app.id.as_str()) {
            // ブラウザーはアドレスバーに打つ。
            if app.id == "firefox" || app.id == "chromium" {
                type_into(&keyboard, stream, "", &[]);
                press(&keyboard, stream, &[CTRL], KEY_L);
            }
            type_into(&keyboard, stream, &typed, &[]);
            next_frame(stream, &format!("a frame of {} after typing", app.id));
            if host {
                press(&keyboard, stream, &[CTRL], KEY_A);
                press(&keyboard, stream, &[CTRL], KEY_C);
                let mut seen = String::new();
                let deadline = Instant::now() + Duration::from_secs(10);
                while !seen.ends_with(&typed) {
                    assert!(
                        Instant::now() < deadline,
                        "{}: copied {seen:?}, not ending with {typed:?}",
                        app.id
                    );
                    thread::sleep(Duration::from_millis(100));
                    seen = host_clipboard().unwrap_or_default();
                }
            }
        } else {
            type_into(&keyboard, stream, "123", &[]);
            next_frame(stream, &format!("a frame of {} after typing", app.id));
        }
    }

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

/// nyaw の中のアプリとホストの間で、両方向にコピーと貼り付けができる。Wayland のアプリ（foot、GNOME テキスト
/// エディター）と X11 のアプリ（xterm の X ディスプレイにつないだ xclip）で確かめる。
#[test]
#[ignore = "starts real apps"]
fn the_clipboard_is_shared_with_the_host() {
    if host_clipboard().is_none() {
        eprintln!("skip: no host display server");
        return;
    }
    let keyboard = desktop::os_keyboard();
    // 起動中のエディターは、もう一度起動しても新しいウィンドウを開かないことがあるので、先に終わらせる。
    for id in ["foot", "org.gnome.TextEditor", "xterm"] {
        kill(id);
    }
    wait("the old windows to close", Duration::from_secs(30), || {
        windows().is_empty().then_some(())
    });
    let mut known = windows();
    let mut start = |id: &str| {
        let app = desktop::installed_app(id).unwrap_or_else(|| panic!("{id} is installed"));
        let source = launch(&app, &known);
        known.push(source.clone());
        let stream = Stream::start(source).unwrap();
        next_frame(&stream, &format!("the first frame of {id}"));
        stream
    };
    let foot = start("foot");
    let editor = start("org.gnome.TextEditor");
    let xterm = start("xterm");
    let marker = std::env::temp_dir().join(format!("nyaw-clipboard-{}", std::process::id()));

    // ホストでコピーした文字列を、nyaw の中の端末に貼り付ける。
    let paste_into_foot = |expected: &str| {
        let _ = std::fs::remove_file(&marker);
        type_into(&keyboard, &foot, "echo '", &[]);
        press(&keyboard, &foot, &[CTRL, SHIFT], KEY_V);
        type_into(
            &keyboard,
            &foot,
            &format!("' > {}", marker.display()),
            &[ENTER],
        );
        let expected = format!("{expected}\n");
        wait("the pasted text", Duration::from_secs(10), || {
            std::fs::read_to_string(&marker)
                .ok()
                .filter(|t| *t == expected)
        });
    };
    set_host_clipboard("ホストから é😀");
    paste_into_foot("ホストから é😀");

    // nyaw の中のエディターでコピーした文字列が、ホストのクリップボードに入る。エディターは前回の内容を後から
    // 読み込むことがあるので、読み込みを待ってから全選択して置き換える。
    thread::sleep(Duration::from_secs(2));
    type_into(&keyboard, &editor, "", &[]);
    press(&keyboard, &editor, &[CTRL], KEY_A);
    type_into(&keyboard, &editor, "エディターから é😀", &[]);
    press(&keyboard, &editor, &[CTRL], KEY_A);
    press(&keyboard, &editor, &[CTRL], KEY_C);
    let mut seen = None;
    let deadline = Instant::now() + Duration::from_secs(10);
    while seen.as_deref() != Some("エディターから é😀") {
        assert!(Instant::now() < deadline, "the host has {seen:?}");
        thread::sleep(Duration::from_millis(100));
        seen = host_clipboard();
    }
    // nyaw の中のほかのアプリにも貼り付けられる。
    paste_into_foot("エディターから é😀");

    // X11 のアプリ（xwayland-satellite 経由）も、同じクリップボードを読み書きする。
    let pid = String::from_utf8(
        Command::new("pgrep")
            .args(["-n", "-x", "xterm"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let environ = std::fs::read(format!("/proc/{}/environ", pid.trim())).unwrap();
    let display = environ
        .split(|&b| b == 0)
        .find_map(|v| v.strip_prefix(b"DISPLAY="))
        .map(|d| String::from_utf8_lossy(d).into_owned())
        .expect("xterm runs on the X display of xwayland-satellite");
    let xclip = |args: &[&str]| {
        let mut c = Command::new("xclip");
        c.args(args)
            .args(["-selection", "clipboard"])
            .env("DISPLAY", &display)
            .env_remove("WAYLAND_DISPLAY");
        c
    };
    // Wayland では、キーボードのフォーカスがあるアプリだけがクリップボードを読み書きできる。xclip は xterm と同じ
    // X ディスプレイの X11 のアプリなので、xterm にフォーカスを移しておく。
    type_into(&keyboard, &xterm, "", &[]);
    set_host_clipboard("ホストから X11 へ");
    wait("the text pasted in X11", Duration::from_secs(10), || {
        let out = xclip(&["-o"]).output().ok()?;
        (out.stdout == "ホストから X11 へ".as_bytes()).then_some(())
    });
    let mut copy = xclip(&["-i"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    copy.stdin
        .take()
        .unwrap()
        .write_all("X11 から é😀".as_bytes())
        .unwrap();
    copy.wait().unwrap();
    wait("the X11 text on the host", Duration::from_secs(10), || {
        (host_clipboard()? == "X11 から é😀").then_some(())
    });
    paste_into_foot("X11 から é😀");

    let _ = std::fs::remove_file(&marker);
    for id in ["foot", "org.gnome.TextEditor", "xterm"] {
        kill(id);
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
