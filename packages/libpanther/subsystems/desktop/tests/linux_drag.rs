//! ミラーリングしながらのドラッグ＆ドロップの受け渡しを、本物の GTK のアプリ（`linux_drag/app.py`）で確認する。テストの名前は、
//! 受け渡しの組み合わせを表す。画面の無い X サーバーか sway が必要なので、`linux_drag.sh x11|sway` で実行する。
//!
//! - ディスプレイ: ホスト画面（X11 か sway の出力）のミラーリング。
//! - アプリ: 内蔵コンポジターで動くアプリのミラーリング。
//! - ゲーム: 受け手のプロセス（`drop_into` と `type_into` の宛先）。sway では Wayland と Xwayland の両方。
#![cfg(target_os = "linux")]

use std::{
    path::PathBuf,
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};

use desktop::{Source, SourceKind, Sources, Stream, Touch, TouchPhase};

const FILE: &str = "test-dropped.txt";

fn sway() -> bool {
    std::env::var_os("SWAYSOCK").is_some()
}

#[track_caller]
fn wait<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(value) = f() {
            return value;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(50));
    }
}

fn pause() {
    thread::sleep(Duration::from_millis(200));
}

fn dir() -> PathBuf {
    use std::{os::unix::fs::DirBuilderExt, sync::OnceLock};

    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        // 共有の `/tmp` で他のユーザーが作ったディレクトリーは使わない。
        for attempt in 0..100 {
            let dir = std::env::temp_dir()
                .join(format!("test-linux-drag-{}-{attempt}", std::process::id()));
            match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
                Ok(()) => {
                    std::fs::write(dir.join(FILE), "dropped").unwrap();
                    return dir;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => panic!("cannot create {}: {e}", dir.display()),
            }
        }
        panic!("cannot create a private drag test directory");
    })
    .clone()
}

struct App {
    child: Child,
    log: PathBuf,
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl App {
    fn read(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }

    /// ファイルのドロップを受け取るまで待つ。
    #[track_caller]
    fn dropped(&self) {
        wait("the dropped file", || {
            let log = self.read();
            log.lines()
                .any(|l| l.starts_with("got file://") && l.ends_with(FILE))
                .then_some(())
        });
    }
}

/// `backend`（`GDK_BACKEND`）で動く GTK のアプリ。`embedded` なら内蔵コンポジターで動かす。
fn app(role: &str, backend: &str, title: &str, (x, y): (i32, i32)) -> App {
    let dir = dir();
    let log = dir.join(format!("{title}.log"));
    let _ = std::fs::remove_file(&log);
    let path = match role {
        "source" => dir.join(FILE),
        _ => log.clone(),
    };
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/linux_drag/app.py");
    let mut command = Command::new("python3");
    command
        .args([script, role, title, &x.to_string(), &y.to_string()])
        .arg(path)
        // GTK の入力メソッドを使わない（XSETTINGS の無い環境では、GTK は動いていない ibus へつなごうとして、
        // キーを入力欄へ渡さない）。
        .env("GTK_IM_MODULE", "gtk-im-context-simple");
    if backend == "embedded" {
        command
            .env("WAYLAND_DISPLAY", desktop::embedded_display().unwrap())
            .env("GDK_BACKEND", "wayland")
            .env_remove("DISPLAY");
    } else {
        command.env("GDK_BACKEND", backend);
    }
    let app = App {
        child: command.spawn().unwrap(),
        log,
    };
    if role == "target" {
        wait("the target window", || {
            app.read().contains("ready").then_some(())
        });
    }
    app
}

/// 画面上の位置: （画面の番号, 画面の左上からのピクセル）。
type Place = (usize, (i32, i32));

/// ホスト画面の配置。sway は 800x600 の出力が左右に2つ、ほかは画面が1つ（番号は0と同じ画面）。
struct Desk {
    screens: [Stream; 2],
    size: (f32, f32),
}

/// 送り手のウィンドウの左上（左の画面）。大きさはどのアプリも 400x300。
const SOURCE: (i32, i32) = (40, 100);

impl Desk {
    fn new() -> Self {
        let sources = sources();
        let screens: Vec<&Source> = sources
            .iter()
            .filter(|s| s.kind == SourceKind::Screen)
            .collect();
        let screen = |i: usize| {
            let source = if sway() {
                let name = format!("HEADLESS-{}", i + 1);
                screens.iter().find(|s| s.name.contains(&name))
            } else {
                screens.first()
            };
            let stream = Stream::start((*source.expect("a screen")).clone()).unwrap();
            let frame = wait("the screen stream", || stream.poll()?.frame);
            (stream, (frame.width as f32, frame.height as f32))
        };
        let ((first, size), (second, _)) = (screen(0), screen(1));
        Self {
            screens: [first, second],
            // 画面の大きさは、映したピクセルの数から決める（倍率は1とする）。
            size,
        }
    }

