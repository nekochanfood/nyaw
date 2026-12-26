use super::*;
use crate::test_util::*;
use kernel::vr::{Quat, mock::MockBackend};
use kernel::{Hand, Parent, Subsystems, Vec2};

fn portals(ov: &mut Overlay) -> &mut HashMap<PanelId, Portal> {
    &mut ov.gestures_mut().get::<HandPortal>().0
}

/// パネルの画像が届き、現れ終わった状態にする。
fn visible(vr: &mut Subsystems<MockBackend>, ov: &mut Overlay, id: PanelId) {
    ov.submit(&mut vr.backend, id, 1, 1, &[200, 100, 50, 255]);
    ov.set_animated(&mut vr.backend, id, false);
    ov.set_animated(&mut vr.backend, id, true);
}

/// 手に持つときは、元の所で下へ抜けながら消え、手に移って下から現れる（ポータル）。途中の移動は見せない。
#[test]
fn taking_it_in_hand_goes_through_the_portal() {
    let (mut vr, mut ov) = setup();
    visible(&mut vr, &mut ov, 0);
    controller(
        &mut vr,
        Pose::new(Vec3::new(0.3, -0.5, -0.3), Quat::IDENTITY),
        &[],
    );
    let before = ov.panel(0).pose;
    let size = ov.panel(0).displayed_size();
    portals(&mut ov);
    ov.attach_to_hand(&mut vr.backend, 0, Hand::Right);
    assert!(portals(&mut ov).contains_key(&0));
    ov.tick(&mut vr);
    // 消える側: 元の姿勢と大きさのまま、下へ動いて薄れる。
    let p = ov.panel(0);
    let view = p.view.expect("portal");
    assert_eq!(view.pose, Some(before));
    assert!(p.displayed_size().abs_diff_eq(size, 1e-4));
    assert!(view.opacity <= 1.0 && view.bar == 0.0);
    // 現れる側: 手の所へ一瞬で移り、元の所には戻らない。
    let half = Duration::from_millis(280);
    portals(&mut ov).get_mut(&0).unwrap().last = Instant::now() - half;
    ov.tick(&mut vr);
    let p = ov.panel(0);
    let view = p.view.expect("portal");
    assert!(view.pose.is_none() && p.pose.position.distance(before.position) > 0.5);
    assert!(p.zoom() == 1.0 && view.opacity < 1.0);
    // 終わると通常に戻る。
    portals(&mut ov).get_mut(&0).unwrap().elapsed = 1.0;
    ov.tick(&mut vr);
    let p = ov.panel(0);
    assert!(p.view.is_none() && p.zoom() == 1.0);
}

/// 手に持った画面をダッシュボードにはめるとき（逆に手へ持つときも）は、移動せずポータルで移る。
#[test]
fn docking_from_the_hand_goes_through_the_portal() {
    let (mut vr, mut ov) = setup();
    let size = Vec2::splat(0.4);
    ov.add_panel(
        &mut vr.backend,
        "screen",
        at(0.0, 0.0, -0.9),
        size,
        (40, 40),
    )
    .unwrap();
    portals(&mut ov);
    visible(&mut vr, &mut ov, 1);
    ov.attach_to_hand(&mut vr.backend, 1, Hand::Right);
    assert!(
        portals(&mut ov).remove(&1).is_some(),
        "手へ持つときもポータル"
    );
    let slot = Parent {
        panel: 0,
        carry: true,
        docked: true,
        slot: Some(0.0),
        ..Default::default()
    };
    ov.set_parent(&mut vr.backend, 1, Some(slot));
    assert!(ov.take_dock_snaps().is_empty(), "現れ始めるまで鳴らさない");
    ov.tick(&mut vr);
    assert!(ov.panel(1).view.unwrap().pose.is_some());
    let half = Duration::from_millis(280);
    portals(&mut ov).get_mut(&1).unwrap().last = Instant::now() - half;
    ov.tick(&mut vr);
    assert_eq!(ov.take_dock_snaps(), [(1, true)]);
}

/// 手に持った画面を、もう片方の手で掴んで磁石ではめたときも、ポータルで移る（磁石がはめる処理の中から始まる）。
#[test]
fn landing_by_the_magnet_starts_the_portal() {
    let (mut vr, mut ov) = setup();
    let size = Vec2::splat(0.4);
    let pose = at(0.0, 0.0, -0.9);
    ov.add_panel(&mut vr.backend, "screen", pose, size, (40, 40))
        .unwrap();
    visible(&mut vr, &mut ov, 1);
    portals(&mut ov);
    ov.gestures_mut().get::<crate::DockMagnet>();
    ov.set_dock_slot(0, Some(0.0));
    ov.set_dockable(1, true);
    // 左手は見えないので、画面は置いた所に留まる。はまる所まで運んで離す。
    ov.attach_to_hand(&mut vr.backend, 1, Hand::Left);
    portals(&mut ov).clear();
    ov.set_pose(0, at(0.0, -1.0, -0.95));
    let lift = ov.dock_pose(1).unwrap().position.y;
    ov.set_pose(0, at(0.0, -1.0 - lift, -0.95));
    let hand = |point: Vec3| Pose::new(Vec3::ZERO, Quat::from_rotation_arc(Vec3::NEG_Z, point));
    controller(&mut vr, hand(Vec3::NEG_Z), &[("squeeze/value", 1.0)]);
    ov.tick(&mut vr);
    assert_eq!(ov.held_by(Hand::Right), Some(1));
    let slot = ov.dock_pose(1).unwrap().position.normalize();
    controller(&mut vr, hand(slot), &[("squeeze/value", 1.0)]);
    settle(&mut vr, &mut ov);
    controller(&mut vr, hand(slot), &[]);
    ov.tick(&mut vr);
    assert!(ov.in_dock(1));
    assert!(portals(&mut ov).contains_key(&1));
}
