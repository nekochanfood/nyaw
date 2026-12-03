use super::*;
use crate::test_util::*;

#[test]
fn in_view_estimates_from_head_direction() {
    let (mut vr, mut ov) = setup();
    ov.tick(&mut vr);
    assert!(ov.in_view(0), "1m straight ahead");
    // 真後ろを向くと不可視。
    vr.backend.frame.hmd = Pose::new(Vec3::ZERO, Quat::from_rotation_y(std::f32::consts::PI));
    ov.tick(&mut vr);
    assert!(!ov.in_view(0));
}

#[test]
fn attached_to_hmd_follows_head_including_rotation() {
    let (mut vr, mut ov) = setup();
    ov.attach(0, Device::Hmd, at(0.0, 0.0, -0.5));
    vr.backend.frame.hmd = Pose::new(
        Vec3::new(1.0, 1.5, 0.0),
        Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
    );
    ov.tick(&mut vr);
    // 左を向いた頭の 0.5m 前方 = −X 方向。
    assert_at(&ov, &vr, Vec3::new(0.5, 1.5, 0.0));
    assert!(
        ov.panel(0)
            .pose
            .orientation
            .abs_diff_eq(vr.backend.frame.hmd.orientation, 1e-5)
    );
}

#[test]
fn attached_to_controller_follows_hand() {
    let (mut vr, mut ov) = setup();
    ov.attach(0, Device::Controller(Hand::Right), at(0.0, 0.1, 0.0));
    controller(&mut vr, at(0.3, -0.2, -0.4), &[]);
    ov.tick(&mut vr);
    assert_at(&ov, &vr, Vec3::new(0.3, -0.1, -0.4));
}

#[test]
fn attached_to_tracker_and_keeps_pose_when_lost() {
    let (mut vr, mut ov) = setup();
    ov.attach(0, Device::Tracker("waist".into()), at(0.0, 0.0, -0.2));
    vr.backend.frame.trackers = vec![("waist".into(), at(0.0, 1.0, 0.0))];
    ov.tick(&mut vr);
    assert_at(&ov, &vr, Vec3::new(0.0, 1.0, -0.2));
    vr.backend.frame.trackers.clear();
    ov.tick(&mut vr);
    assert_at(&ov, &vr, Vec3::new(0.0, 1.0, -0.2));
}

#[test]
fn detach_leaves_panel_in_place() {
    let (mut vr, mut ov) = setup();
    ov.attach(0, Device::Hmd, at(0.0, 0.0, -1.0));
    vr.backend.frame.hmd = at(2.0, 0.0, 0.0);
    ov.tick(&mut vr);
    ov.detach(0);
    vr.backend.frame.hmd = at(5.0, 0.0, 0.0);
    ov.tick(&mut vr);
    assert_at(&ov, &vr, Vec3::new(2.0, 0.0, -1.0));
}

#[test]
fn dragging_attached_panel_reanchors_offset() {
    let (mut vr, mut ov) = setup();
    ov.attach(0, Device::Hmd, at(0.0, 0.0, -1.0));
    // 右手でグラブし 1m 右へ移動後リリースする。
    controller(&mut vr, Pose::IDENTITY, &[("squeeze/value", 1.0)]);
    ov.tick(&mut vr);
    controller(&mut vr, at(1.0, 0.0, 0.0), &[("squeeze/value", 1.0)]);
    settle(&mut vr, &mut ov);
    controller(&mut vr, at(1.0, 0.0, 0.0), &[]);
    ov.tick(&mut vr);
    assert_at(&ov, &vr, Vec3::new(1.0, 0.0, -1.0));
    // 頭が移動すると新オフセットのまま追従する。
    vr.backend.frame.hmd = at(0.0, 0.5, 0.0);
    ov.tick(&mut vr);
    assert_at(&ov, &vr, Vec3::new(1.0, 0.5, -1.0));
}

