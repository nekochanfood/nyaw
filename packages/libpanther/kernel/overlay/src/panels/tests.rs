use super::*;
use crate::hand::SCALE_MIN;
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
    ov.attach(&mut vr.backend, 0, Device::Hmd, at(0.0, 0.0, -0.5));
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
    ov.attach(
        &mut vr.backend,
        0,
        Device::Controller(Hand::Right),
        at(0.0, 0.1, 0.0),
    );
    controller(&mut vr, at(0.3, -0.2, -0.4), &[]);
    ov.tick(&mut vr);
    assert_at(&ov, &vr, Vec3::new(0.3, -0.1, -0.4));
}

#[test]
fn attached_to_tracker_and_keeps_pose_when_lost() {
    let (mut vr, mut ov) = setup();
    ov.attach(
        &mut vr.backend,
        0,
        Device::Tracker("waist".into()),
        at(0.0, 0.0, -0.2),
    );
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
    ov.attach(&mut vr.backend, 0, Device::Hmd, at(0.0, 0.0, -1.0));
    vr.backend.frame.hmd = at(2.0, 0.0, 0.0);
    ov.tick(&mut vr);
    ov.detach(&mut vr.backend, 0);
    vr.backend.frame.hmd = at(5.0, 0.0, 0.0);
    ov.tick(&mut vr);
    assert_at(&ov, &vr, Vec3::new(2.0, 0.0, -1.0));
}

