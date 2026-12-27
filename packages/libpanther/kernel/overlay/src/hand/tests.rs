use super::*;
use crate::test_util::*;

/// レーザーを素通りさせたパネルでは、その前面レイヤー（キャプチャー元のメニューなど）も素通りする。
#[test]
fn a_child_over_a_pass_through_parent_lets_the_laser_through() {
    let (mut vr, mut ov) = setup();
    let popup = ov
        .add_panel(
            &mut vr.backend,
            "popup",
            at(0.0, 0.0, -1.0),
            Vec2::new(0.5, 0.5),
            (50, 50),
        )
        .unwrap();
    ov.set_parent(
        &mut vr.backend,
        popup,
        Some(Parent {
            panel: 0,
            over: Some([0.25, 0.25, 0.5, 0.5]),
            ..Default::default()
        }),
    );
    controller(&mut vr, Pose::IDENTITY, &[]);
    ov.tick(&mut vr);
    assert!(ov.pointed(popup));
    ov.set_pass_through(0, true);
    ov.tick(&mut vr);
    assert!(!ov.pointed(popup) && !ov.pointed(0));
}

/// レーザーを素通りさせたパネルとその前面レイヤーは、キャプチャーするパネルを押したまま運ぶ先（`drag_over`）にもならない。
#[test]
fn a_captured_drag_skips_pass_through_panels() {
    let (mut vr, mut ov) = setup();
    let mut add = |ov: &mut Overlay, name, size| {
        ov.add_panel(
            &mut vr.backend,
            name,
            at(2.0, 0.0, -1.0),
            Vec2::splat(size),
            (100, 100),
        )
        .unwrap()
    };
    let other = add(&mut ov, "other", 1.0);
    let popup = add(&mut ov, "popup", 0.5);
    ov.set_parent(
        &mut vr.backend,
        popup,
        Some(Parent {
            panel: other,
            over: Some([0.25, 0.25, 0.5, 0.5]),
            ..Default::default()
        }),
    );
    for id in [0, other, popup] {
        ov.set_panel_capture(id, true);
    }
    let trigger = [("trigger/value", 1.0)];
    controller(&mut vr, at(0.0, 0.0, 0.0), &trigger);
    ov.tick(&mut vr);
    controller(&mut vr, at(2.0, 0.0, 0.0), &trigger);
    ov.tick(&mut vr);
    assert_eq!(ov.drag_over(Hand::Right).map(|o| o.0), Some(popup));
    ov.set_pass_through(other, true);
    ov.tick(&mut vr);
    assert_eq!(ov.drag_over(Hand::Right), None);
}

#[test]
fn laser_click_on_panel() {
    let (mut vr, mut ov) = setup();
    let center = Vec2::new(50.0, 50.0);
    controller(&mut vr, Pose::IDENTITY, &[("trigger/value", 1.0)]);
    assert_eq!(
        kinds(&ov.tick(&mut vr)),
        [
            PointerEvent::Move { pos: center },
            PointerEvent::Down { pos: center }
        ]
    );
    controller(&mut vr, Pose::IDENTITY, &[]);
    assert_eq!(
        kinds(&ov.tick(&mut vr)),
        [
            PointerEvent::Move { pos: center },
            PointerEvent::Up { pos: center }
        ]
    );
}

#[test]
fn small_shake_while_pressed_keeps_the_press_point() {
    let (mut vr, mut ov) = setup();
    let center = Vec2::new(50.0, 50.0);
    controller(&mut vr, Pose::IDENTITY, &[("trigger/value", 1.0)]);
    ov.tick(&mut vr);
    // 1cm（約 0.6°）ずれて離しても、押した所で離したことになる。
    let shaken = at(0.01, 0.0, 0.0);
    controller(&mut vr, shaken, &[("trigger/value", 1.0)]);
    assert_eq!(
        kinds(&ov.tick(&mut vr)),
        [PointerEvent::Move { pos: center }]
    );
    controller(&mut vr, shaken, &[]);
    assert_eq!(
        kinds(&ov.tick(&mut vr)),
        [
            PointerEvent::Move { pos: center },
            PointerEvent::Up { pos: center }
        ]
    );
    // 離した後は手ブレのままの位置を指す。
    assert_eq!(
        kinds(&ov.tick(&mut vr)),
        [PointerEvent::Move {
            pos: Vec2::new(51.0, 50.0)
        }]
    );
    // 大きく動かすと、押したままでも追う。
    controller(&mut vr, Pose::IDENTITY, &[("trigger/value", 1.0)]);
    ov.tick(&mut vr);
    controller(&mut vr, at(0.1, 0.0, 0.0), &[("trigger/value", 1.0)]);
    assert!((move_x(&ov.tick(&mut vr)) - 60.0).abs() < 1e-3);
}

#[test]
fn panel_is_not_hit_from_behind() {
    let (mut vr, mut ov) = setup();
    // パネル（z = -1、表は +Z）の裏側（z = -2）から +Z へ向けて指しても、当たらない。
    let behind = Pose::new(
        Vec3::new(0.0, 0.0, -2.0),
        Quat::from_rotation_y(std::f32::consts::PI),
    );
    controller(&mut vr, behind, &[("trigger/value", 1.0)]);
    assert_eq!(kinds(&ov.tick(&mut vr)), []);
}

#[test]
fn hit_maps_to_top_left_pixels_and_leave() {
    let (mut vr, mut ov) = setup();
    controller(
        &mut vr,
        Pose::new(Vec3::new(-0.25, 0.25, 0.0), Quat::IDENTITY),
        &[],
    );
    assert_eq!(
        kinds(&ov.tick(&mut vr)),
        [PointerEvent::Move {
            pos: Vec2::new(25.0, 25.0)
        }]
    );
    controller(
        &mut vr,
        Pose::new(Vec3::new(5.0, 0.0, 0.0), Quat::IDENTITY),
        &[],
    );
    assert_eq!(kinds(&ov.tick(&mut vr)), [PointerEvent::Leave]);
}

/// 何も描いていない上端の空きは、レーザーが素通りする。
#[test]
fn the_open_top_lets_the_laser_through() {
    let (mut vr, mut ov) = setup();
    controller(
        &mut vr,
        Pose::new(Vec3::new(-0.25, 0.25, 0.0), Quat::IDENTITY),
        &[],
    );
    ov.set_open_top(0, 30.0);
    assert_eq!(kinds(&ov.tick(&mut vr)), []);
    ov.set_open_top(0, 20.0);
    let pos = Vec2::new(25.0, 25.0);
    assert_eq!(kinds(&ov.tick(&mut vr)), [PointerEvent::Move { pos }]);
}

/// 丸いパネルは、内接円の外（角）ではレーザーが素通りし、円の中では当たる。
#[test]
fn a_round_panel_lets_the_laser_through_its_corners() {
    let (mut vr, mut ov) = setup();
    controller(
        &mut vr,
        Pose::new(Vec3::new(-0.4, 0.4, 0.0), Quat::IDENTITY),
        &[],
    );
    ov.set_round(0, Some(0.0));
    assert_eq!(kinds(&ov.tick(&mut vr)), []);
    ov.set_round(0, None);
    assert!(matches!(
        kinds(&ov.tick(&mut vr))[..],
        [PointerEvent::Move { .. }]
    ));
}

/// 丸いパネルでも、円の中（角に近い所も含む）には当たる。
#[test]
fn a_round_panel_is_hit_inside_its_circle() {
    let (mut vr, mut ov) = setup();
    controller(
        &mut vr,
        Pose::new(Vec3::new(-0.3, 0.3, 0.0), Quat::IDENTITY),
        &[],
    );
    ov.set_round(0, Some(0.0));
    assert!(matches!(
        kinds(&ov.tick(&mut vr))[..],
        [PointerEvent::Move { .. }]
    ));
}

/// 中央の空いた丸いパネルを親の面に重ねると、空いた所では親に、その外側では子に当たる。
#[test]
fn a_round_panel_lets_the_laser_through_its_center_to_the_parent() {
    let (mut vr, mut ov) = setup();
    let ring = ov
        .add_panel(
            &mut vr.backend,
            "ring",
            at(0.0, 0.0, -1.0),
            Vec2::splat(1.0),
            (100, 100),
        )
        .unwrap();
    ov.set_parent(
        &mut vr.backend,
        ring,
        Some(Parent {
            panel: 0,
            over: Some([0.0, 0.0, 1.0, 1.0]),
            ..Default::default()
        }),
    );
    ov.set_round(ring, Some(0.5));
    for (x, hit) in [(0.0, 0), (0.2, 0), (0.3, ring)] {
        controller(&mut vr, at(x, 0.0, 0.0), &[]);
        ov.tick(&mut vr);
        assert!(ov.pointed(hit), "{x}");
        assert!(!ov.pointed(ring - hit), "{x}");
    }
}

