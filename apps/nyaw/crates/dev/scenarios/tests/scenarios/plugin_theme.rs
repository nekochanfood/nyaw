//! E2E for plugin color themes, on both runtimes: a theme in a plugin's `themes/` folder is offered on the page of
//! themes, under its plugin and its group. Choosing it makes it the current theme (without the personal color, which the
//! theme does not use), and choosing a built-in one brings back the built-in colors and the personal color.

use std::path::PathBuf;

use gpui::TestAppContext;
use plugins::Source;
use preferences::ThemeChoice;
use settings::Settings;
use testkit::Driver;

const NAME: &str = "com.example.theme/ocean";
const THEME: &str = "setting-theme-com.example.theme/ocean";
const BACKGROUND: u32 = 0x0a1420ff;

/// A development plugin with one theme and no code (no `init.luau`), in a fresh temporary folder (one per runtime).
fn plugin(runtime: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("nyaw-e2e-theme-{}-{runtime}", std::process::id()))
        .join("theme");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("themes")).unwrap();
    let manifest = "id = \"com.example.theme\"\nname = \"Theme\"\nversion = \"1.0.0\"\napi = 1\n";
    std::fs::write(dir.join("plugin.toml"), manifest).unwrap();
    std::fs::write(
        dir.join("themes/ocean.toml"),
        "name = \"Ocean\"\ngroup = \"Sea\"\nmode = \"dark\"\n[colors]\nbackground = \"#0a1420\"\n",
    )
    .unwrap();
    dir
}

fn scenario<D: Driver<Settings>>(kit: &mut D, step: impl Fn(&mut D)) {
    let current = |kit: &mut D| kit.app(|cx| design::Theme::current(cx).background);
    kit.click("settings-appearance");
    step(kit);
    assert!(kit.try_bounds("accent-blue").is_some());
    kit.click("settings-theme");
    step(kit);
    step(kit);
    // Both the plugin's section and the group in it fold.
    for section in [
        "theme-section-com.example.theme",
        "theme-section-com.example.theme/Sea",
    ] {
        kit.click(section);
        step(kit);
        assert!(kit.try_bounds(THEME).is_none(), "{section} folds");
        kit.click(section);
        step(kit);
    }
    kit.click(THEME);
    for _ in 0..3 {
        step(kit);
    }
    assert_eq!(
        kit.app(|cx| preferences::get(cx).theme),
        ThemeChoice::plugin(NAME).unwrap()
    );
    assert_eq!(current(kit), BACKGROUND);
    kit.click("settings-back");
    for _ in 0..3 {
        step(kit);
    }
    assert!(kit.try_bounds("theme-preview").is_some());
    assert!(kit.try_bounds("accent-blue").is_none(), "no personal color");
    kit.click("settings-theme");
    for _ in 0..3 {
        step(kit);
    }
    kit.click("setting-theme-net.chanfoo.nyaw.theme/midnight");
    for _ in 0..3 {
        step(kit);
    }
    assert_eq!(
        kit.app(|cx| preferences::get(cx).theme),
        ThemeChoice::Midnight
    );
    assert_eq!(current(kit), design::Theme::MIDNIGHT.background);
    kit.click("settings-back");
    for _ in 0..3 {
        step(kit);
    }
    assert!(kit.try_bounds("accent-blue").is_some());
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
