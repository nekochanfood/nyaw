use super::*;
use crate::test_util::*;

#[test]
fn entrance_and_exit_reach_backend_without_new_ui_frames() {
    let (mut vr, mut ov) = setup();
    vr.backend.unsupported_alpha = true;
    let pose = ov.panel(0).pose;
    ov.submit(
        &mut vr.backend,
        0,
        2,
        1,
        &[80, 40, 20, 128, 200, 100, 50, 255],
    );
    assert_eq!(vr.backend.overlays[0].width_m, 0.75);
    assert_eq!(
        vr.backend.overlays[0].texture.as_ref().unwrap().rgba,
        [0; 8]
    );
    advance(&mut ov, &mut vr, 0.1);
    assert!((vr.backend.overlays[0].width_m - 0.96875).abs() < 1e-6);
    assert_eq!(
        vr.backend.overlays[0].texture.as_ref().unwrap().pixel(0, 0),
        [70, 35, 18, 112]
    );
    // UI の次の描画が届いても、インを最初からやり直さない。
    ov.submit(
        &mut vr.backend,
        0,
        2,
        1,
        &[80, 40, 20, 128, 200, 100, 50, 255],
    );
    advance(&mut ov, &mut vr, 0.1);
    assert_eq!(vr.backend.overlays[0].width_m, 1.0);
    assert_eq!(
        vr.backend.overlays[0].texture.as_ref().unwrap().pixel(0, 0),
        [80, 40, 20, 128]
    );
    assert!(ov.animations.is_empty());

    ov.close(&mut vr.backend, 0);
    assert!(ov.panel(0).closed && vr.backend.overlays[0].visible);
    advance(&mut ov, &mut vr, 0.1);
    assert!((vr.backend.overlays[0].width_m - 0.96875).abs() < 1e-6);
    assert_eq!(
        vr.backend.overlays[0].texture.as_ref().unwrap().pixel(0, 0),
        [70, 35, 18, 112]
    );
    // 閉じた UI から遅れて届く描画は、アウトの絵を上書きしない。
    ov.submit(&mut vr.backend, 0, 1, 1, &[255; 4]);
    advance(&mut ov, &mut vr, 0.1);
    assert!(!vr.backend.overlays[0].visible);
    assert_eq!(vr.backend.overlays[0].width_m, 0.75);
    assert_eq!(
        vr.backend.overlays[0].texture.as_ref().unwrap().pixel(0, 0),
        [0; 4]
    );
    assert!(!ov.panel(0).surface.has_texture() && ov.animations.is_empty());
    assert_eq!(ov.panel(0).pose, pose);
}

#[test]
fn native_alpha_does_not_modify_or_resubmit_pixels() {
    let (mut vr, mut ov) = setup();
    ov.submit(&mut vr.backend, 0, 1, 1, &[80, 40, 20, 128]);
    assert_eq!(vr.backend.overlays[0].alpha, 0.0);
    advance(&mut ov, &mut vr, 0.1);
    assert_eq!(vr.backend.overlays[0].alpha, 0.875);
    assert_eq!(vr.backend.overlays[0].pixel_submissions, 1);
    assert_eq!(
        vr.backend.overlays[0].texture.as_ref().unwrap().pixel(0, 0),
        [80, 40, 20, 128]
    );
    ov.submit(&mut vr.backend, 0, 1, 1, &[40, 20, 10, 64]);
    assert_eq!(vr.backend.overlays[0].alpha, 0.875);
    advance(&mut ov, &mut vr, 0.1);
    assert_eq!(vr.backend.overlays[0].alpha, 1.0);
    ov.close(&mut vr.backend, 0);
    advance(&mut ov, &mut vr, 0.1);
    assert_eq!(vr.backend.overlays[0].alpha, 0.875);
    assert_eq!(vr.backend.overlays[0].pixel_submissions, 2);
    assert_eq!(
        vr.backend.overlays[0].texture.as_ref().unwrap().pixel(0, 0),
        [40, 20, 10, 64]
    );
    advance(&mut ov, &mut vr, 0.1);
    assert_eq!(vr.backend.overlays[0].alpha, 0.0);
    assert!(!vr.backend.overlays[0].visible);
}