    /// 左上が `at` のウィンドウの中央の、画面の中の位置（0〜1）。
    fn center(&self, (x, y): (i32, i32)) -> (f32, f32) {
        (
            (x + 200) as f32 / self.size.0,
            (y + 150) as f32 / self.size.1,
        )
    }

    /// `backend` の受け手を置く場所。タイトルは、sway の設定の規則（linux_drag.sh）と対応する。
    fn target(&self, backend: &str) -> (App, Place) {
        let (title, place) = match (sway(), backend) {
            (true, "wayland") => ("test-far", (1, (40, 100))),
            (true, _) => ("test-x11", (0, (390, 280))),
            (false, _) => ("test-x11", (0, (700, 100))),
        };
        (app("target", backend, title, place.1), place)
    }

    fn source(&self) -> App {
        self.source_of("source")
    }

    /// `role` の送り手（`source` はファイル、`link` はブラウザーのリンク）。
    fn source_of(&self, role: &str) -> App {
        let source = app(role, backends()[0], "test-source", SOURCE);
        thread::sleep(Duration::from_secs(1));
        source
    }
}

/// ゲームや移動先にする、ホストのアプリの GDK のバックエンド。
fn backends() -> &'static [&'static str] {
    if sway() {
        &["wayland", "x11"]
    } else {
        &["x11"]
    }
}

fn sources() -> Vec<Source> {
    let pending = Sources::refresh().unwrap();
    wait("sources", || pending.poll()).unwrap()
}

/// 内蔵コンポジターのウィンドウのミラーリング。
fn window(title: &str) -> Stream {
    let source = wait("the embedded window", || {
        sources()
            .into_iter()
            .find(|s| s.kind == SourceKind::Window && s.name == title)
    });
    let stream = Stream::start(source).unwrap();
    wait("the window stream", || stream.poll()?.frame);
    thread::sleep(Duration::from_secs(1));
    stream
}

fn touch(phase: TouchPhase, (x, y): (f32, f32)) -> Touch {
    Touch { id: 0, phase, x, y }
}

/// 押したまま少し動かして、アプリにドラッグを始めさせる。
fn start_drag(stream: &Stream, at: (f32, f32)) {
    // 前の操作とあわせて、ダブルクリックとみなされないように空ける。
    thread::sleep(Duration::from_millis(600));
    stream.touch(touch(TouchPhase::Down, at)).unwrap();
    let _ = stream
        .selection([at.0, at.1])
        .recv_timeout(Duration::from_secs(5));
    for step in 1..=6 {
        thread::sleep(Duration::from_millis(80));
        let moved = (at.0 + 0.015 * step as f32, at.1);
        stream.touch(touch(TouchPhase::Move, moved)).unwrap();
    }
    pause();
}

/// 押しているミラーリングから、別のミラーリングの `at` へ運んで離す。
fn carry(from: &Stream, onto: &Stream, at: (f32, f32)) {
    for point in [(at.0 - 0.02, at.1), at] {
        from.drag_to(touch(TouchPhase::Move, point), onto).unwrap();
        pause();
    }
    from.drag_to(touch(TouchPhase::Up, at), onto).unwrap();
}

