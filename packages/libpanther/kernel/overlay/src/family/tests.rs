use super::*;
use crate::test_util::*;

#[test]
fn nav_bar_hangs_under_its_owner_at_a_constant_apparent_size() {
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
    for z in [-1.0, -3.0] {
        ov.set_pose(0, at(0.0, 0.0, z));
        ov.tick(&mut vr);
        let p = ov.panel(bar);
        // 頭（原点）から見て持ち主面の下端（シャドウマージン内側）の左右中央にバーの上端の左右中央が合う。
        let anchor = Vec3::new(0.0, -0.5 + STYLE.panel.margin / 100.0, z);
        let top = p.pose.position + Vec3::Y * p.size.y / 2.0 - Vec3::Z * HUD_LIFT;
        assert!(
            top.normalize().abs_diff_eq(anchor.normalize(), 1e-5),
            "{top}"
        );
        // バー面は持ち主から HUD_LIFT だけ手前（Z ファイティング回避）。
        assert!((p.pose.position.z - (z + HUD_LIFT)).abs() < 1e-5);
        // 頭から見た見かけサイズは距離に依存しない（1m 先で 0.2m）。
        assert!((p.size.x / top.length() - 0.2).abs() < 1e-5);
        assert!((vr.backend.overlays[bar].width_m - p.size.x).abs() < 1e-5);
    }
    // 持ち主をポイントすればバーもポイント扱い（展開）。どこもポイントしなければ縮小。
    assert!(!ov.pointed(bar));
    controller(&mut vr, Pose::IDENTITY, &[]);
    ov.tick(&mut vr);
    assert!(ov.pointed(0) && ov.pointed(bar));
    // バーをグラブすると持ち主ごと移動し、持ち主を close するとバーも close される。
    let bar_center = ov.panel(bar).pose.position;
    controller(
        &mut vr,
        Pose::new(
            Vec3::ZERO,
            Quat::from_rotation_arc(Vec3::NEG_Z, bar_center.normalize()),
        ),
        &[("squeeze/value", 1.0)],
    );
    ov.tick(&mut vr);
    assert!(ov.grabbed(0));
    assert!(ov.pointed(bar), "グラブ中も展開状態を維持");
    ov.close(&mut vr.backend, 0);
    assert!(ov.panel(bar).closed);
}

/// ポップオーバーを指していれば、その親と、親のナビゲーションバーも指している扱い。ポップオーバーの子のポップオーバーでも
/// 同じ（たどれる先まで）。ポップオーバーでない子（ダイアログ）は親を指している扱いにしない。
#[test]
fn pointing_a_popover_points_its_parents() {
    let (mut vr, mut ov) = setup();
    let mut add = |ov: &mut Overlay, name, z| {
        ov.add_panel(
            &mut vr.backend,
            name,
            at(0.0, 0.0, z),
            Vec2::new(0.4, 0.4),
            (40, 40),
        )
        .unwrap()
    };
    let bar = add(&mut ov, "bar", -1.0);
    let menu = add(&mut ov, "menu", -0.9);
    let sub = add(&mut ov, "sub", -0.8);
    ov.set_nav_bar(&mut vr.backend, bar, 0);
    let popover = |panel| Parent {
        panel,
        carry: true,
        dismiss: true,
        docked: true,
        ..Default::default()
    };
    ov.set_parent(&mut vr.backend, menu, Some(popover(0)));
    ov.set_parent(&mut vr.backend, sub, Some(popover(menu)));
    controller(&mut vr, Pose::IDENTITY, &[]);
    ov.tick(&mut vr);
    assert!(ov.pointed(sub));
    assert!(ov.pointed(menu) && ov.pointed(0) && ov.pointed(bar));

    ov.set_parent(
        &mut vr.backend,
        sub,
        Some(Parent {
            panel: menu,
            dismiss: true,
            ..Default::default()
        }),
    );
    ov.tick(&mut vr);
    assert!(
        ov.pointed(sub) && !ov.pointed(menu),
        "a dialog is not a popover"
    );
}

#[test]
fn nav_bar_enters_and_leaves_with_its_owner() {
    let (mut vr, mut ov) = setup();
    let bar = ov
        .add_panel(
            &mut vr.backend,
            "bar",
            Pose::IDENTITY,
            Vec2::new(0.2, 0.05),
            (2, 2),
        )
        .unwrap();
    ov.set_nav_bar(&mut vr.backend, bar, 0);
    let ratio = |ov: &Overlay, id| ov.panel(id).displayed_size().x / ov.panel(id).size.x;
    let rgba = [255u8; 100 * 100 * 4];
    ov.submit(&mut vr.backend, 0, 100, 100, &rgba);
    ov.tick(&mut vr);
    // バーの描画は後から届いても自身では入場せず持ち主の途中から一緒に出現する。
    ov.submit(&mut vr.backend, bar, 2, 2, &[255u8; 16]);
    ov.tick(&mut vr);
    assert!(ratio(&ov, 0) < 1.0);
    assert!((ratio(&ov, bar) - ratio(&ov, 0)).abs() < 1e-6);
    assert_eq!(vr.backend.overlays[bar].alpha, vr.backend.overlays[0].alpha);
    // close 時も一緒に消え、持ち主が完全に消えるまで残存する。
    ov.close(&mut vr.backend, 0);
    ov.tick(&mut vr);
    assert!(ov.panel(bar).closed);
    assert!((ratio(&ov, bar) - ratio(&ov, 0)).abs() < 1e-6);
    assert_eq!(vr.backend.overlays[bar].alpha, vr.backend.overlays[0].alpha);
}

#[test]
fn idle_nav_bar_gives_its_overlay_back_and_comes_back_when_pointed() {
    let (mut vr, mut ov) = setup();
    let bar = ov
        .add_panel(
            &mut vr.backend,
            "bar",
            Pose::IDENTITY,
            Vec2::new(0.2, 0.05),
            (2, 2),
        )
        .unwrap();
    ov.set_nav_bar(&mut vr.backend, bar, 0);
    ov.set_animated(&mut vr.backend, 0, false);
    ov.set_animated(&mut vr.backend, bar, false);
    ov.submit(&mut vr.backend, 0, 2, 2, &[255u8; 16]);
    ov.submit(&mut vr.backend, bar, 2, 2, &[7u8; 16]);
    let idle = |ov: &mut Overlay| ov.panels[bar].pointed_at -= NAV_BAR_LINGER;
    // ポイント中はいくら経過しても消えない。
    controller(&mut vr, Pose::IDENTITY, &[]);
    ov.tick(&mut vr);
    idle(&mut ov);
    ov.tick(&mut vr);
    assert!(ov.pointed(bar) && !ov.panel(bar).surface.parked());
    // 非ポイント状態が続くと消え、ランタイムのオーバーレイを解放する。パネルは残存し非表示扱い。
    vr.backend.frame.controllers.clear();
    ov.tick(&mut vr);
    assert!(!ov.panel(bar).surface.parked());
    idle(&mut ov);
    ov.tick(&mut vr);
    assert!(ov.panel(bar).surface.parked());
    assert!(vr.backend.overlays[bar].destroyed);
    assert!(!ov.panel(bar).closed && ov.present_ids().contains(&bar));
    assert!(!ov.in_view(bar));
    // 解放中に届いた描画は送信せず保持する。
    ov.submit(&mut vr.backend, bar, 2, 2, &[9u8; 16]);
    ov.tick(&mut vr);
    assert_eq!(vr.backend.overlays.len(), 2);
    // 持ち主をポイントすると同じキー・描画順で再生成し、保持していた描画で出現する。
    controller(&mut vr, Pose::IDENTITY, &[]);
    ov.tick(&mut vr);
    assert!(!ov.panel(bar).surface.parked());
    assert_eq!(ov.panel(bar).overlay_id(), OverlayId(2));
    let o = &vr.backend.overlays[2];
    assert_eq!((o.key.as_str(), o.alpha), ("bar", 1.0));
    assert!(o.sort > vr.backend.overlays[0].sort);
    assert_eq!(o.texture.as_ref().unwrap().rgba, [9u8; 16]);
    assert_eq!(o.pose, ov.panel(bar).pose);
    assert!(!o.destroyed);
    // アニメーションありならフェードアウトに時間をかける（タイムアウト直後はまだ表示中）。
    ov.set_animated(&mut vr.backend, bar, true);
    vr.backend.frame.controllers.clear();
    ov.tick(&mut vr);
    idle(&mut ov);
    ov.tick(&mut vr);
    assert!(!ov.panel(bar).surface.parked());
    assert!(vr.backend.overlays[2].alpha > 0.99);
}