#[test]
fn close_interrupts_entrance_and_repeated_close_does_not_restart() {
    let (mut vr, mut ov) = setup();
    ov.submit(&mut vr.backend, 0, 1, 1, &[255; 4]);
    advance(&mut ov, &mut vr, 0.05);
    let before = vr.backend.overlays[0].width_m;
    ov.close(&mut vr.backend, 0);
    assert_eq!(vr.backend.overlays[0].width_m, before);
    controller(&mut vr, Pose::IDENTITY, &[("trigger/value", 1.0)]);
    assert!(ov.tick(&mut vr).is_empty());
    advance(&mut ov, &mut vr, 0.1);
    assert!(vr.backend.overlays[0].width_m < before);
    ov.close(&mut vr.backend, 0);
    advance(&mut ov, &mut vr, 0.1);
    assert!(!vr.backend.overlays[0].visible && ov.animations.is_empty());
}

#[test]
fn closed_panel_history_does_not_stay_in_tick_set() {
    let (mut vr, mut ov) = setup();
    for i in 0..32 {
        let id = ov
            .add_panel(
                &mut vr.backend,
                &format!("closed-{i}"),
                Pose::IDENTITY,
                Vec2::ONE,
                (1, 1),
            )
            .unwrap();
        ov.close(&mut vr.backend, id);
    }
    ov.tick(&mut vr);
    assert_eq!(ov.len(), 33);
    assert_eq!(ov.present_ids(), &[0]);
}

#[test]
fn opt_out_is_per_panel_and_finishes_running_animation() {
    let (mut vr, mut ov) = setup();
    let other = ov
        .add_panel(
            &mut vr.backend,
            "other",
            Pose::IDENTITY,
            Vec2::ONE,
            (100, 100),
        )
        .unwrap();
    ov.set_animated(&mut vr.backend, other, false);
    for id in [0, other] {
        ov.submit(&mut vr.backend, id, 1, 1, &[255; 4]);
    }
    assert_eq!(vr.backend.overlays[0].width_m, 0.75);
    assert_eq!(vr.backend.overlays[other].width_m, 1.0);
    assert_eq!(
        vr.backend.overlays[other]
            .texture
            .as_ref()
            .unwrap()
            .pixel(0, 0),
        [255; 4]
    );
    ov.set_animated(&mut vr.backend, 0, false);
    assert_eq!(vr.backend.overlays[0].width_m, 1.0);
    assert!(ov.animations.is_empty());
    ov.close(&mut vr.backend, other);
    assert!(!vr.backend.overlays[other].visible);
    ov.set_animated(&mut vr.backend, 0, true);
    ov.close(&mut vr.backend, 0);
    assert!(vr.backend.overlays[0].visible);
    ov.set_animated(&mut vr.backend, 0, false);
    assert!(!vr.backend.overlays[0].visible && ov.animations.is_empty());
}

#[test]
fn tick_uses_elapsed_time_and_pointers_opt_out() {
    let (mut vr, mut ov, laser, cursor) = with_pointers();
    for id in [laser, cursor] {
        assert!(!ov.panel(id).animated);
    }
    ov.submit(&mut vr.backend, 0, 1, 1, &[255; 4]);
    ov.animations.get_mut(&0).unwrap().1 = Instant::now() - std::time::Duration::from_millis(250);
    ov.tick(&mut vr);
    assert_eq!(vr.backend.overlays[0].width_m, 1.0);
    assert_eq!(
        vr.backend.overlays[0].texture.as_ref().unwrap().pixel(0, 0),
        [255; 4]
    );
    assert!(ov.animations.is_empty());
}

#[test]
fn submit_reaches_backend() {
    let (mut vr, mut ov) = setup();
    ov.set_animated(&mut vr.backend, 0, false);
    let mut rgba = vec![0; 200 * 200 * 4];
    rgba[..4].copy_from_slice(&[1, 2, 3, 4]);
    ov.submit(&mut vr.backend, 0, 200, 200, &rgba);
    let tex = vr.backend.overlays[0].texture.as_ref().unwrap();
    assert_eq!((tex.width, tex.height), (200, 200));
    assert_eq!(tex.pixel(0, 0), [1, 2, 3, 4]);
}