#[test]
fn emulated_pointer_is_not_smoothed() {
    let (mut vr, mut ov) = setup();
    vr.backend.frame.emulated = true;
    controller(&mut vr, Pose::IDENTITY, &[]);
    ov.tick(&mut vr);
    // 右へ向けると、手ブレ抑えなしでその場でヒット点が動く。
    let aim = Pose::new(Vec3::ZERO, Quat::from_rotation_y(-0.2));
    controller(&mut vr, aim, &[]);
    let PointerEvent::Move { pos } = ov.tick(&mut vr)[0].event else {
        panic!()
    };
    assert_eq!(Some(pos), hit_test(ov.panel(0), &aim).map(|h| h.0));
}

#[test]
fn pressed_pointer_keeps_its_panel_past_the_edge() {
    let (mut vr, mut ov) = setup();
    ov.set_capture(true);
    controller(&mut vr, Pose::IDENTITY, &[("trigger/value", 1.0)]);
    ov.tick(&mut vr);
    // 押したまま右へはみ出しても、Leave にならずパネルの外の座標で Move が届く。
    let outside = Pose::new(Vec3::new(0.8, 0.0, 0.0), Quat::IDENTITY);
    controller(&mut vr, outside, &[("trigger/value", 1.0)]);
    assert_eq!(
        kinds(&ov.tick(&mut vr)),
        [PointerEvent::Move {
            pos: Vec2::new(130.0, 50.0)
        }]
    );
    // 離すと外で Up、次の tick で離れる。
    controller(&mut vr, outside, &[]);
    assert_eq!(
        kinds(&ov.tick(&mut vr)),
        [
            PointerEvent::Move {
                pos: Vec2::new(130.0, 50.0)
            },
            PointerEvent::Up {
                pos: Vec2::new(130.0, 50.0)
            }
        ]
    );
    assert_eq!(kinds(&ov.tick(&mut vr)), [PointerEvent::Leave]);
}

#[test]
fn released_capture_lets_the_pointer_move_to_another_panel() {
    let (mut vr, mut ov) = setup();
    ov.set_capture(true);
    let right = Pose::new(Vec3::new(1.2, 0.0, -1.0), Quat::IDENTITY);
    ov.add_panel(
        &mut vr.backend,
        "right",
        right,
        Vec2::new(1.0, 1.0),
        (100, 100),
    )
    .unwrap();
    controller(&mut vr, Pose::IDENTITY, &[("trigger/value", 1.0)]);
    ov.tick(&mut vr);
    // ドラッグに切り替わった（キャプチャーを外した）ので、押したまま隣のパネルへ移れる。
    ov.release_capture(Hand::Right);
    let over_right = Pose::new(Vec3::new(1.2, 0.0, 0.0), Quat::IDENTITY);
    controller(&mut vr, over_right, &[("trigger/value", 1.0)]);
    let ev = ov.tick(&mut vr);
    assert!(
        ev.iter()
            .any(|e| e.panel == 1 && matches!(e.event, PointerEvent::Move { .. })),
        "{ev:?}"
    );
}

#[test]
fn lost_controller_leaves_the_panel_once() {
    let (mut vr, mut ov) = setup();
    controller(&mut vr, Pose::IDENTITY, &[("trigger/value", 1.0)]);
    ov.tick(&mut vr);
    vr.backend.frame.controllers.clear();
    assert_eq!(kinds(&ov.tick(&mut vr)), [PointerEvent::Leave]);
    assert!(ov.tick(&mut vr).is_empty());
}

#[test]
fn grab_moves_panel_and_syncs_to_vr() {
    let (mut vr, mut ov) = setup();
    controller(&mut vr, Pose::IDENTITY, &[("squeeze/value", 1.0)]);
    ov.tick(&mut vr);
    let moved = Pose::new(Vec3::new(1.0, 0.0, 0.0), Quat::IDENTITY);
    controller(&mut vr, moved, &[("squeeze/value", 1.0)]);
    assert!(ov.tick(&mut vr).is_empty());
    settle(&mut vr, &mut ov);
    let expected = Vec3::new(1.0, 0.0, -1.0);
    assert!(ov.panel(0).pose.position.abs_diff_eq(expected, 1e-5));
    assert!(
        vr.backend.overlays[0]
            .pose
            .position
            .abs_diff_eq(expected, 1e-5)
    );
}

/// `pointing_hands` はパネルそのものを指している手だけ（ナビゲーションバーを指していても持ち主は含めない。外れれば空）。
#[test]
fn pointing_hands_are_those_aiming_at_the_panel_itself() {
    let (mut vr, mut ov) = setup();
    let bar = ov
        .add_panel(
            &mut vr.backend,
            "bar",
            Pose::IDENTITY,
            Vec2::new(0.2, 0.05),
            (200, 50),
        )
        .unwrap();
    ov.set_nav_bar(&mut vr.backend, bar, 0);
    // バーが持ち主の下に付くまで1回回す。
    ov.tick(&mut vr);
    assert!(ov.pointing_hands(0).is_empty());
    controller(&mut vr, Pose::IDENTITY, &[]);
    ov.tick(&mut vr);
    assert_eq!(ov.pointing_hands(0), vec![Hand::Right]);
    assert!(ov.pointing_hands(bar).is_empty(), "バーは指していない");
    controller(
        &mut vr,
        Pose::new(Vec3::ZERO, Quat::from_rotation_y(1.5)),
        &[],
    );
    ov.tick(&mut vr);
    assert!(ov.pointing_hands(0).is_empty(), "外れれば空");
}

/// 手に持ったパネルとそのナビゲーションバーは、持っている手のレーザーでは指さない（レーザーと一緒に動くので、根元の
/// 近くのバーに誤って当たるだけ）。離せば同じレーザーで指せる。
#[test]
fn the_holding_hand_does_not_point_at_what_it_holds() {
    let (mut vr, mut ov) = setup();
    let bar = ov
        .add_panel(
            &mut vr.backend,
            "bar",
            Pose::IDENTITY,
            Vec2::new(0.2, 0.05),
            (200, 50),
        )
        .unwrap();
    ov.set_nav_bar(&mut vr.backend, bar, 0);
    controller(&mut vr, Pose::IDENTITY, &[]);
    let hand = Device::Controller(Hand::Right);
    ov.attach(&mut vr.backend, 0, hand.clone(), at(0.0, 0.0, -1.0));
    ov.tick(&mut vr);
    // バーがレーザーの真正面に来るよう、持ち主をずらして持ち直す。
    let b = ov.panel(bar).pose.position;
    ov.attach(&mut vr.backend, 0, hand, at(-b.x, -b.y, -1.0));
    ov.tick(&mut vr);
    let hit = |ov: &Overlay| ov.hands[&Hand::Right].ray.and_then(|r| r.hit).map(|h| h.0);
    assert!(ov.tick(&mut vr).is_empty());
    assert_eq!(hit(&ov), None);
    ov.detach(&mut vr.backend, 0);
    ov.tick(&mut vr);
    assert_eq!(hit(&ov), Some(bar));
}

/// 何も無い所を押すと数え、パネルを押したときは数えない。
#[test]
fn presses_on_nothing_are_counted() {
    let (mut vr, mut ov) = setup();
    // パネル（正面 1m）を押す。
    controller(&mut vr, Pose::IDENTITY, &[("trigger/value", 1.0)]);
    ov.tick(&mut vr);
    controller(&mut vr, Pose::IDENTITY, &[]);
    ov.tick(&mut vr);
    assert_eq!(ov.outside_presses(), 0);
    // 横の何も無い所を押す。
    controller(&mut vr, at(5.0, 0.0, 0.0), &[]);
    ov.tick(&mut vr);
    controller(&mut vr, at(5.0, 0.0, 0.0), &[("trigger/value", 1.0)]);
    ov.tick(&mut vr);
    assert_eq!(ov.outside_presses(), 1);
}

/// 暗転している間（ダッシュボードが出ている間）はゲームへの入力を止め、隠す・閉じると戻す。
#[test]
fn app_input_is_blocked_while_the_veil_is_up() {
    let (mut vr, mut ov) = setup();
    ov.set_veil(0, true);
    ov.submit(&mut vr.backend, 0, 1, 1, &[200, 100, 50, 255]);
    ov.tick(&mut vr);
    assert_eq!(vr.backend.app_input_blocked, (true, true));
    ov.set_hidden(&mut vr.backend, 0, true);
    ov.tick(&mut vr);
    assert_eq!(vr.backend.app_input_blocked, (false, false));
    ov.set_hidden(&mut vr.backend, 0, false);
    ov.tick(&mut vr);
    assert_eq!(vr.backend.app_input_blocked, (true, true));
    ov.close(&mut vr.backend, 0);
    ov.tick(&mut vr);
    assert_eq!(vr.backend.app_input_blocked, (false, false));
}

/// 暗転している間は、入力の遮断の設定を切っていてもゲームへの入力を止める。
#[test]
fn the_veil_blocks_app_input_regardless_of_the_setting() {
    let (mut vr, mut ov) = setup();
    ov.set_block_input(false);
    ov.set_veil(0, true);
    ov.submit(&mut vr.backend, 0, 1, 1, &[200, 100, 50, 255]);
    ov.tick(&mut vr);
    assert_eq!(vr.backend.app_input_blocked, (true, true));
}