#[test]
#[ignore = "needs sway (linux_drag.sh sway)"]
fn case1_app_on_screen_a_to_app_on_screen_b() {
    assert!(sway(), "needs two screens");
    let desk = Desk::new();
    let (target, (screen, at)) = desk.target("wayland");
    let _source = desk.source();
    start_drag(&desk.screens[0], desk.center(SOURCE));
    carry(&desk.screens[0], &desk.screens[screen], desk.center(at));
    target.dropped();
}

#[test]
#[ignore = "needs sway (linux_drag.sh sway)"]
fn case1_input_recovers_after_discarding_an_ordinary_press() {
    assert!(sway(), "needs sway");
    let desk = Desk::new();
    let from = &desk.screens[0];
    let (target, (screen, at)) = desk.target("wayland");
    let _source = desk.source();
    // 左の出力の空き領域を押す。ここではアプリがドラッグを始めない。
    let background = (0.95, 0.9);
    from.touch(touch(TouchPhase::Down, background)).unwrap();
    from.drop_into(touch(TouchPhase::Up, background), u32::MAX)
        .unwrap();

    // 保留が残ると、次の押下が送られず、このドラッグは届かない。
    start_drag(from, desk.center(SOURCE));
    carry(from, &desk.screens[screen], desk.center(at));
    target.dropped();
}

#[test]
#[ignore = "needs sway (linux_drag.sh sway)"]
fn case1_input_recovers_after_the_drag_source_disappears() {
    assert!(sway(), "needs sway");
    let desk = Desk::new();
    let from = &desk.screens[0];
    let (target, (screen, at)) = desk.target("wayland");
    let source = desk.source();
    let origin = desk.center(SOURCE);
    start_drag(from, origin);
    wait("the item", || from.dragging_item().then_some(()));
    drop(source);
    pause();
    from.drop_into(touch(TouchPhase::Up, origin), u32::MAX)
        .unwrap();

    let _source = desk.source();
    start_drag(from, origin);
    carry(from, &desk.screens[screen], desk.center(at));
    target.dropped();
}

#[test]
#[ignore = "needs a headless display (linux_drag.sh)"]
fn case2_apps_on_the_same_screen() {
    let desk = Desk::new();
    let at = if sway() { (390, 280) } else { (700, 100) };
    let target = app("target", backends()[0], "test-near", at);
    let _source = desk.source();
    start_drag(&desk.screens[0], desk.center(SOURCE));
    carry(&desk.screens[0], &desk.screens[0], desk.center(at));
    target.dropped();
}

#[test]
#[ignore = "needs a headless display (linux_drag.sh)"]
fn case3_app_to_app() {
    let _source = app("source", "embedded", "test-source", (0, 0));
    let target = app("target", "embedded", "test-inner", (0, 0));
    let (from, onto) = (window("test-source"), window("test-inner"));
    start_drag(&from, (0.5, 0.5));
    carry(&from, &onto, (0.5, 0.5));
    target.dropped();
}

#[test]
#[ignore = "needs a headless display (linux_drag.sh)"]
fn case4_app_to_screen() {
    let desk = Desk::new();
    let _source = app("source", "embedded", "test-source", (0, 0));
    let from = window("test-source");
    for backend in backends() {
        println!("onto a {backend} window");
        let (target, (screen, at)) = desk.target(backend);
        thread::sleep(Duration::from_secs(1));
        start_drag(&from, (0.5, 0.5));
        carry(&from, &desk.screens[screen], desk.center(at));
        target.dropped();
    }
}

#[test]
#[ignore = "needs a headless display (linux_drag.sh)"]
fn case5_screen_to_game() {
    let desk = Desk::new();
    let _source = desk.source();
    let from = &desk.screens[0];
    for backend in backends() {
        println!("into a {backend} game");
        let (game, _) = desk.target(backend);
        thread::sleep(Duration::from_secs(1));
        start_drag(from, desk.center(SOURCE));
        // 何も選んでいなくてもゲームへ送れるように、ファイルのドラッグと分かる。
        wait("the item", || from.dragging_item().then_some(()));
        let up = touch(TouchPhase::Up, desk.center(SOURCE));
        from.drop_into(up, game.child.id()).unwrap();
        game.dropped();
    }
}

