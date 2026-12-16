use super::*;
use crate::panels::HAND_SCALE;
use crate::test_util::*;

const GRAB: &[(&str, f32)] = &[("squeeze/value", 1.0)];

/// バー（0 番）の上端に、はめられる画面（1 番。0.4 × 0.3m）がはまっている組。画面は目の高さの正面 1m に立つ。
/// `nav_bar` なら、画面にナビゲーションバー（2 番）を付ける。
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

/// 頭（原点）から `point` を狙う手。掴んだ点はレーザーに沿って同じ距離のまま付いてくる。
fn aim_at(point: Vec3) -> Pose {
    Pose::new(
        Vec3::ZERO,
        Quat::from_rotation_arc(Vec3::NEG_Z, point.normalize()),
    )
}

/// 掴んだまま `to` の方へ手を向け、落ち着くまで待つ。
fn pull_to(vr: &mut Subsystems<MockBackend>, ov: &mut Overlay, to: Vec3) {
    controller(vr, aim_at(to), GRAB);
    settle(vr, ov);
}

/// 手を離して落ち着くまで待つ（向きはそのまま）。
fn release(vr: &mut Subsystems<MockBackend>, ov: &mut Overlay, to: Vec3) {
    controller(vr, aim_at(to), &[]);
    settle(vr, ov);
}

/// 画面（1 番）を外して、はまる所から横へ離れた所（頭から 1m）に置く。その場所を返す。
fn undock_aside(vr: &mut Subsystems<MockBackend>, ov: &mut Overlay) -> Vec3 {
    ov.set_parent(&mut vr.backend, 1, None);
    let away = Vec3::new(0.6f32.sin(), 0.0, -0.6f32.cos());
    ov.set_pose(1, Pose::new(away, Quat::IDENTITY));
    ov.tick(vr);
    away
}

#[test]
fn a_docked_screen_holds_still_then_pops_out_into_the_hand() {
    let (mut vr, mut ov) = docked(false);
    let (slot, bar) = (ov.panel(1).pose, ov.panel(0).pose);
    controller(&mut vr, aim_at(slot.position), GRAB);
    ov.tick(&mut vr);
    assert!(ov.grabbed(1));
    assert_eq!(ov.dock_hint(Hand::Right), Some(DockHint::Pull));
    // 抜けるまでは、はまる所から動かない（位置も向きも大きさも）。ダッシュボードも動かない。
    pull_to(&mut vr, &mut ov, slot.position + Vec3::new(0.1, 0.05, 0.0));
    let p = ov.panel(1);
    assert_eq!(p.pose, slot);
    assert_eq!(p.displayed_size(), p.size);
    assert!(p.parent.is_some());
    assert_eq!(ov.panel(0).pose, bar);
    assert!(ov.take_dock_changes().is_empty());
    assert!(ov.take_dock_snaps().is_empty());
    // 抜けるまで引くと、ダッシュボードから外れて手に付いて動く（ダッシュボードはその場に残る）。
    let to = slot.position + Vec3::X * 0.5;
    pull_to(&mut vr, &mut ov, to);
    assert!(ov.panel(1).parent.is_none());
    assert_eq!(ov.take_dock_changes(), vec![(1, false)]);
    assert_eq!(ov.take_dock_snaps(), vec![(1, false)]);
    assert_eq!(ov.dock_hint(Hand::Right), Some(DockHint::Attach));
    // 手ブレ抑えでレーザーは少し遅れて付いてくる。
    let got = ov.panel(1).pose.position;
    assert!(got.abs_diff_eq(to.normalize(), 0.01), "{got}");
    assert_eq!(ov.panel(0).pose, bar);
    // 離しても外れたまま。
    release(&mut vr, &mut ov, to);
    assert!(ov.panel(1).parent.is_none());
    assert!(ov.take_dock_changes().is_empty());
}

#[test]
fn letting_go_before_it_pops_out_leaves_it_docked() {
    let (mut vr, mut ov) = docked(false);
    let slot = ov.panel(1).pose;
    controller(&mut vr, aim_at(slot.position), GRAB);
    ov.tick(&mut vr);
    let to = slot.position + Vec3::new(0.08, 0.05, 0.0);
    pull_to(&mut vr, &mut ov, to);
    release(&mut vr, &mut ov, to);
    let p = ov.panel(1);
    assert!(p.parent.is_some());
    assert_eq!(p.pose, slot);
    assert!(ov.take_dock_changes().is_empty());
}