/// 暗転していない間は、レーザーがパネルを指している間だけ、その手のゲームへの入力を止める。設定を切ると通し、出ている最中に
/// 切り替えても次の tick で効く。
#[test]
fn pointing_at_a_panel_blocks_app_input_unless_turned_off() {
    let (mut vr, mut ov) = setup();
    controller(&mut vr, Pose::IDENTITY, &[]);
    ov.tick(&mut vr);
    assert_eq!(vr.backend.app_input_blocked, (false, true));
    controller(&mut vr, at(5.0, 0.0, 0.0), &[]);
    ov.tick(&mut vr);
    assert_eq!(vr.backend.app_input_blocked, (false, false));
    controller(&mut vr, Pose::IDENTITY, &[]);
    ov.tick(&mut vr);
    assert_eq!(vr.backend.app_input_blocked, (false, true));
    ov.set_block_input(false);
    ov.tick(&mut vr);
    assert_eq!(vr.backend.app_input_blocked, (false, false));
    ov.set_block_input(true);
    ov.tick(&mut vr);
    assert_eq!(vr.backend.app_input_blocked, (false, true));
}

/// 止めるのはパネルを指している手だけで、もう一方のハンドトラッキング入力はゲームへ通す。
#[test]
fn only_the_pointing_hand_is_blocked() {
    let (mut vr, mut ov) = setup();
    controller(&mut vr, Pose::IDENTITY, &[]);
    let right = vr.backend.frame.controllers[0].clone();
    let left = RawController {
        hand: Hand::Left,
        ..right.clone()
    };
    let away = |c: &RawController| RawController {
        aim: at(5.0, 0.0, 0.0),
        ..c.clone()
    };
    for (controllers, blocked) in [
        ([left.clone(), away(&right)], (true, false)),
        ([away(&left), right.clone()], (false, true)),
        ([left.clone(), right.clone()], (true, true)),
        ([away(&left), away(&right)], (false, false)),
    ] {
        vr.backend.frame.controllers = controllers.to_vec();
        ov.tick(&mut vr);
        assert_eq!(vr.backend.app_input_blocked, blocked);
    }
}

#[test]
fn reports_trackers_menu_and_grab() {
    let (mut vr, mut ov) = setup();
    vr.backend.frame.trackers = vec![("LHR-1".into(), Pose::IDENTITY)];
    controller(
        &mut vr,
        Pose::IDENTITY,
        &[("b/click", 1.0), ("squeeze/value", 1.0)],
    );
    ov.tick(&mut vr);
    assert_eq!(ov.trackers(), ["LHR-1"]);
    assert!(!ov.quit_requested());
    vr.backend.frame.quit = true;
    ov.tick(&mut vr);
    assert!(ov.quit_requested());
    vr.backend.frame.quit = false;
    assert!(ov.menu_held() && ov.grabbed(0));
    controller(&mut vr, Pose::IDENTITY, &[]);
    ov.tick(&mut vr);
    assert!(!ov.menu_held() && !ov.grabbed(0));
}

#[test]
fn pulling_the_trigger_steadies_and_fast_swings_follow() {
    // 同じだけ向きを変えたとき、1 tick で進んだ量（ピクセル）。
    let step = |turn: f32, trigger: f32| {
        let (mut vr, mut ov) = setup();
        // 仕組みを見るため、既定値によらない強さ・緩める角度（約 1.1°）にする。
        ov.set_pointer_smoothing(0.9);
        ov.set_pointer_release(0.02f32.to_degrees());
        controller(&mut vr, Pose::IDENTITY, &[("trigger/value", trigger)]);
        ov.tick(&mut vr);
        let aim = Pose::new(Vec3::ZERO, Quat::from_rotation_y(-turn));
        controller(&mut vr, aim, &[("trigger/value", trigger)]);
        (move_x(&ov.tick(&mut vr)) - 50.0) / (hit_test(ov.panel(0), &aim).unwrap().0.x - 50.0)
    };
    // 押下前にトリガーを引いている間は、手ブレをほとんど拾わない。
    let (free, pulling) = (step(0.01, 0.0), step(0.01, 0.55));
    assert!(pulling < free / 2.0, "{pulling} {free}");
    // 速く振るほど遅れない。
    let fast = step(0.3, 0.0);
    assert!(fast > 0.8 && fast > free, "{fast} {free}");
}

#[test]
fn smoothing_steadies_hits_and_pointer_together() {
    let (mut vr, mut ov, laser, cursor) = with_pointers();
    // 仕組みを見るため、既定値によらない強さ・緩める角度・線の長さにする。
    ov.set_pointer_smoothing(0.9);
    ov.set_pointer_release(0.02f32.to_degrees());
    ov.set_laser_length(LASER_MAX);
    controller(&mut vr, Pose::IDENTITY, &[]);
    ov.tick(&mut vr);
    // 右へ向けると、交点（クリック位置）もポインターも途中から追う。
    let turned = Pose::new(Vec3::ZERO, Quat::from_rotation_y(-0.3));
    let target = hit_test(ov.panel(0), &turned).unwrap().0.x;
    controller(&mut vr, turned, &[]);
    let x = move_x(&ov.tick(&mut vr));
    assert!(50.0 < x && x < target, "{x} {target}");
    // カーソルはヒット点（パネルの面の上）、レーザーの先端にある。
    let c = vr.backend.overlays[cursor].pose.position;
    let hit = ov.panel(0).pixel_to_world(Vec2::new(x, 50.0));
    assert!(
        c.abs_diff_eq(hit + Vec3::Z * CURSOR_LIFT, 1e-4),
        "{c} {hit}"
    );
    let tip = vr.backend.overlays[laser].pose.position * 2.0;
    assert!(
        tip.abs_diff_eq(hit - hit.normalize() * LASER_GAP, 1e-4),
        "{tip}"
    );
    for _ in 0..200 {
        ov.tick(&mut vr);
    }
    assert!((move_x(&ov.tick(&mut vr)) - target).abs() < 0.01);
    // 抑えを切れば即座に当たる。
    ov.set_pointer_smoothing(0.0);
    controller(&mut vr, Pose::IDENTITY, &[]);
    assert_eq!(move_x(&ov.tick(&mut vr)), 50.0);
}

#[test]
fn grabbed_panel_faces_head_and_stays_level() {
    let (mut vr, mut ov) = setup();
    // 手ブレ抑えが効くとグラブしたパネルは抑えたレーザーに追従して遅れるので、ここでは向きのみ確認する。
    ov.set_pointer_smoothing(0.0);
    controller(&mut vr, Pose::IDENTITY, &[("squeeze/value", 1.0)]);
    ov.tick(&mut vr);
    // 頭を傾けて横にずらし、手首もひねる。パネルは頭の方を向き、傾かない。
    vr.backend.frame.hmd = Pose::new(Vec3::new(0.5, 0.3, 0.2), Quat::from_rotation_z(0.3));
    let aim = Pose::new(
        Vec3::ZERO,
        Quat::from_rotation_y(0.5) * Quat::from_rotation_z(1.0),
    );
    controller(&mut vr, aim, &[("squeeze/value", 1.0)]);
    settle(&mut vr, &mut ov);
    let p = ov.panel(0).pose;
    assert!(
        p.position
            .abs_diff_eq(aim.transform_point(Vec3::new(0.0, 0.0, -1.0)), 1e-5),
        "{} {}",
        p.position,
        aim.transform_point(Vec3::new(0.0, 0.0, -1.0))
    );
    let normal = p.orientation * Vec3::Z;
    let to_head = (vr.backend.frame.hmd.position - p.position).normalize();
    assert!(normal.abs_diff_eq(to_head, 1e-5), "{normal}");
    assert!((p.orientation * Vec3::X).y.abs() < 1e-5, "horizontal");
}

#[test]
fn grabbed_panel_follows_the_head_tilt_while_lying() {
    let (mut vr, mut ov) = setup();
    ov.set_pointer_smoothing(0.0);
    controller(&mut vr, Pose::IDENTITY, &[("squeeze/value", 1.0)]);
    ov.tick(&mut vr);
    let aim = Pose::new(Vec3::ZERO, Quat::from_rotation_y(0.5));
    // 横向きに寝転がり、首をさらに傾けていく。パネルは頭の方を向き、上は頭の上に付いてくる。
    for roll in [1.3_f32, 1.57, 1.9] {
        let head = Quat::from_rotation_z(roll);
        vr.backend.frame.hmd = Pose::new(Vec3::new(0.5, 0.3, 0.2), head);
        controller(&mut vr, aim, &[("squeeze/value", 1.0)]);
        settle(&mut vr, &mut ov);
        let p = ov.panel(0).pose;
        let normal = p.orientation * Vec3::Z;
        let to_head = (vr.backend.frame.hmd.position - p.position).normalize();
        assert!(normal.abs_diff_eq(to_head, 1e-5), "{normal}");
        let head_up = head * Vec3::Y;
        assert!(
            (p.orientation * Vec3::X).dot(head_up).abs() < 1e-5,
            "{roll}"
        );
        assert!((p.orientation * Vec3::Y).dot(head_up) > 0.5, "{roll}");
    }
    // 起き上がると、これまでどおり水平に戻る。
    vr.backend.frame.hmd = Pose::new(Vec3::new(0.5, 0.3, 0.2), Quat::from_rotation_z(0.3));
    controller(&mut vr, aim, &[("squeeze/value", 1.0)]);
    settle(&mut vr, &mut ov);
    assert!((ov.panel(0).pose.orientation * Vec3::X).y.abs() < 1e-5);
}