/// 表示維持を要求されたバーは、指していなくても消えない。眠っていたバーは再表示し、要求を外すとまた消える。
#[test]
fn a_nav_bar_asked_to_stay_awake_does_not_go_away() {
    let (mut vr, mut ov) = setup();
    let bar = ov
        .add_panel(
            &mut vr.backend,
            "bar",
            Pose::IDENTITY,
            Vec2::new(0.2, 0.05),
            (2, 2),
        )
        .unwrap();
    ov.set_nav_bar(&mut vr.backend, bar, 0);
    ov.set_animated(&mut vr.backend, 0, false);
    ov.set_animated(&mut vr.backend, bar, false);
    ov.submit(&mut vr.backend, 0, 2, 2, &[255u8; 16]);
    ov.submit(&mut vr.backend, bar, 2, 2, &[7u8; 16]);
    let idle = |ov: &mut Overlay| ov.panels[bar].pointed_at -= NAV_BAR_LINGER;
    ov.tick(&mut vr);
    idle(&mut ov);
    ov.tick(&mut vr);
    assert!(ov.panel(bar).surface.parked(), "asleep while nobody points");
    ov.set_stay_awake(bar, true);
    ov.tick(&mut vr);
    assert!(!ov.panel(bar).surface.parked());
    idle(&mut ov);
    ov.tick(&mut vr);
    assert!(!ov.panel(bar).surface.parked(), "stays while asked");
    ov.set_stay_awake(bar, false);
    ov.tick(&mut vr);
    idle(&mut ov);
    ov.tick(&mut vr);
    assert!(ov.panel(bar).surface.parked());
}

#[test]
fn hidden_docked_panel_keeps_its_nav_bar_size_while_undocking() {
    let (mut vr, mut ov) = with_slot_child();
    let bar = ov
        .add_panel(
            &mut vr.backend,
            "nav",
            Pose::IDENTITY,
            Vec2::new(0.2, 0.05),
            (200, 50),
        )
        .unwrap();
    ov.set_nav_bar(&mut vr.backend, bar, 1);
    ov.tick(&mut vr);
    let size = ov.panel(bar).size;
    ov.set_hidden(&mut vr.backend, 1, true);
    ov.set_parent(&mut vr.backend, 1, None);
    ov.tick(&mut vr);
    assert_eq!(ov.panel(bar).size, size);
}

#[test]
fn child_follows_its_parent() {
    let (mut vr, mut ov) = with_child(false);
    ov.set_pose(0, at(1.0, 2.0, -1.0));
    ov.tick(&mut vr);
    assert!(
        ov.panel(1)
            .pose
            .position
            .abs_diff_eq(Vec3::new(1.0, 2.0, -0.9), 1e-5)
    );
    assert!(
        vr.backend.overlays[1]
            .pose
            .position
            .abs_diff_eq(Vec3::new(1.0, 2.0, -0.9), 1e-5)
    );
    // デバイスアタッチした親にも追従する。
    ov.attach(&mut vr.backend, 0, Device::Hmd, at(0.0, 0.0, -1.0));
    vr.backend.frame.hmd = at(3.0, 0.0, 0.0);
    ov.tick(&mut vr);
    assert!(
        ov.panel(1)
            .pose
            .position
            .abs_diff_eq(Vec3::new(3.0, 0.0, -0.9), 1e-5)
    );
}

#[test]
fn grabbing_the_child_carries_the_parent_only_when_asked() {
    for carry in [true, false] {
        let (mut vr, mut ov) = with_child(carry);
        // 子（手前）をグラブして右へ移動する。
        controller(&mut vr, Pose::IDENTITY, &[("squeeze/value", 1.0)]);
        ov.tick(&mut vr);
        controller(&mut vr, at(1.0, 0.0, 0.0), &[("squeeze/value", 1.0)]);
        settle(&mut vr, &mut ov);
        assert!(ov.panel(1).pose.position.x > 0.9);
        assert_eq!(ov.panel(0).pose.position.x > 0.9, carry, "carry = {carry}");
        // リリース後も親が移動すれば子は新しい相対位置のまま追従する。
        controller(&mut vr, at(1.0, 0.0, 0.0), &[]);
        ov.tick(&mut vr);
        let (parent, child) = (ov.panel(0).pose, ov.panel(1).pose.position);
        ov.set_pose(0, Pose::new(parent.position + Vec3::Y, parent.orientation));
        ov.tick(&mut vr);
        assert!(ov.panel(1).pose.position.abs_diff_eq(child + Vec3::Y, 1e-4));
    }
}

#[test]
fn parent_is_dimmed_and_blocked_while_a_child_is_open() {
    let (mut vr, mut ov) = with_child(false);
    // ランタイムが明度乗算に非対応の場合はピクセルを暗くして送信する。
    vr.backend.unsupported_tint = true;
    ov.set_animated(&mut vr.backend, 0, false);
    ov.submit(&mut vr.backend, 0, 1, 1, &[200, 100, 50, 255]);
    ov.tick(&mut vr);
    let pixel =
        |vr: &Subsystems<MockBackend>| vr.backend.overlays[0].texture.as_ref().unwrap().pixel(0, 0);
    assert_eq!(pixel(&vr), [110, 55, 28, 255]);
    // 子の外（親のみの領域）をプレスしても親には届かない。
    controller(&mut vr, at(0.45, 0.0, 0.0), &[("trigger/value", 1.0)]);
    assert!(ov.tick(&mut vr).is_empty());
    controller(&mut vr, at(0.45, 0.0, 0.0), &[]);
    ov.tick(&mut vr);
    // 子が close されると復帰する。
    ov.close(&mut vr.backend, 1);
    ov.tick(&mut vr);
    assert_eq!(pixel(&vr), [200, 100, 50, 255]);
    controller(&mut vr, at(0.45, 0.0, 0.0), &[("trigger/value", 1.0)]);
    assert!(!ov.tick(&mut vr).is_empty());
}

