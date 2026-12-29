//! E2E for the page stack (push transition and swipe back) on the NavTest screen and in the Settings content, with the VR laser.
//! Pressing an item slides the next page in from the right; holding the trigger and moving from left to right goes back.
//! The hand that holds (grips) the panel is ignored: only the other hand's laser can swipe.

use gpui::{Render, TestAppContext};
use kernel::subsystems::keyboard::KeyboardType;
use kernel::{DominantHand, PointerMode, Setting};
use preferences::{Language, ThemeChoice};
use settings::{Category, Page, SIDEBAR_BG, SIDEBAR_INDICATOR, SIDEBAR_INDICATOR_INSET, Settings};
use testing::{BACKGROUND, NavPage, NavTest};
use testkit::{Action, Driver, Hand, Vec2, VrKit};

/// Holds the trigger near the left end of `selector`'s row and moves right by a bit more than half the page width, then releases.
fn swipe_back<V: Render>(kit: &mut VrKit<V>, page: &'static str, selector: &'static str) {
    let b = kit.bounds(page);
    let width = f32::from(b.size.width);
    let c = kit.bounds(selector).center();
    let from = Vec2::new(f32::from(b.origin.x) + 30.0, f32::from(c.y));
    kit.point_at(from).press(Action::Select);
    for i in 1..=20 {
        kit.point_at(from + Vec2::new(width * 0.6 * i as f32 / 20.0, 0.0));
    }
    kit.release(Action::Select).step();
}

fn stack(kit: &mut VrKit<NavTest>) -> Vec<NavPage> {
    kit.read(|v| v.stack.clone())
}

#[gpui::test]
fn items_push_pages_and_the_back_button_pops(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| NavTest::new(0));
    kit.click("nav-item-1");
    assert_eq!(stack(&mut kit), [NavPage::Root, NavPage::Detail(1)]);
    kit.click("nav-deeper");
    assert_eq!(stack(&mut kit).len(), 3);
    kit.click("nav-back");
    // The back button vanishes with its page while pointed at, so its tooltip must go too.
    kit.hover("nav-back").step();
    let tip =
        |kit: &mut VrKit<NavTest>| kit.panel_control(|c| c.tooltip.get(&Hand::Right).cloned());
    assert!(tip(&mut kit).is_some(), "the back button has a tooltip");
    kit.click("nav-back").step().step();
    assert_eq!(stack(&mut kit), [NavPage::Root]);
    assert_eq!(tip(&mut kit), None, "the tooltip left with the button");
    assert_eq!(kit.read(|v| v.swiped_back), 0);
}

#[gpui::test]
fn laser_swipe_goes_back_without_pressing_what_is_under_it(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| NavTest::new(0));
    kit.click("nav-item-0");
    swipe_back(&mut kit, "nav", "nav-tap");
    assert_eq!(stack(&mut kit), [NavPage::Root]);
    assert_eq!(kit.read(|v| (v.swiped_back, v.taps)), (1, 0));
}

#[gpui::test]
fn touch_long_press_then_swipe_goes_back(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| NavTest::new(0));
    kit.kernel.set(Setting::PointerMode(PointerMode::Touch));
    kit.step();
    kit.click("nav-item-0");
    assert_eq!(stack(&mut kit).len(), 2);
    // Holding still past the long press turns the touch into a mouse press; then moving right swipes back.
    let b = kit.bounds("nav");
    let width = f32::from(b.size.width);
    let c = kit.bounds("nav-tap").center();
    let from = Vec2::new(f32::from(b.origin.x) + 30.0, f32::from(c.y));
    kit.point_at(from).press(Action::Select);
    std::thread::sleep(ui::LONG_PRESS + std::time::Duration::from_millis(50));
    kit.step().step();
    for i in 1..=20 {
        kit.point_at(from + Vec2::new(width * 0.6 * i as f32 / 20.0, 0.0));
    }
    kit.release(Action::Select).step();
    assert_eq!(stack(&mut kit), [NavPage::Root]);
    assert_eq!(kit.read(|v| (v.swiped_back, v.taps)), (1, 0));
}