#[test]
fn grab_glides_toward_hand() {
    let (mut vr, mut ov) = setup();
    controller(&mut vr, Pose::IDENTITY, &[("squeeze/value", 1.0)]);
    ov.tick(&mut vr);
    controller(&mut vr, at(1.0, 0.0, 0.0), &[("squeeze/value", 1.0)]);
    ov.tick(&mut vr);
    // 1 tick では途中まで。
    let x = ov.panel(0).pose.position.x;
    assert!(0.0 < x && x < 1.0, "{x}");
}

#[test]
fn trigger_and_move_scales_grabbed_panel_in_place() {
    let (mut vr, mut ov) = setup();
    ov.set_pointer_smoothing(0.0);
    let both = [("squeeze/value", 1.0), ("trigger/value", 1.0)];
    controller(&mut vr, Pose::IDENTITY, &[("squeeze/value", 1.0)]);
    settle(&mut vr, &mut ov);
    let (w0, pos) = (ov.panel(0).size.x, ov.panel(0).pose.position);
    controller(&mut vr, Pose::IDENTITY, &both);
    ov.tick(&mut vr);
    // 前へ出すと大きく、その場に留まる。
    controller(&mut vr, at(0.0, 0.0, -0.2), &both);
    settle(&mut vr, &mut ov);
    let w1 = ov.panel(0).size.x;
    assert!((w1 / w0 - (0.2 * SCALE_RATE).exp()).abs() < 1e-3, "{w1}");
    assert!(ov.panel(0).pose.position.abs_diff_eq(pos, 1e-3));
    // 引くと縮む。
    controller(&mut vr, Pose::IDENTITY, &both);
    settle(&mut vr, &mut ov);
    assert!((ov.panel(0).size.x - w0).abs() < 1e-3);
    // トリガーなしで動かしても大きさは変わらない。
    controller(&mut vr, at(0.0, 0.0, -0.2), &[("squeeze/value", 1.0)]);
    settle(&mut vr, &mut ov);
    assert!((ov.panel(0).size.x - w0).abs() < 1e-3);
}

#[test]
fn resize_input_scales_only_the_grabbed_panel() {
    let (mut vr, mut ov) = setup();
    const RESIZE: &str = vr::RESIZE_INPUT;
    let resize = |r| [("squeeze/value", 1.0), (RESIZE, r)];
    controller(&mut vr, Pose::IDENTITY, &resize(0.0));
    settle(&mut vr, &mut ov);
    let (w0, h0, pos) = (
        ov.panel(0).size.x,
        ov.panel(0).size.y,
        ov.panel(0).pose.position,
    );
    // 押している間、tick ごとに大きくなる。縦横比は保ち、その場に留まる。
    controller(&mut vr, Pose::IDENTITY, &resize(1.0));
    for _ in 0..10 {
        ov.tick(&mut vr);
    }
    let w1 = ov.panel(0).size.x;
    assert!((w1 / w0 - (10.0 * RESIZE_STEP).exp()).abs() < 1e-3, "{w1}");
    assert!((ov.panel(0).size.y / h0 - w1 / w0).abs() < 1e-4);
    assert!(ov.panel(0).pose.position.abs_diff_eq(pos, 1e-3));
    // 逆向きで同じだけ縮むと元に戻る。
    controller(&mut vr, Pose::IDENTITY, &resize(-1.0));
    for _ in 0..10 {
        ov.tick(&mut vr);
    }
    assert!((ov.panel(0).size.x - w0).abs() < 1e-3);
    // 掴んでいなければ変わらない。
    controller(&mut vr, Pose::IDENTITY, &[]);
    settle(&mut vr, &mut ov);
    controller(&mut vr, Pose::IDENTITY, &[(RESIZE, 1.0)]);
    settle(&mut vr, &mut ov);
    assert!((ov.panel(0).size.x - w0).abs() < 1e-3);
}

/// 大きさの範囲を外れたパネル（幅だけ解像度を変えて下限を下回った等）も、掴んで動かすだけでは大きさを変えない。
#[test]
fn grabbing_without_resize_input_keeps_an_out_of_range_size() {
    let (mut vr, mut ov) = setup();
    let space = ov.panel(0).space;
    let size = Vec2::new(SCALE_MIN * space * 0.9, SCALE_MIN * space * 2.0);
    ov.panels[0].size = size;
    controller(&mut vr, Pose::IDENTITY, &[("squeeze/value", 1.0)]);
    settle(&mut vr, &mut ov);
    controller(&mut vr, at(0.3, 0.0, 0.0), &[("squeeze/value", 1.0)]);
    settle(&mut vr, &mut ov);
    assert!(
        ov.panel(0).size.abs_diff_eq(size, 1e-6),
        "{}",
        ov.panel(0).size
    );
    // 拡大縮小の入力があれば、範囲に収める。
    const RESIZE: &str = vr::RESIZE_INPUT;
    controller(
        &mut vr,
        at(0.3, 0.0, 0.0),
        &[("squeeze/value", 1.0), (RESIZE, 1.0)],
    );
    ov.tick(&mut vr);
    assert!(ov.panel(0).size.x >= SCALE_MIN * space - 1e-6);
}

#[test]
fn stick_pushes_and_pulls_grabbed_panel() {
    let (mut vr, mut ov) = setup();
    controller(&mut vr, Pose::IDENTITY, &[("squeeze/value", 1.0)]);
    ov.tick(&mut vr);
    let dist = |ov: &Overlay| -ov.panel(0).pose.position.z;
    let push = |y| [("squeeze/value", 1.0), ("thumbstick/y", y)];
    controller(&mut vr, Pose::IDENTITY, &push(1.0));
    settle(&mut vr, &mut ov);
    controller(&mut vr, Pose::IDENTITY, &push(0.0));
    settle(&mut vr, &mut ov);
    let far = dist(&ov);
    assert!(far > 1.5, "{far}");
    // 遊びの中では動かない。
    controller(&mut vr, Pose::IDENTITY, &push(0.1));
    settle(&mut vr, &mut ov);
    assert!((dist(&ov) - far).abs() < 1e-4);
    // 引き寄せても手より手前には来ない。
    controller(&mut vr, Pose::IDENTITY, &push(-1.0));
    for _ in 0..1000 {
        ov.tick(&mut vr);
    }
    assert!((dist(&ov) - GRAB_MIN).abs() < 1e-4, "{}", dist(&ov));
}

/// 奥行きの変化は距離によらず一定の速さ（近くでも遅くならない）。
#[test]
fn stick_push_is_linear_in_distance() {
    let (mut vr, mut ov) = setup();
    controller(&mut vr, Pose::IDENTITY, &[("squeeze/value", 1.0)]);
    ov.tick(&mut vr);
    let dist = |ov: &Overlay| -ov.panel(0).pose.position.z;
    let pull = |vr: &mut Subsystems<MockBackend>, ov: &mut Overlay| {
        controller(
            vr,
            Pose::IDENTITY,
            &[("squeeze/value", 1.0), ("thumbstick/y", -1.0)],
        );
        for _ in 0..10 {
            ov.tick(vr);
        }
        controller(vr, Pose::IDENTITY, &[("squeeze/value", 1.0)]);
        settle(vr, ov);
    };
    let d0 = dist(&ov);
    pull(&mut vr, &mut ov);
    let d1 = dist(&ov);
    pull(&mut vr, &mut ov);
    let d2 = dist(&ov);
    assert!(((d0 - d1) - (d1 - d2)).abs() < 0.02, "{d0} {d1} {d2}");
}

#[test]
fn stick_moves_grabbed_point_along_the_laser() {
    let (mut vr, mut ov) = setup();
    ov.set_pointer_smoothing(0.0);
    // パネルの右寄り（中心から 0.3m）を斜めに掴み、押し出す。
    let aim = Pose::new(Vec3::ZERO, Quat::from_rotation_y(-0.3f32.atan()));
    controller(&mut vr, aim, &[("squeeze/value", 1.0)]);
    settle(&mut vr, &mut ov);
    let before = ov.panel(0).pose.position;
    controller(
        &mut vr,
        aim,
        &[("squeeze/value", 1.0), ("thumbstick/y", 1.0)],
    );
    for _ in 0..20 {
        ov.tick(&mut vr);
    }
    controller(&mut vr, aim, &[("squeeze/value", 1.0)]);
    settle(&mut vr, &mut ov);
    // 中心（= 掴んだ点）はレーザーと平行に、手から遠ざかる向きへ動く。
    let moved = ov.panel(0).pose.position - before;
    assert!(moved.length() > 0.3);
    assert!(
        moved.normalize().abs_diff_eq(aim.forward(), 1e-4),
        "{moved}"
    );
}

