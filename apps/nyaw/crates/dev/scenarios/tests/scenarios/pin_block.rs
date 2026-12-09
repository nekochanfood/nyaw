//! Pinning and blocking input from the navigation bar's "…" popover. A pinned panel still takes the laser but cannot be
//! grabbed (moved or resized); a panel with its input blocked lets the laser through, and its bar is usable only while the
//! dashboard shows.

use gpui::TestAppContext;
use kernel::PanelCommand;
use testing::Testing;
use testkit::{Driver, VrKit, on_every_runtime};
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

#[gpui::test]
fn a_pinned_panel_works_but_does_not_move(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| Testing::new(0));
    kit.click("spawn-panel").step();
    choose(&mut kit, 3, "nav-pin");
    assert!(kit.kernel.panel(OWNER).locked);

    kit.panel(OWNER).click("click-me");
    assert_eq!(kit.read(|t| t.clicks), 1, "still takes the laser");
    let pose = kit.kernel.panel(OWNER).pose;
    kit.panel(OWNER)
        .drag_panel(testkit::Vec3::new(0.2, 0.1, -0.6));
    assert_eq!(kit.kernel.panel(OWNER).pose, pose, "not grabbed");

    // Unpinning lets it be grabbed again.
    choose(&mut kit, 4, "nav-pin");
    assert!(!kit.kernel.panel(OWNER).locked);
}

#[gpui::test]
fn a_blocked_panel_lets_the_laser_through(cx: &mut TestAppContext) {
    // Panel 0 stands in for the dashboard once it is the dock.
    let mut kit = scenarios::vr(cx, |_, _| Testing::new(0));
    kit.click("spawn-panel").step();
    choose(&mut kit, 3, "nav-block");
    assert!(kit.kernel.panel(OWNER).pass_through);
    // Without the dashboard, the bar stays folded and lets the laser through too.
    assert!(kit.kernel.panel(BAR).pass_through);
    assert!(!kit.kernel.panel(BAR).stay_awake);
    kit.panel(OWNER).click("click-me");
    assert_eq!(kit.read(|t| t.clicks), 0, "the laser passes through");

    // With the dashboard showing, the bar stays out and takes the laser, so the block can be lifted.
    kit.app(|cx| cx.default_global::<ui::PanelControl>().dock = Some((0, 0.0)));
    kit.step().step();
    assert!(!kit.kernel.panel(BAR).pass_through);
    assert!(kit.kernel.panel(BAR).stay_awake);
    kit.kernel.apply(0, PanelCommand::Hide(true));
    kit.step().step();
    assert!(kit.kernel.panel(BAR).pass_through, "dashboard hidden");
    kit.kernel.apply(0, PanelCommand::Hide(false));
    kit.step().step();

    choose(&mut kit, 4, "nav-block");
    assert!(!kit.kernel.panel(OWNER).pass_through);
    assert!(!kit.kernel.panel(BAR).pass_through);
    assert!(!kit.kernel.panel(BAR).stay_awake);
    kit.panel(OWNER).click("click-me");
    assert_eq!(kit.read(|t| t.clicks), 1);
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