#[test]
fn slot_child_stands_on_its_parent_without_dimming_or_blocking_it() {
    let (mut vr, mut ov) = with_child(true);
    let tilt = 0.5;
    if let Some(p) = ov.panels[1].parent.as_mut() {
        (p.docked, p.slot) = (true, Some(tilt));
    }
    ov.set_animated(&mut vr.backend, 0, false);
    ov.submit(&mut vr.backend, 0, 1, 1, &[200, 100, 50, 255]);
    ov.tick(&mut vr);
    // 親は暗転せずプレス可能。
    assert_eq!(ov.panel(0).dim, 0.0);
    controller(&mut vr, at(0.45, -0.45, 0.0), &[("trigger/value", 1.0)]);
    assert!(!ov.tick(&mut vr).is_empty());
    // 子は親の上端に親から見て `tilt` だけ傾けて立つ。面の下端は上端から隙間分だけ上。
    let (parent, child) = (ov.panel(0).pose, ov.panel(1));
    let local = parent.inverse() * child.pose;
    assert!(
        local
            .orientation
            .abs_diff_eq(Quat::from_rotation_x(tilt), 1e-5)
    );
    let up = local.orientation * Vec3::Y;
    let bottom = local.position - up * (child.size.y / 2.0 - face_margin(child));
    let top = 0.5 - face_margin(ov.panel(0));
    assert!(
        bottom.abs_diff_eq(Vec3::Y * top + up * SLOT_GAP, 1e-4),
        "{bottom}"
    );
    // 親を移動すると追従する。
    ov.set_pose(0, at(0.0, 1.0, -1.0));
    ov.tick(&mut vr);
    assert!(
        (ov.panel(0).pose.inverse() * ov.panel(1).pose)
            .position
            .abs_diff_eq(local.position, 1e-4)
    );
}

#[test]
fn undocking_a_slot_child_pulls_it_away_from_its_parent() {
    let (mut vr, mut ov) = with_child(true);
    let slot = Parent {
        panel: 0,
        carry: true,
        docked: true,
        slot: Some(0.0),
        ..Default::default()
    };
    ov.set_parent(&mut vr.backend, 1, Some(slot));
    ov.set_animated(&mut vr.backend, 1, false);
    ov.tick(&mut vr);
    let docked = ov.panel(1).pose;
    ov.set_parent(&mut vr.backend, 1, None);
    ov.tick(&mut vr);
    let pulled = docked * Pose::new(Vec3::Z * UNDOCK_PULL, Quat::IDENTITY);
    assert!(ov.panel(1).pose.position.abs_diff_eq(pulled.position, 1e-4));
    // アンドック後は親に追従しない。
    ov.set_pose(0, at(0.0, 1.0, -1.0));
    ov.tick(&mut vr);
    assert!(ov.panel(1).pose.position.abs_diff_eq(pulled.position, 1e-4));
}

#[test]
fn grabbing_the_parent_moves_the_slot_child_and_resizes_nothing() {
    const RESIZE: &str = vr::RESIZE_INPUT;
    let (mut vr, mut ov) = with_slot_child();
    let sizes = (ov.panel(0).size, ov.panel(1).size);
    // 親のみの領域をグラブすると上のスロット子をグラブした扱いになる。
    let p = ov.panel(0).pose.position;
    controller(
        &mut vr,
        at(p.x + 0.45, p.y - 0.45, 0.0),
        &[("squeeze/value", 1.0)],
    );
    ov.tick(&mut vr);
    assert!(ov.grabbed(1) && !ov.grabbed(0));
    // リサイズ入力を加えても、グラブ対象（親）とは異なるためサイズは変わらない。
    controller(
        &mut vr,
        at(p.x + 1.45, p.y - 0.45, 0.0),
        &[("squeeze/value", 1.0), (RESIZE, 1.0)],
    );
    settle(&mut vr, &mut ov);
    assert_eq!((ov.panel(0).size, ov.panel(1).size), sizes);
    // 子は頭方向を向いて直立し、親は子の下に追従する。
    assert!(ov.panel(1).pose.position.x > 0.9);
    let local = ov.panel(0).pose.inverse() * ov.panel(1).pose;
    let expected = ov.slot_offset(1, 0, 0.0);
    assert!(
        local.position.abs_diff_eq(expected.position, 1e-3),
        "{local:?}"
    );
}

#[test]
fn a_stream_in_a_slot_keeps_its_height_and_follows_the_aspect_in_width() {
    let (_vr, mut ov) = with_slot_child();
    let height = ov.panel(1).size.y;
    ov.set_content_resolution(1, (1920, 1080));
    assert_eq!(ov.panel(1).size.y, height);
    assert!((ov.panel(1).size.x - height * 16.0 / 9.0).abs() < 1e-5);
    // ドックしていなければ従来どおり幅を維持する。
    let width = ov.panel(0).size.x;
    ov.set_content_resolution(0, (1920, 1080));
    assert_eq!(ov.panel(0).size.x, width);
}

#[test]
fn fitting_height_restores_a_stream_captured_before_docking() {
    let (mut vr, mut ov) = with_slot_child();
    ov.set_parent(&mut vr.backend, 1, None);
    ov.set_content_resolution(1, (1920, 1080));
    assert!(ov.panel(1).size.y < 0.768);
    ov.set_parent(
        &mut vr.backend,
        1,
        Some(Parent {
            panel: 0,
            docked: true,
            slot: Some(0.0),
            ..Default::default()
        }),
    );
    ov.fit_height(&mut vr.backend, 1, 0.768);
    assert!((ov.panel(1).size.y - 0.768).abs() < 1e-5);
    assert!((ov.panel(1).size.x - 0.768 * 16.0 / 9.0).abs() < 1e-5);
}

/// ドック画面が入れ替わりで消える（隠す・閉じる）際は後方へ退避する。アンドック時は手前へ出さない。
#[test]
fn a_slot_child_retreats_while_it_fades_away() {
    let (mut vr, mut ov) = with_slot_child();
    ov.set_animated(&mut vr.backend, 1, true);
    ov.submit(&mut vr.backend, 1, 1, 1, &[200, 100, 50, 255]);
    ov.panels[1].opacity = 1.0;
    let before = ov.panel(1).pose;
    ov.set_hidden(&mut vr.backend, 1, true);
    ov.set_parent(&mut vr.backend, 1, None);
    let glide = &ov.glides[&1];
    let back = before * Pose::new(Vec3::NEG_Z * SLOT_RETREAT, Quat::IDENTITY);
    assert!(
        glide
            .to
            .is_some_and(|to| to.position.abs_diff_eq(back.position, 1e-5))
    );
    assert!(
        ov.panel(1).pose.position.abs_diff_eq(before.position, 1e-5),
        "手前への移動なし"
    );
}