#[test]
fn dimming_fades_in_and_out_like_the_panels() {
    let (mut vr, mut ov) = with_child(false);
    ov.submit(&mut vr.backend, 0, 1, 1, &[200, 100, 50, 255]);
    ov.animations.clear();
    ov.tick(&mut vr);
    let dim = |ov: &Overlay| ov.panel(0).dim;
    assert_eq!(dim(&ov), 0.0);
    let step = |ov: &mut Overlay, vr: &mut Subsystems<MockBackend>, secs: f32| {
        let now = Instant::now();
        for (_, last) in ov.dims.values_mut() {
            *last = now - std::time::Duration::from_secs_f32(secs);
        }
        ov.animate(&mut vr.backend, now);
    };
    step(&mut ov, &mut vr, 0.1);
    assert!(0.0 < dim(&ov) && dim(&ov) < DIM, "{}", dim(&ov));
    step(&mut ov, &mut vr, 0.1);
    assert_eq!(dim(&ov), DIM);
    assert!(ov.dims.is_empty());
    ov.close(&mut vr.backend, 1);
    ov.tick(&mut vr);
    step(&mut ov, &mut vr, 0.075);
    assert!(0.0 < dim(&ov) && dim(&ov) < DIM);
    step(&mut ov, &mut vr, 0.075);
    assert_eq!(dim(&ov), 0.0);
}

#[test]
fn veil_darkens_the_space_behind_the_panels_while_its_panel_is_open() {
    let (mut vr, mut ov) = setup();
    ov.set_veil(0, true);
    ov.tick(&mut vr);
    assert_eq!(
        vr.backend.overlays.len(),
        1,
        "最初の描画が届くまでは暗くしない"
    );
    ov.submit(&mut vr.backend, 0, 1, 1, &[200, 100, 50, 255]);
    ov.tick(&mut vr);
    fn veil(vr: &Subsystems<MockBackend>) -> &vr::mock::MockOverlay {
        &vr.backend.overlays[1]
    }
    assert!(veil(&vr).sort < vr.backend.overlays[0].sort);
    assert_eq!(veil(&vr).texture.as_ref().unwrap().rgba, [0, 0, 0, 255]);
    let step = |ov: &mut Overlay, vr: &mut Subsystems<MockBackend>, secs: f32| {
        if let Some((_, last)) = &mut ov.veil.fade {
            *last -= std::time::Duration::from_secs_f32(secs);
        }
        ov.tick(vr);
    };
    step(&mut ov, &mut vr, 0.1);
    assert!(0.0 < veil(&vr).alpha && veil(&vr).alpha < VEIL);
    step(&mut ov, &mut vr, 0.2);
    assert_eq!(veil(&vr).alpha, VEIL);
    assert!(veil(&vr).visible);
    // 暗転中に濃さを変更すると、新しい濃さへフェードする。範囲外の値は 0〜1 に収め、非数は既定値に戻す。
    ov.set_veil_opacity(0.8);
    ov.tick(&mut vr);
    step(&mut ov, &mut vr, 0.1);
    assert!(VEIL < veil(&vr).alpha && veil(&vr).alpha < 0.8);
    step(&mut ov, &mut vr, 0.2);
    assert_eq!(veil(&vr).alpha, 0.8);
    for (given, kept) in [(3.0, 1.0), (-1.0, 0.0), (f32::NAN, VEIL), (0.8, 0.8)] {
        ov.set_veil_opacity(given);
        assert_eq!(ov.veil_opacity(), kept, "{given}");
    }
    ov.close(&mut vr.backend, 0);
    ov.tick(&mut vr);
    step(&mut ov, &mut vr, 0.075);
    assert!(0.0 < veil(&vr).alpha && veil(&vr).alpha < 0.8);
    step(&mut ov, &mut vr, 0.2);
    assert_eq!(veil(&vr).alpha, 0.0);
    assert!(!veil(&vr).visible);
}