#[gpui::test]
fn touch_swipe_goes_back(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| NavTest::new(0));
    kit.kernel.set(Setting::PointerMode(PointerMode::Touch));
    kit.step();
    kit.click("nav-item-2").click("nav-deeper");
    assert_eq!(stack(&mut kit).len(), 3);
    swipe_back(&mut kit, "nav", "nav");
    assert_eq!(stack(&mut kit), [NavPage::Root, NavPage::Detail(2)]);
    // Sliding the slider's handle to the right moves the slider, not the page.
    let before = kit.read(|v| v.value);
    let h = kit.bounds("nav-slider-handle").center();
    let from = Vec2::new(f32::from(h.x), f32::from(h.y));
    kit.point_at(from).press(Action::Select);
    for i in 1..=10 {
        kit.point_at(from + Vec2::new(10.0 * i as f32, 0.0));
    }
    kit.release(Action::Select).step();
    assert_eq!(stack(&mut kit).len(), 2);
    assert!(kit.read(|v| v.value) > before);
}

#[gpui::test]
fn the_hand_holding_the_panel_is_ignored(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| NavTest::new(0));
    kit.click("nav-item-0");
    // The left hand grips the panel, then pulls the trigger and sweeps right (that scales the held panel).
    let tap = kit.bounds("nav-tap").center();
    kit.hand(Hand::Left)
        .point_at(Vec2::new(f32::from(tap.x), f32::from(tap.y)))
        .press(Action::Grab)
        .press(Action::Select);
    let mut aim = kit
        .kernel
        .subsystems
        .backend
        .frame
        .controllers
        .iter()
        .find(|c| c.hand == Hand::Left)
        .expect("left hand")
        .aim;
    for _ in 0..20 {
        aim.position.x += 0.02;
        kit.move_hand(aim);
    }
    kit.release(Action::Select).step();
    assert_eq!(stack(&mut kit).len(), 2, "the holding hand does not swipe");
    assert!(
        kit.kernel.panel(0).pose.position.x > 0.1,
        "it moved the panel"
    );

    // While the left hand keeps holding, the right hand can still swipe back.
    kit.hand(Hand::Right);
    swipe_back(&mut kit, "nav", "nav-tap");
    assert_eq!(stack(&mut kit), [NavPage::Root]);
    assert_eq!(kit.read(|v| (v.swiped_back, v.taps)), (1, 0));
    kit.hand(Hand::Left).release(Action::Grab);
}

#[gpui::test]
fn settings_selects_change_the_settings(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| Settings::new(0));
    scenarios::choose(&mut kit, "setting-language", "setting-lang-ja");
    assert_eq!(kit.app(|cx| preferences::get(cx)).language, Language::JA);
    kit.click("settings-input");
    scenarios::choose(&mut kit, "setting-dominant-hand", "setting-hand-left");
    assert_eq!(kit.kernel.settings().dominant_hand, DominantHand::Left);
    kit.click("settings-appearance")
        .click("settings-theme")
        .click("setting-theme-net.chanfoo.nyaw.theme/light");
    assert_eq!(pages(&mut kit), (Category::Appearance, vec![Page::Theme]));
    assert_eq!(kit.app(|cx| preferences::get(cx)).theme, ThemeChoice::Light);
    // The mirroring rows are below the fold.
    kit.click("settings-display")
        .scroll("setting-dashboard-height", -30.0);
    scenarios::choose(&mut kit, "setting-mirror-fps", "setting-fps-30");
    assert_eq!(kit.kernel.settings().mirror_frame_rate, 30);
    if kernel::desktop::capabilities().monitor_capture {
        use kernel::desktop::MonitorCapture;
        assert_eq!(kit.kernel.settings().monitor_capture, MonitorCapture::Wgc);
        scenarios::choose(&mut kit, "setting-monitor-capture", "setting-monitor-dxgi");
        assert_eq!(kit.kernel.settings().monitor_capture, MonitorCapture::Dxgi);
        scenarios::choose(&mut kit, "setting-monitor-capture", "setting-monitor-wgc");
        assert_eq!(kit.kernel.settings().monitor_capture, MonitorCapture::Wgc);
        assert_eq!(kit.kernel.settings().mirror_frame_rate, 30);
    }
    kit.click("settings-input")
        .click("settings-keyboard")
        .click("settings-keyboard-looks");
    scenarios::choose(&mut kit, "setting-keyboard", "setting-keyboard-compact");
    assert_eq!(
        kit.app(|cx| preferences::get(cx)).keyboard,
        KeyboardType::Compact
    );
}

