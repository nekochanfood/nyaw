use super::*;
use crate::test_util::*;

/// ダッシュボード（0番）の上端にドッキング可能なパネル（1番、0.4 × 0.3m）がドッキングされた構成。パネルは目の高さの正面 1m に配置される。
/// `nav_bar` が `true` ならパネルにナビゲーションバー（2番）を付与する。
fn docked(nav_bar: bool) -> (Subsystems<MockBackend>, Overlay) {
    let (mut vr, mut ov) = setup();
    // バーは低く（影の余白が画面の中心に重ならない）。
    ov.fit_height(&mut vr.backend, 0, 0.2);
    let screen = ov
        .add_panel(
            &mut vr.backend,
            "screen",
            at(0.0, 0.0, -1.0),
            Vec2::new(0.4, 0.3),
            (400, 300),
        )
        .unwrap();
    if nav_bar {
        let bar = ov
            .add_panel(
                &mut vr.backend,
                "nav",
                Pose::IDENTITY,
                Vec2::new(0.2, 0.03),
                (200, 30),
            )
            .unwrap();
        ov.set_nav_bar(&mut vr.backend, bar, screen);
    }
    ov.set_animated(&mut vr.backend, screen, false);
    ov.set_resizable(0, false);
    ov.set_dock_slot(0, Some(0.0));
    ov.set_dockable(screen, true);
    ov.set_parent(&mut vr.backend, screen, Some(slot_parent()));
    ov.tick(&mut vr);
    let lift = ov.panel(screen).pose.position.y;
    ov.set_pose(0, at(0.0, -lift, -1.0));
    ov.tick(&mut vr);
    (vr, ov)
}

fn slot_parent() -> Parent {
    Parent {
        panel: 0,
        carry: true,
        docked: true,
        slot: Some(0.0),
        ..Default::default()
    }
}

/// パネル（1番）をドッキング解除し、スロットから横へ離れた位置（頭部から 1m）へ配置してその座標を返す。
fn undock_aside(vr: &mut Subsystems<MockBackend>, ov: &mut Overlay) -> Vec3 {
    ov.set_parent(&mut vr.backend, 1, None);
    let away = Vec3::new(0.6f32.sin(), 0.0, -0.6f32.cos());
    ov.set_pose(1, Pose::new(away, Quat::IDENTITY));
    ov.tick(vr);
    away
}

/// ダッシュボードから呼び出してドッキングする（ダッシュボードやナビゲーションバーのボタン。[`Overlay::set_parent`]）場合も、
/// 手でドッキングする場合と同様に、スロットを少し行き過ぎてから収束する（[`Style::dock`]）。
#[test]
fn docking_from_the_dashboard_overshoots_and_settles() {
    let (mut vr, mut ov) = docked(false);
    let slot = ov.panel(1).pose.position;
    ov.set_animated(&mut vr.backend, 1, true);
    ov.submit(&mut vr.backend, 1, 1, 1, &[255; 4]);
    ov.set_parent(&mut vr.backend, 1, None);
    ov.glides.clear();
    ov.set_pose(1, at(0.6, 0.0, -1.0));
    let toward = (slot - ov.panel(1).pose.position).normalize();
    ov.set_parent(&mut vr.backend, 1, Some(slot_parent()));
    // 再生時間を 20ms ずつ進め、スロットへ向かう向きにどれだけ行き過ぎたかを計測する。最後はスロットに収束する。
    let mut past = 0.0f32;
    for _ in 0..30 {
        if let Some(g) = ov.glides.get_mut(&1) {
            g.last -= std::time::Duration::from_millis(20);
        }
        ov.settle_family(&mut vr.backend, &[], &[]);
        ov.glide(&[], Instant::now());
        past = past.max((ov.panel(1).pose.position - slot).dot(toward));
    }
    assert!(past > 0.01, "{past}");
    let last = ov.panel(1).pose.position.distance(slot);
    assert!(last < 1e-4, "{last}");
}

/// 表示中の独立パネルをグラブせずにドッキングする（ダッシュボードやナビゲーションバーのメニューから呼び戻す）と、
/// 呼び出し元によらず装着音を鳴らすよう通知する。非表示のパネル（ドッキング中のミラーリング）と、未描画のパネル
/// （開いた直後）は視覚的に移動しないため通知しない。
#[test]
fn docking_a_visible_free_screen_without_holding_it_announces_the_snap() {
    let (mut vr, mut ov) = docked(false);
    assert!(
        ov.take_dock_snaps().is_empty(),
        "描いていない画面をはめても鳴らない"
    );
    ov.submit(&mut vr.backend, 1, 1, 1, &[255; 4]);
    undock_aside(&mut vr, &mut ov);
    assert!(ov.take_dock_snaps().is_empty(), "取り外しは知らせない");
    ov.set_parent(&mut vr.backend, 1, Some(slot_parent()));
    assert_eq!(ov.take_dock_snaps(), vec![(1, true)]);
    assert!(
        ov.take_dock_changes().is_empty(),
        "はめた記録は呼んだ側が持つ"
    );
    // はまっているものを付け直しても鳴らない。
    ov.set_parent(&mut vr.backend, 1, Some(slot_parent()));
    assert!(ov.take_dock_snaps().is_empty());
    // 非表示にしてからドッキング解除して再ドッキングする（非表示にしたミラーリングを再表示する）場合は鳴らない。
    ov.set_hidden(&mut vr.backend, 1, true);
    ov.set_parent(&mut vr.backend, 1, None);
    ov.set_parent(&mut vr.backend, 1, Some(slot_parent()));
    assert!(ov.take_dock_snaps().is_empty());
}
