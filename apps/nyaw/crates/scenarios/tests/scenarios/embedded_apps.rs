//! Linux: launching an installed app from the dashboard's launcher starts it in nyaw's own Wayland compositor, and
//! its window is streamed to a panel that takes the pointer and the keyboard. Runs the real wrist and dashboard on
//! the novr emulator with a real app (foot), so it is run explicitly on a Linux machine where foot is installed:
//! `cargo test -p scenarios --test scenarios -- --ignored embedded_apps::`.
#![cfg(target_os = "linux")]

use std::time::{Duration, Instant};

use gpui::TestAppContext;
use kernel::desktop::{self, Source, SourceKind, Sources};
use kernel::subsystems::os::keyboard::{Output, chord};
use testkit::{Button, Driver, NoVrKit};
use wrist::Wrist;

fn settle(kit: &mut NoVrKit<Wrist>) {
    for _ in 0..12 {
        kit.step();
    }
}

/// Advances the test clock (the launcher polls on GPUI timers) and real time (the app and the compositor run on
/// their own threads) until `done` holds.
fn wait_for(
    kit: &mut NoVrKit<Wrist>,
    what: &str,
    mut done: impl FnMut(&mut NoVrKit<Wrist>) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done(kit) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        kit.advance(Duration::from_millis(100));
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn click(kit: &mut NoVrKit<Wrist>, selector: &'static str) {
    let panel = kit
        .find(selector)
        .unwrap_or_else(|| panic!("{selector:?} is not shown"));
    kit.select_panel(panel).click(selector);
    settle(kit);
}

fn foot_windows() -> Vec<Source> {
    let pending = Sources::refresh().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(result) = pending.poll() {
            return result
                .unwrap_or_default()
                .into_iter()
                .filter(|s| s.kind == SourceKind::Window && s.app.as_deref() == Some("foot"))
                .collect();
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[gpui::test]
#[ignore = "starts a real app; run explicitly on Linux with foot installed"]
fn an_app_launched_from_the_launcher_is_streamed_and_operated(cx: &mut TestAppContext) {
    assert!(
        desktop::installed_app("foot").is_some(),
        "foot is installed"
    );
    let mut kit = scenarios::novr(cx, |_, cx| {
        Wrist::new(
            0,
            |f, o| testing::spec(f, o),
            |f, o| settings::spec(f, o),
            cx,
        )
    });
    kit.step().step();
    // The left hand's X button twice opens the dashboard.
    for held in [true, false, true, false] {
        kit.kernel.subsystems.backend.set_button(Button::X, held);
        kit.kernel.tick();
    }
    settle(&mut kit);
    assert!(kit.read(|w| w.dashboard).is_some(), "the dashboard opened");

    // The launcher lists the installed apps; searching narrows them to foot.
    // The bar's buttons slide in over real time, so press again until the launcher opens.
    wait_for(&mut kit, "the launcher", |kit| {
        let open = kit.find("dashboard-search").is_some();
        if !open {
            click(kit, "dashboard-launcher");
        }
        open
    });
    click(&mut kit, "dashboard-search");
    kit.type_keys("f o o t");
    wait_for(&mut kit, "foot in the launcher", |kit| {
        kit.find("dashboard-app-0").is_some()
    });
    let before = foot_windows().len();
    click(&mut kit, "dashboard-app-0");

    // The app starts in the embedded compositor; once its window shows up, a panel streams it.
    wait_for(&mut kit, "the window to be streamed", |kit| {
        (0..kit.panel_count()).any(|p| kit.kernel.desktop_streaming(p))
    });
    let panel = (0..kit.panel_count())
        .find(|&p| kit.kernel.desktop_streaming(p))
        .unwrap();
    let windows = foot_windows();
    assert_eq!(windows.len(), before + 1, "one new window");
    let resolution = kit.kernel.panel(panel).resolution;
    assert!(resolution.0 > 0 && resolution.1 > 0);

    // Clicking the panel reaches the app: it takes the keyboard focus, so the OS keyboard sends to its window.
    let keyboard = desktop::os_keyboard();
    let center = kit.kernel.panel(panel).pixel_to_world(kernel::Vec2::new(
        resolution.0 as f32 / 2.0,
        resolution.1 as f32 / 2.0,
    ));
    let on_screen = kit.kernel.subsystems.backend.project(center);
    assert!(on_screen.is_some(), "the panel is in view");
    kit.move_mouse(on_screen)
        .press(Button::Trigger)
        .release(Button::Trigger);
    settle(&mut kit);
    let deadline = Instant::now() + Duration::from_secs(10);
    let window = loop {
        let foreground = keyboard.settings().foreground;
        if foreground != 0 && foreground >> 32 != 0 {
            break foreground;
        }
        assert!(Instant::now() < deadline, "the window never took the focus");
        kit.advance(Duration::from_millis(50));
    };

    // Typing a command into the terminal runs it.
    let marker = std::env::temp_dir().join(format!("nyaw-scenario-{}", std::process::id()));
    let _ = std::fs::remove_file(&marker);
    keyboard
        .send(
            window,
            Output::Text(format!("echo ok > {}", marker.display())),
        )
        .unwrap();
    keyboard.send(window, Output::Keys(chord(&[], 28))).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while std::fs::read_to_string(&marker).ok().as_deref() != Some("ok\n") {
        assert!(Instant::now() < deadline, "the typed command did not run");
        kit.advance(Duration::from_millis(50));
    }
    let _ = std::fs::remove_file(&marker);

    // Typing `exit` closes the window, and the panel stops streaming it.
    keyboard.send(window, Output::Text("exit".into())).unwrap();
    keyboard.send(window, Output::Keys(chord(&[], 28))).unwrap();
    wait_for(&mut kit, "the stream to end", |kit| {
        !kit.kernel.desktop_streaming(panel)
    });
    assert_eq!(foot_windows().len(), before);
}

fn kate_windows() -> Vec<Source> {
    desktop::embedded_windows()
        .into_iter()
        .filter(|s| s.app.as_deref() == Some("org.kde.kate"))
        .collect()
}

/// The size of Kate's window `id`, read from a stream of its own.
fn window_size(id: u64) -> (u32, u32) {
    let Some(stream) = kate_windows()
        .into_iter()
        .filter_map(|s| desktop::Stream::start(s).ok())
        .find(|s| s.window() == Some(id))
    else {
        return (0, 0);
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Some(frame) = stream.poll().and_then(|u| u.frame) {
            return (frame.width, frame.height);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    (0, 0)
}

/// A selector built at run time (the kit takes `&'static str`).
fn selector(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

/// The panel streaming a window, other than `except`.
fn streaming(kit: &NoVrKit<Wrist>, except: &[usize]) -> Option<usize> {
    (0..kit.panel_count()).find(|p| !except.contains(p) && kit.kernel.desktop_streaming(*p))
}

/// Linux: the windows of an app launched from the launcher are managed like a desktop's: the bar shows the app as
/// soon as it is launched, a text field brings up the keyboard, a new window opens a new panel, resizing the panel
/// resizes the window, and the close button closes the window and then its panel. Uses Kate (a Qt app); run
/// explicitly on Linux with Kate installed and not already running:
/// `cargo test -p scenarios --test scenarios -- --ignored embedded_apps::windows`.
#[gpui::test]
#[ignore = "starts a real app; run explicitly on Linux with Kate installed"]
fn windows_of_a_launched_app_are_managed_like_a_desktop(cx: &mut TestAppContext) {
    assert!(
        desktop::installed_app("org.kde.kate").is_some(),
        "Kate is installed"
    );
    let mut kit = scenarios::novr(cx, |_, cx| {
        Wrist::new(
            0,
            |f, o| testing::spec(f, o),
            |f, o| settings::spec(f, o),
            cx,
        )
    });
    kit.step().step();
    for held in [true, false, true, false] {
        kit.kernel.subsystems.backend.set_button(Button::X, held);
        kit.kernel.tick();
    }
    settle(&mut kit);
    wait_for(&mut kit, "the launcher", |kit| {
        let open = kit.find("dashboard-search").is_some();
        if !open {
            click(kit, "dashboard-launcher");
        }
        open
    });
    click(&mut kit, "dashboard-search");
    kit.type_keys("k a t e");
    wait_for(&mut kit, "Kate in the launcher", |kit| {
        kit.find("dashboard-app-0").is_some()
    });
    assert!(kate_windows().is_empty(), "Kate is not running yet");
    click(&mut kit, "dashboard-app-0");

    // The bar shows the app as soon as it is launched, before its window appears.
    let first = kit
        .find("mirror-waiting")
        .expect("the panel waits for the window");
    assert!(
        kit.find(selector(format!("dashboard-stream-{first}")))
            .is_some(),
        "the bar shows the launched app"
    );
    wait_for(&mut kit, "the window to be streamed", |kit| {
        kit.kernel.desktop_streaming(first)
    });

    // A new document (Ctrl+N) focuses the editor's text field, which brings up the keyboard for the panel. Kate starts
    // on its welcome screen, which has no text field. Clicking the panel gives the window the keyboard focus.
    let resolution = kit.kernel.panel(first).resolution;
    let center = kit.kernel.panel(first).pixel_to_world(kernel::Vec2::new(
        resolution.0 as f32 / 2.0,
        resolution.1 as f32 / 2.0,
    ));
    let on_screen = kit.kernel.subsystems.backend.project(center);
    kit.move_mouse(on_screen)
        .press(Button::Trigger)
        .release(Button::Trigger);
    settle(&mut kit);
    assert!(!kit.app(|cx| ui::keyboard::keyboard_visible(first, cx)));
    let keyboard = desktop::os_keyboard();
    let window = kit.kernel.mirrored_window(first).expect("a window");
    wait_for(&mut kit, "the window to take the keyboard", |_| {
        keyboard.settings().foreground == window
    });
    keyboard
        .send(window, Output::Keys(chord(&[29], 49)))
        .unwrap();
    wait_for(&mut kit, "the keyboard for the text field", |kit| {
        kit.app(|cx| ui::keyboard::keyboard_visible(first, cx))
    });

    // A new window (File > New Window) opens in a new panel, docked in front.
    keyboard
        .send(window, Output::Keys(chord(&[29, 42], 49)))
        .unwrap();
    wait_for(&mut kit, "a panel for the new window", |kit| {
        streaming(kit, &[first]).is_some()
    });
    let second = streaming(&kit, &[first]).unwrap();
    assert_eq!(kate_windows().len(), 2);
    assert!(
        kit.find(selector(format!("dashboard-stream-{second}")))
            .is_some(),
        "the bar shows the new window"
    );

    // Resizing the panel (the corner handle changes its resolution) resizes the window.
    kit.kernel
        .apply(second, kernel::PanelCommand::Resize(1000, 600));
    let resized = kit.kernel.mirrored_window(second).expect("a window");
    wait_for(&mut kit, "the window to be resized", |kit| {
        kit.kernel.panel(second).resolution == (1000, 600) && window_size(resized) == (1000, 600)
    });

    // The close button closes the window, and its panel closes with it.
    kit.app(|cx| ui::command(second, kernel::PanelCommand::CloseSource, cx));
    wait_for(
        &mut kit,
        "the second window and its panel to close",
        |kit| kit.kernel.panel(second).closed && kate_windows().len() == 1,
    );
    assert!(!kit.kernel.panel(first).closed);
    kit.app(|cx| ui::command(first, kernel::PanelCommand::CloseSource, cx));
    wait_for(&mut kit, "Kate to close", |kit| {
        kit.kernel.panel(first).closed && kate_windows().is_empty()
    });
}

/// The ids of the apps nyaw would have to close before quitting.
fn embedded_ids() -> Vec<String> {
    let mut ids: Vec<String> = desktop::embedded_apps().into_iter().map(|a| a.id).collect();
    ids.sort();
    ids
}

/// Writes the emulator screen to `$NYAW_SHOT_DIR/<name>.ppm` (for looking at the dialog), when the variable is set.
#[allow(clippy::disallowed_methods)] // a test writing its own picture
fn shot(kit: &mut NoVrKit<Wrist>, name: &str) {
    let Some(dir) = std::env::var_os("NYAW_SHOT_DIR") else {
        return;
    };
    settle(kit);
    let frame = kit.screenshot();
    let mut ppm = format!(
        "P6 {} {} 255
",
        frame.width, frame.height
    )
    .into_bytes();
    for pixel in frame.rgba.as_chunks::<4>().0 {
        ppm.extend_from_slice(&pixel[..3]);
    }
    std::fs::write(std::path::Path::new(&dir).join(format!("{name}.ppm")), ppm).unwrap();
}

/// Opens the quit dialog from the dashboard's menu.
fn open_quit_dialog(kit: &mut NoVrKit<Wrist>) {
    wait_for(kit, "the dashboard menu", |kit| {
        let open = kit.find("menu-quit").is_some();
        if !open {
            click(kit, "dashboard-menu");
        }
        open
    });
    click(kit, "menu-quit");
    wait_for(kit, "the quit dialog", |kit| {
        kit.find("quit-cancel").is_some()
    });
}

/// Linux: quitting lists the apps running in nyaw, closes them one at a time, keeps the ones that do not close
/// (here because of unsaved text), and force quits those only after a second press. Run explicitly on Linux with Mousepad, FeatherPad,
/// foot and xterm (through xwayland-satellite) installed:
/// `cargo test -p scenarios --test scenarios -- --ignored embedded_apps::quitting`.
#[gpui::test]
#[ignore = "starts real apps; run explicitly on Linux"]
fn quitting_closes_the_apps_one_at_a_time(cx: &mut TestAppContext) {
    // The editors keep their unsaved text in the window; the others close when asked.
    let editors = ["org.xfce.mousepad", "featherpad"];
    let others = ["foot", "xterm"];
    let mut kit = scenarios::novr(cx, |_, cx| {
        Wrist::new(
            0,
            |f, o| testing::spec(f, o),
            |f, o| settings::spec(f, o),
            cx,
        )
    });
    kit.step().step();
    for held in [true, false, true, false] {
        kit.kernel.subsystems.backend.set_button(Button::X, held);
        kit.kernel.tick();
    }
    settle(&mut kit);

    for (opened, id) in editors.iter().chain(&others).enumerate() {
        desktop::launch(id).unwrap_or_else(|e| panic!("{id}: {e}"));
        wait_for(&mut kit, id, |_| {
            desktop::embedded_apps().len() == opened + 1
        });
    }
    println!("apps: {:?}", embedded_ids());
    // Type into the editors, so that they ask before closing.
    let keyboard = desktop::os_keyboard();
    for id in editors {
        let source = desktop::embedded_windows()
            .into_iter()
            .find(|s| s.app.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(id)))
            .unwrap_or_else(|| panic!("no window of {id}"));
        let stream = desktop::Stream::start(source).unwrap();
        let window = stream.window().unwrap();
        // The dashboard focuses the windows it shows, so ask until this one has the keyboard.
        wait_for(&mut kit, "the focus", |_| {
            let _ = stream.poll();
            stream.focus().unwrap();
            keyboard.settings().foreground == window
        });
        keyboard
            .send(window, Output::Text("unsaved text".into()))
            .unwrap();
        // The app draws the text only while its picture is being taken.
        let until = Instant::now() + Duration::from_secs(1);
        while Instant::now() < until {
            let _ = stream.poll();
            kit.advance(Duration::from_millis(50));
        }
    }

    open_quit_dialog(&mut kit);
    assert!(
        kit.find("quit-app-featherpad").is_some(),
        "the apps are listed"
    );
    shot(&mut kit, "1-ask");
    click(&mut kit, "quit-confirm");
    wait_for(&mut kit, "the force quit button", |kit| {
        kit.find("quit-force").is_some()
    });
    shot(&mut kit, "2-refused");
    assert_eq!(
        embedded_ids(),
        ["featherpad", "org.xfce.mousepad"],
        "only the editors with unsaved text are left"
    );
    for id in editors {
        assert!(
            kit.find(selector(format!("quit-app-{id}"))).is_some(),
            "{id} is still listed"
        );
    }
    assert!(!kit.app(|cx| cx.default_global::<ui::PanelControl>().quit));

    // Cancelling keeps nyaw and the apps; asking again finds the same apps refusing.
    click(&mut kit, "quit-cancel");
    assert!(kit.find("quit-force").is_none());
    assert_eq!(embedded_ids().len(), 2);
    open_quit_dialog(&mut kit);
    click(&mut kit, "quit-confirm");
    wait_for(&mut kit, "the force quit button again", |kit| {
        kit.find("quit-force").is_some()
    });

    // The first press only arms the button.
    click(&mut kit, "quit-force");
    shot(&mut kit, "3-armed");
    assert_eq!(embedded_ids().len(), 2);
    click(&mut kit, "quit-force");
    wait_for(&mut kit, "nyaw to quit", |kit| {
        kit.app(|cx| cx.default_global::<ui::PanelControl>().quit)
    });
    assert!(desktop::embedded_apps().is_empty());
    desktop::shutdown_embedded_apps();
}
