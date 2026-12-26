//! 実際のアプリを内蔵コンポジターで起動し、利用の流れどおりに使えることを確認するスモークテスト。
//! アプリが導入された Linux で `cargo test -p desktop --test embedded_apps -- --ignored --test-threads=1` を実行する。
//! 対象のアプリは `PANTHER_SMOKE_APPS`（`.desktop` のファイル名をカンマで区切る）で変えられる。導入されていないアプリは
//! スキップする。ホストの表示サーバーは不要だが、あれば（Xvfb、ヘッドレスの sway など）ホストとのクリップボード共有も
//! 確認する（`xclip` か `wl-clipboard` が必要）。端末に入力する文字列を確認するので、UTF-8 のロケール（`LANG=C.UTF-8` など）で
//! 実行する。
#![cfg(target_os = "linux")]

mod common;

use std::{
    collections::HashSet,
    io::Write,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use common::*;
use desktop::{InstalledApp, Status, Stream, Touch, TouchPhase};

/// 既定の対象。端末、GTK 4、GTK 3、Qt 6（電卓とエディター）、ブラウザー2つ、X11 専用の端末（`xwayland-satellite` を
/// 通す）、Vulkan で描画する Blender（DMA-BUF のバッファーで画面を渡す）。
const APPS: &str = "foot,org.gnome.Calculator,org.gnome.TextEditor,org.xfce.mousepad,org.kde.kcalc,featherpad,firefox,chromium,xterm,blender";

/// GPU で描画し、DMA-BUF で画面を渡すアプリ。
const GPU_APPS: [&str; 1] = ["blender"];

/// 入力する文字列。US 配列に無い文字（é）、日本語、絵文字（4バイト）を含む。
const TEXT: &str = "test é日本語😀";

/// 文字を入力する欄があり、全選択（Ctrl+A）とコピー（Ctrl+C）で打った文字列を取り出せるアプリ。
const EDITORS: [&str; 5] = [
    "org.gnome.TextEditor",
    "org.xfce.mousepad",
    "featherpad",
    "firefox",
    "chromium",
];

/// 導入されている対象のアプリ。
fn apps() -> Vec<InstalledApp> {
    std::env::var("PANTHER_SMOKE_APPS")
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

fn colors(rgba: &[u8]) -> usize {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .step_by(7)
        .map(|p| u32::from_le_bytes(*p))
        .collect::<HashSet<_>>()
        .len()
}

/// `stream` の次の画像を `PANTHER_SMOKE_SHOTS` のディレクトリーに残す（指定が無ければ何もしない）。失敗した時点の画面を
/// 確認するのに使う。
fn save_frame(stream: &Stream, name: &str) {
    let Some(dir) = std::env::var_os("PANTHER_SMOKE_SHOTS") else {
        return;
    };
    let frame = (0..100).find_map(|_| {
        thread::sleep(Duration::from_millis(20));
        stream.poll()?.frame
    });
    if let Some(frame) = frame
        && let desktop::Pixels::Rgba(rgba) = &frame.pixels
    {
        let path = std::path::Path::new(&dir).join(format!("{name}.png"));
        image::save_buffer(
            &path,
            rgba,
            frame.width,
            frame.height,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    }
}

fn tap(stream: &Stream, x: f32, y: f32) {
    for phase in [TouchPhase::Move, TouchPhase::Down, TouchPhase::Up] {
        stream.touch(Touch { id: 0, phase, x, y }).unwrap();
    }
}

/// 対象のアプリをすべて起動して同時に開いたまま、それぞれをミラーリングし、押下・スクロール・文字入力を行う。
/// 端末では入力したコマンドが実行されること（ファイルが作成されること）まで確認する。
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
        let (w, h, mut rgba) = next_frame(&stream, &format!("the first frame of {}", app.id));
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
        if GPU_APPS.contains(&app.id.as_str()) {
            // GPU で描画するアプリは、起動直後は何も描画していない（単色）ことがある。DMA-BUF のバッファーから、画面の内容が
            // 正しく読めること（色が増えること）を確認する。
            let started = Instant::now();
            while colors(&rgba) < 8 {
                assert!(
                    started.elapsed() < Duration::from_secs(60),
                    "{}: the window stays blank",
                    app.id
                );
                (_, _, rgba) = next_frame(&stream, &format!("a frame of {}", app.id));
            }
        }
        open.push((app, source, stream));
    }

    // すべてを開いたまま、順に操作する。操作すると再描画された画像が届く。
    for (app, _, stream) in &open {
        tap(stream, 0.5, 0.5);
        stream.scroll(0.5, 0.5, 0.0, -6.0).unwrap();
        next_frame(stream, &format!("a frame of {} after the pointer", app.id));
    }
    // 入力した文字列（日本語と絵文字を含む）がそのまま届く。端末ではコマンドの出力を、エディターではコピーした
    // 文字列（ホストのクリップボードがあるとき）を確認する。
    let marker = std::env::temp_dir().join(format!("test-smoke-{}", std::process::id()));
    let _ = std::fs::remove_file(&marker);
    let host = host_clipboard().is_some();
    // エディターは前回の内容を後から読み込むことがあるので、今回入力した文字列が末尾にあることを確認する。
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
                    if Instant::now() >= deadline {
                        save_frame(stream, &format!("{}-copy", app.id));
                    }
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

    // ほかのウィンドウを操作している間も、それぞれのミラーリングは続く。
    for (app, _, stream) in &open {
        tap(stream, 0.3, 0.3);
        next_frame(stream, &format!("a frame of {} at the end", app.id));
    }
    for (app, _, _) in &open {
        kill(&app.id);
    }
}

/// アプリを短時間に大量に起動し、すべてをミラーリングしてから強制終了する。コンポジターが止まらず、その後も起動できること。
#[test]
#[ignore = "starts real apps"]
fn many_launches_and_kills_do_not_break_the_compositor() {
    let count: usize = std::env::var("PANTHER_SMOKE_COUNT")
        .ok()
        .and_then(|c| c.parse().ok())
        .unwrap_or(30);
    let foot = desktop::installed_app("foot").expect("foot is installed");
    let before = windows().len();
    for _ in 0..count {
        desktop::launch(&foot.id).unwrap();
    }
    let all = wait("all the windows", Duration::from_secs(120), || {
        let list: Vec<_> = windows()
            .into_iter()
            .filter(|s| s.owned_by(&foot))
            .collect();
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
    // ミラーリング中に強制終了する（アプリが異常終了した場合と同じ）。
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
    // その後も起動してミラーリングできる。
    let source = launch(&foot, &[]);
    let stream = Stream::start(source).unwrap();
    next_frame(&stream, "a frame after the kills");
    kill("foot");
}

/// 起動中のブラウザーをもう一度起動すると、デスクトップと同じく、起動中のブラウザーが新しいウィンドウを開く。
/// そのウィンドウも内蔵コンポジターの中に出て、どちらのウィンドウもミラーリングできる。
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
        let both: Vec<_> = windows().into_iter().filter(|s| s.owned_by(&app)).collect();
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
            (!windows().iter().any(|s| s.owned_by(&app))).then_some(())
        });
    }
}