/// 基準（`grab_anchor`）を持つパネルは、掴むと基準を手で動かして頭へ向け、パネルはそこに付いてくる。
#[test]
fn grabbing_a_panel_with_an_anchor_turns_the_anchor_to_the_head() {
    let (mut vr, mut ov) = setup();
    // 画面が立つ所: パネルの 0.6m 上で、パネルから見て 0.5 rad 起こした向き。
    let anchor = Pose::new(Vec3::Y * 0.6, Quat::from_rotation_x(0.5));
    ov.set_grab_anchor(0, Some(anchor));
    controller(&mut vr, Pose::IDENTITY, &[("squeeze/value", 1.0)]);
    ov.tick(&mut vr);
    assert!(ov.grabbed(0));
    controller(&mut vr, at(0.5, 0.0, 0.0), &[("squeeze/value", 1.0)]);
    settle(&mut vr, &mut ov);
    let reference = ov.panel(0).pose * anchor;
    // 基準の面は頭（原点）を向き、パネルは基準から決まる所にある。
    let to_eye = (Vec3::ZERO - reference.position).normalize();
    assert!((reference.orientation * Vec3::Z).abs_diff_eq(to_eye, 1e-3));
    assert!(reference.position.x > 0.4);
}

/// 基準を持つパネルを掴んで大きさを変えると、基準も大きさに合わせて動く（キーボードのホームポジションに付いたまま）。
#[test]
fn resizing_moves_the_grab_anchor_with_the_panel() {
    const RESIZE: &str = vr::RESIZE_INPUT;
    let (mut vr, mut ov) = setup();
    ov.set_grab_anchor(0, Some(Pose::new(Vec3::X * 0.3, Quat::IDENTITY)));
    controller(&mut vr, Pose::IDENTITY, &[("squeeze/value", 1.0)]);
    ov.tick(&mut vr);
    assert!(ov.grabbed(0));
    let width = ov.panel(0).size.x;
    controller(
        &mut vr,
        Pose::IDENTITY,
        &[("squeeze/value", 1.0), (RESIZE, 1.0)],
    );
    ov.tick(&mut vr);
    let scale = ov.panel(0).size.x / width;
    assert!(scale > 1.0);
    let anchor = ov.panel(0).grab_anchor.unwrap();
    assert!((anchor.position.x - 0.3 * scale).abs() < 1e-5, "{anchor:?}");
}

/// 掴んでいる間に基準を付け替えても（キーボードの配列が変わってホームポジションが動いた）、パネルは手の中で跳ねない。
#[test]
fn moving_the_grab_anchor_while_held_keeps_the_panel_in_place() {
    let (mut vr, mut ov) = setup();
    ov.set_grab_anchor(0, Some(Pose::new(Vec3::X * 0.3, Quat::IDENTITY)));
    controller(&mut vr, Pose::IDENTITY, &[("squeeze/value", 1.0)]);
    ov.tick(&mut vr);
    assert!(ov.grabbed(0));
    settle(&mut vr, &mut ov);
    let before = ov.panel(0).pose.position;
    ov.move_grab_anchor_across(0, Vec2::new(-0.1, 0.0));
    let moved = ov.panel(0).pose.position;
    assert!(!moved.abs_diff_eq(before, 1e-3), "{moved} {before}");
    settle(&mut vr, &mut ov);
    let now = ov.panel(0).pose.position;
    assert!(now.abs_diff_eq(moved, 1e-4), "{now} {moved}");
}

/// 幅に対する割合で基準を付け替えても、基準の向きは今の基準のまま（パネルは回らない）。
#[test]
fn moving_the_grab_anchor_across_keeps_its_orientation() {
    let (_vr, mut ov) = setup();
    let turn = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
    ov.set_grab_anchor(0, Some(Pose::new(Vec3::X * 0.1, turn)));
    let before = ov.panel(0).pose.orientation;
    ov.move_grab_anchor_across(0, Vec2::new(-0.25, 0.0));
    let anchor = ov.panel(0).grab_anchor.unwrap();
    assert!(anchor.orientation.abs_diff_eq(turn, 1e-5), "{anchor:?}");
    let after = ov.panel(0).pose.orientation;
    assert!(after.abs_diff_eq(before, 1e-5), "{after} {before}");
}

/// 大きさに対する割合の基準は縦にも付く（候補欄を足してキー列が下へ寄っても、キー列の同じ点を指す）。今の基準のあった
/// 所に新しい基準が来る。
#[test]
fn moving_the_grab_anchor_across_reaches_up_and_down() {
    let (_vr, mut ov) = setup();
    ov.set_grab_anchor(0, Some(Pose::new(Vec3::X * 0.1, Quat::IDENTITY)));
    let fixed = ov.panel(0).pose * ov.panel(0).grab_anchor.unwrap();
    ov.move_grab_anchor_across(0, Vec2::new(0.2, -0.25));
    let size = ov.panel(0).size;
    let anchor = ov.panel(0).grab_anchor.unwrap();
    let expected = Vec3::new(0.2 * size.x, -0.25 * size.y, 0.0);
    assert!(anchor.position.abs_diff_eq(expected, 1e-6), "{anchor:?}");
    let now = ov.panel(0).pose * anchor;
    assert!(
        now.position.abs_diff_eq(fixed.position, 1e-5),
        "{now:?} {fixed:?}"
    );
}

/// 親に付いたパネルを掴んでいる間に基準を付け替えても、パネルは動かない（手の持つ基準もそのまま）。
#[test]
fn moving_the_grab_anchor_of_a_held_child_keeps_it_in_place() {
    let (mut vr, mut ov) = setup();
    ov.set_pointer_smoothing(0.0);
    let child = ov
        .add_panel(
            &mut vr.backend,
            "child",
            Pose::new(Vec3::new(0.0, 0.0, -0.95), Quat::IDENTITY),
            Vec2::new(0.2, 0.2),
            (20, 20),
        )
        .unwrap();
    ov.set_parent(
        &mut vr.backend,
        child,
        Some(Parent {
            panel: 0,
            ..Default::default()
        }),
    );
    ov.set_grab_anchor(child, Some(Pose::new(Vec3::X * 0.05, Quat::IDENTITY)));
    controller(&mut vr, at(0.0, 0.0, 0.0), &[("squeeze/value", 1.0)]);
    settle(&mut vr, &mut ov);
    assert!(ov.grabbed(child));
    let before = ov.panel(child).pose.position;
    ov.move_grab_anchor_across(child, Vec2::new(-0.25, 0.0));
    settle(&mut vr, &mut ov);
    let now = ov.panel(child).pose.position;
    assert!(now.abs_diff_eq(before, 1e-3), "{now} {before}");
}

/// レーザーを素通りさせるパネル（HUD）は指せず、後ろのパネルを指す。
#[test]
fn a_pass_through_panel_lets_the_laser_reach_what_is_behind() {
    let (mut vr, mut ov) = setup();
    let hud = ov
        .add_panel(
            &mut vr.backend,
            "hud",
            at(0.0, 0.0, -0.5),
            Vec2::splat(0.5),
            (50, 50),
        )
        .unwrap();
    controller(&mut vr, Pose::IDENTITY, &[]);
    assert_eq!(ov.tick(&mut vr)[0].panel, hud);
    ov.set_pass_through(hud, true);
    let events = ov.tick(&mut vr);
    assert!(
        events
            .iter()
            .all(|e| e.panel != hud || e.event == PointerEvent::Leave)
    );
    assert!(events.iter().any(|e| e.panel == 0), "{events:?}");
}

/// 入力を止めたパネルは、レーザーが指すが（ナビゲーションバーが出る）入力は受けず、掴んで動かせる。ロックすれば掴めない。
#[test]
fn an_input_blocked_panel_is_pointed_at_and_grabbed_but_takes_no_input() {
    let (mut vr, mut ov) = setup();
    ov.set_pointer_smoothing(0.0);
    ov.set_input_blocked(0, true);
    controller(&mut vr, Pose::IDENTITY, &[]);
    let events = ov.tick(&mut vr);
    assert!(
        events.iter().all(|e| e.event == PointerEvent::Leave),
        "{events:?}"
    );
    assert!(ov.pointed(0), "the bar still wakes");
    // 押しても何も届かない。
    controller(&mut vr, Pose::IDENTITY, &[("trigger/value", 1.0)]);
    assert!(ov.tick(&mut vr).is_empty());
    // ロックすると掴めない。外すと掴んで動かせる。
    ov.set_locked(&mut vr.backend, 0, true);
    let grab = [("squeeze/value", 1.0)];
    controller(&mut vr, Pose::IDENTITY, &grab);
    ov.tick(&mut vr);
    controller(
        &mut vr,
        Pose::new(Vec3::new(1.0, 0.0, 0.0), Quat::IDENTITY),
        &grab,
    );
    settle(&mut vr, &mut ov);
    assert!(
        ov.panel(0)
            .pose
            .position
            .abs_diff_eq(Vec3::new(0.0, 0.0, -1.0), 1e-5)
    );
    controller(&mut vr, Pose::IDENTITY, &[]);
    ov.tick(&mut vr);
    ov.set_locked(&mut vr.backend, 0, false);
    controller(&mut vr, Pose::IDENTITY, &grab);
    ov.tick(&mut vr);
    controller(
        &mut vr,
        Pose::new(Vec3::new(1.0, 0.0, 0.0), Quat::IDENTITY),
        &grab,
    );
    settle(&mut vr, &mut ov);
    assert!(
        ov.panel(0)
            .pose
            .position
            .abs_diff_eq(Vec3::new(1.0, 0.0, -1.0), 1e-5)
    );
}