/// 動きを止めている間は、暗転の幕もフェードせずに濃さが切り替わる。フェードの途中で止めた場合は、その場で遷移先になる。
#[test]
fn reduced_motion_switches_the_veil_without_a_fade() {
    let (mut vr, mut ov) = setup();
    ov.set_veil(0, true);
    ov.tick(&mut vr);
    ov.submit(&mut vr.backend, 0, 1, 1, &[200, 100, 50, 255]);
    ov.tick(&mut vr);
    if let Some((_, last)) = &mut ov.veil.fade {
        *last -= std::time::Duration::from_secs_f32(0.1);
    }
    ov.tick(&mut vr);
    let alpha = vr.backend.overlays[1].alpha;
    assert!(0.0 < alpha && alpha < VEIL, "フェードの途中: {alpha}");
    ov.set_reduced_motion(&mut vr.backend, true);
    ov.tick(&mut vr);
    assert_eq!(vr.backend.overlays[1].alpha, VEIL, "その場で遷移先になる");
    ov.set_veil_opacity(0.8);
    ov.tick(&mut vr);
    assert_eq!(
        vr.backend.overlays[1].alpha, 0.8,
        "濃さの変更もフェードしない"
    );
    ov.close(&mut vr.backend, 0);
    ov.tick(&mut vr);
    assert_eq!(vr.backend.overlays[1].alpha, 0.0);
    assert!(!vr.backend.overlays[1].visible);
}

#[test]
fn the_stick_scrolls_the_same_amount_per_second_at_any_frame_rate() {
    for hz in [45, 72, 90, 120, 144] {
        let total: f32 = (0..hz).map(|_| scroll_scale(Some(1.0 / hz as f32))).sum();
        assert!((total - SCROLL_RATE).abs() < 0.01, "{hz} Hz: {total}");
    }
    assert_eq!(scroll_scale(None), 1.0);
    assert_eq!(scroll_scale(Some(10.0)), TICK_MAX * SCROLL_RATE);
}

#[test]
fn shown_again_panel_stays_invisible_until_a_new_picture_arrives() {
    for animated in [true, false] {
        let (mut vr, mut ov) = setup();
        ov.set_animated(&mut vr.backend, 0, animated);
        ov.submit(&mut vr.backend, 0, 1, 1, &[1; 4]);
        ov.settle(&mut vr.backend, 0);
        ov.set_hidden(&mut vr.backend, 0, true);
        ov.settle(&mut vr.backend, 0);
        ov.set_hidden(&mut vr.backend, 0, false);
        // 待っている間にアニメーションを切り替えても見せない。
        ov.set_animated(&mut vr.backend, 0, false);
        ov.set_animated(&mut vr.backend, 0, animated);
        ov.tick(&mut vr);
        assert_eq!(
            vr.backend.overlays[0].alpha, 0.0,
            "the old picture is not shown"
        );
        ov.submit(&mut vr.backend, 0, 1, 1, &[2; 4]);
        assert!(ov.panel(0).awaiting.is_none());
        assert_eq!(ov.animations.contains_key(&0), animated);
        assert_eq!(ov.panel(0).opacity, if animated { 0.0 } else { 1.0 });

        // 絵が届かなくても、待ち切ったら出す。
        ov.settle(&mut vr.backend, 0);
        ov.set_hidden(&mut vr.backend, 0, true);
        ov.settle(&mut vr.backend, 0);
        ov.set_hidden(&mut vr.backend, 0, false);
        ov.panels[0].awaiting = Instant::now().checked_sub(REVEAL_WAIT);
        ov.tick(&mut vr);
        assert!(ov.panel(0).awaiting.is_none());
    }
}

#[test]
fn streamed_panel_is_shown_again_without_waiting() {
    let (mut vr, mut ov) = setup();
    ov.submit_owned(&mut vr.backend, 0, 1, 1, vec![1; 4]);
    ov.settle(&mut vr.backend, 0);
    ov.set_hidden(&mut vr.backend, 0, true);
    ov.settle(&mut vr.backend, 0);
    ov.set_hidden(&mut vr.backend, 0, false);
    assert!(ov.panel(0).awaiting.is_none());
}