/// ポップオーバー（ドックして外側プレスで閉じる子）は他パネルより前の描画順。
#[test]
fn popovers_are_drawn_in_front_of_panels() {
    let (mut vr, mut ov) = with_child(true);
    ov.set_parent(
        &mut vr.backend,
        1,
        Some(Parent {
            panel: 0,
            carry: true,
            docked: true,
            dismiss: true,
            ..Default::default()
        }),
    );
    ov.tick(&mut vr);
    assert!(vr.backend.overlays[1].sort > vr.backend.overlays[0].sort);
}

#[test]
fn docked_panels_nav_bar_keeps_its_size_at_any_distance() {
    let (mut vr, mut ov) = with_slot_child();
    let bar = ov
        .add_panel(
            &mut vr.backend,
            "bar",
            Pose::IDENTITY,
            Vec2::new(0.4, 0.05),
            (40, 5),
        )
        .unwrap();
    ov.set_nav_bar(&mut vr.backend, bar, 1);
    ov.tick(&mut vr);
    let near = ov.panel(bar).size;
    vr.backend.frame.hmd.position = Vec3::Z * 3.0;
    ov.tick(&mut vr);
    assert!(ov.panel(bar).size.abs_diff_eq(near, 1e-5));
    assert!(
        near.abs_diff_eq(Vec2::new(0.4, 0.05), 1e-5),
        "1m 先でのサイズ固定"
    );
}

/// 切り離し・はめ込みで固定と距離比例が入れ替わっても、バーの大きさは一瞬で飛ばず滑らかに移る。
#[test]
fn nav_bar_eases_between_fixed_and_distance_scaling() {
    let (mut vr, mut ov) = with_slot_child();
    let bar = ov
        .add_panel(
            &mut vr.backend,
            "bar",
            Pose::IDENTITY,
            Vec2::new(0.4, 0.05),
            (2, 2),
        )
        .unwrap();
    ov.set_nav_bar(&mut vr.backend, bar, 1);
    ov.submit(&mut vr.backend, bar, 2, 2, &[255u8; 16]);
    vr.backend.frame.hmd.position = Vec3::Z * 3.0;
    ov.tick(&mut vr);
    let slot = ov.panel(1).parent;
    let t0 = Instant::now();
    for (secs, parent, docked) in [(0, None, false), (2, slot, true)] {
        let from = ov.panel(bar).size.x;
        ov.set_parent(&mut vr.backend, 1, parent);
        let start = t0 + std::time::Duration::from_secs(secs);
        let mut at = |ov: &mut Overlay, ms| {
            ov.place_nav_bars(
                &mut vr.backend,
                start + std::time::Duration::from_millis(ms),
            );
            ov.panel(bar).size.x
        };
        let first = at(&mut ov, 0);
        assert!((first - from).abs() < 1e-4, "{from} → {first}");
        let mid = at(&mut ov, 150);
        let last = at(&mut ov, 1000);
        assert!((mid - from) * (last - mid) > 0.0, "{from} → {mid} → {last}");
        assert_eq!((last - 0.4).abs() < 1e-5, docked, "{last}");
    }
}

#[test]
fn resizing_a_slot_child_keeps_its_bottom_on_the_parent() {
    const RESIZE: &str = vr::RESIZE_INPUT;
    let (mut vr, mut ov) = with_slot_child();
    // 実際のピクセル密度でシャドウマージンを計算し、親と子の面が重ならないようにする。
    ov.panels[0].resolution = (1000, 1000);
    ov.panels[1].resolution = (400, 400);
    ov.tick(&mut vr);
    let eye_level = ov.panel(1).pose.position.y;
    let parent_pose = ov.panel(0).pose;
    ov.set_pose(
        0,
        Pose::new(
            parent_pose.position - Vec3::Y * eye_level,
            parent_pose.orientation,
        ),
    );
    ov.tick(&mut vr);
    // 子をグラブして（グラブ対象そのものなので）リサイズする。
    let c = ov.panel(1).pose.position;
    let aim = at(c.x, c.y, 0.0);
    controller(&mut vr, aim, &[("squeeze/value", 1.0)]);
    ov.tick(&mut vr);
    assert!(ov.grabbed(1));
    let parent = ov.panel(0).pose.position;
    let size = ov.panel(1).size;
    controller(&mut vr, aim, &[("squeeze/value", 1.0), (RESIZE, 1.0)]);
    for _ in 0..5 {
        ov.tick(&mut vr);
    }
    assert!(ov.panel(1).size.x > size.x);
    // リサイズしても親はほぼ不動（頭方向を向くためのわずかな回転はある）。
    assert!(
        ov.panel(0).pose.position.abs_diff_eq(parent, 1e-2),
        "{} -> {}",
        parent,
        ov.panel(0).pose.position
    );
    let held = ov.panel(1).pose.position;
    controller(&mut vr, aim, &[]);
    ov.tick(&mut vr);
    assert!(ov.panel(1).pose.position.abs_diff_eq(held, 1e-3));
}

#[test]
fn hiding_a_parent_hides_its_children_and_stops_input_until_shown() {
    let (mut vr, mut ov) = with_child(true);
    ov.set_animated(&mut vr.backend, 0, false);
    ov.set_animated(&mut vr.backend, 1, false);
    ov.set_hidden(&mut vr.backend, 0, true);
    ov.tick(&mut vr);
    assert!(ov.panel(0).hidden && ov.panel(1).hidden && !ov.panel(0).closed);
    assert_eq!(ov.panel(0).opacity, 0.0);
    controller(&mut vr, at(0.0, 0.0, 0.0), &[("trigger/value", 1.0)]);
    assert!(ov.tick(&mut vr).is_empty());
    controller(&mut vr, at(0.0, 0.0, 0.0), &[]);
    ov.tick(&mut vr);
    ov.set_hidden(&mut vr.backend, 0, false);
    ov.tick(&mut vr);
    assert!(!ov.panel(1).hidden && ov.panel(0).opacity == 1.0);
    controller(&mut vr, at(0.0, 0.0, 0.0), &[("trigger/value", 1.0)]);
    assert!(!ov.tick(&mut vr).is_empty());
}

#[test]
fn hiding_a_dialog_restores_its_parents_brightness() {
    let (mut vr, mut ov) = with_child(true);
    ov.tick(&mut vr);
    assert_eq!(ov.panel(0).dim_to, STYLE.dim);
    ov.set_hidden(&mut vr.backend, 1, true);
    ov.tick(&mut vr);
    assert_eq!(ov.panel(0).dim_to, 0.0);
}

#[test]
fn hidden_state_is_inherited_without_losing_the_childs_own_request() {
    let (mut vr, mut ov) = with_child(false);
    ov.set_hidden(&mut vr.backend, 1, true);
    ov.set_hidden(&mut vr.backend, 0, true);
    ov.set_hidden(&mut vr.backend, 0, false);
    assert!(ov.panel(1).hidden, "the child's own hide request remains");
    ov.set_hidden(&mut vr.backend, 1, false);
    assert!(!ov.panel(1).hidden);

    ov.set_parent(&mut vr.backend, 1, None);
    ov.set_hidden(&mut vr.backend, 0, true);
    ov.set_parent(
        &mut vr.backend,
        1,
        Some(Parent {
            panel: 0,
            ..Default::default()
        }),
    );
    assert!(
        ov.panel(1).hidden,
        "a newly attached child inherits the parent state"
    );
    ov.set_hidden(&mut vr.backend, 1, false);
    assert!(ov.panel(1).hidden, "a hidden parent still hides its child");
    ov.set_parent(&mut vr.backend, 1, None);
    assert!(
        !ov.panel(1).hidden,
        "detaching removes inherited visibility"
    );
}