/// 親の面に吸着する子は、面の近くでグラブすると面に沿って動き、手前へ引くか面の外へ出すと分離する。ドッキング通知は出さない。
#[test]
fn a_surface_child_sticks_to_its_parent_until_pulled_away() {
    let (mut vr, mut ov) = setup();
    ov.set_pointer_smoothing(0.0);
    let child = ov
        .add_panel(
            &mut vr.backend,
            "child",
            Pose::new(Vec3::new(0.0, 0.0, -0.95), Quat::IDENTITY),
            Vec2::new(0.2, 0.2),
            (20, 20),
        )
        .unwrap();
    ov.set_parent(
        &mut vr.backend,
        child,
        Some(Parent {
            panel: 0,
            docked: true,
            surface: true,
            ..Default::default()
        }),
    );
    let grab = [("squeeze/value", 1.0)];
    let hold = |vr: &mut Subsystems<MockBackend>, ov: &mut Overlay, x: f32, z: f32| {
        controller(vr, at(x, 0.0, z), &grab);
        settle(vr, ov);
        ov.panel(child).pose.position
    };
    let on = hold(&mut vr, &mut ov, 0.0, 0.0);
    assert!((on.z + 0.985).abs() < 1e-3, "{on}");
    // 横へ動かしても面に沿う。
    let moved = hold(&mut vr, &mut ov, 0.3, 0.0);
    assert!(
        (moved.x - 0.3).abs() < 1e-2 && (moved.z + 0.985).abs() < 1e-3,
        "{moved}"
    );
    // 手前へ引くと離れる。
    let pulled = hold(&mut vr, &mut ov, 0.3, 0.2);
    assert!(pulled.z > -0.9, "{pulled}");
    // 戻すと吸着し、面の外まで運ぶと分離する。
    let back = hold(&mut vr, &mut ov, 0.3, 0.0);
    assert!((back.z + 0.985).abs() < 1e-3, "{back}");
    hold(&mut vr, &mut ov, 0.9, 0.0);
    // 外では面に沿わず、手の奥行きにそのまま付いてくる（引き量が離れる距離に満たなくても）。
    let outside = hold(&mut vr, &mut ov, 0.9, 0.05);
    assert!(outside.z > -0.96, "{outside}");
    assert!(ov.take_dock_snaps().is_empty());
}

/// 親の裏側からグラブした子は、面に吸着しない。
#[test]
fn a_hand_behind_the_parent_does_not_stick() {
    let (_, ov) = setup();
    let parent = ov.panel(0);
    let behind = Vec3::new(0.0, 0.0, -2.0);
    let on_face = Vec3::new(0.0, 0.0, -0.99);
    let mut state = Some((1.0, 1.0));
    assert_eq!(
        surface::on_surface(parent, behind, on_face, 1.0, &mut state),
        None
    );
    assert_eq!(state, None);
}

/// 面に付いて出た子は、最初に掴んだときから面に沿う。レーザーの向きを変えて運んでも、面から浮かず、傾きは親と同じ。
#[test]
fn a_child_spawned_on_the_surface_follows_it_from_the_first_grab() {
    let (mut vr, mut ov) = setup();
    ov.set_pointer_smoothing(0.0);
    let child = ov
        .add_panel(
            &mut vr.backend,
            "child",
            Pose::new(Vec3::new(0.0, 0.0, -1.0 + SURFACE_LIFT), Quat::IDENTITY),
            Vec2::new(0.2, 0.2),
            (20, 20),
        )
        .unwrap();
    ov.set_parent(
        &mut vr.backend,
        child,
        Some(Parent {
            panel: 0,
            docked: true,
            surface: true,
            ..Default::default()
        }),
    );
    let grab = [("squeeze/value", 1.0)];
    controller(&mut vr, Pose::IDENTITY, &grab);
    settle(&mut vr, &mut ov);
    let right = Pose::new(Vec3::ZERO, Quat::from_rotation_y(-0.35));
    controller(&mut vr, right, &grab);
    settle(&mut vr, &mut ov);
    let pose = ov.panel(child).pose;
    assert!(pose.position.x > 0.3, "{}", pose.position);
    assert!(
        (pose.position.z + 1.0 - SURFACE_LIFT).abs() < 2e-3,
        "{}",
        pose.position
    );
    assert!(pose.orientation.angle_between(Quat::IDENTITY) < 1e-3);
}

/// 親の面に吸着する兄弟は、後に付けたものが手前になる。後ろのパネルを押すと、そのパネルが手前に出る。
#[test]
fn pressing_a_surface_child_brings_it_to_the_front() {
    let (mut vr, mut ov) = setup();
    ov.set_pointer_smoothing(0.0);
    let [first, second] = [0.0, 0.1].map(|x| {
        let child = ov
            .add_panel(
                &mut vr.backend,
                "child",
                Pose::new(Vec3::new(x, 0.0, -1.0 + SURFACE_LIFT), Quat::IDENTITY),
                Vec2::new(0.2, 0.2),
                (20, 20),
            )
            .unwrap();
        ov.set_parent(
            &mut vr.backend,
            child,
            Some(Parent {
                panel: 0,
                docked: true,
                surface: true,
                ..Default::default()
            }),
        );
        child
    });
    let sorts = |ov: &Overlay| {
        (
            ov.panels[first].surface.sort(),
            ov.panels[second].surface.sort(),
        )
    };
    controller(&mut vr, at(-0.05, 0.0, 0.0), &[]);
    settle(&mut vr, &mut ov);
    let (a, b) = sorts(&ov);
    assert!(a < b, "{a} {b}");
    // 重なっていない左の部分で、先のパネルを押す。
    controller(&mut vr, at(-0.05, 0.0, 0.0), &[("trigger/value", 1.0)]);
    settle(&mut vr, &mut ov);
    let (a, b) = sorts(&ov);
    assert!(a > b, "{a} {b}");
    // 重なる所を指すと、手前に出たパネルに当たる。
    controller(&mut vr, at(0.05, 0.0, 0.0), &[]);
    settle(&mut vr, &mut ov);
    assert_eq!(ov.hands[&Hand::Right].hover, Some(first));
}

/// 取得元のメニュー（[`Parent::over`]）は、同じ面に付くパネル（[`Parent::surface`]）に覆われない。本体のメニューも、
/// 下になった兄弟のメニューも、指せばメニューに当たる。
#[test]
fn menus_are_in_front_of_the_surface_children() {
    let (mut vr, mut ov) = setup();
    ov.set_pointer_smoothing(0.0);
    let add = |vr: &mut Subsystems<MockBackend>, ov: &mut Overlay, parent: Parent| {
        let id = ov
            .add_panel(
                &mut vr.backend,
                "child",
                Pose::new(Vec3::new(0.0, 0.0, -1.0 + SURFACE_LIFT), Quat::IDENTITY),
                Vec2::new(0.4, 0.4),
                (200, 200),
            )
            .unwrap();
        ov.set_parent(&mut vr.backend, id, Some(parent));
        id
    };
    let surface = Parent {
        panel: 0,
        docked: true,
        surface: true,
        ..Default::default()
    };
    let menu = |panel| Parent {
        panel,
        over: Some([0.25, 0.25, 0.5, 0.5]),
        ..Default::default()
    };
    let lower = add(&mut vr, &mut ov, surface);
    let upper = add(&mut vr, &mut ov, surface);
    let hover = |vr: &mut Subsystems<MockBackend>, ov: &mut Overlay| {
        controller(vr, Pose::IDENTITY, &[]);
        settle(vr, ov);
        ov.hands[&Hand::Right].hover
    };
    assert_eq!(hover(&mut vr, &mut ov), Some(upper));

    let main_menu = add(&mut vr, &mut ov, menu(0));
    assert_eq!(hover(&mut vr, &mut ov), Some(main_menu), "main menu");
    ov.close(&mut vr.backend, main_menu);

    let lower_menu = add(&mut vr, &mut ov, menu(lower));
    assert_eq!(hover(&mut vr, &mut ov), Some(lower_menu), "lower menu");
    assert!(ov.panels[lower_menu].surface.sort() > ov.panels[upper].surface.sort());
}