#[test]
#[ignore = "needs a headless display (linux_drag.sh)"]
fn case6_app_to_game() {
    let desk = Desk::new();
    let _source = app("source", "embedded", "test-source", (0, 0));
    let from = window("test-source");
    for backend in backends() {
        println!("into a {backend} game");
        let (game, _) = desk.target(backend);
        thread::sleep(Duration::from_secs(1));
        start_drag(&from, (0.5, 0.5));
        wait("the item", || from.dragging_item().then_some(()));
        let up = touch(TouchPhase::Up, (0.5, 0.5));
        from.drop_into(up, game.child.id()).unwrap();
        game.dropped();
    }
}

#[test]
#[ignore = "needs a headless display (linux_drag.sh)"]
fn text_is_typed_into_a_game() {
    let desk = Desk::new();
    let screen = &desk.screens[0];
    // X11 を先にする。sway の画面の無い環境では、仮想キーボードで送った後の配列が残る。
    for backend in backends().iter().rev() {
        println!("into a {backend} game");
        let (game, _) = desk.target(backend);
        thread::sleep(Duration::from_secs(1));
        screen.type_into(game.child.id(), "ab語");
        wait("the pasted text", || {
            (pasted(&game).as_deref() == Some("ab語")).then_some(())
        });
    }
}

// ブラウザーのリンクのドラッグ（`app.py` の `link`）が、ゲームに文字として入力される。
// ゲームは X11 だけにする。同じ sway で2回目の Wayland のゲームへの入力は、キーマップが届かず失敗する。
const LINK: &str = "http://example.test/link";

#[track_caller]
fn typed_link(game: &App) {
    wait("the pasted link", || {
        (pasted(game).as_deref() == Some(LINK)).then_some(())
    });
}

/// ゲームの入力欄に貼り付けられた、最新の全文。
fn pasted(game: &App) -> Option<String> {
    game.read()
        .lines()
        .filter_map(|l| l.strip_prefix("text "))
        .next_back()
        .map(str::to_owned)
}

#[test]
#[ignore = "needs a headless display (linux_drag.sh)"]
fn a_link_from_the_screen_is_typed_into_a_game() {
    let desk = Desk::new();
    let _source = desk.source_of("link");
    let from = &desk.screens[0];
    let (game, _) = desk.target("x11");
    thread::sleep(Duration::from_secs(1));
    // ユーザーと同じく、先に一度押してウィンドウを選ぶ。GNOME の Xwayland は、フォーカスの無い X11 のウィンドウへの
    // 最初の押下を、フォーカスの移動だけに使い、アプリへ渡さない（起動したばかりのセッションで確認）。
    for phase in [TouchPhase::Down, TouchPhase::Up] {
        from.touch(touch(phase, desk.center(SOURCE))).unwrap();
    }
    start_drag(from, desk.center(SOURCE));
    wait("the item", || from.dragging_item().then_some(()));
    let up = touch(TouchPhase::Up, desk.center(SOURCE));
    from.drop_into(up, game.child.id()).unwrap();
    typed_link(&game);
}

#[test]
#[ignore = "needs a headless display (linux_drag.sh)"]
fn a_link_from_an_app_is_typed_into_a_game() {
    let desk = Desk::new();
    let _source = app("link", "embedded", "test-source", (0, 0));
    let from = window("test-source");
    let (game, _) = desk.target("x11");
    thread::sleep(Duration::from_secs(1));
    start_drag(&from, (0.5, 0.5));
    wait("the item", || from.dragging_item().then_some(()));
    let up = touch(TouchPhase::Up, (0.5, 0.5));
    from.drop_into(up, game.child.id()).unwrap();
    typed_link(&game);
}
