//! E2E for the plugins page on the Settings screen (`settings-plugins`): an installed plugin is listed but does not run
//! until it is enabled through the confirmation dialog, turning it off stops it at once, and removing it (also
//! confirmed) deletes its folder.

use std::path::PathBuf;

use gpui::TestAppContext;
use plugins::Source;
use settings::{Page, Settings};
use testkit::Driver;

const ID: &str = "com.example.e2e";
const STATE: &str = "plugin-state-com.example.e2e";
const SWITCH: &str = "plugin-switch-com.example.e2e";
const REMOVE: &str = "plugin-remove-com.example.e2e";

/// An installed plugin with a page, in a fresh temporary folder.
fn plugin() -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("nyaw-e2e-plugins-{}", std::process::id()))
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

#[gpui::test]
fn an_installed_plugin_runs_only_after_it_is_enabled_and_can_be_removed(cx: &mut TestAppContext) {
    let dir = plugin();
    let installed = dir.clone();
    let mut kit = scenarios::vr(cx, move |_, cx| {
        plugins::load_now(&installed, Source::Installed, cx);
        Settings::new(0)
    });
    let summary =
        |kit: &mut testkit::VrKit<'_, Settings>| kit.app(|cx| plugins::list(cx)[0].clone());
    kit.click("settings-plugins").step();
    assert!(kit.read(|s| s.pages == [Page::Plugins]));
    kit.bounds(STATE);
    assert!(summary(&mut kit).disabled);
    assert_eq!(
        summary(&mut kit).page,
        None,
        "not running before it is enabled"
    );

    // Turning it on asks first; only the dialog's button enables it.
    kit.click(SWITCH).step().step();
    let dialog = 1;
    assert_eq!(kit.kernel.status(dialog).parent, Some(0));
    assert!(
        summary(&mut kit).disabled,
        "the dialog alone enables nothing"
    );
    kit.panel(dialog).click("plugins-ok").step().step();
    assert!(kit.kernel.panel(dialog).closed);
    // The watcher reads it again on its next pass.
    kit.app(|cx| plugins::load_now(&dir, Source::Installed, cx));
    assert!(!summary(&mut kit).disabled);
    assert_eq!(summary(&mut kit).page.as_deref(), Some("E2E"));

    // Turning it off stops it at once, without asking.
    kit.panel(0).click(SWITCH).step();
    assert!(summary(&mut kit).disabled);
    assert_eq!(summary(&mut kit).page, None);

    // Removing asks first, then deletes the folder.
    kit.click(REMOVE).step().step();
    let dialog = 2;
    assert!(dir.exists(), "nothing is deleted before the answer");
    kit.panel(dialog).click("plugins-ok").step().step();
    assert!(!dir.exists());
}