#[test]
fn resizing_a_docked_screen_does_not_pull_it_out() {
    let (mut vr, mut ov) = docked(false);
    let slot = ov.panel(1).pose;
    let resize = [GRAB[0], ("trigger/value", 1.0)];
    controller(&mut vr, aim_at(slot.position), GRAB);
    ov.tick(&mut vr);
    controller(&mut vr, aim_at(slot.position), &resize);
    ov.tick(&mut vr);
    // トリガーを押したまま手を前に出して大きさを変えている間は、抜ける距離より大きく手を横に振っても抜けない。
    let size = ov.panel(1).size;
    let to = slot.position + Vec3::X * 0.5;
    let aim = aim_at(to);
    controller(
        &mut vr,
        Pose::new(aim.forward() * 0.05, aim.orientation),
        &resize,
    );
    settle(&mut vr, &mut ov);
    assert!(ov.panel(1).size.x > size.x);
    assert!(ov.panel(1).parent.is_some());
    assert_eq!(ov.dock_hint(Hand::Right), Some(DockHint::Pull));
    // トリガーを離しただけでは抜けない。
    pull_to(&mut vr, &mut ov, to);
    assert!(ov.panel(1).parent.is_some());
    assert!(ov.take_dock_changes().is_empty());
    // そこからさらに引くと抜ける。
    pull_to(&mut vr, &mut ov, to + Vec3::X * 0.5);
    assert!(ov.panel(1).parent.is_none());
    assert_eq!(ov.take_dock_changes(), vec![(1, false)]);
}

#[test]
fn a_free_screen_is_drawn_in_catches_and_docks_when_let_go() {
    let (mut vr, mut ov) = docked(false);
    let slot = ov.panel(1).pose;
    let away = undock_aside(&mut vr, &mut ov);
    controller(&mut vr, aim_at(away), GRAB);
    ov.tick(&mut vr);
    assert_eq!(ov.dock_hint(Hand::Right), Some(DockHint::Attach));
    // 近づけていくと、手の位置よりはまる所へ引き寄せられる（まだ離せば独立したまま）。
    let near = slot.position + Vec3::X * 0.2;
    pull_to(&mut vr, &mut ov, near);
    let hand = near.normalize();
    let got = ov.panel(1).pose.position;
    assert!(
        got.distance(slot.position) < hand.distance(slot.position) - 0.02,
        "{got}"
    );
    assert_eq!(ov.dock_hint(Hand::Right), Some(DockHint::Attach));
    // さらに近づけると吸い付いてはまる所に収まり、離せばはまると分かる一行になる（離すまでは、まだはまっていない）。
    let close = slot.position + Vec3::X * 0.05;
    pull_to(&mut vr, &mut ov, close);
    assert!(ov.panel(1).pose.position.abs_diff_eq(slot.position, 1e-4));
    assert_eq!(ov.dock_hint(Hand::Right), Some(DockHint::Release));
    assert!(DockHint::Release.docks() && !DockHint::Attach.docks());
    assert!(ov.panel(1).parent.is_none());
    assert!(ov.take_dock_changes().is_empty());
    assert_eq!(ov.take_dock_snaps(), vec![(1, true)]);
    // 離すとはまる（吸い付いたのは離す前なので、吸い付きとしては入らない）。
    release(&mut vr, &mut ov, close);
    let p = ov.panel(1);
    assert_eq!(p.parent, Some(slot_parent()));
    assert!(p.pose.position.abs_diff_eq(slot.position, 1e-4));
    assert_eq!(ov.take_dock_changes(), vec![(1, true)]);
    assert!(ov.take_dock_snaps().is_empty());
}