#[test]
fn a_nav_bar_cannot_also_be_a_child_and_a_child_cannot_be_a_nav_bar() {
    let (mut vr, mut ov) = with_child(false);
    ov.set_parent(&mut vr.backend, 1, None);
    ov.set_animated(&mut vr.backend, 0, false);
    ov.set_animated(&mut vr.backend, 1, false);
    let bar = ov
        .add_panel(
            &mut vr.backend,
            "bar",
            Pose::IDENTITY,
            Vec2::new(0.2, 0.05),
            (200, 50),
        )
        .unwrap();
    ov.set_animated(&mut vr.backend, bar, false);
    ov.set_nav_bar(&mut vr.backend, bar, 1);

    // 隠れている別のパネルを親に付けようとしても拒否され、持ち主の表示にそのまま従う。
    ov.set_hidden(&mut vr.backend, 0, true);
    ov.set_parent(
        &mut vr.backend,
        bar,
        Some(Parent {
            panel: 0,
            ..Default::default()
        }),
    );
    assert_eq!(ov.panel(bar).parent, None);
    assert_eq!(ov.panel(bar).nav_bar_of, Some(1));
    ov.tick(&mut vr);
    assert!(!ov.panel(bar).hidden);
    assert_eq!(ov.panel(bar).opacity, 1.0);
    let center = ov.panel(bar).pose.position;
    let aim = Pose::new(
        Vec3::ZERO,
        Quat::from_rotation_arc(Vec3::NEG_Z, center.normalize()),
    );
    controller(&mut vr, aim, &[]);
    ov.tick(&mut vr);
    controller(&mut vr, aim, &[("trigger/value", 1.0)]);
    let events = ov.tick(&mut vr);
    assert!(
        events
            .iter()
            .any(|e| e.panel == bar && matches!(e.event, PointerEvent::Down { .. })),
        "a visible nav bar stays selectable"
    );
    controller(&mut vr, aim, &[]);
    ov.tick(&mut vr);

    // 親の表示・非表示や切り離しは、ナビゲーションバーの関係に影響しない。
    ov.set_hidden(&mut vr.backend, 0, false);
    ov.tick(&mut vr);
    assert!(!ov.panel(bar).hidden && ov.panel(bar).opacity == 1.0);
    ov.set_parent(&mut vr.backend, bar, None);
    assert_eq!(ov.panel(bar).nav_bar_of, Some(1));

    // 逆順でも同じである。子はナビゲーションバーになれず、切り離してからになれる。
    ov.set_hidden(&mut vr.backend, 0, true);
    ov.set_parent(
        &mut vr.backend,
        1,
        Some(Parent {
            panel: 0,
            ..Default::default()
        }),
    );
    assert!(ov.panel(1).hidden, "the child inherits the hidden parent");
    let owner = ov
        .add_panel(
            &mut vr.backend,
            "owner",
            at(0.5, 0.0, -1.0),
            Vec2::new(0.4, 0.4),
            (40, 40),
        )
        .unwrap();
    ov.set_nav_bar(&mut vr.backend, 1, owner);
    assert_eq!(ov.panel(1).nav_bar_of, None);
    ov.set_parent(&mut vr.backend, 1, None);
    assert!(!ov.panel(1).hidden);
    ov.set_nav_bar(&mut vr.backend, 1, owner);
    assert_eq!(ov.panel(1).nav_bar_of, Some(owner));
    ov.tick(&mut vr);
    assert!(!ov.panel(1).hidden);
}

#[test]
fn a_dialogs_nav_bar_is_inside_the_dialog() {
    let (mut vr, mut ov) = with_child(false);
    ov.panels[1].parent.as_mut().unwrap().dismiss = true;
    let bar = ov
        .add_panel(
            &mut vr.backend,
            "dialog-bar",
            Pose::IDENTITY,
            Vec2::new(0.2, 0.05),
            (200, 50),
        )
        .unwrap();
    ov.set_nav_bar(&mut vr.backend, bar, 1);
    ov.tick(&mut vr);
    let center = ov.panel(bar).pose.position;
    let aim = Pose::new(
        Vec3::ZERO,
        Quat::from_rotation_arc(Vec3::NEG_Z, center.normalize()),
    );
    controller(&mut vr, aim, &[]);
    ov.tick(&mut vr);
    controller(&mut vr, aim, &[("trigger/value", 1.0)]);
    let events = ov.tick(&mut vr);
    assert!(!ov.panel(1).closed);
    assert!(
        events
            .iter()
            .any(|e| e.panel == bar && matches!(e.event, PointerEvent::Down { .. }))
    );
}

#[test]
fn parent_and_nav_bar_relations_reject_cycles_and_invalid_ids() {
    let (mut vr, mut ov) = with_child(false);
    let bar = ov
        .add_panel(
            &mut vr.backend,
            "bar",
            Pose::IDENTITY,
            Vec2::new(0.2, 0.05),
            (200, 50),
        )
        .unwrap();
    ov.set_nav_bar(&mut vr.backend, bar, 1);
    ov.set_parent(
        &mut vr.backend,
        1,
        Some(Parent {
            panel: bar,
            ..Default::default()
        }),
    );
    assert_eq!(ov.panel(1).parent.unwrap().panel, 0);
    ov.set_nav_bar(&mut vr.backend, 0, 1);
    assert_eq!(ov.panel(0).nav_bar_of, None);
    ov.set_parent(
        &mut vr.backend,
        1,
        Some(Parent {
            panel: usize::MAX,
            ..Default::default()
        }),
    );
    ov.set_parent(&mut vr.backend, usize::MAX, None);
    ov.set_nav_bar(&mut vr.backend, 1, usize::MAX);
    assert_eq!(ov.panel(1).parent.unwrap().panel, 0);
}

/// 子の親から見た姿勢を変えると、子はそこへ移り、以後は新しい姿勢で親に付いてくる。
#[test]
fn set_offset_moves_a_child_to_its_new_place_by_its_parent() {
    let (mut vr, mut ov) = with_child(true);
    let to = Pose::new(Vec3::new(0.5, 0.2, 0.1), Quat::IDENTITY);
    ov.set_offset(1, to);
    for _ in 0..3 {
        ov.tick(&mut vr);
    }
    let want = ov.panel(0).pose * to;
    assert!(ov.panel(1).pose.position.abs_diff_eq(want.position, 1e-4));
    // 親のない独立したパネルは動かさない。
    let before = ov.panel(0).pose;
    ov.set_offset(0, to);
    ov.tick(&mut vr);
    assert_eq!(ov.panel(0).pose, before);
}

