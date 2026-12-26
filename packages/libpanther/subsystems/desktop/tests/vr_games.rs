//! VR のゲームへの転送を、ゲームを模した受け手（`linux_drag/vrchat.py`、`linux_drag/resonite.py`）で確認する。
//! 送り手は内蔵コンポジターのアプリなので、ホスト画面のミラーリングは不要で、どのデスクトップでも同じケースを
//! 実行できる。`vr_games.sh x11|sway|hyprland` でデスクトップを画面の無いモードで起動して、`vr_games.sh session` で
//! 実行中のデスクトップ（GNOME、KDE Plasma など）の中で実行する。
//!
//! - VRChat: Unity の uGUI の Input Field を選んだ状態で、文字列を貼り付けで受け取る。キーは毎フレームの状態で読む。
//! - Resonite: ウィンドウに落としたファイルを取り込む（Proton では XDND がファイルのドロップになる）。
//! - VR のキーボード: フォーカスのあるデスクトップのアプリへ、確認画面を出さずに打つ。
//!
//! ゲームは Proton で動く Xwayland のウィンドウ（`x11`）と、Wayland のウィンドウ（`wayland`）の両方を試す。
//! `PANTHER_GAME_BACKENDS`（`x11,wayland` など）で絞れる。
#![cfg(target_os = "linux")]

use std::{
    path::PathBuf,
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};

use desktop::{SourceKind, Sources, Stream, Touch, TouchPhase};

/// 落とすファイルの内容。
const CONTENT: &str = "test dropped this file";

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

/// テストごとの、自分だけが入れるディレクトリー（共有の `/tmp` でのすり替えを防ぐ）。
fn dir(name: &str) -> PathBuf {
    use std::os::unix::fs::DirBuilderExt;

    for attempt in 0..100 {
        let dir = std::env::temp_dir().join(format!(
            "test-vr-games-{name}-{}-{attempt}",
            std::process::id()
        ));
        match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => return dir,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => panic!("cannot create {}: {e}", dir.display()),
        }
    }
    panic!("cannot create a private test directory");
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

    fn pid(&self) -> u32 {
        self.child.id()
    }
}

fn script(name: &str) -> String {
    format!("{}/tests/linux_drag/{name}", env!("CARGO_MANIFEST_DIR"))
}

/// ゲームを模した受け手を、`backend`（GDK_BACKEND）で起動し、表示されるまで待つ。
fn game(name: &str, backend: &str, dir: &std::path::Path) -> App {
    let log = dir.join(format!("{name}-{backend}.log"));
    let game = App {
        child: Command::new("python3")
            .arg(script(name))
            .arg(format!("test-{name}"))
            .arg(&log)
            .env("GDK_BACKEND", backend)
            .spawn()
            .unwrap(),
        log,
    };
    wait("the game window", || {
        game.read().contains("ready").then_some(())
    });
    // 表示された直後は、コンポジターがまだウィンドウを一覧に載せていないことがある。
    thread::sleep(Duration::from_secs(1));
    game
}

/// 内蔵コンポジターで動く送り手（`app.py` の `role`）。`path` は送るファイルか、送る内容を書く先。
fn sender(role: &str, title: &str, path: &std::path::Path) -> (App, Stream) {
    let app = App {
        child: Command::new("python3")
            .args([&script("app.py"), role, title, "0", "0"])
            .arg(path)
            .env("WAYLAND_DISPLAY", desktop::embedded_display().unwrap())
            .env("GDK_BACKEND", "wayland")
            .env_remove("DISPLAY")
            .spawn()
            .unwrap(),
        log: path.to_owned(),
    };
    let source = wait("the embedded window", || {
        let pending = Sources::refresh().unwrap();
        wait("sources", || pending.poll())
            .unwrap()
            .into_iter()
            .find(|s| s.kind == SourceKind::Window && s.name == title)
    });
    let stream = Stream::start(source).unwrap();
    wait("the window stream", || stream.poll()?.frame);
    thread::sleep(Duration::from_secs(1));
    (app, stream)
}

fn backends() -> Vec<String> {
    std::env::var("PANTHER_GAME_BACKENDS")
        .unwrap_or_else(|_| "x11,wayland".into())
        .split(',')
        .map(str::to_owned)
        .collect()
}

fn touch(phase: TouchPhase, (x, y): (f32, f32)) -> Touch {
    Touch { id: 0, phase, x, y }
}

/// 送り手の中央を押したまま少し動かしてドラッグを始めさせ、ゲームのウィンドウへ落とす。
fn drag_into(from: &Stream, game: &App) {
    let at = (0.5, 0.5);
    thread::sleep(Duration::from_millis(600));
    from.touch(touch(TouchPhase::Down, at)).unwrap();
    for step in 1..=6 {
        thread::sleep(Duration::from_millis(80));
        let moved = (at.0 + 0.015 * step as f32, at.1);
        from.touch(touch(TouchPhase::Move, moved)).unwrap();
    }
    wait("the dragged item", || from.dragging_item().then_some(()));
    from.drop_into(touch(TouchPhase::Up, at), game.pid())
        .unwrap();
}