/// `reach` 設定済みの取り付けパネルは、グラブで遠方へ移動しても取り付け先から指定距離でクランプされ、その位置に再取り付けされる。
#[test]
fn reach_keeps_a_dragged_attached_panel_near_its_device() {
    let (mut vr, mut ov) = setup();
    ov.attach(0, Device::Hmd, at(0.0, 0.0, -1.0));
    ov.set_reach(0, Some(1.5));
    controller(&mut vr, Pose::IDENTITY, &[("squeeze/value", 1.0)]);
    ov.tick(&mut vr);
    controller(&mut vr, at(3.0, 0.0, 0.0), &[("squeeze/value", 1.0)]);
    settle(&mut vr, &mut ov);
    let toward = Vec3::new(3.0, 0.0, -1.0).normalize() * 1.5;
    assert_at(&ov, &vr, toward);
    controller(&mut vr, at(3.0, 0.0, 0.0), &[]);
    ov.tick(&mut vr);
    vr.backend.frame.hmd = at(0.0, 0.5, 0.0);
    ov.tick(&mut vr);
    assert_at(&ov, &vr, toward + Vec3::Y * 0.5);
}

/// グラブ中にロックするとグラブが取り消され、取り付けパネルはグラブ前のオフセットに復帰する。リリース時の再取り付けは行わない。
#[test]
fn locking_mid_grab_undoes_the_grab_of_an_attached_panel() {
    let (mut vr, mut ov) = setup();
    ov.attach(0, Device::Hmd, at(0.0, 0.0, -1.0));
    controller(&mut vr, Pose::IDENTITY, &[("squeeze/value", 1.0)]);
    ov.tick(&mut vr);
    controller(&mut vr, at(1.0, 0.0, 0.0), &[("squeeze/value", 1.0)]);
    settle(&mut vr, &mut ov);
    assert_at(&ov, &vr, Vec3::new(1.0, 0.0, -1.0));
    ov.set_locked(&mut vr.backend, 0, true);
    assert!(!ov.grabbed(0));
    ov.tick(&mut vr);
    assert_at(&ov, &vr, Vec3::new(0.0, 0.0, -1.0));
    controller(&mut vr, at(1.0, 0.0, 0.0), &[]);
    ov.tick(&mut vr);
    vr.backend.frame.hmd = at(0.0, 0.5, 0.0);
    ov.tick(&mut vr);
    assert_at(&ov, &vr, Vec3::new(0.0, 0.5, -1.0));
}

/// 手持ちパネルはレーザー射出点の前方に配置され（上面視でコントローラ先端に面がある）、`HAND_TILT` 分手前に起きる。
/// パネル下端中央は面に沿って射出点から `HAND_GAP` の位置。長辺が `HAND_SIZE` を超える場合は縮小する。
#[test]
fn panel_in_hand_lies_ahead_of_the_laser_tilted_toward_the_user() {
    let (mut vr, mut ov) = setup();
    ov.attach_to_hand(&mut vr.backend, 0, Hand::Right);
    assert!(matches!(
        ov.panel(0).attached,
        Some((Device::Controller(Hand::Right), _))
    ));
    assert!(ov.panel(0).size.abs_diff_eq(Vec2::splat(HAND_SIZE), 1e-6));
    assert!((vr.backend.overlays[0].width_m - HAND_SIZE).abs() < 1e-5);
    let face = ov.panel(0).size.y / 2.0 - face_margin(ov.panel(0));
    let hand = Vec3::new(0.2, -0.3, -0.4);
    let (sin, cos) = HAND_TILT.sin_cos();
    let eq = |a: Vec3, b: Vec3| assert!(a.abs_diff_eq(b, 1e-5), "{a} != {b}");
    // 水平前方の手: 面は前方に伸び、上端（前端）が手前に起き、表面は上方やや手前を向く。
    controller(&mut vr, Pose::new(hand, Quat::IDENTITY), &[]);
    ov.tick(&mut vr);
    let p = ov.panel(0).pose;
    let up = Vec3::new(0.0, sin, -cos);
    eq(p.orientation * Vec3::Y, up);
    eq(p.orientation * Vec3::Z, Vec3::new(0.0, cos, sin));
    eq(p.position - up * face, hand + up * HAND_GAP);
    // 手を起こす（レーザーが真上）と面が立ち、上端が手前に傾き、表面が手前（+Z）を向いて正立する。
    let raised = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    controller(&mut vr, Pose::new(hand, raised), &[]);
    ov.tick(&mut vr);
    let p = ov.panel(0).pose;
    let up = Vec3::new(0.0, cos, sin);
    eq(p.orientation * Vec3::Y, up);
    eq(p.orientation * Vec3::Z, Vec3::new(0.0, -sin, cos));
    eq(p.orientation * Vec3::X, Vec3::X);
    eq(p.position - up * face, hand + up * HAND_GAP);
}