/// 掴んだまま吸い付いた画面のナビゲーションバーは、離すのを待たずに固定の大きさになり、抜ければ距離に比例に戻る。
#[test]
fn the_nav_bar_switches_scaling_as_the_held_screen_catches_and_pops_out() {
    let (mut vr, mut ov) = docked(true);
    // 頭を 1m 下げて、固定（1m 先の大きさ 0.2m）と距離に比例（約 2 倍）を見分ける。
    vr.backend.frame.hmd.position = Vec3::Z;
    let slot = ov.panel(1).pose.position;
    let away = undock_aside(&mut vr, &mut ov);
    controller(&mut vr, aim_at(away), GRAB);
    ov.tick(&mut vr);
    assert!(ov.panel(2).size.x > 0.35);
    pull_to(&mut vr, &mut ov, slot + Vec3::X * 0.05);
    assert!(ov.grabbed(1) && ov.panel(1).parent.is_none());
    let caught = ov.panel(2).size.x;
    assert!((caught - 0.2).abs() < 1e-4, "{caught}");
    pull_to(&mut vr, &mut ov, slot - Vec3::X * 0.5);
    let free = ov.panel(2).size.x;
    assert!(free > 0.35, "{free}");
}

/// ダッシュボードから呼び出してはめる（バーやナビゲーションバーのボタン。[`Overlay::set_parent`]）ときも、手ではめるときと
/// 同じく、はまる所を少し行き過ぎてから収まる（[`Style::dock`]）。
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
    // 動きの時間を 20ms ずつ進め、はまる所へ向かう向きにどれだけ行き過ぎたかを測る。最後ははまる所に着く。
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

/// 見えている独立した画面を、掴まずにはめる（ダッシュボードのバーやナビゲーションバーのメニューで呼び戻す）と、
/// 呼び出し元によらず装着音を鳴らさせる。隠れている画面（格納した配信）と、まだ描いていない画面（開いたばかり）は、
/// 目に見えて移らないので鳴らさせない。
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
    // 隠してから外してはめる（格納した配信を出し直す）なら鳴らない。
    ov.set_hidden(&mut vr.backend, 1, true);
    ov.set_parent(&mut vr.backend, 1, None);
    ov.set_parent(&mut vr.backend, 1, Some(slot_parent()));
    assert!(ov.take_dock_snaps().is_empty());
}

/// 見えている画面を手で吸い付けて離したときは、吸い付いたときだけ鳴らさせ、離してはまったときは鳴らさせない。
#[test]
fn a_drawn_screen_caught_by_hand_announces_only_the_catch() {
    let (mut vr, mut ov) = docked(false);
    ov.submit(&mut vr.backend, 1, 1, 1, &[255; 4]);
    let slot = ov.panel(1).pose;
    let away = undock_aside(&mut vr, &mut ov);
    controller(&mut vr, aim_at(away), GRAB);
    ov.tick(&mut vr);
    let close = slot.position + Vec3::X * 0.05;
    pull_to(&mut vr, &mut ov, close);
    assert_eq!(ov.take_dock_snaps(), vec![(1, true)]);
    release(&mut vr, &mut ov, close);
    assert_eq!(ov.panel(1).parent, Some(slot_parent()));
    assert_eq!(ov.take_dock_changes(), vec![(1, true)]);
    assert!(ov.take_dock_snaps().is_empty());
}

#[test]
fn a_caught_screen_can_be_pulled_off_again_without_docking() {
    let (mut vr, mut ov) = docked(false);
    let slot = ov.panel(1).pose;
    let away = undock_aside(&mut vr, &mut ov);
    controller(&mut vr, aim_at(away), GRAB);
    ov.tick(&mut vr);
    pull_to(&mut vr, &mut ov, slot.position + Vec3::X * 0.05);
    assert_eq!(ov.dock_hint(Hand::Right), Some(DockHint::Release));
    assert_eq!(ov.take_dock_snaps(), vec![(1, true)]);
    // 親は変わっていなくても、抜けたことは入る。
    let far = slot.position - Vec3::X * 0.5;
    pull_to(&mut vr, &mut ov, far);
    assert_eq!(ov.dock_hint(Hand::Right), Some(DockHint::Attach));
    assert_eq!(ov.take_dock_snaps(), vec![(1, false)]);
    release(&mut vr, &mut ov, far);
    assert!(ov.panel(1).parent.is_none());
    assert!(ov.take_dock_changes().is_empty());
    assert!(ov.take_dock_snaps().is_empty());
}

