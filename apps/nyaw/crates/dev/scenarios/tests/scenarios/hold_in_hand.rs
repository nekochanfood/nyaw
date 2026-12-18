//! Holding a panel in a hand: the navigation bar's "…" button opens a popover; pointing at its "Placement…" opens a menu
//! beside it that picks the left or right hand. The panel
//! then rides on that controller, laid ahead of where its laser comes out, and stands up facing the user when the controller is
//! raised. While it is held, it can be grabbed (moved, turned, resized) only while the dashboard shows; if the dashboard goes
//! away mid-grab, the grab is undone (as with the wrist).

use std::f32::consts::FRAC_PI_2;

use gpui::TestAppContext;
use kernel::PanelCommand;
use testing::Testing;
use testkit::{Action, Device, Driver, Hand, Pose, Quat, Vec2, Vec3, VrKit};

/// Spawned Testing panel, its navigation bar, the "…" popover opened from it and the placement menu opened from that.
const OWNER: usize = 1;
const BAR: usize = 2;
const MENU: usize = 3;
const PLACE: usize = 4;

/// The left controller raised so that its laser points straight up.
fn raised_left() -> Pose {
    Pose::new(
        Vec3::new(-0.2, -0.2, -0.4),
        Quat::from_rotation_x(FRAC_PI_2),
    )
}

/// The right controller, in front of the panel held in the raised left hand.
fn in_front() -> Pose {
    Pose::new(Vec3::new(0.2, -0.3, 0.0), Quat::IDENTITY)
}

/// Spawns a Testing panel and holds it in the left hand through its navigation bar, with the left controller raised.
/// Returns the panel's size before it was held.
fn hold_in_left_hand(kit: &mut VrKit<Testing>) -> Vec2 {
    kit.click("spawn-panel").step();
    let size = kit.kernel.panel(OWNER).size;
    kit.panel(BAR).click("nav-more").step();
    assert_eq!(kit.kernel.panel(MENU).parent.map(|p| p.panel), Some(OWNER));
    kit.panel(MENU).hover("nav-place").step();
    assert_eq!(kit.kernel.panel(PLACE).parent.map(|p| p.panel), Some(MENU));
    kit.panel(PLACE).click("hand-left").step();
    assert!(
        kit.kernel.panel(PLACE).closed,
        "choosing closes the popover"
    );
    assert!(kit.kernel.panel(MENU).closed, "and the menu it came from");
    assert!(matches!(
        kit.kernel.panel(OWNER).attached,
        Some((Device::Controller(Hand::Left), _))
    ));
    kit.hand(Hand::Left)
        .move_hand(raised_left())
        .hand(Hand::Right);
    size
}

#[gpui::test]
fn nav_bar_puts_a_panel_in_the_left_hand(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| Testing::new(0));
    let before = hold_in_left_hand(&mut kit);
    // The big Testing panel shrinks to a size to hold, keeping its aspect ratio.
    let size = kit.kernel.panel(OWNER).size;
    assert!(size.x < before.x * 0.9, "{size} {before}");
    assert!((size.x / size.y - before.x / before.y).abs() < 1e-4);
    // Standing above the raised controller, upright, its top leaning toward the user and its face turned back to them.
    let hand = raised_left().position;
    let p = kit.kernel.panel(OWNER).pose;
    let (face, up) = (p.orientation * Vec3::Z, p.orientation * Vec3::Y);
    assert!(face.z > 0.6 && up.y > 0.6, "{face} {up}");
    assert!(up.z > 0.6, "leans toward the user: {up}");
    let rise = p.position.y - hand.y;
    assert!(rise > size.y / 4.0, "above the controller: {rise}");
    assert!((p.position.x - hand.x).abs() < 1e-4);
    // It follows the hand.
    let moved = Pose::new(Vec3::new(0.1, 0.0, 0.1), Quat::IDENTITY) * raised_left();
    kit.hand(Hand::Left).move_hand(moved).hand(Hand::Right);
    let q = kit.kernel.panel(OWNER).pose.position;
    assert!(
        q.abs_diff_eq(p.position + Vec3::new(0.1, 0.0, 0.1), 1e-4),
        "{q}"
    );
    // The other hand still operates it.
    kit.panel(OWNER).click("click-me");
    assert_eq!(kit.read(|t| t.clicks), 1);
    // Letting go restores its size and backs it away from the head by the same factor, so it looks no bigger.
    kit.panel(BAR).click("nav-more").step();
    kit.panel(PLACE + 1).hover("nav-place").step();
    kit.panel(PLACE + 2).click("hand-detach").step().step();
    assert_eq!(kit.kernel.panel(OWNER).attached, None);
    assert!(kit.kernel.panel(OWNER).size.abs_diff_eq(before, 1e-4));
    let back = kit.kernel.panel(OWNER).pose.position;
    assert!(
        back.abs_diff_eq(q * (before.x / size.x), 1e-3),
        "{back} {q}"
    );
    assert!(!kit.kernel.panel(OWNER).locked);
    // Out of the hand it is back at its own size: the hand is a smaller space, not a smaller panel.
    let size = kit.kernel.panel(OWNER).size;
    assert!(size.abs_diff_eq(before, 1e-4), "{size} {before}");
}