/// The options open in a panel of their own: a child of the settings, in front of the row that opened it. While it is open
/// the settings are dimmed and take no input; the space around stays as it is.
#[gpui::test]
fn settings_popover_is_a_panel_over_the_dimmed_settings(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| Settings::new(0));
    let tint = |kit: &VrKit<Settings>| kit.kernel.subsystems.backend.overlays[0].tint;
    assert_eq!(tint(&kit), 1.0);
    kit.click("setting-language").settle();
    assert!(kit.try_bounds("setting-lang-ja").is_none());
    let popover = kit.find("setting-lang-ja").expect("the popover is open");
    let [nav, row] = ["settings-nav", "setting-language"].map(|s| kit.bounds(s));
    let (settings, panel) = (kit.kernel.panel(0), kit.kernel.panel(popover));
    assert_eq!(panel.parent.map(|p| p.panel), Some(0));
    assert!(!panel.veil, "the space is not darkened");
    assert!(tint(&kit) < 1.0, "the settings are dimmed");
    // Its card ends at the right edge of the row and starts right below it.
    let at = settings.pose.inverse().transform_point(panel.pose.position);
    let width = f32::from(nav.right()) + design::PANEL_MARGIN;
    let height = f32::from(nav.bottom()) + design::PANEL_MARGIN;
    let px = width / settings.size.x;
    let (size, margin) = (panel.size * px, design::PANEL_MARGIN);
    let right = width / 2.0 + at.x * px + size.x / 2.0 - margin;
    let top = height / 2.0 - at.y * px - size.y / 2.0 + margin;
    assert!(at.z > 0.0, "in front of the settings");
    assert!((right - f32::from(row.right())).abs() < 1.5, "{right}");
    let gap = top - f32::from(row.bottom());
    assert!((gap - design::spacing::XS).abs() < 1.5, "{gap}");
    // Choosing brings the settings back.
    kit.panel(popover).click("setting-lang-ja");
    kit.panel(0).settle();
    assert!(kit.kernel.panel(popover).closed);
    assert_eq!(tint(&kit), 1.0);
}

#[gpui::test]
fn settings_popover_closes_on_outside_press(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| Settings::new(0));
    // Pressing the open row again closes it instead of reopening.
    kit.click("setting-language").step().step();
    assert!(kit.find("setting-lang-ja").is_some());
    kit.click("setting-language").step().step();
    assert!(kit.find("setting-lang-ja").is_none());
    // The room around its card for the shadow is part of its panel, but counts as outside.
    kit.click("setting-language").step().step();
    let popover = kit.find("setting-lang-ja").expect("the popover is open");
    let edge = design::PANEL_MARGIN / 2.0;
    kit.panel(popover).point_at(Vec2::splat(edge));
    kit.press(Action::Select).release(Action::Select);
    kit.panel(0).step().step();
    assert!(kit.kernel.panel(popover).closed);
    // A press outside closes it without reaching what is under it.
    kit.click("setting-language").step().step();
    kit.click("settings-accessibility").step().step();
    assert!(kit.find("setting-lang-ja").is_none());
    assert_eq!(kit.read(|v| v.category), Category::General);
}

fn pages(kit: &mut VrKit<Settings>) -> (Category, Vec<Page>) {
    kit.read(|v| (v.category, v.pages.clone()))
}