#[test]
fn grabbing_the_bar_still_moves_the_whole_dashboard() {
    let (mut vr, mut ov) = docked(false);
    let bar = ov.panel(0).pose.position;
    controller(&mut vr, aim_at(bar), GRAB);
    ov.tick(&mut vr);
    assert_eq!(ov.dock_hint(Hand::Right), None);
    pull_to(&mut vr, &mut ov, bar + Vec3::X * 0.5);
    assert!(ov.panel(0).pose.position.distance(bar) > 0.3);
    assert!(ov.panel(1).parent.is_some());
    assert!(ov.take_dock_changes().is_empty());
}

#[test]
fn no_magnet_when_another_screen_is_docked_or_the_panel_cannot_dock() {
    let (mut vr, mut ov) = docked(false);
    let away = Vec3::new(0.6f32.sin(), 0.0, -0.6f32.cos());
    let other = ov
        .add_panel(
            &mut vr.backend,
            "other",
            Pose::new(away, Quat::IDENTITY),
            Vec2::new(0.4, 0.3),
            (400, 300),
        )
        .unwrap();
    ov.set_dockable(other, true);
    ov.tick(&mut vr);
    controller(&mut vr, aim_at(away), GRAB);
    ov.tick(&mut vr);
    assert!(ov.grabbed(other));
    assert_eq!(ov.dock_hint(Hand::Right), None);
    // 空いていても、はめられない画面には効かない。
    release(&mut vr, &mut ov, away);
    ov.set_parent(&mut vr.backend, 1, None);
    ov.set_dockable(other, false);
    controller(&mut vr, aim_at(away), GRAB);
    ov.tick(&mut vr);
    assert_eq!(ov.dock_hint(Hand::Right), None);
}

#[test]
fn a_slot_that_appears_while_the_screen_is_held_still_docks_it() {
    let (mut vr, mut ov) = docked(false);
    let slot = ov.panel(1).pose;
    let away = undock_aside(&mut vr, &mut ov);
    // ダッシュボードを閉じた状態で掴み、掴んだまま開く。
    ov.set_hidden(&mut vr.backend, 0, true);
    controller(&mut vr, aim_at(away), GRAB);
    ov.tick(&mut vr);
    assert!(ov.grabbed(1));
    assert_eq!(ov.dock_hint(Hand::Right), None);
    ov.set_hidden(&mut vr.backend, 0, false);
    ov.tick(&mut vr);
    assert_eq!(ov.dock_hint(Hand::Right), Some(DockHint::Attach));
    let close = slot.position + Vec3::X * 0.05;
    pull_to(&mut vr, &mut ov, close);
    assert_eq!(ov.dock_hint(Hand::Right), Some(DockHint::Release));
    release(&mut vr, &mut ov, close);
    assert_eq!(ov.panel(1).parent, Some(slot_parent()));
    assert_eq!(ov.take_dock_changes(), vec![(1, true)]);
}

#[test]
fn a_slot_that_disappears_while_the_screen_is_held_stops_pulling_it() {
    let (mut vr, mut ov) = docked(false);
    let slot = ov.panel(1).pose;
    let away = undock_aside(&mut vr, &mut ov);
    controller(&mut vr, aim_at(away), GRAB);
    ov.tick(&mut vr);
    // はまる所に吸い付かせてから、掴んだままダッシュボードを閉じる。
    let close = slot.position + Vec3::X * 0.05;
    pull_to(&mut vr, &mut ov, close);
    assert_eq!(ov.dock_hint(Hand::Right), Some(DockHint::Release));
    ov.set_hidden(&mut vr.backend, 0, true);
    settle(&mut vr, &mut ov);
    assert!(ov.grabbed(1));
    assert_eq!(ov.dock_hint(Hand::Right), None);
    let got = ov.panel(1).pose.position;
    assert!(got.abs_diff_eq(close.normalize(), 0.01), "{got}");
    // 開き直すと、また吸い付く。
    ov.set_hidden(&mut vr.backend, 0, false);
    settle(&mut vr, &mut ov);
    assert_eq!(ov.dock_hint(Hand::Right), Some(DockHint::Release));
}

