use super::*;
use crate::test_util::*;

/// 腕時計注視姿勢（手首を顔前に上げ面を頭方向へ向ける構え）のみを注視と判定する。
#[test]
fn a_panel_is_gazed_only_while_it_faces_the_head_in_front() {
    let (mut vr, mut ov) = setup();
    let watch = ov
        .add_panel(
            &mut vr.backend,
            "watch",
            Pose::IDENTITY,
            Vec2::splat(0.1),
            (40, 40),
        )
        .unwrap();
    let look = |vr: &mut Subsystems<MockBackend>, ov: &mut Overlay, at: Vec3, face: Vec3| {
        let facing = Quat::from_rotation_arc(Vec3::Z, face.normalize());
        ov.set_pose(watch, Pose::new(at, facing));
        ov.tick(vr);
        ov.gazed(watch)
    };
    // 頭（原点、正面 −Z）の下方手前で面が頭方向を向く配置。
    let raised = Vec3::new(0.05, -0.15, -0.35);
    assert!(look(&mut vr, &mut ov, raised, -raised));
    let tilted_up = Quat::from_rotation_x(-60f32.to_radians()) * -raised;
    assert!(
        look(&mut vr, &mut ov, raised, tilted_up),
        "手首未完回転（面が頭方向から約 60° 上向き）"
    );
    assert!(
        !look(&mut vr, &mut ov, raised, Vec3::new(0.0, 1.0, -0.6)),
        "面が反対側に倒れている（頭方向を向いていない）"
    );
    let lowered = Vec3::new(0.2, -0.6, -0.1);
    assert!(
        !look(&mut vr, &mut ov, lowered, -lowered),
        "腕が下がっている（視線外）"
    );
    assert!(
        !look(&mut vr, &mut ov, Vec3::new(0.0, 0.0, -1.5), Vec3::Z),
        "遠い"
    );
    ov.set_hidden(&mut vr.backend, watch, true);
    assert!(!look(&mut vr, &mut ov, raised, -raised), "隠れている");
}

/// 見ているとみなす角度（頭の正面から時計まで）は設定で変わる。範囲の外は端に収める。
#[test]
fn the_gaze_angle_sets_how_far_off_the_front_the_watch_still_counts() {
    let (mut vr, mut ov) = setup();
    let watch = ov
        .add_panel(
            &mut vr.backend,
            "watch",
            Pose::IDENTITY,
            Vec2::splat(0.1),
            (40, 40),
        )
        .unwrap();
    // 頭（原点、正面 −Z）から見て `deg` 度下、0.4m の所で、面が頭を向く。
    let gazed_at = |deg: f32, vr: &mut Subsystems<MockBackend>, ov: &mut Overlay| {
        let at = Quat::from_rotation_x(-deg.to_radians()) * Vec3::new(0.0, 0.0, -0.4);
        let facing = Quat::from_rotation_arc(Vec3::Z, -at.normalize());
        ov.set_pose(watch, Pose::new(at, facing));
        ov.tick(vr);
        ov.gazed(watch)
    };
    assert_eq!(ov.gaze_angle(), GAZE_ANGLE_DEG);
    assert!(gazed_at(25.0, &mut vr, &mut ov));
    assert!(!gazed_at(35.0, &mut vr, &mut ov));
    ov.set_gaze_angle(20.0);
    assert!(!gazed_at(25.0, &mut vr, &mut ov), "狭めると外れる");
    ov.set_gaze_angle(50.0);
    assert!(gazed_at(35.0, &mut vr, &mut ov), "広げると入る");
    ov.set_gaze_angle(1.0);
    assert_eq!(ov.gaze_angle(), GAZE_ANGLE_DEG_MIN);
    ov.set_gaze_angle(f32::NAN);
    assert_eq!(ov.gaze_angle(), GAZE_ANGLE_DEG);
}
