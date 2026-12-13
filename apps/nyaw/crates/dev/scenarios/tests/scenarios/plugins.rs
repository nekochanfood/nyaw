//! E2E for the plugins page on the Settings screen (`settings-plugins`), on both runtimes: an installed plugin is listed
//! but does not run until it is enabled through the confirmation dialog, turning it off stops it at once, and removing
//! it (also confirmed) deletes its folder. Pinning and removing are in the row's "…" menu, to the right of the switch.

use std::path::PathBuf;

use gpui::TestAppContext;
use kernel::PanelId;
use plugins::Source;
use settings::{Page, Settings};
use testkit::Driver;

const ID: &str = "com.example.e2e";
const MENU: &str = "plugin-menu-com.example.e2e";
const SWITCH: &str = "plugin-switch-com.example.e2e";
const REMOVE: &str = "plugin-remove-com.example.e2e";
const PIN: &str = "plugin-pin-com.example.e2e";

/// An installed plugin with a page, in a fresh temporary folder (one per runtime, since the tests run in parallel).
fn plugin(runtime: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("nyaw-e2e-plugins-{}-{runtime}", std::process::id()))
        .join("e2e");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = format!("id = \"{ID}\"\nname = \"E2E\"\nversion = \"1.2.0\"\napi = 1\n");
    std::fs::write(dir.join("plugin.toml"), manifest).unwrap();
    std::fs::write(
        dir.join("init.luau"),
        "nyaw.page { title = 'E2E', render = function() return nyaw.ui.text('hi') end }",
    )
    .unwrap();
    dir
}

fn summary<D: Driver<Settings>>(kit: &mut D) -> plugins::Summary {
    kit.app(|cx| plugins::list(cx)[0].clone())
}

/// The same steps on each runtime. `on` points the kit at a panel (the settings are 0; the dialogs open as its children,
/// 1 and then 2), and `closed` says whether a panel has closed.
fn scenario<D: Driver<Settings>>(
    kit: &mut D,
    dir: PathBuf,
    on: impl Fn(&mut D, PanelId),
    closed: impl Fn(&mut D, PanelId) -> bool,
    step: impl Fn(&mut D),
) {
    kit.click("settings-plugins");
    step(kit);
    assert!(kit.read(|s| s.pages == [Page::Plugins]));
    kit.hover(SWITCH);
    assert!(summary(kit).disabled);
    assert_eq!(summary(kit).page, None, "not running before it is enabled");

    // Turning it on asks first; only the dialog's button enables it.
    kit.click(SWITCH);
    step(kit);
    step(kit);
    assert!(summary(kit).disabled, "the dialog alone enables nothing");
    on(kit, 1);
    kit.click("plugins-ok");
    step(kit);
    step(kit);
    assert!(closed(kit, 1));
    // The watcher reads it again on its next pass.
    kit.app(|cx| plugins::load_now(&dir, Source::Installed, cx));
    assert!(!summary(kit).disabled);
    assert_eq!(summary(kit).page.as_deref(), Some("E2E"));

    // A running plugin with a page can be pinned to the dashboard bar from the menu, and unpinned again. Choosing an
    // item closes the menu.
    on(kit, 0);
    step(kit);
    kit.click(MENU);
    step(kit);
    assert!(kit.read(|s| s.plugin_menu.as_deref() == Some(ID)));
    kit.click(PIN);
    step(kit);
    assert!(summary(kit).pinned);
    assert!(kit.read(|s| s.plugin_menu.is_none()));
    assert_eq!(kit.app(|cx| plugins::bar(cx).len()), 1);
    kit.click(MENU);
    step(kit);
    kit.click(PIN);
    step(kit);
    assert!(!summary(kit).pinned);

    // Turning it off stops it at once, without asking.
    on(kit, 0);
    kit.click(SWITCH);
    step(kit);
    assert!(summary(kit).disabled);
    assert_eq!(summary(kit).page, None);

    // Removing asks first, then deletes the folder (on another thread).
    kit.click(MENU);
    step(kit);
    kit.click(REMOVE);
    step(kit);
    step(kit);
    assert!(dir.exists(), "nothing is deleted before the answer");
    on(kit, 2);
    kit.click("plugins-ok");
    step(kit);
    step(kit);
    assert!(closed(kit, 2));
    for _ in 0..50 {
        if !dir.exists() {
            break;
        }
        step(kit);
    }
    assert!(!dir.exists());
}

#[gpui::test]
fn novr(cx: &mut TestAppContext) {
    let dir = plugin("novr");
    let installed = dir.clone();
    let mut kit = scenarios::novr(cx, move |_, cx| {
        plugins::load_now(&installed, Source::Installed, cx);
        Settings::new(0)
    });
    scenario(
        &mut kit,
        dir,
        |kit, panel| {
            kit.select_panel(panel);
        },
        |kit, panel| kit.kernel.panel(panel).closed,
        |kit| {
            kit.step();
        },
    );
}

#[gpui::test]
fn vr(cx: &mut TestAppContext) {
    let dir = plugin("vr");
    let installed = dir.clone();
    let mut kit = scenarios::vr(cx, move |_, cx| {
        plugins::load_now(&installed, Source::Installed, cx);
        Settings::new(0)
    });
    scenario(
        &mut kit,
        dir,
        |kit, panel| {
            kit.panel(panel);
        },
        |kit, panel| kit.kernel.panel(panel).closed,
        |kit| {
            kit.step();
        },
    );
}