#[test]
fn failed_external_submit_keeps_waiting_for_a_picture() {
    let (mut vr, mut ov) = setup();
    ov.set_animated(&mut vr.backend, 0, false);
    ov.submit(&mut vr.backend, 0, 1, 1, &[1; 4]);
    ov.set_hidden(&mut vr.backend, 0, true);
    ov.set_hidden(&mut vr.backend, 0, false);
    let awaiting = ov.panel(0).awaiting;
    assert!(awaiting.is_some());

    static PIXEL: [u8; 4] = [0; 4];
    // SAFETY: `PIXEL` は書き換えず、プロセスの終了まで有効である。
    let memory = unsafe { vr::HostMemory::new(PIXEL.as_ptr(), PIXEL.len(), 0, 4) };
    let image =
        vr::ExternalImage::new(1, 1, vr::PixelFormat::Bgra, vr::Memory::Host(memory), || {});
    vr.backend.import = Some(Default::default());
    vr.backend.reject_external = true;
    assert!(
        ov.submit_external(&mut vr.backend, 0, Arc::new(image.unwrap()))
            .is_err()
    );
    assert_eq!(ov.panel(0).awaiting, awaiting);
    assert_eq!(vr.backend.overlays[0].alpha, 0.0);

    // 失敗した配信の絵は、次に出し直すときも最後の絵として扱わない。
    ov.set_hidden(&mut vr.backend, 0, true);
    ov.set_hidden(&mut vr.backend, 0, false);
    assert!(ov.panel(0).awaiting.is_some());
    ov.submit(&mut vr.backend, 0, 1, 1, &[2; 4]);
    assert!(ov.panel(0).awaiting.is_none());
    assert_eq!(vr.backend.overlays[0].alpha, 1.0);
}

#[test]
fn turning_off_animation_keeps_the_panel_invisible_until_submit() {
    for reduced_motion in [false, true] {
        let (mut vr, mut ov) = setup();
        ov.submit(&mut vr.backend, 0, 1, 1, &[1; 4]);
        ov.settle(&mut vr.backend, 0);
        ov.set_hidden(&mut vr.backend, 0, true);
        ov.settle(&mut vr.backend, 0);
        ov.set_hidden(&mut vr.backend, 0, false);
        let awaiting = ov.panel(0).awaiting;
        assert!(awaiting.is_some());

        if reduced_motion {
            ov.set_reduced_motion(&mut vr.backend, true);
        } else {
            ov.set_animated(&mut vr.backend, 0, false);
        }
        assert_eq!(ov.panel(0).awaiting, awaiting);
        assert_eq!(vr.backend.overlays[0].alpha, 0.0);

        ov.submit(&mut vr.backend, 0, 1, 1, &[2; 4]);
        assert!(ov.panel(0).awaiting.is_none());
        assert!(!ov.animations.contains_key(&0));
        assert_eq!(vr.backend.overlays[0].alpha, 1.0);
        if reduced_motion {
            ov.set_reduced_motion(&mut vr.backend, false);
        }
    }
}

/// ミラーリングの絵に明るさを掛けない設定で外部の画像を取り込めなかったら、前の絵の明るさに戻す。
#[test]
fn failed_external_submit_keeps_the_brightness_of_the_last_picture() {
    let (mut vr, mut ov) = setup();
    ov.set_brightness(&mut vr.backend, 0.5);
    ov.set_brightness_mirrors(&mut vr.backend, false);
    ov.submit(&mut vr.backend, 0, 1, 1, &[1; 4]);
    assert!((vr.backend.overlays[0].tint - 0.5).abs() < 1e-6);

    static PIXEL: [u8; 4] = [0; 4];
    // SAFETY: `PIXEL` は書き換えず、プロセスの終了まで有効である。
    let memory = unsafe { vr::HostMemory::new(PIXEL.as_ptr(), PIXEL.len(), 0, 4) };
    let image =
        vr::ExternalImage::new(1, 1, vr::PixelFormat::Bgra, vr::Memory::Host(memory), || {});
    vr.backend.import = Some(Default::default());
    vr.backend.reject_external = true;
    assert!(
        ov.submit_external(&mut vr.backend, 0, Arc::new(image.unwrap()))
            .is_err()
    );
    assert!((vr.backend.overlays[0].tint - 0.5).abs() < 1e-6);
}
