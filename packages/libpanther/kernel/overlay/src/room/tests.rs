use super::*;
use crate::test_util::*;

/// 呼び出しに従う 1m 四方のパネルを `pose` に足す。
fn add(vr: &mut Subsystems<MockBackend>, ov: &mut Overlay, pose: Pose) -> PanelId {
    let id = ov
        .add_panel(&mut vr.backend, "other", pose, Vec2::ONE, (100, 100))
        .unwrap();
    ov.set_follow_summon(&mut vr.backend, id, true);
    id
}

/// 同じ所のパネルは間隔だけ奥へ、その奥にあったパネルはさらに奥へ押す。もう一度呼んでも動かさない。
#[test]
fn colliding_panels_line_up_behind_the_new_one() {
    let (mut vr, mut ov) = setup();
    let same = add(&mut vr, &mut ov, at(0.1, 0.0, -1.0));
    let behind = add(&mut vr, &mut ov, at(0.0, 0.1, -1.2));
    for _ in 0..2 {
        ov.make_room(0, 0.15);
        assert_eq!(ov.panel(0).pose, at(0.0, 0.0, -1.0), "出したものは動かない");
        let pose = |id: PanelId| ov.panel(id).pose.position;
        assert!(pose(same).abs_diff_eq(Vec3::new(0.1, 0.0, -1.15), 1e-4));
        assert!(pose(behind).abs_diff_eq(Vec3::new(0.0, 0.1, -1.3), 1e-4));
    }
}

/// ぶつからないもの（横・十分に手前・十分に奥）と、動かしてはいけないもの（従わない・掴めない・隠れている）は動かさない。
#[test]
fn others_stay_where_they_are() {
    let (mut vr, mut ov) = setup();
    let poses = [
        at(1.2, 0.0, -1.0),
        at(0.0, 0.0, -0.5),
        at(0.0, 0.0, -1.5),
        at(0.0, 0.0, -1.0),
        at(0.0, 0.0, -1.0),
        at(0.0, 0.0, -1.0),
    ];
    let ids = poses.map(|pose| add(&mut vr, &mut ov, pose));
    ov.set_follow_summon(&mut vr.backend, ids[3], false);
    ov.set_locked(&mut vr.backend, ids[4], true);
    ov.set_hidden(&mut vr.backend, ids[5], true);
    ov.make_room(0, 0.15);
    for (id, pose) in ids.into_iter().zip(poses) {
        assert_eq!(ov.panel(id).pose, pose, "{id}");
    }
}

/// 描いてあるパネルは、その場で飛ばずに滑らかに押される。
#[test]
fn a_drawn_panel_glides_back() {
    let (mut vr, mut ov) = setup();
    let other = add(&mut vr, &mut ov, at(0.0, 0.0, -1.0));
    ov.submit(&mut vr.backend, other, 1, 1, &[255; 4]);
    ov.make_room(0, 0.15);
    assert_eq!(ov.panel(other).pose, at(0.0, 0.0, -1.0), "まだ動き始め");
    let to = ov.rest_pose(other).position;
    assert!(to.abs_diff_eq(Vec3::new(0.0, 0.0, -1.15), 1e-4), "{to}");
}