/// 見本のパネル（右手）を足す。
fn add_ghost(vr: &mut Subsystems<MockBackend>, ov: &mut Overlay) -> PanelId {
    let ghost = ov
        .add_panel(
            &mut vr.backend,
            "ghost",
            Pose::IDENTITY,
            Vec2::splat(0.1),
            (64, 64),
        )
        .unwrap();
    ov.set_pointer(&mut vr.backend, ghost, Hand::Right, Pointer::Dock);
    ghost
}

/// 見本の絵（今の解像度）が届いたことにする。
fn draw_ghost(vr: &mut Subsystems<MockBackend>, ov: &mut Overlay, ghost: PanelId) {
    let (w, h) = ov.panel(ghost).resolution;
    ov.submit(&mut vr.backend, ghost, w, h, &vec![0; (w * h * 4) as usize]);
}

#[test]
fn the_ghost_frames_the_slot_without_moving_and_waits_for_its_picture() {
    let (mut vr, mut ov) = docked(true);
    let ghost = add_ghost(&mut vr, &mut ov);
    // 起動時の絵（前の大きさ）は届いていても、掴んだ画面に合わせた絵が届くまでは出さない（前の絵を一瞬見せない）。
    draw_ghost(&mut vr, &mut ov, ghost);
    ov.tick(&mut vr);
    assert!(!vr.backend.overlays[ghost].visible);
    assert!(vr.backend.overlays[ghost].sort < vr.backend.overlays[1].sort);
    let slot = ov.panel(1).pose;
    controller(&mut vr, aim_at(slot.position), GRAB);
    ov.tick(&mut vr);
    ov.tick(&mut vr);
    assert!(!vr.backend.overlays[ghost].visible, "絵が届くまで出さない");
    draw_ghost(&mut vr, &mut ov, ghost);
    // 届いた次からフェードインする。
    ov.tick(&mut vr);
    std::thread::sleep(std::time::Duration::from_millis(20));
    ov.tick(&mut vr);
    assert!(vr.backend.overlays[ghost].visible);
    // 地の縁より少し外まで、帯の分だけ上に伸び、Z ファイティングしないよう少し奥にある。
    let margin = STYLE.panel.margin * 0.3 / 300.0;
    let rect = Vec2::new(0.4, 0.3) - Vec2::splat(2.0 * margin)
        + Vec2::splat(2.0 * STYLE.panel.frame_pad / 1000.0);
    let band = DOCK_HINT_PX as f32 / 1000.0;
    let at = slot.position + Vec3::Y * band / 2.0 - Vec3::Z * GHOST_SINK;
    let res = (
        (rect.x * 1000.0).round() as u32,
        (rect.y * 1000.0).round() as u32 + DOCK_HINT_PX,
    );
    // 引いている間も、抜けて上下・左右に動かしている間も、見本は動かない（外れたナビゲーションバーの大きさに釣られない）。
    // 画面がはまる所から遠ざかるとフェードアウトし、近づくとフェードインする。濃さは距離で変えない（近いか遠いかの二択）。
    // 境目の辺り（0.5m）では、それまでの見え方のまま（行き来しない）。
    for (to, near) in [
        (Vec3::X * 0.1, true),
        (Vec3::X * 0.5, true),
        (Vec3::new(0.9, 0.6, 0.0), false),
        (Vec3::X * 0.5, false),
        (Vec3::new(0.2, 0.15, 0.0), true),
        (Vec3::new(0.15, -0.2, 0.1), true),
    ] {
        pull_to(&mut vr, &mut ov, slot.position + to);
        std::thread::sleep(std::time::Duration::from_millis(
            STYLE.enter.duration_ms() + 50,
        ));
        ov.tick(&mut vr);
        let o = &vr.backend.overlays[ghost];
        if !near {
            assert!(!o.visible, "{to}: 遠ざかると消える");
            continue;
        }
        assert!(
            o.visible && (o.alpha - 1.0).abs() < 1e-6,
            "{to}: {}",
            o.alpha
        );
        assert!((o.width_m - rect.x).abs() < 1e-4, "{}", o.width_m);
        assert!(
            o.pose.position.abs_diff_eq(at, 1e-4),
            "{to}: {}",
            o.pose.position
        );
        assert_eq!(o.pose.orientation, slot.orientation);
        assert_eq!(ov.panel(ghost).resolution, res);
    }
    assert!(ov.panel(1).parent.is_none());
    // 離すと薄れて消える。
    release(&mut vr, &mut ov, slot.position + Vec3::new(0.15, -0.2, 0.1));
    std::thread::sleep(std::time::Duration::from_millis(
        STYLE.exit.duration_ms() + 50,
    ));
    ov.tick(&mut vr);
    assert!(!vr.backend.overlays[ghost].visible);
}