/// 元々小さいパネルは手持ち時にもサイズを維持する。
#[test]
fn small_panel_keeps_its_size_in_hand() {
    let (mut vr, mut ov) = setup();
    let small = Vec2::new(0.3, 0.2);
    let id = ov
        .add_panel(&mut vr.backend, "small", Pose::IDENTITY, small, (300, 200))
        .unwrap();
    ov.attach_to_hand(&mut vr.backend, id, Hand::Left);
    assert_eq!(ov.panel(id).size, small);
}

/// リサイズ中にロックするとサイズもグラブ前に復帰する。手持ちパネルの調整取り消し。
#[test]
fn locking_mid_grab_undoes_the_resize() {
    const RESIZE: &str = subsystems::vr::RESIZE_INPUT;
    let (mut vr, mut ov) = setup();
    ov.attach(0, Device::Hmd, at(0.0, 0.0, -1.0));
    let before = ov.panel(0).size;
    controller(&mut vr, Pose::IDENTITY, &[("squeeze/value", 1.0)]);
    ov.tick(&mut vr);
    controller(
        &mut vr,
        Pose::IDENTITY,
        &[("squeeze/value", 1.0), (RESIZE, 1.0)],
    );
    settle(&mut vr, &mut ov);
    assert!(ov.panel(0).size.x > before.x * 1.5);
    ov.set_locked(&mut vr.backend, 0, true);
    assert_eq!(ov.panel(0).size, before);
    let width = vr.backend.overlays[0].width_m;
    assert!((width - before.x).abs() < 1e-5, "{width}");
    ov.tick(&mut vr);
    assert_eq!(ov.panel(0).size, before);
    assert_at(&ov, &vr, Vec3::new(0.0, 0.0, -1.0));
}

#[test]
fn locked_panel_ignores_grab_but_still_takes_pointer() {
    let (mut vr, mut ov) = setup();
    ov.set_locked(&mut vr.backend, 0, true);
    controller(&mut vr, Pose::IDENTITY, &[("squeeze/value", 1.0)]);
    assert_eq!(
        kinds(&ov.tick(&mut vr)),
        [PointerEvent::Move {
            pos: Vec2::new(50.0, 50.0)
        }]
    );
    controller(&mut vr, at(1.0, 0.0, 0.0), &[("squeeze/value", 1.0)]);
    ov.tick(&mut vr);
    assert_at(&ov, &vr, Vec3::new(0.0, 0.0, -1.0));
}

#[test]
fn lazy_following_panel_ignores_grab_but_still_takes_pointer() {
    let (mut vr, mut ov) = setup();
    ov.set_lazy_follow(0, Some(LazyFollow::new(1.0)));
    controller(&mut vr, Pose::IDENTITY, &[("squeeze/value", 1.0)]);
    assert_eq!(
        kinds(&ov.tick(&mut vr)),
        [PointerEvent::Move {
            pos: Vec2::new(50.0, 50.0)
        }]
    );
    // 手を移動してもパネルは追従しない（グラブ不可）。LazyFollow が配置した頭の正面位置のまま。
    controller(&mut vr, at(1.0, 0.0, 0.0), &[("squeeze/value", 1.0)]);
    settle(&mut vr, &mut ov);
    assert_at(&ov, &vr, Vec3::new(0.0, 0.0, -1.0));
    // LazyFollow を解除すればグラブ可能。いったんリリースして再グラブする。
    ov.set_lazy_follow(0, None);
    controller(&mut vr, Pose::IDENTITY, &[]);
    ov.tick(&mut vr);
    controller(&mut vr, Pose::IDENTITY, &[("squeeze/value", 1.0)]);
    ov.tick(&mut vr);
    controller(&mut vr, at(1.0, 0.0, 0.0), &[("squeeze/value", 1.0)]);
    settle(&mut vr, &mut ov);
    assert_at(&ov, &vr, Vec3::new(1.0, 0.0, -1.0));
}