/// 入力を止める前に押し始めた操作は、離すまで送り続ける。止めてから押したものは受けない。
#[test]
fn input_blocked_while_pressed_keeps_the_gesture_until_release() {
    let (mut vr, mut ov) = setup();
    ov.set_panel_capture(0, true);
    let center = Vec2::new(50.0, 50.0);
    controller(&mut vr, Pose::IDENTITY, &[("trigger/value", 1.0)]);
    ov.tick(&mut vr);
    ov.set_input_blocked(0, true);
    assert_eq!(
        kinds(&ov.tick(&mut vr)),
        [PointerEvent::Move { pos: center }],
        "still pressed"
    );
    controller(&mut vr, Pose::IDENTITY, &[]);
    assert_eq!(
        kinds(&ov.tick(&mut vr)),
        [
            PointerEvent::Move { pos: center },
            PointerEvent::Up { pos: center }
        ]
    );
    controller(&mut vr, Pose::IDENTITY, &[("trigger/value", 1.0)]);
    let events = ov.tick(&mut vr);
    assert!(
        events.iter().all(|e| e.event == PointerEvent::Leave),
        "a new press is not taken: {events:?}"
    );
}

/// `grab_face_hmd` が既定では `true` であり、`false` にすると HMD の位置や向きを考慮せず、
/// グラブ中のコントローラーの位置と回転にのみ従う。スティックでの前後移動でも回転を維持し、`true` に戻すと再び頭を向く。
#[test]
fn grabbed_panel_follows_only_the_controller_when_grab_face_hmd_is_disabled() {
    let (mut vr, mut ov) = setup();
    ov.set_pointer_smoothing(0.0);
    assert!(ov.panel(0).grab_face_hmd, "既定は HMD 方向を考慮する");

    let initial = Pose::new(Vec3::new(0.0, 0.0, -1.0), Quat::from_rotation_x(0.35));
    ov.set_pose(0, initial);
    ov.set_grab_face_hmd(0, false);

    let start_aim = Pose::IDENTITY;
    controller(&mut vr, start_aim, &[("squeeze/value", 1.0)]);
    ov.tick(&mut vr);

    // HMD を大きく移動・傾け、コントローラーも位置と回転（ヨー・ピッチ・ロール）を動かす。
    vr.backend.frame.hmd = Pose::new(Vec3::new(0.8, 0.5, 0.4), Quat::from_rotation_z(0.6));
    let moved_aim = Pose::new(
        Vec3::new(0.3, -0.2, 0.1),
        Quat::from_rotation_y(0.5) * Quat::from_rotation_x(-0.3) * Quat::from_rotation_z(0.9),
    );
    controller(&mut vr, moved_aim, &[("squeeze/value", 1.0)]);
    settle(&mut vr, &mut ov);

    let expected = moved_aim * (start_aim.inverse() * initial);
    let actual = ov.panel(0).pose;
    assert!(
        actual.position.abs_diff_eq(expected.position, 1e-5),
        "pos: actual={} expected={}",
        actual.position,
        expected.position
    );
    assert!(
        actual.orientation.angle_between(expected.orientation) < 1e-4,
        "rot: actual={} expected={} angle={}",
        actual.orientation,
        expected.orientation,
        actual.orientation.angle_between(expected.orientation)
    );

    // HMD をさらに動かしても、パネルの位置・回転は一切変わらない。
    vr.backend.frame.hmd = Pose::new(Vec3::new(-1.2, -0.4, 0.7), Quat::from_rotation_z(-1.2));
    controller(&mut vr, moved_aim, &[("squeeze/value", 1.0)]);
    settle(&mut vr, &mut ov);
    assert!(
        ov.panel(0)
            .pose
            .position
            .abs_diff_eq(expected.position, 1e-5)
    );
    assert!(
        ov.panel(0)
            .pose
            .orientation
            .angle_between(expected.orientation)
            < 1e-4
    );

    // スティックで押し引きしても回転はコントローラー基準のまま維持される。
    controller(
        &mut vr,
        moved_aim,
        &[("squeeze/value", 1.0), ("thumbstick/y", 1.0)],
    );
    ov.tick(&mut vr);
    controller(&mut vr, moved_aim, &[("squeeze/value", 1.0)]);
    settle(&mut vr, &mut ov);
    assert!(
        ov.panel(0)
            .pose
            .orientation
            .angle_between(expected.orientation)
            < 1e-4
    );
    assert!(
        ov.panel(0).pose.position.distance(moved_aim.position)
            > expected.position.distance(moved_aim.position)
    );

    // `true` に戻すと再び HMD 方向を向く。
    ov.set_grab_face_hmd(0, true);
    controller(&mut vr, moved_aim, &[("squeeze/value", 1.0)]);
    settle(&mut vr, &mut ov);
    let p = ov.panel(0).pose;
    let normal = p.orientation * Vec3::Z;
    let to_head = (vr.backend.frame.hmd.position - p.position).normalize();
    assert!(normal.abs_diff_eq(to_head, 1e-4), "{normal} {to_head}");
}

/// 手にアタッチされたパネルで `grab_face_hmd` を無効にしてグラブ・回転させて離すと、
/// HMD に引き戻されずグラブしたコントローラーの回転がそのまま新しいアタッチオフセットとして保存される。
#[test]
fn hand_attached_panel_saves_controller_driven_rotation_on_release() {
    let (mut vr, mut ov) = setup();
    ov.set_pointer_smoothing(0.0);
    let left_pose = Pose::new(Vec3::new(-0.3, 0.0, -0.5), Quat::IDENTITY);
    let set_hands = |vr: &mut Subsystems<MockBackend>, right_aim: Pose, inputs: &[(&str, f32)]| {
        vr.backend.frame.controllers = vec![
            RawController {
                hand: Hand::Left,
                profile: "valve/index_controller".into(),
                model: String::new(),
                aim: left_pose,
                inputs: Default::default(),
            },
            RawController {
                hand: Hand::Right,
                profile: "valve/index_controller".into(),
                model: String::new(),
                aim: right_aim,
                inputs: inputs.iter().map(|(n, v)| (n.to_string(), *v)).collect(),
            },
        ];
    };
    let initial_offset = Pose::new(Vec3::new(0.3, 0.0, -0.5), Quat::IDENTITY);
    ov.attach(
        &mut vr.backend,
        0,
        Device::Controller(Hand::Left),
        initial_offset,
    );
    ov.set_grab_face_hmd(0, false);
    let start_aim = Pose::IDENTITY;
    set_hands(&mut vr, start_aim, &[]);
    ov.tick(&mut vr);

    let initial_world = ov.panel(0).pose;
    set_hands(&mut vr, start_aim, &[("squeeze/value", 1.0)]);
    ov.tick(&mut vr);

    vr.backend.frame.hmd = Pose::new(Vec3::new(1.0, 0.6, 0.2), Quat::from_rotation_z(0.5));
    let moved_aim = Pose::new(
        Vec3::new(0.1, 0.05, 0.0),
        Quat::from_rotation_z(0.8) * Quat::from_rotation_x(0.4),
    );
    set_hands(&mut vr, moved_aim, &[("squeeze/value", 1.0)]);
    settle(&mut vr, &mut ov);

    let expected_world = moved_aim * (start_aim.inverse() * initial_world);
    // 離すとアタッチオフセットが再計算される。
    set_hands(&mut vr, moved_aim, &[("squeeze/value", 0.0)]);
    ov.tick(&mut vr);

    let (_, saved_offset) = ov.panel(0).attached.clone().unwrap();
    let expected_offset = left_pose.inverse() * expected_world;
    assert!(
        saved_offset
            .position
            .abs_diff_eq(expected_offset.position, 1e-4)
    );
    assert!(
        saved_offset
            .orientation
            .angle_between(expected_offset.orientation)
            < 1e-4
    );
}

/// `grab_face_hmd` を無効にした面に吸着する子は、回転を持つグラブ基準があっても、手を回さずに面から引き離したとき
/// 基準の回転が足されない（吸着時点の持ち方も、グラブ開始・持ち直しと同じくグラブ基準で保存する）。
#[test]
fn a_surface_child_does_not_turn_when_pulled_away_without_facing_the_hmd() {
    let (mut vr, mut ov) = setup();
    ov.set_pointer_smoothing(0.0);
    let child = ov
        .add_panel(
            &mut vr.backend,
            "child",
            Pose::new(Vec3::new(0.0, 0.0, -0.95), Quat::IDENTITY),
            Vec2::new(0.2, 0.2),
            (20, 20),
        )
        .unwrap();
    ov.set_parent(
        &mut vr.backend,
        child,
        Some(Parent {
            panel: 0,
            docked: true,
            surface: true,
            ..Default::default()
        }),
    );
    ov.set_grab_anchor(
        child,
        Some(Pose::new(
            Vec3::ZERO,
            Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
        )),
    );
    ov.set_grab_face_hmd(child, false);
    let grab = [("squeeze/value", 1.0)];
    let hold = |vr: &mut Subsystems<MockBackend>, ov: &mut Overlay, z: f32| {
        controller(vr, at(0.0, 0.0, z), &grab);
        settle(vr, ov);
        ov.panel(child).pose
    };
    let on = hold(&mut vr, &mut ov, 0.0);
    assert!((on.position.z + 0.985).abs() < 1e-3, "{}", on.position);
    assert!(on.orientation.angle_between(Quat::IDENTITY) < 1e-3);
    // 手を回さずに手前へ引いて離す。
    let pulled = hold(&mut vr, &mut ov, 0.2);
    assert!(pulled.position.z > -0.9, "{}", pulled.position);
    assert!(
        pulled.orientation.angle_between(Quat::IDENTITY) < 1e-3,
        "{}",
        pulled.orientation
    );
}