/// クリップボードを確認する端末とエディター（導入されているもの）。端末は入力したコマンドの出力で貼り付けた文字列を
/// 確認し、エディターは入力した文字列をコピーする。
const TERMINALS: [&str; 2] = ["foot", "org.kde.konsole"];
const CLIPBOARD_EDITORS: [&str; 2] = ["org.gnome.TextEditor", "org.kde.kate"];

/// 内蔵コンポジターの端末とエディターを開く。起動中のものは、もう一度起動しても新しいウィンドウを開かないことがあるので、
/// 先に終了させる。
fn open_clipboard_apps(keyboard: &os::keyboard::Watcher) -> (String, Stream, String, Stream) {
    let pick = |ids: &[&str]| {
        ids.iter()
            .find(|id| desktop::installed_app(id).is_some())
            .unwrap_or_else(|| panic!("one of {ids:?} is installed"))
            .to_string()
    };
    let (terminal, editor) = (pick(&TERMINALS), pick(&CLIPBOARD_EDITORS));
    for id in [&terminal, &editor] {
        kill(id);
    }
    wait("the old windows to close", Duration::from_secs(30), || {
        windows().is_empty().then_some(())
    });
    let mut known = windows();
    let mut start = |id: &str| {
        let app = desktop::installed_app(id).unwrap();
        let source = launch(&app, &known);
        known.push(source.clone());
        let stream = Stream::start(source).unwrap();
        next_frame(&stream, &format!("the first frame of {id}"));
        stream
    };
    let terminal_stream = start(&terminal);
    let editor_stream = start(&editor);
    // Kate は起動するとウェルカム画面を出すので、新しい文書を開く。エディターは前回の内容を後から読み込むことが
    // あるので、読み込みを待つ。
    thread::sleep(Duration::from_secs(2));
    if editor == "org.kde.kate" {
        type_into(keyboard, &editor_stream, "", &[]);
        press(keyboard, &editor_stream, &[CTRL], 49);
        thread::sleep(Duration::from_secs(1));
    }
    (terminal, terminal_stream, editor, editor_stream)
}

/// エディターで `text` に置き換えてコピーする。
fn copy_in_editor(keyboard: &os::keyboard::Watcher, editor: &Stream, text: &str) {
    type_into(keyboard, editor, "", &[]);
    press(keyboard, editor, &[CTRL], KEY_A);
    type_into(keyboard, editor, text, &[]);
    press(keyboard, editor, &[CTRL], KEY_A);
    press(keyboard, editor, &[CTRL], KEY_C);
    // キーは OS キーボードのスレッドを通して後から届く。届く前に別のアプリへフォーカスを移すと、キーもそちらへ届く。
    thread::sleep(Duration::from_secs(1));
}