/// 子がいなくても `set_dimmed` で暗くでき、戻すと明るくなる。暗くしても入力は止めない（止めるのは描画側）。
#[test]
fn a_dimmed_panel_darkens_without_a_child_and_still_takes_input() {
    let (mut vr, mut ov) = setup();
    ov.set_dimmed(0, true);
    ov.tick(&mut vr);
    assert_eq!(ov.panel(0).dim_to, STYLE.dim);
    controller(&mut vr, at(0.0, 0.0, 0.0), &[("trigger/value", 1.0)]);
    assert!(ov.tick(&mut vr).iter().any(|e| e.panel == 0));
    ov.set_dimmed(0, false);
    ov.tick(&mut vr);
    assert_eq!(ov.panel(0).dim_to, 0.0);
}

#[test]
fn hud_child_sits_in_the_top_left_corner_without_taking_input() {
    let (mut vr, mut ov) = with_child(false);
    ov.panels[1].parent.as_mut().unwrap().hud = true;
    ov.tick(&mut vr);
    let corner = Vec3::new(-0.3, 0.3, -1.0 + HUD_LIFT);
    assert!(ov.panel(1).pose.position.abs_diff_eq(corner, 1e-5));
    // 親のアスペクト比が変わっても角に追従する。
    ov.panels[0].size = Vec2::new(1.0, 0.5);
    ov.tick(&mut vr);
    let corner = Vec3::new(-0.3, 0.05, -1.0 + HUD_LIFT);
    assert!(ov.panel(1).pose.position.abs_diff_eq(corner, 1e-5));
    // 重なった部分をプレスしてもレーザーは透過して親へ届く（親はブロックされない）。
    controller(&mut vr, at(-0.3, 0.05, 0.0), &[("trigger/value", 1.0)]);
    let events = ov.tick(&mut vr);
    assert!(!events.is_empty());
    assert!(events.iter().all(|e| e.panel == 0));
}

/// `id` を親（ID 0）の面の `area` に重ねる。
fn lay_over(vr: &mut Subsystems<MockBackend>, ov: &mut Overlay, id: PanelId, area: [f32; 4]) {
    ov.set_parent(
        &mut vr.backend,
        id,
        Some(Parent {
            panel: 0,
            over: Some(area),
            ..Default::default()
        }),
    );
}

/// 前面レイヤー（`Parent::over`）は親の面の指定した範囲に配置され、親のサイズが変わっても追従する。親を暗くせず、重なった所を押すと子に届く。
#[test]
fn over_child_covers_its_area_of_the_parent_and_takes_input() {
    let (mut vr, mut ov) = with_child(false);
    // どちらも全面描画（影の余白なし）。
    ov.set_panel_capture(0, true);
    ov.set_panel_capture(1, true);
    ov.set_content_resolution(1, (25, 50));
    lay_over(&mut vr, &mut ov, 1, [0.5, 0.25, 0.25, 0.5]);
    assert!(ov.panel(1).size.abs_diff_eq(Vec2::new(0.25, 0.5), 1e-5));
    let at_area = Vec3::new(0.125, 0.0, -1.0 + LIFT_STEP);
    assert!(ov.panel(1).pose.position.abs_diff_eq(at_area, 1e-5));
    ov.panels[0].size = Vec2::new(2.0, 2.0);
    ov.tick(&mut vr);
    assert!(ov.panel(1).size.abs_diff_eq(Vec2::new(0.5, 1.0), 1e-5));
    let at_area = Vec3::new(0.25, 0.0, -1.0 + LIFT_STEP);
    assert!(ov.panel(1).pose.position.abs_diff_eq(at_area, 1e-5));
    assert_eq!(ov.panel(0).dim_to, 0.0);
    controller(&mut vr, at(0.25, 0.0, 0.0), &[("trigger/value", 1.0)]);
    let events = ov.tick(&mut vr);
    assert!(!events.is_empty());
    assert!(events.iter().all(|e| e.panel == 1));
}

/// 前面レイヤー（`Parent::over`）をグラブすると親をグラブし、子は親の面の同じ位置に追従する。
#[test]
fn grabbing_an_over_child_grabs_the_parent() {
    let (mut vr, mut ov) = with_child(false);
    ov.set_panel_capture(0, true);
    ov.set_panel_capture(1, true);
    lay_over(&mut vr, &mut ov, 1, [0.5, 0.25, 0.25, 0.5]);
    // 親から見た子の位置（掴んだ親は頭へ向くので、空間の座標では比べない）。
    let local = |ov: &Overlay| {
        ov.panel(0)
            .pose
            .inverse()
            .transform_point(ov.panel(1).pose.position)
    };
    let before = local(&ov);
    controller(&mut vr, at(0.125, 0.0, 0.0), &[("squeeze/value", 1.0)]);
    ov.tick(&mut vr);
    assert!(ov.grabbed(0) && !ov.grabbed(1));
    controller(&mut vr, at(1.125, 0.0, 0.0), &[("squeeze/value", 1.0)]);
    settle(&mut vr, &mut ov);
    assert!(ov.panel(0).pose.position.x > 0.9);
    assert!(local(&ov).abs_diff_eq(before, 1e-4));
}

/// キャプチャーするパネルを押したまま別のキャプチャーするパネルを指すと、入力は押したパネルへ送り、指しているパネルを
/// `drag_over` で通知する。
#[test]
fn a_captured_drag_reports_the_other_captured_panel_it_points_at() {
    let (mut vr, mut ov) = with_child(false);
    ov.set_panel_capture(0, true);
    ov.set_panel_capture(1, true);
    ov.set_content_resolution(1, (25, 50));
    lay_over(&mut vr, &mut ov, 1, [0.5, 0.25, 0.25, 0.5]);
    controller(&mut vr, at(-0.25, 0.0, 0.0), &[("trigger/value", 1.0)]);
    ov.tick(&mut vr);
    assert_eq!(ov.drag_over(Hand::Right), None);
    controller(&mut vr, at(0.125, 0.0, 0.0), &[("trigger/value", 1.0)]);
    let events = ov.tick(&mut vr);
    assert!(events.iter().all(|e| e.panel == 0));
    assert_eq!(ov.drag_over(Hand::Right).map(|o| o.0), Some(1));
    // 離した tick も指している先を通知する。
    controller(&mut vr, at(0.125, 0.0, 0.0), &[]);
    ov.tick(&mut vr);
    assert_eq!(ov.drag_over(Hand::Right).map(|o| o.0), Some(1));
    ov.tick(&mut vr);
    assert_eq!(ov.drag_over(Hand::Right), None);
}

/// 範囲と縦横比が違っても引き伸ばさず収める。影の余白がある子は、余白を除いた面を範囲に合わせる。
#[test]
fn over_child_fits_its_face_into_the_area_without_stretching() {
    let (mut vr, mut ov) = with_child(false);
    ov.set_panel_capture(0, true);
    let margin = STYLE.panel.margin as u32;
    ov.set_content_resolution(1, (100 + 2 * margin, 100 + 2 * margin));
    lay_over(&mut vr, &mut ov, 1, [0.0, 0.0, 0.5, 0.25]);
    let child = ov.panel(1);
    assert!((child.size.x - child.size.y).abs() < 1e-5);
    let face = child.size - Vec2::splat(2.0 * face_margin(child));
    assert!(face.abs_diff_eq(Vec2::splat(0.25), 1e-5), "{face}");
    let center = Vec3::new(-0.25, 0.375, -1.0 + LIFT_STEP);
    assert!(child.pose.position.abs_diff_eq(center, 1e-5));
}