#[gpui::test]
fn a_held_panel_is_adjustable_only_while_the_dashboard_shows(cx: &mut TestAppContext) {
    // Panel 0 stands in for the dashboard: screens dock to it while it shows.
    let mut kit = scenarios::vr(cx, |_, cx| {
        cx.default_global::<ui::PanelControl>().dock = Some((0, 0.0));
        Testing::new(0)
    });
    hold_in_left_hand(&mut kit);
    let offset = |kit: &VrKit<Testing>| kit.kernel.panel(OWNER).attached.clone().unwrap().1;
    let start = offset(&kit);
    assert!(!kit.kernel.panel(OWNER).locked);

    // With the dashboard hidden, the held panel is locked and does not move when grabbed.
    kit.kernel.apply(0, PanelCommand::Hide(true));
    kit.step().step();
    assert!(kit.kernel.panel(OWNER).locked);
    kit.panel(OWNER).drag_panel(Vec3::new(0.2, 0.1, -0.6));
    assert_eq!(offset(&kit), start);

    // With it shown again, the other hand moves the panel, and it stays there in the left hand.
    // The drag above carried the right hand along; bring it back in front of the panel first.
    kit.kernel.apply(0, PanelCommand::Hide(false));
    kit.step().step();
    assert!(!kit.kernel.panel(OWNER).locked);
    kit.move_hand(in_front())
        .drag_panel(Vec3::new(0.2, 0.1, -0.6));
    let moved = offset(&kit);
    assert!(!moved.position.abs_diff_eq(start.position, 1e-3));
    kit.hand(Hand::Left)
        .move_hand(Pose::IDENTITY)
        .hand(Hand::Right);
    assert!(
        kit.kernel
            .panel(OWNER)
            .pose
            .position
            .abs_diff_eq(moved.position, 1e-4)
    );
    kit.hand(Hand::Left)
        .move_hand(raised_left())
        .hand(Hand::Right);
    let (pose, size) = (kit.kernel.panel(OWNER).pose, kit.kernel.panel(OWNER).size);

    // Grab it again and resize it (trigger held, hand pushed forward), then the dashboard goes away mid-grab: the grab is
    // undone, and the panel is back in the hand where it was, at its old size.
    // The drags above carried the right hand along; bring it back in front of the panel first.
    let res = kit.kernel.panel(OWNER).resolution;
    kit.move_hand(in_front())
        .point_at(Vec2::new(res.0 as f32, res.1 as f32) / 2.0)
        .press(Action::Grab)
        .press(Action::Select);
    for _ in 0..10 {
        let aim = kit
            .kernel
            .controllers()
            .iter()
            .find(|c| c.hand == Hand::Right)
            .unwrap()
            .aim;
        kit.move_hand(Pose::new(
            aim.position + aim.orientation * Vec3::NEG_Z * 0.02,
            aim.orientation,
        ));
    }
    assert!(kit.kernel.panel(OWNER).size.x > size.x * 1.1, "resized");
    kit.kernel.apply(0, PanelCommand::Hide(true));
    kit.step().step();
    assert!(kit.kernel.panel(OWNER).locked);
    assert_eq!(kit.kernel.panel(OWNER).size, size);
    assert_eq!(offset(&kit), moved);
    let p = kit.kernel.panel(OWNER).pose;
    assert!(
        p.position.abs_diff_eq(pose.position, 1e-4),
        "{p:?} {pose:?}"
    );
    kit.release(Action::Select).release(Action::Grab);
    assert_eq!(offset(&kit), moved);
}

