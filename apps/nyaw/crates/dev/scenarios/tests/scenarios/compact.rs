//! The compact dashboard style: the shortcut's double press shows buttons around the wrist (compose mode) instead of
//! the bar, screens open on their own in front of the head, and the tutorial explains the buttons on the wrist. Runs the
//! real wrist and dashboard on the novr emulator.

use app_shell::AppShell as Wrist;
use gpui::TestAppContext;
use kernel::PanelCommand;
use preferences::{DashboardStyle, Preference};
use testkit::{Button, Driver, NoVrKit, Pose, Quat, Vec2, Vec3};

/// Frames for a click to take effect (open a panel, apply its commands, hand the status back).
fn settle(kit: &mut NoVrKit<Wrist>) {
    for _ in 0..12 {
        kit.step();
    }
}

/// The left hand's X button twice (novr: the X key). Ticks only the kernel, so both presses fall within
/// `kernel::DOUBLE_PRESS` even in a slow debug build (see `dashboard.rs`).
fn press_x_twice(kit: &mut NoVrKit<Wrist>) {
    for held in [true, false, true, false] {
        kit.kernel.subsystems.backend.set_button(Button::X, held);
        kit.kernel.tick();
    }
    settle(kit);
}

/// Opens the wrist with the compact style chosen.
fn compact(cx: &mut TestAppContext) -> NoVrKit<'_, Wrist> {
    let mut kit = scenarios::novr(cx, |_, cx| {
        preferences::set(Preference::DashboardStyle(DashboardStyle::Compact), cx);
        Wrist::new(
            0,
            |f, o| testing::spec(f, o),
            |f, o| settings::spec(f, o),
            cx,
        )
    });
    kit.step().step();
    kit
}

/// Clicks `selector` on the panel that shows it.
fn click(kit: &mut NoVrKit<Wrist>, selector: &'static str) {
    let panel = kit
        .find(selector)
        .unwrap_or_else(|| panic!("{selector:?} is not shown"));
    kit.select_panel(panel).click(selector);
    settle(kit);
}

/// The double press shows the buttons around the wrist and not the bar. A screen opens on its own (not docked), hides
/// when compose mode closes and comes back when it opens (in front of a turned head: `pin_block.rs`).
#[gpui::test]
fn compose_mode_opens_screens_that_follow_it(cx: &mut TestAppContext) {
    let mut kit = compact(&mut *cx);
    press_x_twice(&mut kit);
    let ring = kit.find("compose").expect("the buttons show");
    assert_eq!(
        kit.kernel.panel(ring).parent.map(|p| p.panel),
        Some(0),
        "on the wrist"
    );
    let bar = kit.read(|w| w.dashboard).expect("dashboard");
    assert!(kit.kernel.status(bar).hidden, "the bar stays hidden");

    kit.select_panel(ring).click("dashboard-quick-settings");
    settle(&mut kit);
    let screen = kit.find("quick-time").expect("quick settings opened");
    assert!(kit.kernel.panel(screen).parent.is_none(), "not docked");
    press_x_twice(&mut kit);
    assert!(kit.kernel.status(ring).hidden);
    assert!(kit.kernel.status(screen).hidden, "the screen goes with it");
    press_x_twice(&mut kit);
    assert!(!kit.kernel.status(ring).hidden);
    assert!(!kit.kernel.status(screen).hidden, "and comes back");

    // Pressing the screen's button again closes it. novr puts the wrist straight ahead, behind the screen; move the
    // screen aside so the press reaches the button.
    let aside = Pose::new(Vec3::new(2.0, 0.0, -1.3), Quat::IDENTITY);
    kit.kernel.apply(screen, PanelCommand::Place(aside));
    settle(&mut kit);
    kit.select_panel(ring).click("dashboard-quick-settings");
    settle(&mut kit);
    assert!(kit.kernel.panel(screen).closed);
}

/// Lets the buttons or the list on the watch face finish moving.
fn advance(kit: &mut NoVrKit<Wrist>) {
    design::drive::advance(std::time::Duration::from_secs(1));
    settle(kit);
}