/// 同じ親の前面レイヤー（`Parent::over`）どうしは、後から開いたものが描画順も奥行きも上。先の子が閉じたら詰める。枚数に上限はない。
#[test]
fn later_over_children_stack_above_earlier_ones() {
    let (mut vr, mut ov) = with_child(false);
    lay_over(&mut vr, &mut ov, 1, [0.1, 0.1, 0.5, 0.5]);
    let mut ids = vec![1];
    for i in 0..10 {
        let key = format!("over{i}");
        let id = ov
            .add_panel(
                &mut vr.backend,
                &key,
                at(0.0, 0.0, -0.9),
                Vec2::splat(0.4),
                (40, 40),
            )
            .unwrap();
        lay_over(&mut vr, &mut ov, id, [0.1, 0.1, 0.5, 0.5]);
        ids.push(id);
    }
    ov.tick(&mut vr);
    let sorts = |ov: &Overlay, ids: &[PanelId]| -> Vec<u32> {
        ids.iter().map(|&i| ov.panel(i).surface.sort()).collect()
    };
    let depth = |ov: &Overlay, id: PanelId| ov.panel(id).pose.position.z + 1.0;
    assert!(sorts(&ov, &ids).is_sorted_by(|a, b| a < b));
    for (i, &id) in ids.iter().enumerate() {
        let want = LIFT_STEP * (i + 1) as f32;
        assert!((depth(&ov, id) - want).abs() < 1e-5, "{i}");
    }
    ov.set_animated(&mut vr.backend, 1, false);
    ov.close(&mut vr.backend, 1);
    ov.tick(&mut vr);
    ov.tick(&mut vr);
    assert!((depth(&ov, ids[1]) - LIFT_STEP).abs() < 1e-5);
}

#[test]
fn pressing_outside_the_child_closes_it_unless_blocked() {
    let press = |ov: &mut Overlay, vr: &mut Subsystems<MockBackend>, x: f32| {
        controller(vr, at(x, 0.0, 0.0), &[]);
        ov.tick(vr);
        controller(vr, at(x, 0.0, 0.0), &[("trigger/value", 1.0)]);
        ov.tick(vr);
    };
    // 子の内部をプレスしても閉じない。
    let (mut vr, mut ov) = with_child(false);
    ov.panels[1].parent.as_mut().unwrap().dismiss = true;
    press(&mut ov, &mut vr, 0.0);
    assert!(!ov.panel(1).closed);
    // 親上でも空間上でも閉じる。
    for x in [0.45, 3.0] {
        let (mut vr, mut ov) = with_child(false);
        ov.panels[1].parent.as_mut().unwrap().dismiss = true;
        press(&mut ov, &mut vr, x);
        assert!(ov.panel(1).closed && !ov.panel(0).closed, "x = {x}");
    }
    // dismiss 未設定の子は閉じない。
    let (mut vr, mut ov) = with_child(false);
    press(&mut ov, &mut vr, 0.45);
    assert!(!ov.panel(1).closed);
    // dismiss 時のプレスはその下の親には届かない（プレス中もリリースも）。
    let (mut vr, mut ov) = with_child(false);
    ov.panels[1].parent.as_mut().unwrap().dismiss = true;
    let mut seen = Vec::new();
    controller(&mut vr, at(0.45, 0.0, 0.0), &[]);
    seen.extend(ov.tick(&mut vr));
    for _ in 0..3 {
        controller(&mut vr, at(0.45, 0.0, 0.0), &[("trigger/value", 1.0)]);
        seen.extend(ov.tick(&mut vr));
    }
    controller(&mut vr, at(0.45, 0.0, 0.0), &[]);
    seen.extend(ov.tick(&mut vr));
    assert!(ov.panel(1).closed);
    assert!(
        !seen
            .iter()
            .any(|e| matches!(e.event, PointerEvent::Down { .. } | PointerEvent::Up { .. })),
        "{seen:?}"
    );
    // リリース後は親を通常どおりプレス可能。
    controller(&mut vr, at(0.45, 0.0, 0.0), &[("trigger/value", 1.0)]);
    assert!(
        ov.tick(&mut vr)
            .iter()
            .any(|e| matches!(e.event, PointerEvent::Down { .. }))
    );
}

/// 外側を押してポップオーバーを閉じた押下の間も、レーザーが当たっている親とナビゲーションバーは指している扱い
/// （バーが縮まない）。親の入力を止める子がまだ開いていれば、押している間も指していない扱いのまま。
#[test]
fn the_press_that_closes_a_popover_keeps_the_nav_bar_pointed() {
    for dialog in [false, true] {
        let (mut vr, mut ov) = with_child(true);
        let mut add = |ov: &mut Overlay, name, x| {
            ov.add_panel(
                &mut vr.backend,
                name,
                at(x, 0.0, -1.0),
                Vec2::splat(0.2),
                (20, 20),
            )
            .unwrap()
        };
        let bar = add(&mut ov, "bar", 0.0);
        let beside = add(&mut ov, "beside", 3.0);
        ov.set_nav_bar(&mut vr.backend, bar, 0);
        let popover = ov.panels[1].parent.as_mut().unwrap();
        (popover.docked, popover.dismiss) = (true, true);
        if dialog {
            let parent = Parent {
                panel: 0,
                ..Default::default()
            };
            ov.set_parent(&mut vr.backend, beside, Some(parent));
        }
        // 親の上で、ポップオーバーの外側。
        for (step, trigger) in [0.0, 1.0, 1.0, 0.0].into_iter().enumerate() {
            controller(&mut vr, at(0.45, 0.0, 0.0), &[("trigger/value", trigger)]);
            ov.tick(&mut vr);
            assert_eq!(ov.panel(1).closed, step > 0);
            assert_eq!(
                (ov.pointed(0), ov.pointed(bar)),
                (!dialog, !dialog),
                "dialog = {dialog}, step {step}"
            );
        }
    }
}

#[test]
fn pressing_a_nested_child_keeps_its_parent_dialog() {
    let (mut vr, mut ov) = with_child(false);
    ov.panels[1].parent.as_mut().unwrap().dismiss = true;
    let inner = ov
        .add_panel(
            &mut vr.backend,
            "inner",
            at(0.0, 0.0, -0.8),
            Vec2::new(0.2, 0.2),
            (20, 20),
        )
        .unwrap();
    ov.set_parent(
        &mut vr.backend,
        inner,
        Some(Parent {
            panel: 1,
            carry: false,
            dismiss: true,
            hud: false,
            docked: false,
            slot: None,
            stack: false,
            over: None,
            surface: false,
        }),
    );
    controller(&mut vr, at(0.0, 0.0, 0.0), &[("trigger/value", 1.0)]);
    ov.tick(&mut vr);
    assert!(!ov.panel(1).closed && !ov.panel(inner).closed);
    // 外側の子をプレスすると内側の子だけが閉じる。
    controller(&mut vr, at(0.15, 0.0, 0.0), &[]);
    ov.tick(&mut vr);
    controller(&mut vr, at(0.15, 0.0, 0.0), &[("trigger/value", 1.0)]);
    ov.tick(&mut vr);
    assert!(ov.panel(inner).closed && !ov.panel(1).closed);
}