/// 端末に貼り付けた文字列を、コマンドの出力で確認する。
fn paste_into_terminal(keyboard: &os::keyboard::Watcher, terminal: &Stream, expected: &str) {
    let marker = std::env::temp_dir().join(format!("test-clipboard-{}", std::process::id()));
    let _ = std::fs::remove_file(&marker);
    type_into(keyboard, terminal, "echo '", &[]);
    press(keyboard, terminal, &[CTRL, SHIFT], KEY_V);
    // 端末はクリップボードを非同期に読む（ホストの文字列は別のスレッドで読んで渡す）。読み終える前に続きを打つと、
    // 貼り付けた文字列が後ろに入る（Konsole）。
    thread::sleep(Duration::from_millis(700));
    type_into(
        keyboard,
        terminal,
        &format!("' > {}", marker.display()),
        &[ENTER],
    );
    let expected = format!("{expected}\n");
    let deadline = Instant::now() + Duration::from_secs(10);
    while std::fs::read_to_string(&marker).ok().as_deref() != Some(expected.as_str()) {
        if Instant::now() > deadline {
            save_frame(terminal, "terminal");
            panic!(
                "the pasted text: {:?}",
                std::fs::read_to_string(&marker).ok()
            );
        }
        thread::sleep(Duration::from_millis(50));
    }
    let _ = std::fs::remove_file(&marker);
}

/// 内蔵コンポジターのアプリとホストの間で、両方向にコピーと貼り付けができる。Wayland のアプリ（端末とエディター）と、
/// 導入されていれば X11 のアプリ（`xterm` の X ディスプレイにつないだ `xclip`）で確認する。
#[test]
#[ignore = "starts real apps"]
fn the_clipboard_is_shared_with_the_host() {
    if host_clipboard().is_none() {
        eprintln!("skip: no host display server");
        return;
    }
    let keyboard = desktop::os_keyboard();
    let (terminal_id, terminal, editor_id, editor) = open_clipboard_apps(&keyboard);

    // ホストでコピーした文字列を、内蔵コンポジターの端末に貼り付ける。
    set_host_clipboard("ホストから é😀");
    paste_into_terminal(&keyboard, &terminal, "ホストから é😀");

    // 内蔵コンポジターのエディターでコピーした文字列が、ホストのクリップボードに入る。
    copy_in_editor(&keyboard, &editor, "エディターから é😀");
    let mut seen = None;
    let deadline = Instant::now() + Duration::from_secs(10);
    while seen.as_deref() != Some("エディターから é😀") {
        assert!(Instant::now() < deadline, "the host has {seen:?}");
        thread::sleep(Duration::from_millis(100));
        seen = host_clipboard();
    }
    // 内蔵コンポジターのほかのアプリにも貼り付けられる。
    paste_into_terminal(&keyboard, &terminal, "エディターから é😀");

    // X11 のアプリ（xwayland-satellite 経由）も、同じクリップボードを読み書きする。
    let xclip_installed = Command::new("xclip")
        .arg("-version")
        .stderr(Stdio::null())
        .status()
        .is_ok();
    if xclip_installed && let Some(app) = desktop::installed_app("xterm") {
        let xterm = Stream::start(launch(&app, &windows())).unwrap();
        next_frame(&xterm, "the first frame of xterm");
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
        // Wayland では、キーボードのフォーカスがあるアプリだけがクリップボードを読み書きできる。xclip は xterm と
        // 同じ X ディスプレイの X11 のアプリなので、xterm にフォーカスを移しておく。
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
        paste_into_terminal(&keyboard, &terminal, "X11 から é😀");
        kill("xterm");
    } else {
        eprintln!("skip the X11 app: xclip or xterm is not installed");
    }
    for id in [terminal_id, editor_id] {
        kill(&id);
    }
}

/// ホストの表示サーバーが無いときも、内蔵コンポジターのアプリどうしでコピーと貼り付けができる（ホストへは置かず、
/// コンポジターの中で受け渡す）。`WAYLAND_DISPLAY` と `DISPLAY` を外して実行する。
#[test]
#[ignore = "starts real apps"]
fn the_clipboard_works_inside_the_compositor_without_a_host() {
    if host_clipboard().is_some() {
        eprintln!("skip: run without WAYLAND_DISPLAY and DISPLAY");
        return;
    }
    let keyboard = desktop::os_keyboard();
    let (terminal_id, terminal, editor_id, editor) = open_clipboard_apps(&keyboard);
    copy_in_editor(&keyboard, &editor, "test の中で é😀");
    paste_into_terminal(&keyboard, &terminal, "test の中で é😀");
    for id in [terminal_id, editor_id] {
        kill(&id);
    }
}
