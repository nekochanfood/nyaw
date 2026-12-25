//! Pinning and blocking input from the navigation bar's "…" popover. A pinned panel still takes the laser but cannot be
//! grabbed (moved or resized) unless the dashboard is open; a panel with its input blocked is still pointed at and can be
//! grabbed, but takes no presses. The bar of either is usable only while the dashboard is open, which is where the pin and the
//! block are lifted: otherwise the laser passes through it.

use gpui::TestAppContext;
use testing::Testing;
use testkit::{Action, Driver, Pose, Quat, Vec2, Vec3, VrKit, on_every_runtime};
use ui::NavMenu;

/// Spawned Testing panel and its navigation bar.
const OWNER: usize = 1;
const BAR: usize = 2;

/// Opens the "…" popover (panel `menu`) and chooses `item`.
fn choose(kit: &mut VrKit<Testing>, menu: usize, item: &'static str) {
    // Point at the bar first so that it is open where "…" is clicked.
    kit.panel(BAR).hover("nav-more").step().step();
    kit.panel(BAR).click("nav-more").step();
    assert_eq!(kit.kernel.panel(menu).parent.map(|p| p.panel), Some(OWNER));
    kit.panel(menu).click(item).step().step();
    assert!(kit.kernel.panel(menu).closed, "choosing closes the popover");
}

/// Points at where the open bar has its "…" button and presses, and returns whether the bar reacted in any way (pointed at,
/// or opened the popover, which would be panel `menu`). The button itself cannot be aimed at: while the bar is folded into
/// a line, it overlaps the panel's bottom edge.
fn bar_reacts(kit: &mut VrKit<Testing>, menu: usize) -> bool {
    // The button sits in the round left end of the bar, whose margins are the same on every side.
    let mid = kit.kernel.panel(BAR).resolution.1 as f32 / 2.0;
    kit.panel(BAR).point_at(Vec2::new(mid, mid)).step().step();
    let pointed = kit.kernel.status(BAR).pointed;
    kit.press(Action::Select)
        .release(Action::Select)
        .step()
        .step();
    pointed || kit.kernel.get_panel(menu).is_some()
}

/// Moves the panel by dragging it, and returns whether it moved.
fn moves(kit: &mut VrKit<Testing>) -> bool {
    let pose = kit.kernel.panel(OWNER).pose;
    kit.panel(OWNER)
        .drag_panel(testkit::Vec3::new(0.2, 0.1, -0.6));
    kit.kernel.panel(OWNER).pose != pose
}

#[gpui::test]
fn a_pinned_panel_works_but_does_not_move_unless_the_dashboard_is_open(cx: &mut TestAppContext) {
    // Panel 0 stands in for the dashboard: summoning is what showing the dashboard does.
    let mut kit = scenarios::vr(cx, |_, _| Testing::new(0));
    kit.click("spawn-panel").step();
    choose(&mut kit, 3, "nav-pin");
    assert!(kit.kernel.panel(OWNER).locked);

    kit.panel(OWNER).click("click-me");
    assert_eq!(kit.read(|t| t.clicks), 1, "still takes the laser");
    assert!(!moves(&mut kit), "not grabbed");
    assert!(!bar_reacts(&mut kit, 4), "the bar is out of reach");

    // With the dashboard open it can be grabbed, and it is locked again, but stays, when the dashboard goes.
    kit.app(|cx| ui::summon(0, true, cx));
    kit.step().step();
    assert!(!kit.kernel.panel(OWNER).locked);
    assert!(moves(&mut kit), "grabbed while the dashboard is open");
    kit.app(|cx| ui::summon(0, false, cx));
    kit.step().step();
    assert!(kit.kernel.panel(OWNER).locked);
    assert!(!kit.kernel.panel(OWNER).hidden, "a pinned panel stays");

    assert!(!bar_reacts(&mut kit, 4), "out of reach again");

    // With the dashboard open the bar works. Unpinning lets the panel be grabbed again.
    kit.app(|cx| ui::summon(0, true, cx));
    kit.step().step();
    choose(&mut kit, 4, "nav-pin");
    assert!(!kit.kernel.panel(OWNER).locked);
}

#[gpui::test]
fn a_blocked_panel_takes_no_input_but_can_be_grabbed(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| Testing::new(0));
    kit.click("spawn-panel").step();
    choose(&mut kit, 3, "nav-block");
    assert!(kit.kernel.panel(OWNER).input_blocked);
    assert!(!kit.kernel.panel(OWNER).pass_through, "still pointed at");
    kit.panel(OWNER).click("click-me");
    assert_eq!(kit.read(|t| t.clicks), 0, "no input");
    assert!(moves(&mut kit), "can be grabbed");

    // With the dashboard closed, its bar takes neither presses nor hovers.
    assert!(!bar_reacts(&mut kit, 4));

    // With the dashboard open the bar works, so the block can be lifted.
    kit.app(|cx| ui::summon(0, true, cx));
    kit.step().step();
    choose(&mut kit, 4, "nav-block");
    assert!(!kit.kernel.panel(OWNER).input_blocked);
    kit.panel(OWNER).click("click-me");
    assert_eq!(kit.read(|t| t.clicks), 1);
}