/// The menu button opens its list on the watch face, in the same panel as the buttons. The back button, the menu
/// button, another button and closing compose mode bring the face back, and picking a row also acts on it.
#[gpui::test]
fn the_menu_opens_on_the_watch_face(cx: &mut TestAppContext) {
    let mut kit = compact(&mut *cx);
    // The kit opens the first panel at the test window's size; give the watch its own, so the buttons surround the face.
    kit.kernel.apply(0, PanelCommand::Resize(448, 448));
    settle(&mut kit);
    press_x_twice(&mut kit);
    // The buttons slide out one after another.
    advance(&mut kit);
    let ring = kit.find("compose").expect("the buttons show");
    let press = |kit: &mut NoVrKit<Wrist>, selector| {
        // The hidden bar has buttons with the same names.
        kit.select_panel(ring).click(selector);
        advance(kit);
    };
    for close in ["compose-back", "dashboard-menu", "dashboard-quick-settings"] {
        press(&mut kit, "dashboard-menu");
        assert_eq!(kit.find("menu-settings"), Some(ring), "in the same panel");
        // Debug builds have one more row, which pushes the back button below the face.
        kit.select_panel(ring).scroll("menu-settings", -10.0);
        settle(&mut kit);
        press(&mut kit, close);
        assert!(kit.find("compose-list").is_none(), "{close} closes it");
    }
    let screen = kit.find("quick-time").expect("quick settings opened");
    let aside = Pose::new(Vec3::new(2.0, 0.0, -1.3), Quat::IDENTITY);
    kit.kernel.apply(screen, PanelCommand::Place(aside));
    settle(&mut kit);

    press(&mut kit, "dashboard-menu");
    press_x_twice(&mut kit);
    advance(&mut kit);
    press_x_twice(&mut kit);
    advance(&mut kit);
    assert!(kit.find("compose-list").is_none(), "starts from the face");

    // Only the open list takes the laser on the face.
    let middle = kit.select_panel(ring).on_screen("compose");
    for (open, hit) in [(false, 0), (true, ring), (false, 0)] {
        if kit.find("compose-list").is_some() != open {
            press(&mut kit, "dashboard-menu");
        }
        kit.move_mouse(Some(middle));
        settle(&mut kit);
        assert!(kit.kernel.status(hit).pointed, "list open: {open}");
        assert!(!kit.kernel.status(ring - hit).pointed, "list open: {open}");
    }

    press(&mut kit, "dashboard-menu");
    press(&mut kit, "menu-quit");
    assert!(kit.find("compose-list").is_none());
    assert!(kit.find("quit-cancel").is_some(), "asks before quitting");
}

/// The buttons leave the face itself free: in compose mode a swipe on it still switches the watch's screens.
#[gpui::test]
fn the_watch_face_swipes_in_compose_mode(cx: &mut TestAppContext) {
    use gpui::{InteractiveElement, IntoElement, ParentElement, Styled, div, px};

    let mut kit = compact(&mut *cx);
    // The kit opens the first panel at the test window's size; give the watch its own, so the buttons surround the face.
    kit.kernel.apply(0, PanelCommand::Resize(448, 448));
    settle(&mut kit);
    kit.app(|cx| {
        let screen = ui::WristScreen {
            id: "sample",
            shown: |_| true,
            draw: |d, _, _| {
                let label = div()
                    .debug_selector(|| "wrist-sample".into())
                    .child("sample");
                div().size(px(d)).child(label).into_any_element()
            },
        };
        ui::register_wrist_screen(screen, cx);
    });
    press_x_twice(&mut kit);
    let ring = kit.find("compose").expect("the buttons show");
    // Pointing at the middle of the buttons reaches the face and wakes it.
    let from = kit.select_panel(ring).on_screen("compose");
    kit.select_panel(0).move_mouse(Some(from));
    settle(&mut kit);
    assert!(kit.kernel.status(0).pointed && !kit.kernel.status(ring).pointed);
    assert!(kit.try_bounds("wrist-screens").is_some(), "awake");
    assert!(
        kit.try_bounds("wrist-sample").is_none(),
        "starts on the face"
    );

    kit.press(Button::Trigger);
    // Swipe from the center toward the left edge of the face, staying on it.
    let face = kit.bounds("wrist-screens");
    let left = Vec2::new(face.left().into(), face.center().y.into());
    let world = kit.kernel.panel(0).pixel_to_world(left);
    let edge = kit.kernel.subsystems.backend.project(world);
    let edge = edge.expect("in front of the eye");
    for part in [0.3, 0.6, 0.9] {
        kit.move_mouse(Some(from.lerp(edge, part)));
    }
    assert!(kit.kernel.status(0).pointed, "still on the face");
    kit.release(Button::Trigger);
    settle(&mut kit);
    assert!(kit.try_bounds("wrist-sample").is_some(), "swiped to it");
}