fn sha256(path: &std::path::Path) -> String {
    let out = Command::new("sha256sum").arg(path).output().unwrap();
    String::from_utf8(out.stdout).unwrap()[..64].to_owned()
}

/// 1つの受け手の種類で確認し、失敗をまとめて報告する（どの種類で失敗したかを残す）。
fn each_backend(case: impl Fn(&str)) {
    let failed: Vec<String> = backends()
        .into_iter()
        .filter(|backend| {
            println!("== {backend} game");
            let ok =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| case(backend))).is_ok();
            !ok
        })
        .collect();
    assert!(failed.is_empty(), "failed for the {failed:?} game windows");
}

#[test]
#[ignore = "needs a desktop session (vr_games.sh)"]
fn vrchat_input_field_receives_the_text() {
    // 配列に無い文字（日本語、絵文字）、記号、URL を含める。
    const TEXT: &str = "こんにちは VRChat! ab語😀 https://example.test/?q=1&r=2";
    let dir = dir("vrchat");
    let (_app, stream) = sender("source", "test-sender", &dir.join("unused.txt"));
    each_backend(|backend| {
        let game = game("vrchat.py", backend, &dir);
        stream.type_into(game.pid(), TEXT);
        wait("the text in the input field", || {
            game.read()
                .lines()
                .filter_map(|l| l.strip_prefix("text "))
                .next_back()
                .filter(|text| *text == TEXT)
                .map(drop)
        });
    });
}

#[test]
#[ignore = "needs a desktop session (vr_games.sh)"]
fn the_vr_keyboard_types_into_the_focused_app() {
    // 大文字（Shift の段）、記号、配列に無い文字（日本語、絵文字）を含める。
    const TEXT: &str = "Hi test! 42 語😀 ok";
    let dir = dir("keyboard");
    let keyboard = desktop::os_keyboard();
    each_backend(|backend| {
        let log = dir.join(format!("target-{backend}.log"));
        let _ = std::fs::remove_file(&log);
        let mut command = Command::new("python3");
        command
            .args([&script("app.py"), "target", "test-keyboard", "0", "0"])
            .arg(&log)
            .env("GDK_BACKEND", backend)
            // GTK の入力メソッドを使わない（XSETTINGS の無い環境では、GTK は動いていない ibus へつなごうとして、
            // キーを入力欄へ渡さない）。ゲームは入力メソッドを通さずにキーを読む。
            .env("GTK_IM_MODULE", "gtk-im-context-simple");
        // ウィンドウマネージャーの無い X11 では、ユーザーがフォーカスを移す手段が無いので、アプリが自分で移す。
        if wm::backend().is_none() {
            command.env("PANTHER_FOCUS_SELF", "1");
        }
        let app = App {
            child: command.spawn().unwrap(),
            log,
        };
        wait("the app window", || {
            app.read().contains("ready").then_some(())
        });
        thread::sleep(Duration::from_secs(1));
        // ユーザーがアプリを選ぶのと同じく、コンポジターにフォーカスを移させる。
        if wm::backend().is_some() {
            assert!(
                wm::focus(app.pid(), Duration::from_secs(2)),
                "cannot focus the test app"
            );
        }
        // 確認画面が出る環境では、答えが無いので送れない。
        let target = wait("the focused app", || {
            Some(keyboard.settings().foreground).filter(|&f| f != 0)
        });
        keyboard
            .send(target, os::keyboard::Output::Text(TEXT.into()))
            .unwrap();
        wait("the typed text", || {
            app.read()
                .lines()
                .any(|l| l == format!("text {TEXT}"))
                .then_some(())
        });
    });
}

#[test]
#[ignore = "needs a desktop session (vr_games.sh)"]
fn resonite_imports_a_dropped_file() {
    let dir = dir("resonite-file");
    let file = dir.join("test-dropped.txt");
    std::fs::write(&file, CONTENT).unwrap();
    let expected = format!(
        "import test-dropped.txt {} {}",
        CONTENT.len(),
        sha256(&file)
    );
    let (_app, stream) = sender("source", "test-file", &file);
    each_backend(|backend| {
        let game = game("resonite.py", backend, &dir);
        drag_into(&stream, &game);
        wait("the imported file", || {
            game.read().contains(&expected).then_some(())
        });
    });
}

#[test]
#[ignore = "needs a desktop session (vr_games.sh)"]
fn resonite_imports_a_dropped_image() {
    // ブラウザーの画像のように、ファイルの無い内容だけのドラッグ。`desktop` がファイルに書き出してから渡す。
    let dir = dir("resonite-image");
    let png = dir.join("offered.png");
    let (_app, stream) = sender("image", "test-image", &png);
    wait("the offered image", || png.exists().then_some(()));
    let digest = sha256(&png);
    each_backend(|backend| {
        let game = game("resonite.py", backend, &dir);
        drag_into(&stream, &game);
        wait("the imported image", || {
            game.read()
                .lines()
                .any(|l| l.starts_with("import ") && l.ends_with(&digest))
                .then_some(())
        });
    });
}