#[test]
fn unlocked_panel_can_be_grabbed_again() {
    let (mut vr, mut ov) = setup();
    ov.set_locked(&mut vr.backend, 0, true);
    ov.set_locked(&mut vr.backend, 0, false);
    controller(&mut vr, Pose::IDENTITY, &[("squeeze/value", 1.0)]);
    ov.tick(&mut vr);
    controller(&mut vr, at(1.0, 0.0, 0.0), &[("squeeze/value", 1.0)]);
    settle(&mut vr, &mut ov);
    assert_at(&ov, &vr, Vec3::new(1.0, 0.0, -1.0));
}

#[test]
fn locked_attached_panel_still_follows_device() {
    let (mut vr, mut ov) = setup();
    ov.attach(0, Device::Hmd, at(0.0, 0.0, -1.0));
    ov.set_locked(&mut vr.backend, 0, true);
    vr.backend.frame.hmd = at(0.0, 0.5, 0.0);
    ov.tick(&mut vr);
    assert_at(&ov, &vr, Vec3::new(0.0, 0.5, -1.0));
}

#[test]
fn pixel_to_world_inverts_hit_test() {
    let (_, ov) = setup();
    let p = ov.panel(0);
    let px = Vec2::new(10.0, 70.0);
    let target = p.pixel_to_world(px);
    let aim = Pose::new(
        Vec3::ZERO,
        Quat::from_rotation_arc(Vec3::NEG_Z, target.normalize()),
    );
    let (hit, _) = hit_test(p, &aim).unwrap();
    assert!(hit.abs_diff_eq(px, 1e-3), "{hit}");
}

/// フェードのみのパネルは非表示時にサイズ変更やスロット位置からの後退を行わない。アニメーションはコンテンツ側が担当する。
#[test]
fn a_fade_only_panel_keeps_its_size_and_place_while_it_fades() {
    let (mut vr, mut ov) = with_slot_child();
    ov.set_animated(&mut vr.backend, 1, true);
    ov.submit(&mut vr.backend, 1, 1, 1, &[200, 100, 50, 255]);
    ov.panels[1].opacity = 1.0;
    ov.animations.clear();
    ov.set_fade_only(1, true);
    let size = ov.panel(1).size;
    ov.set_hidden(&mut vr.backend, 1, true);
    assert!(!ov.glides.contains_key(&1), "後退しない");
    advance(&mut ov, &mut vr, 0.05);
    let p = ov.panel(1);
    assert!(
        p.opacity > 0.0 && p.opacity < 1.0,
        "フェード中: {}",
        p.opacity
    );
    assert_eq!(p.displayed_size(), size);
}

/// 動きを止める設定は、動いている途中のものを最終状態にし、新しいパネルにも効く。解除すると各パネルの `animated` に戻る。
#[test]
fn reduced_motion_ends_a_running_fade_and_covers_new_panels() {
    let (mut vr, mut ov) = with_slot_child();
    ov.set_animated(&mut vr.backend, 1, true);
    ov.submit(&mut vr.backend, 1, 1, 1, &[200, 100, 50, 255]);
    ov.panels[1].opacity = 1.0;
    ov.animations.clear();
    ov.set_fade_only(1, true);
    ov.set_hidden(&mut vr.backend, 1, true);
    advance(&mut ov, &mut vr, 0.05);
    assert!(ov.panel(1).opacity > 0.0, "フェードの途中");

    ov.set_reduced_motion(&mut vr.backend, true);
    assert_eq!(ov.panel(1).opacity, 0.0, "最終状態");
    assert!(!ov.panel(1).animates());
    let added = ov
        .add_panel(
            &mut vr.backend,
            "added",
            Pose::IDENTITY,
            Vec2::ONE,
            (100, 100),
        )
        .unwrap();
    assert!(!ov.panel(added).animates(), "新しいパネルも動かさない");

    ov.set_reduced_motion(&mut vr.backend, false);
    assert!(ov.panel(1).animates() && ov.panel(added).animates());
    ov.set_animated(&mut vr.backend, added, false);
    ov.set_reduced_motion(&mut vr.backend, true);
    ov.set_reduced_motion(&mut vr.backend, false);
    assert!(
        !ov.panel(added).animates(),
        "個別に無効にしたものは戻らない"
    );
}