/// Progressive disclosure: the sidebar has a few categories, and the larger groups of settings are pages opened from
/// a row of their category. A page slides in on top (its heading has a back button), back or a swipe takes it off, and
/// choosing a category in the sidebar (even the selected one) goes back to that category.
#[gpui::test]
fn settings_pages_open_from_their_category(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| Settings::new(0));
    for page in [
        "settings-theme",
        "settings-watch",
        "settings-pointer",
        "settings-keyboard",
    ] {
        assert!(kit.try_bounds(page).is_none(), "{page} is not a category");
    }
    assert!(
        kit.try_bounds("settings-back").is_none(),
        "no back on a category"
    );
    kit.click("settings-about");
    assert_eq!(pages(&mut kit), (Category::General, vec![Page::About]));
    kit.bounds("setting-version");
    kit.click("setting-licenses");
    assert_eq!(
        pages(&mut kit),
        (Category::General, vec![Page::About, Page::Licenses])
    );
    kit.click("settings-back");
    assert_eq!(pages(&mut kit), (Category::General, vec![Page::About]));
    swipe_back(&mut kit, "settings-nav", "setting-version");
    assert_eq!(pages(&mut kit), (Category::General, vec![]));
    assert!(kit.try_bounds("settings-update").is_none());

    kit.click("settings-input").click("settings-pointer");
    assert_eq!(pages(&mut kit), (Category::Input, vec![Page::Pointer]));
    kit.click("settings-input");
    assert_eq!(
        pages(&mut kit),
        (Category::Input, vec![]),
        "the selected category"
    );
    kit.click("settings-keyboard").click("settings-appearance");
    assert_eq!(pages(&mut kit), (Category::Appearance, vec![]));
}

/// The color 2px in from the left edge of `selector`, halfway down (where the selected row's indicator is).
fn left_edge(kit: &mut VrKit<Settings>, selector: &'static str) -> u32 {
    let b = kit.bounds(selector);
    kit.vr_color_at_px(Vec2::new(
        f32::from(b.origin.x) + SIDEBAR_INDICATOR_INSET + 2.0,
        f32::from(b.center().y),
    ))
}

#[gpui::test]
fn settings_sidebar_marks_only_the_selected_category(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| Settings::new(0));
    kit.hover("setting-language");
    assert_ne!(SIDEBAR_BG, BACKGROUND, "two-tone");
    assert_eq!(
        kit.color_at("settings-general"),
        SIDEBAR_BG,
        "no background"
    );
    assert_eq!(kit.color_at("settings-display"), SIDEBAR_BG);
    assert_eq!(left_edge(&mut kit, "settings-general"), SIDEBAR_INDICATOR);
    assert_eq!(left_edge(&mut kit, "settings-display"), SIDEBAR_BG);
    kit.click("settings-display")
        .hover("setting-dashboard-height");
    assert_eq!(left_edge(&mut kit, "settings-display"), SIDEBAR_INDICATOR);
    assert_eq!(left_edge(&mut kit, "settings-general"), SIDEBAR_BG);
}

#[gpui::test]
fn touch_swipe_goes_back_with_the_default_smoothing(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| NavTest::new(0));
    kit.kernel.set(Setting::PointerMode(PointerMode::Touch));
    for hold in [false, true] {
        // Pressing the item without smoothing (the lag would miss it); the swipe runs with the production smoothing.
        kit.kernel.set(Setting::PointerSmoothing(0.0));
        kit.click("nav-item-0");
        kit.kernel.set(Setting::PointerSmoothing(0.998));
        kit.step().step();
        assert_eq!(stack(&mut kit).len(), 2, "pushed (hold {hold})");
        let b = kit.bounds("nav");
        let width = f32::from(b.size.width);
        let from = Vec2::new(f32::from(b.origin.x) + 30.0, f32::from(b.center().y));
        kit.point_at(from).press(Action::Select);
        if hold {
            std::thread::sleep(ui::LONG_PRESS + std::time::Duration::from_millis(50));
            kit.step().step();
        }
        for i in 1..=20 {
            kit.point_at(from + Vec2::new(width * 0.6 * i as f32 / 20.0, 0.0));
        }
        kit.release(Action::Select).step().step();
        assert_eq!(stack(&mut kit), [NavPage::Root], "hold {hold}");
    }
}

/// The About screen starts with the full logo, centered, with equal space above and below it.
#[gpui::test]
fn settings_about_shows_centered_logo(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| Settings::new(0));
    kit.click("settings-about");
    let logo = kit.bounds("about-logo");
    let version = kit.bounds("setting-version");
    assert!(
        logo.bottom() <= version.top(),
        "logo sits above the version row"
    );
    // The block is 144px of logo plus 24px of padding on both sides.
    assert_eq!(f32::from(logo.size.height), 144.0 + 48.0);
}