/// Every compact step in order, as its `debug_selector` on the coach.
const COMPACT_STEPS: [&str; 11] = [
    "tutorial-step-Intro",
    "tutorial-step-Ring",
    "tutorial-step-QuickSettings",
    "tutorial-step-Toggle",
    "tutorial-step-NavBar",
    "tutorial-step-Launcher",
    "tutorial-step-Pick",
    "tutorial-step-Operate",
    "tutorial-step-Minimize",
    "tutorial-step-Recall",
    "tutorial-step-Done",
];

/// The coach shows `step`, and the screens are as that step begins.
fn expect_step(kit: &mut NoVrKit<Wrist>, step: &'static str) {
    assert!(kit.find(step).is_some(), "not at {step}");
    let screen = kit.find("quick-time").is_some();
    let launcher = kit.find("dashboard-search").is_some();
    let practice = kit.find("practice-list");
    let hidden = practice.map(|p| kit.kernel.status(p).hidden);
    let (want_screen, want_launcher, want_practice) = match step {
        "tutorial-step-Toggle" | "tutorial-step-NavBar" => (true, false, None),
        "tutorial-step-Pick" => (false, true, None),
        "tutorial-step-Operate" | "tutorial-step-Minimize" => (false, false, Some(false)),
        "tutorial-step-Recall" | "tutorial-step-Done" => (false, false, Some(true)),
        _ => (false, false, None),
    };
    assert_eq!(screen, want_screen, "{step}: quick settings open");
    assert_eq!(launcher, want_launcher, "{step}: launcher open");
    assert_eq!(hidden, want_practice, "{step}: practice window hidden");
}

/// The tutorial starts in compose mode and walks through the compact steps to the end, back to the start and to the
/// end again. On the toggle step, closing compose mode keeps the coach in view with only how to open it again.
#[gpui::test]
fn the_compact_tour_explains_the_buttons_on_the_wrist(cx: &mut TestAppContext) {
    let mut kit = compact(&mut *cx);
    kit.app(ui::tour::start);
    press_x_twice(&mut kit);
    expect_step(&mut kit, COMPACT_STEPS[0]);
    let coach = kit.find(COMPACT_STEPS[0]).expect("coach");
    assert!(kit.kernel.panel(coach).parent.is_none(), "not on a bar");

    for step in &COMPACT_STEPS[1..4] {
        click(&mut kit, "tutorial-next");
        expect_step(&mut kit, step);
    }
    // Closing compose mode hides the screen, but the coach stays and follows the head with only the hint.
    let screen = kit.find("quick-time").expect("quick settings");
    press_x_twice(&mut kit);
    assert!(kit.kernel.status(screen).hidden);
    assert!(!kit.kernel.status(coach).hidden);
    assert!(kit.kernel.panel(coach).lazy_follow.is_some());
    assert!(kit.find("tutorial-hint").is_some());
    press_x_twice(&mut kit);
    assert!(!kit.kernel.status(screen).hidden);
    assert!(kit.kernel.panel(coach).lazy_follow.is_none());
    assert!(
        kit.find("tutorial-done").is_some(),
        "closing and opening is done"
    );

    for step in &COMPACT_STEPS[4..] {
        click(&mut kit, "tutorial-next");
        expect_step(&mut kit, step);
    }
    for step in COMPACT_STEPS[..COMPACT_STEPS.len() - 1].iter().rev() {
        click(&mut kit, "tutorial-back");
        expect_step(&mut kit, step);
    }
    for step in &COMPACT_STEPS[1..] {
        click(&mut kit, "tutorial-next");
        expect_step(&mut kit, step);
    }
    let practice = kit.find("practice-list").expect("practice window");
    click(&mut kit, "tutorial-finish");
    assert!(!kit.app(|cx| ui::tour::running(cx)));
    assert!(kit.kernel.panel(practice).closed);
}