/// An unpinned panel hides when the dashboard goes. Opening it again after turning around brings the panel back in front of
/// the head, where it was before the turn; a minimized one stays minimized.
#[gpui::test]
fn an_unpinned_panel_comes_back_in_front_of_the_turned_head(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| Testing::new(0));
    kit.click("spawn-panel").step();
    kit.app(|cx| ui::summon(0, true, cx));
    kit.step();
    let head = kit.kernel.hmd().leveled();
    let before = head.inverse() * kit.kernel.panel(OWNER).pose;
    kit.app(|cx| ui::summon(0, false, cx));
    kit.step();
    assert!(kit.kernel.panel(OWNER).hidden);

    kit.kernel.subsystems.backend.frame.hmd = Pose::new(
        Vec3::new(0.5, 1.6, 0.0),
        Quat::from_rotation_y(std::f32::consts::PI),
    );
    kit.step();
    kit.app(|cx| ui::summon(0, true, cx));
    kit.step();
    let p = kit.kernel.panel(OWNER);
    assert!(!p.hidden);
    let after = kit.kernel.hmd().leveled().inverse() * p.pose;
    assert!(
        after.position.distance(before.position) < 1e-3,
        "same place seen from the head: {before:?} {after:?}"
    );
}

/// Pointing at "Placement…" opens its menu beside the "…" menu, to the right where there is room, with their bottoms lined
/// up. Pointing at another row closes it, and pointing back opens it again. It stays while pointed at, and closes once the
/// laser leaves both menus.
#[gpui::test]
fn the_placement_menu_opens_on_the_right_while_pointed(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| Testing::new(0));
    kit.click("spawn-panel").step();
    let (menu, place) = (3, 4);
    kit.panel(BAR).hover("nav-more").step().step();
    kit.panel(BAR).click("nav-more").step();
    kit.panel(menu).hover("nav-place").step().step();
    let (m, p) = (kit.kernel.panel(menu), kit.kernel.panel(place));
    assert_eq!(p.parent.map(|q| q.panel), Some(menu));
    let local = m.pose.inverse().transform_point(p.pose.position);
    // Side by side: one card width (less the shadow margins the windows share) to the right.
    assert!(
        local.x > 0.75 * m.size.x && local.x < m.size.x,
        "to the right: {local} {}",
        m.size.x
    );
    let bottom = |y: f32, h: f32| y - h / 2.0;
    assert!(
        (bottom(local.y, p.size.y) - bottom(0.0, m.size.y)).abs() < 1e-4,
        "bottoms line up: {local}"
    );

    kit.panel(menu).hover("nav-pin").step();
    assert!(kit.kernel.panel(place).closed, "another row closes it");
    assert!(!kit.kernel.panel(menu).closed);
    kit.panel(menu).hover("nav-place").step();
    assert!(!kit.kernel.panel(place + 1).closed, "opens again");

    kit.panel(place + 1).hover("hand-left").step();
    assert!(!kit.kernel.panel(place + 1).closed, "pointed at");
    // Off both menus, onto the far corner of the panel behind them.
    let res = kit.kernel.panel(OWNER).resolution;
    kit.panel(OWNER)
        .point_at(testkit::Vec2::new(res.0 as f32 * 0.9, res.1 as f32 * 0.1))
        .step();
    assert!(kit.kernel.panel(place + 1).closed, "left both menus");
    assert!(!kit.kernel.panel(menu).closed, "the menu itself stays");
}

/// The "…" menu answers the pointer the same way on every runtime: pointing at "Placement…" opens its menu, pointing at
/// another row closes it, and clicking "Placement…" opens it again. The menu stands as the main panel here.
fn placement_opens_while_pointed(kit: &mut impl Driver<NavMenu>) {
    kit.hover("nav-place");
    assert!(kit.read(NavMenu::placing), "pointing opens it");
    kit.hover("nav-pin");
    assert!(!kit.read(NavMenu::placing), "another row closes it");
    kit.click("nav-place");
    assert!(kit.read(NavMenu::placing), "clicking opens it");
}
on_every_runtime!(
    placement_opens_while_pointed,
    |_, cx| NavMenu::new(0, 0, false, cx),
    ui::install
);