/// 同じ画面を掴み直すと見本の大きさは変わらず、UI 層は同じ絵を送り直さない。それでも、届いている絵で見本を出す。
#[test]
fn regrabbing_shows_the_ghost_again_without_a_new_picture() {
    let (mut vr, mut ov) = docked(false);
    let ghost = add_ghost(&mut vr, &mut ov);
    let slot = ov.panel(1).pose.position;
    controller(&mut vr, aim_at(slot), GRAB);
    ov.tick(&mut vr);
    draw_ghost(&mut vr, &mut ov, ghost);
    let wait = |m: Curve| {
        std::thread::sleep(std::time::Duration::from_millis(m.duration_ms() + 50));
    };
    // `faded` が真なら、離して見本が消えきってから掴み直す。偽なら、消えかけている間に素早く掴み直す。
    for faded in [false, true, false] {
        ov.tick(&mut vr);
        wait(STYLE.enter);
        ov.tick(&mut vr);
        let o = &vr.backend.overlays[ghost];
        assert!(
            o.visible && (o.alpha - 1.0).abs() < 1e-6,
            "{faded}: {}",
            o.alpha
        );
        controller(&mut vr, aim_at(slot), &[]);
        ov.tick(&mut vr);
        if faded {
            wait(STYLE.exit);
            ov.tick(&mut vr);
            assert!(!vr.backend.overlays[ghost].visible);
        }
        controller(&mut vr, aim_at(slot), GRAB);
        ov.tick(&mut vr);
        assert_eq!(ov.dock_hint(Hand::Right), Some(DockHint::Pull));
    }
}

/// 手に持った画面を掴んでダッシュボードへ運ぶ間、はまる所と見本ははめた後の大きさ（等倍の空間）で決まる: 吸い付いた位置の
/// まま、離すと見本どおりの大きさではまる。
#[test]
fn a_held_screen_previews_and_lands_at_its_dock_size() {
    let (mut vr, mut ov) = docked(false);
    let (slot, size) = (ov.panel(1).pose, ov.panel(1).size);
    let ghost = ov
        .add_panel(
            &mut vr.backend,
            "ghost",
            Pose::IDENTITY,
            Vec2::new(0.1, 0.1),
            (8, 8),
        )
        .unwrap();
    ov.set_pointer(&mut vr.backend, ghost, Hand::Right, Pointer::Dock);
    ov.set_parent(&mut vr.backend, 1, None);
    ov.attach_to_hand(&mut vr.backend, 1, Hand::Left);
    // 左手は見えないので、画面は置いた所に留まる。はまる所の横に置き直す。
    let away = Vec3::new(0.6f32.sin(), 0.0, -0.6f32.cos());
    ov.set_pose(1, Pose::new(away, Quat::IDENTITY));
    ov.tick(&mut vr);
    controller(&mut vr, aim_at(away), GRAB);
    ov.tick(&mut vr);
    assert!(ov.grabbed(1));
    pull_to(&mut vr, &mut ov, slot.position);
    assert_eq!(ov.dock_hint(Hand::Right), Some(DockHint::Release));
    // 掴んでいる間はまだ手の空間の大きさ。はまる所の中心は、はめた後の中心。
    assert!(ov.panel(1).size.abs_diff_eq(size * HAND_SCALE, 1e-5));
    let held = ov.panel(1).pose.position;
    assert!(
        held.abs_diff_eq(slot.position, 1e-3),
        "{held} {}",
        slot.position
    );
    // 見本ははめた後の面より大きい。
    let (_, width, _) = ov.hands[&Hand::Right].ghost.at.unwrap();
    assert!(width > size.x * 0.9, "{width} {size}");
    release(&mut vr, &mut ov, slot.position);
    assert!(ov.panel(1).parent.is_some());
    assert!(ov.panel(1).attached.is_none());
    assert!(
        ov.panel(1).size.abs_diff_eq(size, 1e-5),
        "{}",
        ov.panel(1).size
    );
    let got = ov.panel(1).pose.position;
    assert!(got.abs_diff_eq(slot.position, 1e-3), "{got}");
}

