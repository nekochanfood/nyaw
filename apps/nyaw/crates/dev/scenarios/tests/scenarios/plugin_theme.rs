//! E2E for plugin color themes, on both runtimes: a theme in a plugin's `themes/` folder is offered on the Appearance
//! page, choosing it makes it the current theme, and choosing Standard brings back the built-in colors.

use std::path::PathBuf;

use gpui::TestAppContext;
use plugins::Source;
use preferences::ThemeChoice;
use settings::Settings;
use testkit::Driver;

const NAME: &str = "com.example.theme/ocean";
const BACKGROUND: u32 = 0x0a1420ff;

/// A development plugin with one theme, in a fresh temporary folder (one per runtime).
fn plugin(runtime: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("nyaw-e2e-theme-{}-{runtime}", std::process::id()))
        .join("theme");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("themes")).unwrap();
    let manifest = "id = \"com.example.theme\"\nname = \"Theme\"\nversion = \"1.0.0\"\napi = 1\n";
    std::fs::write(dir.join("plugin.toml"), manifest).unwrap();
    std::fs::write(dir.join("init.luau"), "").unwrap();
    std::fs::write(
        dir.join("themes/ocean.toml"),
        "name = \"Ocean\"\n[dark]\nbackground = \"#0a1420\"\n",
    )
    .unwrap();
    dir
}

fn scenario<D: Driver<Settings>>(kit: &mut D, step: impl Fn(&mut D)) {
    let current = |kit: &mut D| kit.app(|cx| design::Theme::current(cx).background);
    kit.click("settings-appearance");
    step(kit);
    kit.click("setting-plugin-theme");
    step(kit);
    kit.click("setting-plugin-theme-com.example.theme/ocean");
    for _ in 0..3 {
        step(kit);
    }
    assert_eq!(
        kit.app(|cx| preferences::get(cx).plugin_theme),
        ThemeChoice::plugin(NAME).unwrap()
    );
    assert_eq!(current(kit), BACKGROUND);
    kit.click("setting-plugin-theme");
    step(kit);
    kit.click("setting-plugin-theme-standard");
    for _ in 0..3 {
        step(kit);
    }
    assert_eq!(
        kit.app(|cx| preferences::get(cx).plugin_theme),
        ThemeChoice::Standard
    );
    assert_eq!(current(kit), design::Theme::DARK.background);
}

#[gpui::test]
fn novr(cx: &mut TestAppContext) {
    let dir = plugin("novr");
    let mut kit = scenarios::novr(cx, move |_, cx| {
        plugins::load_now(&dir, Source::Dev, cx);
        Settings::new(0)
    });
    scenario(&mut kit, |kit| {
        kit.step();
    });
}

#[gpui::test]
fn vr(cx: &mut TestAppContext) {
    let dir = plugin("vr");
    let mut kit = scenarios::vr(cx, move |_, cx| {
        plugins::load_now(&dir, Source::Dev, cx);
        Settings::new(0)
    });
    scenario(&mut kit, |kit| {
        kit.step();
    });
}