#[test]
fn closing_the_parent_closes_its_children_and_cycles_are_refused() {
    let (mut vr, mut ov) = with_child(false);
    ov.set_parent(
        &mut vr.backend,
        0,
        Some(Parent {
            panel: 1,
            carry: false,
            dismiss: false,
            hud: false,
            docked: false,
            slot: None,
            stack: false,
            over: None,
            surface: false,
        }),
    );
    assert_eq!(
        ov.panel(0).parent,
        None,
        "a child cannot be its parent's parent"
    );
    ov.close(&mut vr.backend, 0);
    assert!(ov.panel(1).closed);
}

/// 通知のグループ: 親（0番。バー）・ドッキングパネル（1番）・別の親（2番。手首）とロックされた小型通知（3番。描画済み）。
fn with_toast() -> (Subsystems<MockBackend>, Overlay, PanelId) {
    let (mut vr, mut ov) = with_slot_child();
    let wrist = ov
        .add_panel(
            &mut vr.backend,
            "wrist",
            at(0.3, -0.4, -0.4),
            Vec2::splat(0.1),
            (40, 40),
        )
        .unwrap();
    let toast = ov
        .add_panel(
            &mut vr.backend,
            "toast",
            at(0.0, 0.3, -1.5),
            Vec2::new(0.3, 0.1),
            (300, 100),
        )
        .unwrap();
    ov.set_locked(&mut vr.backend, toast, true);
    ov.submit(&mut vr.backend, toast, 1, 1, &[200, 100, 50, 255]);
    ov.panels[toast].opacity = 1.0;
    ov.animations.clear();
    assert_eq!(wrist, 2);
    (vr, ov, toast)
}

/// トランジションを完了させスタック子が追従するまで tick する（1 tick は最低 1/120 秒進行）。
fn finish_glides(vr: &mut Subsystems<MockBackend>, ov: &mut Overlay) {
    for _ in 0..120 {
        ov.tick(vr);
    }
}

fn stack_on(panel: PanelId) -> Option<Parent> {
    Some(Parent {
        panel,
        carry: true,
        docked: true,
        slot: Some(0.0),
        stack: true,
        ..Default::default()
    })
}

/// スタック子はドック画面があればその上端の上に、無ければ親の上端の上に立つ。
#[test]
fn a_stacked_child_stands_on_the_docked_screen() {
    let (mut vr, mut ov, toast) = with_toast();
    ov.set_animated(&mut vr.backend, toast, false);
    ov.set_parent(&mut vr.backend, toast, stack_on(0));
    ov.tick(&mut vr);
    let (screen, t) = (ov.panel(1), ov.panel(toast));
    let screen_top = screen.pose.position.y + screen.size.y / 2.0 - face_margin(screen);
    let toast_bottom = t.pose.position.y - t.size.y / 2.0 + face_margin(t);
    assert!(
        (toast_bottom - screen_top - SLOT_GAP).abs() < 1e-4,
        "{toast_bottom} {screen_top}"
    );
    // 画面が隠れるとバーの上（画面の位置）へ降下する。
    ov.set_hidden(&mut vr.backend, 1, true);
    finish_glides(&mut vr, &mut ov);
    let (bar, t) = (ov.panel(0), ov.panel(toast));
    let bar_top = bar.pose.position.y + bar.size.y / 2.0 - face_margin(bar);
    let toast_bottom = t.pose.position.y - t.size.y / 2.0 + face_margin(t);
    assert!(
        (toast_bottom - bar_top - SLOT_GAP).abs() < 1e-3,
        "{toast_bottom} {bar_top}"
    );
}

/// 非表示中にスタック先へ移した子は再表示時に前の位置からスライドしない（その場に出現する。トーストの移動方式）。
/// ドック画面より前に描画する（ドック画面の出入りで上に移動する際、重なり部分のフリッカーを防止）。
#[test]
fn a_stacked_child_appears_in_place_and_in_front() {
    let (mut vr, mut ov, toast) = with_toast();
    ov.set_hidden(&mut vr.backend, toast, true);
    finish_glides(&mut vr, &mut ov);
    // 完全に消えてから移動（トーストはフェードアウト完了後に次の位置へ移動）。フェードは実時間で進むため即座に完了させる。
    ov.panels[toast].opacity = 0.0;
    ov.set_parent(&mut vr.backend, toast, stack_on(0));
    ov.set_hidden(&mut vr.backend, toast, false);
    ov.tick(&mut vr);
    let first = ov.panel(toast).pose.position;
    finish_glides(&mut vr, &mut ov);
    let last = ov.panel(toast).pose.position;
    assert!(first.distance(last) < 1e-3, "{first} → {last}");
    let sort = |key: &str| {
        vr.backend
            .overlays
            .iter()
            .find(|o| o.key == key)
            .unwrap()
            .sort
    };
    assert!(sort("toast") > sort("child"));
}

/// ロックされた子（スタックされた通知）があってもバーをグラブするとドック画面をグラブした扱いになる。
#[test]
fn a_locked_docked_child_does_not_change_what_a_grab_moves() {
    let (mut vr, mut ov, toast) = with_toast();
    ov.set_parent(&mut vr.backend, toast, stack_on(0));
    ov.tick(&mut vr);
    let frame = vr.poll();
    assert_eq!(
        crate::hand::grab_target(&ov.panels, &ov.present, 0, &frame).0,
        1
    );
    ov.set_parent(&mut vr.backend, 1, None);
    ov.set_parent(&mut vr.backend, toast, stack_on(2));
    assert_eq!(
        crate::hand::grab_target(&ov.panels, &ov.present, 2, &frame),
        (2, Pose::IDENTITY)
    );
}
/// デバイス追従パネルのナビゲーションバーと子（ポップオーバー）も同じデバイスへ相対配置される（ランタイムがルートと
/// 同じ姿勢で移動するため遅延なし）。ルートが未アタッチなら配置しない。
#[test]
fn nav_bar_and_children_follow_the_device_their_root_rides_on() {
    let (mut vr, mut ov) = with_child(true);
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
    ov.tick(&mut vr);
    assert_eq!(ov.panels[bar].follow, None);
    assert_eq!(ov.panels[1].follow, None);
    let device = Device::Controller(Hand::Right);
    ov.attach(&mut vr.backend, 0, device.clone(), at(0.0, 0.2, -0.5));
    let hand = Pose::new(Vec3::new(0.3, -0.2, -0.4), Quat::from_rotation_y(0.5));
    controller(&mut vr, hand, &[]);
    ov.tick(&mut vr);
    for id in [bar, 1] {
        let (d, offset) = ov.panels[id].follow.clone().expect("follows the device");
        assert_eq!(d, device);
        let pose = hand * offset;
        let p = ov.panels[id].pose;
        assert!(pose.position.abs_diff_eq(p.position, 1e-5), "{id}");
        assert!(pose.orientation.abs_diff_eq(p.orientation, 1e-5), "{id}");
    }
}