/// 動きを止めている間は、吸い付いても行き過ぎる動きを付けず、その場ではまる所へ移る。
#[test]
fn reduced_motion_catches_a_screen_in_one_tick() {
    // 手を近づけていき、吸い付いた tick で画面がはまる所からどれだけ離れているか。
    let at_the_catch = |reduced: bool| {
        let (mut vr, mut ov) = docked(false);
        ov.set_reduced_motion(&mut vr.backend, reduced);
        let slot = ov.panel(1).pose;
        let away = undock_aside(&mut vr, &mut ov);
        controller(&mut vr, aim_at(away), GRAB);
        ov.tick(&mut vr);
        controller(&mut vr, aim_at(slot.position + Vec3::X * 0.05), GRAB);
        for _ in 0..60 {
            ov.tick(&mut vr);
            if !ov.take_dock_snaps().is_empty() {
                return ov.panel(1).pose.position.distance(slot.position);
            }
        }
        panic!("吸い付かなかった");
    };
    assert!(at_the_catch(true) < 1e-4, "{}", at_the_catch(true));
    assert!(at_the_catch(false) > 0.01, "{}", at_the_catch(false));
}

/// 動きを止めている間は、はまる所の見本もフェードインせず、すぐに出る。
#[test]
fn reduced_motion_shows_the_ghost_without_a_fade() {
    let alpha = |reduced: bool| {
        let (mut vr, mut ov) = docked(true);
        ov.set_reduced_motion(&mut vr.backend, reduced);
        let ghost = add_ghost(&mut vr, &mut ov);
        draw_ghost(&mut vr, &mut ov, ghost);
        ov.tick(&mut vr);
        let slot = ov.panel(1).pose;
        controller(&mut vr, aim_at(slot.position), GRAB);
        ov.tick(&mut vr);
        ov.tick(&mut vr);
        draw_ghost(&mut vr, &mut ov, ghost);
        ov.tick(&mut vr);
        ov.tick(&mut vr);
        vr.backend.overlays[ghost].alpha
    };
    assert_eq!(alpha(true), 1.0);
    assert!(alpha(false) < 1.0, "{}", alpha(false));
}

/// はまる所の見本にも UI の明るさを掛ける。出ている間に明るさを変えても、見本のフェードの不透明度は保つ。
#[test]
fn the_ghost_follows_the_ui_brightness() {
    let (mut vr, mut ov) = docked(true);
    ov.set_reduced_motion(&mut vr.backend, true);
    ov.set_brightness(&mut vr.backend, 0.5);
    let ghost = add_ghost(&mut vr, &mut ov);
    draw_ghost(&mut vr, &mut ov, ghost);
    ov.tick(&mut vr);
    let slot = ov.panel(1).pose;
    controller(&mut vr, aim_at(slot.position), GRAB);
    ov.tick(&mut vr);
    ov.tick(&mut vr);
    draw_ghost(&mut vr, &mut ov, ghost);
    ov.tick(&mut vr);
    ov.tick(&mut vr);
    let shown = &vr.backend.overlays[ghost];
    assert_eq!(shown.alpha, 1.0);
    assert!((shown.tint - 0.5).abs() < 1e-6, "{}", shown.tint);
    ov.set_brightness(&mut vr.backend, 0.8);
    let shown = &vr.backend.overlays[ghost];
    assert_eq!(shown.alpha, 1.0);
    assert!((shown.tint - 0.8).abs() < 1e-6, "{}", shown.tint);
}