#[test]
fn dragging_attached_panel_reanchors_offset() {
    let (mut vr, mut ov) = setup();
    ov.attach(&mut vr.backend, 0, Device::Hmd, at(0.0, 0.0, -1.0));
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
    ov.attach(&mut vr.backend, 0, Device::Hmd, at(0.0, 0.0, -1.0));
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
    ov.attach(&mut vr.backend, 0, Device::Hmd, at(0.0, 0.0, -1.0));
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
/// パネル下端中央は面に沿って射出点から `HAND_GAP` の位置。大きさは手の空間の縮尺（`HAND_SCALE`）になる。
#[test]
fn panel_in_hand_lies_ahead_of_the_laser_tilted_toward_the_user() {
    let (mut vr, mut ov) = setup();
    ov.attach_to_hand(&mut vr.backend, 0, Hand::Right);
    assert!(matches!(
        ov.panel(0).attached,
        Some((Device::Controller(Hand::Right), _))
    ));
    assert!(ov.panel(0).size.abs_diff_eq(Vec2::splat(HAND_SCALE), 1e-6));
    assert!((vr.backend.overlays[0].width_m - HAND_SCALE).abs() < 1e-5);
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

/// 手の空間は縮尺の違う世界: どのパネルも同じ比率で縮み（小さいパネルも）、手から外すと元の大きさに戻る。
/// 何度行き来しても、持ち替えても、比率は重ならない。
#[test]
fn the_hand_is_a_smaller_space_and_leaving_it_restores_the_size() {
    let (mut vr, mut ov) = setup();
    for size in [Vec2::new(1.365, 0.768), Vec2::new(0.3, 0.2)] {
        let id = ov
            .add_panel(&mut vr.backend, "p", Pose::IDENTITY, size, (300, 200))
            .unwrap();
        for _ in 0..3 {
            ov.attach_to_hand(&mut vr.backend, id, Hand::Left);
            ov.attach_to_hand(&mut vr.backend, id, Hand::Right);
            assert!(ov.panel(id).size.abs_diff_eq(size * HAND_SCALE, 1e-5));
            let width = vr.backend.overlays[id].width_m;
            assert!(
                (width - ov.panel(id).displayed_size().x).abs() < 1e-5,
                "{width}"
            );
            ov.detach(&mut vr.backend, id);
            assert!(ov.panel(id).size.abs_diff_eq(size, 1e-5));
            let width = vr.backend.overlays[id].width_m;
            assert!(
                (width - ov.panel(id).displayed_size().x).abs() < 1e-5,
                "{width}"
            );
        }
        // デバイスへの直接の取り付けは手の空間ではない（等倍）。
        ov.attach_to_hand(&mut vr.backend, id, Hand::Left);
        ov.attach(&mut vr.backend, id, Device::Hmd, at(0.0, 0.0, -1.0));
        assert!(ov.panel(id).size.abs_diff_eq(size, 1e-5));
    }
}

/// 手からドックへはめると、はめる場所の空間の大きさになる。取り付けたまま独立の指定（格納）を受けても手の空間のまま。
#[test]
fn docking_a_held_panel_gives_it_the_dock_size() {
    let (mut vr, mut ov) = with_slot_child();
    let size = ov.panel(1).size;
    let dock = ov.panel(1).parent.unwrap();
    ov.set_parent(&mut vr.backend, 1, None);
    ov.attach_to_hand(&mut vr.backend, 1, Hand::Left);
    ov.set_parent(&mut vr.backend, 1, None);
    assert!(ov.panel(1).size.abs_diff_eq(size * HAND_SCALE, 1e-5));
    ov.set_parent(&mut vr.backend, 1, Some(dock));
    assert!(ov.panel(1).attached.is_none());
    assert!(
        ov.panel(1).size.abs_diff_eq(size, 1e-5),
        "{}",
        ov.panel(1).size
    );
}

/// 手の中で変えた大きさは、手の空間の中の大きさの変化として、外へ出ても比率のまま残る。大きさの上限・下限は等倍の空間の
/// 値で掛かる（手の中では縮尺を掛けた値。手の中の小さいパネルを、下限が勝手に広げない）。
#[test]
fn resizing_in_the_hand_carries_over_to_the_world() {
    const RESIZE: &str = vr::RESIZE_INPUT;
    let (mut vr, mut ov) = setup();
    let before = ov.panel(0).size;
    ov.attach_to_hand(&mut vr.backend, 0, Hand::Left);
    let held = ov.panel(0).size;
    let resize = |vr: &mut Subsystems<MockBackend>, ov: &mut Overlay, v: f32, ticks: usize| {
        controller(vr, Pose::IDENTITY, &[("squeeze/value", 1.0), (RESIZE, v)]);
        for _ in 0..ticks {
            ov.tick(vr);
        }
    };
    controller(&mut vr, Pose::IDENTITY, &[("squeeze/value", 1.0)]);
    ov.tick(&mut vr);
    resize(&mut vr, &mut ov, 1.0, 50);
    let grown = ov.panel(0).size.x / held.x;
    assert!(grown > 1.5, "{grown}");
    // 下限まで縮める。
    resize(&mut vr, &mut ov, -1.0, 1000);
    let min = ov.panel(0).size.x;
    assert!((min - SCALE_MIN * HAND_SCALE).abs() < 1e-5, "{min}");
    resize(&mut vr, &mut ov, 1.0, 50);
    let ratio = ov.panel(0).size.x / held.x;
    controller(&mut vr, Pose::IDENTITY, &[]);
    ov.tick(&mut vr);
    ov.detach(&mut vr.backend, 0);
    assert!((ov.panel(0).size.x / before.x - ratio).abs() < 1e-4);
}

/// 掴んでいる途中で手から外れ、そのあとロックで取り消しても、戻る大きさは今いる空間のもの。
#[test]
fn locking_after_leaving_the_hand_mid_grab_keeps_the_world_size() {
    let (mut vr, mut ov) = setup();
    let before = ov.panel(0).size;
    ov.attach_to_hand(&mut vr.backend, 0, Hand::Left);
    controller(&mut vr, Pose::IDENTITY, &[("squeeze/value", 1.0)]);
    ov.tick(&mut vr);
    assert!(ov.grabbed(0));
    ov.detach(&mut vr.backend, 0);
    ov.set_locked(&mut vr.backend, 0, true);
    assert!(
        ov.panel(0).size.abs_diff_eq(before, 1e-5),
        "{}",
        ov.panel(0).size
    );
}

/// 手に持ったパネルの子（ダイアログ）は同じ空間に入る: 持つ前から開いていても、持ってから開いても。大きさと親からの位置が
/// 一緒に変わる。ポップオーバーはナビゲーションバーに合わせた大きさなので変えない。
#[test]
fn children_share_the_space_of_a_held_panel() {
    let (mut vr, mut ov) = with_child(true);
    let size = ov.panel(1).size;
    let offset = ov.panel(0).pose.inverse() * ov.panel(1).pose;
    ov.attach_to_hand(&mut vr.backend, 0, Hand::Left);
    ov.tick(&mut vr);
    let from = |ov: &Overlay, id: PanelId| ov.panel(0).pose.inverse() * ov.panel(id).unlifted();
    assert!(ov.panel(1).size.abs_diff_eq(size * HAND_SCALE, 1e-5));
    assert!(
        from(&ov, 1)
            .position
            .abs_diff_eq(offset.position * HAND_SCALE, 1e-5)
    );
    let mut open = |ov: &mut Overlay, popover: bool| {
        let pose = ov.panel(0).pose * at(0.0, 0.0, 0.1);
        let id = ov
            .add_panel(&mut vr.backend, "late", pose, size, (40, 40))
            .unwrap();
        let parent = Parent {
            panel: 0,
            carry: true,
            dismiss: popover,
            docked: popover,
            ..Default::default()
        };
        ov.set_parent(&mut vr.backend, id, Some(parent));
        id
    };
    let (dialog, popover) = (open(&mut ov, false), open(&mut ov, true));
    ov.tick(&mut vr);
    assert!(ov.panel(dialog).size.abs_diff_eq(size * HAND_SCALE, 1e-5));
    assert!(
        from(&ov, dialog)
            .position
            .abs_diff_eq(Vec3::Z * 0.1 * HAND_SCALE, 1e-5)
    );
    assert_eq!(ov.panel(popover).size, size);
    ov.detach(&mut vr.backend, 0);
    ov.tick(&mut vr);
    assert!(ov.panel(1).size.abs_diff_eq(size, 1e-5));
    assert!(ov.panel(dialog).size.abs_diff_eq(size, 1e-5));
    assert!(from(&ov, 1).position.abs_diff_eq(offset.position, 1e-5));
    assert_eq!(ov.panel(popover).size, size);
    // 開いたままのポップオーバー（「手に持つ」を選んだメニュー）も、持ち主と一緒には変えない。
    ov.attach_to_hand(&mut vr.backend, 0, Hand::Left);
    assert_eq!(ov.panel(popover).size, size);
    // 手に持ったパネルから独立した子は、等倍の空間に戻る。
    ov.set_parent(&mut vr.backend, 1, None);
    assert!(ov.panel(1).size.abs_diff_eq(size, 1e-5));
}

/// 手に持っている間に指定する長さ（高さ合わせ・グラブ基準）も、手の空間の長さになる。
#[test]
fn lengths_given_to_a_held_panel_are_in_hand_space() {
    let (mut vr, mut ov) = setup();
    ov.set_grab_anchor(0, Some(at(0.0, -0.4, 0.0)));
    ov.attach_to_hand(&mut vr.backend, 0, Hand::Left);
    assert!((ov.panel(0).grab_anchor.unwrap().position.y + 0.4 * HAND_SCALE).abs() < 1e-6);
    ov.fit_height(&mut vr.backend, 0, 0.5);
    assert!((ov.panel(0).size.y - 0.5 * HAND_SCALE).abs() < 1e-6);
    ov.set_grab_anchor(0, Some(at(0.0, -0.2, 0.0)));
    assert!((ov.panel(0).grab_anchor.unwrap().position.y + 0.2 * HAND_SCALE).abs() < 1e-6);
    ov.detach(&mut vr.backend, 0);
    assert!((ov.panel(0).size.y - 0.5).abs() < 1e-6);
    assert!((ov.panel(0).grab_anchor.unwrap().position.y + 0.2).abs() < 1e-6);
}

/// リサイズ中にロックするとサイズもグラブ前に復帰する。手持ちパネルの調整取り消し。
#[test]
fn locking_mid_grab_undoes_the_resize() {
    const RESIZE: &str = vr::RESIZE_INPUT;
    let (mut vr, mut ov) = setup();
    ov.attach(&mut vr.backend, 0, Device::Hmd, at(0.0, 0.0, -1.0));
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
    ov.attach(&mut vr.backend, 0, Device::Hmd, at(0.0, 0.0, -1.0));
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

/// 見えているパネル（アニメーションあり）にして、空間を移る動きを見られるようにする。
fn visible(vr: &mut Subsystems<MockBackend>, ov: &mut Overlay) {
    ov.set_animated(&mut vr.backend, 0, true);
    ov.submit(&mut vr.backend, 0, 1, 1, &[200, 100, 50, 255]);
    ov.panels[0].opacity = 1.0;
    ov.animations.clear();
}

/// 手から外すとき、大きさは移動しながら変わる。外した瞬間に目の前で大きくならず、終わると等倍の大きさになる。
#[test]
fn leaving_the_hand_grows_while_moving_not_at_once() {
    let (mut vr, mut ov) = setup();
    visible(&mut vr, &mut ov);
    ov.attach_to_hand(&mut vr.backend, 0, Hand::Left);
    advance(&mut ov, &mut vr, 10.0);
    ov.tick(&mut vr);
    let held = ov.panel(0).displayed_size();
    ov.detach(&mut vr.backend, 0);
    assert!(ov.panel(0).size.x > held.x, "実寸は等倍に戻る");
    assert!(
        ov.panel(0).displayed_size().abs_diff_eq(held, 1e-4),
        "見た目は手の中の大きさのまま始まる"
    );
    advance(&mut ov, &mut vr, 0.1);
    let mid = ov.panel(0).displayed_size().x;
    assert!(mid > held.x && mid < ov.panel(0).size.x, "{mid}");
    advance(&mut ov, &mut vr, 10.0);
    assert!(
        ov.panel(0)
            .displayed_size()
            .abs_diff_eq(ov.panel(0).size, 1e-4)
    );
}

/// 手から空中へ放すと、頭から見た見かけの大きさを保つ距離まで遠ざかる。手元で大きくならない。
#[test]
fn releasing_into_the_air_keeps_the_distance_from_the_head() {
    let (mut vr, mut ov) = setup();
    visible(&mut vr, &mut ov);
    controller(&mut vr, Pose::IDENTITY, &[]);
    ov.attach_to_hand(&mut vr.backend, 0, Hand::Right);
    advance(&mut ov, &mut vr, 10.0);
    ov.tick(&mut vr);
    for _ in 0..3 {
        finish_glide(&mut ov);
        ov.tick(&mut vr);
    }
    let eye = ov.hmd.position;
    let near = ov.panel(0).pose.position.distance(eye);
    assert!(near > 0.0 && near < 0.6, "{near}");
    ov.detach(&mut vr.backend, 0);
    for _ in 0..3 {
        finish_glide(&mut ov);
        ov.tick(&mut vr);
    }
    let far = ov.panel(0).pose.position.distance(eye);
    assert!(
        (far / near - 1.0 / HAND_SCALE).abs() < 0.05,
        "{near} -> {far}"
    );
}

/// 移動のトランジションを完了させる。
fn finish_glide(ov: &mut Overlay) {
    let now = Instant::now();
    for g in ov.glides.values_mut() {
        g.last = now - std::time::Duration::from_secs(10);
    }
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

/// 表示を限っている間は、残したパネル以外が隠れ、残したパネルも指せない。戻すと、各パネルの非表示要求どおりに戻る。
#[test]
fn isolation_hides_the_rest_and_stops_pointing() {
    let (mut vr, mut ov) = setup();
    let other = ov
        .add_panel(
            &mut vr.backend,
            "other",
            at(2.0, 0.0, -1.0),
            Vec2::new(1.0, 1.0),
            (100, 100),
        )
        .unwrap();
    controller(&mut vr, Pose::IDENTITY, &[]);
    assert!(!kinds(&ov.tick(&mut vr)).is_empty(), "限る前は指せる");
    ov.set_isolation(&mut vr.backend, Some(vec![0]));
    assert!(!ov.panel(0).hidden && ov.panel(other).hidden);
    let events = ov.tick(&mut vr);
    assert!(
        events
            .iter()
            .all(|e| e.event == PointerEvent::Leave && e.panel == 0),
        "残したパネルも指せない: {events:?}"
    );
    assert!(kinds(&ov.tick(&mut vr)).is_empty());
    let late = ov
        .add_panel(
            &mut vr.backend,
            "late",
            at(-2.0, 0.0, -1.0),
            Vec2::new(1.0, 1.0),
            (100, 100),
        )
        .unwrap();
    ov.tick(&mut vr);
    assert!(ov.panel(late).hidden, "限っている間に開いたパネルも隠す");
    ov.set_hidden(&mut vr.backend, other, true);
    ov.set_isolation(&mut vr.backend, None);
    assert!(ov.panel(other).hidden, "パネル自身の非表示要求は残る");
    assert!(!ov.panel(late).hidden && !ov.panel(0).hidden);
}

/// 呼び出しを終えると、呼び出しに従う独立したパネルだけが隠れる。次に呼び出すと、頭を回した分だけ頭の周りを回った所に、
/// 頭へ向いたまま出る。パネル自身の非表示要求は残る。
#[test]
fn summon_hides_followers_and_brings_them_before_the_new_head() {
    let (mut vr, mut ov) = setup();
    let add = |ov: &mut Overlay, vr: &mut Subsystems<MockBackend>, key: &str| {
        ov.add_panel(
            &mut vr.backend,
            key,
            at(0.0, 0.0, -1.0),
            Vec2::ONE,
            (100, 100),
        )
        .unwrap()
    };
    let (stays, own, worn) = (
        add(&mut ov, &mut vr, "stays"),
        add(&mut ov, &mut vr, "own"),
        add(&mut ov, &mut vr, "worn"),
    );
    for id in [0, own, worn] {
        ov.set_follow_summon(&mut vr.backend, id, true);
    }
    ov.attach(&mut vr.backend, worn, Device::Hmd, at(0.0, 0.0, -0.5));
    let facing = ov.panel(0).pose.orientation;
    ov.set_summoned(&mut vr.backend, true, Pose::IDENTITY);
    ov.set_summoned(&mut vr.backend, false, Pose::IDENTITY);
    assert!(ov.panel(0).hidden && ov.panel(own).hidden);
    assert!(!ov.panel(stays).hidden, "従わないパネルは残る");
    assert!(!ov.panel(worn).hidden, "取り付けたパネルは残る");

    ov.set_hidden(&mut vr.backend, own, true);
    let turned = Pose::new(
        Vec3::new(1.0, 1.5, 0.0),
        Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
    );
    ov.set_summoned(&mut vr.backend, true, turned);
    let p = ov.panel(0);
    assert!(!p.hidden);
    // 左を向いた頭の 1m 前方 = −X 方向。向きも頭と同じだけ回る。
    assert!(
        p.pose.position.distance(Vec3::new(0.0, 1.5, 0.0)) < 1e-4,
        "{:?}",
        p.pose
    );
    assert!(
        p.pose.orientation.dot(turned.orientation * facing).abs() > 0.99999,
        "{:?}",
        p.pose
    );
    assert!(ov.panel(own).hidden, "パネル自身の非表示要求は残る");
}

/// 掴んだ子と一緒に動く親は、呼び出しを終えても隠さない（隠すと、掴んでいる子も一緒に隠れて掴みが外れる）。
#[test]
fn ending_the_summon_keeps_the_parent_of_a_held_child() {
    let (mut vr, mut ov) = with_child(true);
    ov.set_follow_summon(&mut vr.backend, 0, true);
    ov.set_summoned(&mut vr.backend, true, Pose::IDENTITY);
    controller(&mut vr, Pose::IDENTITY, &[("squeeze/value", 1.0)]);
    ov.tick(&mut vr);
    assert!(ov.grabbed(1) && !ov.grabbed(0));
    ov.set_summoned(&mut vr.backend, false, Pose::IDENTITY);
    assert!(!ov.panel(0).hidden && !ov.panel(1).hidden);
}

/// 従わなくしたら、隠していてもその場で出す。
#[test]
fn leaving_the_summon_shows_a_stashed_panel_in_place() {
    let (mut vr, mut ov) = setup();
    ov.set_follow_summon(&mut vr.backend, 0, true);
    ov.set_summoned(&mut vr.backend, true, Pose::IDENTITY);
    ov.set_summoned(&mut vr.backend, false, Pose::IDENTITY);
    let pose = ov.panel(0).pose;
    ov.set_follow_summon(&mut vr.backend, 0, false);
    assert!(!ov.panel(0).hidden);
    assert_eq!(ov.panel(0).pose, pose);
}

/// 呼び出しを終えた後に、隠れた親から外れた画面は、隠れたまま次の呼び出しで頭の前に出る。
#[test]
fn a_panel_undocked_after_the_summon_waits_for_the_next_one() {
    let (mut vr, mut ov) = with_slot_child();
    ov.set_follow_summon(&mut vr.backend, 1, true);
    ov.set_summoned(&mut vr.backend, true, Pose::IDENTITY);
    let docked = ov.panel(1).pose;
    ov.set_summoned(&mut vr.backend, false, Pose::IDENTITY);
    ov.set_hidden(&mut vr.backend, 0, true);
    ov.set_parent(&mut vr.backend, 1, None);
    assert!(ov.panel(1).hidden, "1 枚だけ残って見えない");
    ov.set_summoned(&mut vr.backend, true, Pose::IDENTITY);
    assert!(!ov.panel(1).hidden);
    let back = ov.panel(1).pose.position;
    assert!(back.abs_diff_eq(docked.position, 1e-4), "{back}");
}