#[gpui::test]
fn a_held_panel_follows_only_the_grabbing_controller_until_detached(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, cx| {
        cx.default_global::<ui::PanelControl>().dock = Some((0, 0.0));
        Testing::new(0)
    });
    kit.kernel.set(kernel::Setting::PointerSmoothing(0.0));
    hold_in_left_hand(&mut kit);
    kit.step();
    assert!(
        !kit.kernel.panel(OWNER).grab_faces_hmd(),
        "手に装着中は HMD 方向を考慮しない"
    );

    // 右手で掴んでロール・ピッチ回転させると、HMD 方向を向かずコントローラの回転にだけ従う。
    let res = kit.kernel.panel(OWNER).resolution;
    let center = Vec2::new(res.0 as f32, res.1 as f32) / 2.0;
    kit.panel(OWNER)
        .move_hand(in_front())
        .point_at(center)
        .press(Action::Grab);
    let start_aim = kit
        .kernel
        .controllers()
        .iter()
        .find(|c| c.hand == Hand::Right)
        .unwrap()
        .aim;
    let initial_pose = kit.kernel.panel(OWNER).pose;

    let moved_aim = Pose::new(
        start_aim.position + Vec3::new(0.15, 0.05, -0.05),
        start_aim.orientation * Quat::from_rotation_z(0.8) * Quat::from_rotation_x(0.35),
    );
    kit.move_hand(moved_aim);
    for _ in 0..60 {
        kit.step();
    }
    let expected = moved_aim * (start_aim.inverse() * initial_pose);
    let actual = kit.kernel.panel(OWNER).pose;
    assert!(
        actual.position.abs_diff_eq(expected.position, 1e-4),
        "pos: {actual:?} vs {expected:?}"
    );
    assert!(
        actual.orientation.angle_between(expected.orientation) < 1e-3,
        "rot: {actual:?} vs {expected:?}"
    );
    // 掴んだまま HMD を移動させても、HMD 方向を考慮せず姿勢が変わらない。
    kit.kernel.subsystems.backend.frame.hmd =
        Pose::new(Vec3::new(0.8, 0.4, 0.3), Quat::from_rotation_y(0.6));
    for _ in 0..30 {
        kit.step();
    }
    let after_hmd_move = kit.kernel.panel(OWNER).pose;
    assert!(
        after_hmd_move.position.abs_diff_eq(expected.position, 1e-4),
        "HMD 移動で位置が変わらない: {after_hmd_move:?} vs {expected:?}"
    );
    assert!(
        after_hmd_move
            .orientation
            .angle_between(expected.orientation)
            < 1e-3,
        "HMD 移動で回転が変わらない: {after_hmd_move:?} vs {expected:?}"
    );
    kit.kernel.subsystems.backend.frame.hmd = Pose::IDENTITY;
    kit.release(Action::Grab);

    // 手から外すと HMD 考慮が再び有効になり、掴んでロール回転させても HMD 方向を向いて水平を保つ。
    kit.panel(BAR).click("nav-more").step();
    kit.panel(PLACE + 1).hover("nav-place").step();
    kit.panel(PLACE + 2).click("hand-detach").step().step();
    assert_eq!(kit.kernel.panel(OWNER).attached, None);
    assert!(
        kit.kernel.panel(OWNER).grab_faces_hmd(),
        "手から外れると HMD 考慮が有効に戻る"
    );

    kit.panel(OWNER)
        .move_hand(Pose::IDENTITY)
        .point_at(center)
        .press(Action::Grab);
    let detached_aim = kit
        .kernel
        .controllers()
        .iter()
        .find(|c| c.hand == Hand::Right)
        .unwrap()
        .aim;
    let rolled = Pose::new(
        detached_aim.position + Vec3::new(0.2, 0.1, 0.0),
        detached_aim.orientation * Quat::from_rotation_z(0.9),
    );
    kit.move_hand(rolled);
    for _ in 0..60 {
        kit.step();
    }
    let after = kit.kernel.panel(OWNER).pose;
    assert!(
        (after.orientation * Vec3::X).y.abs() < 1e-4,
        "手以外のコンテキストでは水平に保たれる: {:?}",
        after.orientation * Vec3::X
    );
    // 手から外れた状態では、掴んだまま HMD を動かすと HMD 方向へ追従して回転する。
    kit.kernel.subsystems.backend.frame.hmd = Pose::new(Vec3::new(1.0, 0.5, 0.0), Quat::IDENTITY);
    for _ in 0..60 {
        kit.step();
    }
    let after_detached_hmd_move = kit.kernel.panel(OWNER).pose;
    assert!(
        after
            .orientation
            .angle_between(after_detached_hmd_move.orientation)
            > 0.2,
        "手から外れた状態では HMD 移動に追従して回転する: {after:?} -> {after_detached_hmd_move:?}"
    );
    kit.release(Action::Grab);
}