/// 位置を持つグラブ基準の面に吸着する子は、吸着後に手を止めていれば中心が動かない
/// （面の処理に渡す点と、吸着時点で保存する持ち方の座標が揃っている）。
#[test]
fn a_surface_child_with_an_offset_anchor_stays_put_after_sticking() {
    let (mut vr, mut ov) = setup();
    ov.set_pointer_smoothing(0.0);
    let child = ov
        .add_panel(
            &mut vr.backend,
            "child",
            Pose::new(Vec3::new(0.0, 0.0, -0.95), Quat::IDENTITY),
            Vec2::new(0.2, 0.2),
            (20, 20),
        )
        .unwrap();
    ov.set_parent(
        &mut vr.backend,
        child,
        Some(Parent {
            panel: 0,
            docked: true,
            surface: true,
            ..Default::default()
        }),
    );
    ov.set_grab_anchor(
        child,
        Some(Pose::new(Vec3::new(0.05, 0.0, 0.0), Quat::IDENTITY)),
    );
    ov.set_grab_face_hmd(child, false);
    let grab = [("squeeze/value", 1.0)];
    controller(&mut vr, Pose::IDENTITY, &grab);
    settle(&mut vr, &mut ov);
    let first = ov.panel(child).pose.position;
    // 手の正面に中心が来る（グラブ基準の位置だけずれない）。
    assert!(
        first.x.abs() < 1e-3 && (first.z + 0.985).abs() < 1e-3,
        "{first}"
    );
    settle(&mut vr, &mut ov);
    let later = ov.panel(child).pose.position;
    assert!(later.abs_diff_eq(first, 1e-4), "{first} -> {later}");
}

/// 左右の手（コントローラー）にアタッチしている間は、`grab_face_hmd` の指定によらず頭へ向けない。デタッチするとパネルの指定に戻り、
/// 取り付け中に指定を書き換えることもない（`false` にしたパネルは外しても `false` のまま）。
#[test]
fn a_panel_in_a_hand_does_not_face_the_hmd_and_keeps_its_own_setting() {
    let (mut vr, mut ov) = setup();
    let offset = Pose::new(Vec3::new(0.0, 0.0, -0.3), Quat::IDENTITY);
    assert!(ov.panel(0).grab_faces_hmd());
    ov.attach(&mut vr.backend, 0, Device::Hmd, offset);
    assert!(
        ov.panel(0).grab_faces_hmd(),
        "手以外への取り付けでは変えない"
    );
    ov.attach(&mut vr.backend, 0, Device::Controller(Hand::Left), offset);
    assert!(!ov.panel(0).grab_faces_hmd());
    assert!(ov.panel(0).grab_face_hmd, "指定は書き換えない");
    ov.detach(&mut vr.backend, 0);
    assert!(ov.panel(0).grab_faces_hmd());

    ov.set_grab_face_hmd(0, false);
    ov.attach(&mut vr.backend, 0, Device::Controller(Hand::Right), offset);
    assert!(!ov.panel(0).grab_faces_hmd());
    ov.detach(&mut vr.backend, 0);
    assert!(!ov.panel(0).grab_faces_hmd(), "外してもパネルの指定のまま");
}

/// 左右のコントローラーを配置する（右手のみ `inputs` を適用）。
fn both_hands(vr: &mut Subsystems<MockBackend>, left: Pose, right: Pose, inputs: &[(&str, f32)]) {
    vr.backend.frame.controllers = [(Hand::Left, left, &[][..]), (Hand::Right, right, inputs)]
        .into_iter()
        .map(|(hand, aim, inputs)| RawController {
            hand,
            profile: "valve/index_controller".into(),
            model: String::new(),
            aim,
            inputs: inputs.iter().map(|(n, v)| (n.to_string(), *v)).collect(),
        })
        .collect();
}

/// 手にアタッチしたパネルは、アタッチ直後のグラブからコントローラーの位置と回転にのみ従う（指定を送り直さなくてよい）。
#[test]
fn a_panel_attached_to_a_hand_follows_the_controller_from_the_first_grab() {
    let (mut vr, mut ov) = setup();
    ov.set_pointer_smoothing(0.0);
    let left = Pose::new(Vec3::new(-0.3, 0.0, -0.5), Quat::IDENTITY);
    let start = Pose::IDENTITY;
    both_hands(&mut vr, left, start, &[]);
    ov.tick(&mut vr);
    ov.attach(
        &mut vr.backend,
        0,
        Device::Controller(Hand::Left),
        left.inverse() * ov.panel(0).pose,
    );
    let initial = ov.panel(0).pose;
    both_hands(&mut vr, left, start, &[("squeeze/value", 1.0)]);
    ov.tick(&mut vr);

    vr.backend.frame.hmd = Pose::new(Vec3::new(0.8, 0.5, 0.4), Quat::from_rotation_z(0.6));
    let moved = Pose::new(
        Vec3::new(0.1, 0.05, 0.0),
        Quat::from_rotation_z(0.8) * Quat::from_rotation_x(0.4),
    );
    both_hands(&mut vr, left, moved, &[("squeeze/value", 1.0)]);
    settle(&mut vr, &mut ov);

    let expected = moved * (start.inverse() * initial);
    let actual = ov.panel(0).pose;
    assert!(
        actual.position.abs_diff_eq(expected.position, 1e-4),
        "{actual:?} {expected:?}"
    );
    assert!(
        actual.orientation.angle_between(expected.orientation) < 1e-3,
        "{actual:?} {expected:?}"
    );
}

/// 頭へ向けて掴んでいる途中で手に取り付けると、掴み始めの相対回転へ跳ねず、今の姿勢のまま持ち直す。そのまま離すと、
/// 今の姿勢が取り付けオフセットになる。
#[test]
fn attaching_mid_grab_keeps_the_panel_where_it_is() {
    let (mut vr, mut ov) = setup();
    ov.set_pointer_smoothing(0.0);
    let left = Pose::new(Vec3::new(-0.3, 0.0, -0.5), Quat::IDENTITY);
    let start = Pose::IDENTITY;
    both_hands(&mut vr, left, start, &[("squeeze/value", 1.0)]);
    ov.tick(&mut vr);
    // 手をロールさせても、頭へ向けて水平を保つ。
    let rolled = Pose::new(Vec3::ZERO, Quat::from_rotation_z(0.8));
    both_hands(&mut vr, left, rolled, &[("squeeze/value", 1.0)]);
    settle(&mut vr, &mut ov);
    let level = ov.panel(0).pose;
    assert!(
        level.orientation.angle_between(Quat::IDENTITY) < 1e-3,
        "{level:?}"
    );

    ov.attach(
        &mut vr.backend,
        0,
        Device::Controller(Hand::Left),
        Pose::IDENTITY,
    );
    settle(&mut vr, &mut ov);
    let held = ov.panel(0).pose;
    assert!(
        held.position.abs_diff_eq(level.position, 1e-4),
        "{held:?} {level:?}"
    );
    assert!(
        held.orientation.angle_between(level.orientation) < 1e-3,
        "{held:?} {level:?}"
    );

    both_hands(&mut vr, left, rolled, &[("squeeze/value", 0.0)]);
    ov.tick(&mut vr);
    let (_, saved) = ov.panel(0).attached.clone().unwrap();
    let expected = left.inverse() * level;
    assert!(
        saved.position.abs_diff_eq(expected.position, 1e-4),
        "{saved:?} {expected:?}"
    );
    assert!(
        saved.orientation.angle_between(expected.orientation) < 1e-3,
        "{saved:?} {expected:?}"
    );
}

/// 握りの入力が途絶えても放したとはみなさず、パネルはその場で待つ。また届けばグラブを続け、0が届けば放す。
#[test]
fn losing_the_grip_input_does_not_let_go_of_the_panel() {
    let (mut vr, mut ov) = setup();
    let grab: &[(&str, f32)] = &[("squeeze/value", 1.0)];
    controller(&mut vr, Pose::IDENTITY, grab);
    ov.tick(&mut vr);
    assert!(ov.grabbed(0));
    vr.backend.frame.controllers[0].inputs.clear();
    ov.tick(&mut vr);
    assert!(ov.grabbed(0));
    controller(&mut vr, Pose::IDENTITY, grab);
    ov.tick(&mut vr);
    assert!(ov.grabbed(0));
    controller(&mut vr, Pose::IDENTITY, &[]);
    ov.tick(&mut vr);
    assert!(!ov.grabbed(0));
}
