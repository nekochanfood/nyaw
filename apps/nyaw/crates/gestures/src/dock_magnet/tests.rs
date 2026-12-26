use super::*;
use crate::test_util::*;
use kernel::vr::{Quat, mock::MockBackend};
use kernel::{Parent, Pointer, Subsystems};

const GRAB: &[(&str, f32)] = &[("squeeze/value", 1.0)];

/// バー（0番）の上端に、ドッキング可能なパネル（1番。0.4 × 0.3m）がドッキングしているペア。パネルは目の高さの正面 1m に立つ。
/// `nav_bar` なら、パネルにナビゲーションバー（2番）を付ける。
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
    magnet(&mut ov);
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

fn magnet(ov: &mut Overlay) -> &mut DockMagnet {
    ov.gestures_mut().get()
}

/// 右手で掴んでいる画面に出す一行。
fn hint(ov: &mut Overlay) -> Option<DockHint> {
    let hands = std::mem::take(magnet(ov));
    let hint = hands.hint(ov, Hand::Right);
    *magnet(ov) = hands;
    hint
}

/// 頭（原点）から `point` を狙う手。掴んだ点はレーザーに沿って同じ距離のまま付いてくる。
fn aim_at(point: Vec3) -> Pose {
    Pose::new(
        Vec3::ZERO,
        Quat::from_rotation_arc(Vec3::NEG_Z, point.normalize()),
    )
}

/// グラブしたまま `to` の方へ手を向け、収束するまで待つ。
fn pull_to(vr: &mut Subsystems<MockBackend>, ov: &mut Overlay, to: Vec3) {
    controller(vr, aim_at(to), GRAB);
    settle(vr, ov);
}

/// 手を離して収束するまで待つ（向きはそのまま）。
fn release(vr: &mut Subsystems<MockBackend>, ov: &mut Overlay, to: Vec3) {
    controller(vr, aim_at(to), &[]);
    settle(vr, ov);
}

/// パネル（1番）を外して、スロットから横へ離れた所（頭から1m）に置く。その場所を返す。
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
    assert_eq!(hint(&mut ov), Some(DockHint::Pull));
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
    assert_eq!(hint(&mut ov), Some(DockHint::Attach));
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
    assert_eq!(hint(&mut ov), Some(DockHint::Pull));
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
    assert_eq!(hint(&mut ov), Some(DockHint::Attach));
    // 近づけていくと、手の位置よりはまる所へ引き寄せられる（まだ離せば独立したまま）。
    let near = slot.position + Vec3::X * 0.2;
    pull_to(&mut vr, &mut ov, near);
    let hand = near.normalize();
    let got = ov.panel(1).pose.position;
    assert!(
        got.distance(slot.position) < hand.distance(slot.position) - 0.02,
        "{got}"
    );
    assert_eq!(hint(&mut ov), Some(DockHint::Attach));
    // さらに近づけると吸着してスロットに収まり、離すとドッキングすると分かる1行になる（離すまでは、まだドッキングしていない）。
    let close = slot.position + Vec3::X * 0.05;
    pull_to(&mut vr, &mut ov, close);
    assert!(ov.panel(1).pose.position.abs_diff_eq(slot.position, 1e-4));
    assert_eq!(hint(&mut ov), Some(DockHint::Release));
    assert!(DockHint::Release.docks() && !DockHint::Attach.docks());
    assert!(ov.panel(1).parent.is_none());
    assert!(ov.take_dock_changes().is_empty());
    assert_eq!(ov.take_dock_snaps(), vec![(1, true)]);
    // 離すとドッキングする（吸着したのは離す前なので、吸着としては入らない）。
    release(&mut vr, &mut ov, close);
    let p = ov.panel(1);
    assert_eq!(p.parent, Some(slot_parent()));
    assert!(p.pose.position.abs_diff_eq(slot.position, 1e-4));
    assert_eq!(ov.take_dock_changes(), vec![(1, true)]);
    assert!(ov.take_dock_snaps().is_empty());
}

/// グラブしたまま吸着したパネルのナビゲーションバーは、離すのを待たずに固定の大きさになり、抜ければ距離に比例に戻る。
#[test]
fn the_nav_bar_switches_scaling_as_the_held_screen_catches_and_pops_out() {
    let (mut vr, mut ov) = docked(true);
    // 頭を 1m 下げて、固定（1m 先の大きさ 0.2m）と距離に比例（約2倍）を判定する。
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

/// 見えているパネルを手で吸着させて離したときは、吸着したときだけ鳴らさせ、離してドッキングしたときは鳴らさせない。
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
    assert_eq!(hint(&mut ov), Some(DockHint::Release));
    assert_eq!(ov.take_dock_snaps(), vec![(1, true)]);
    // 親は変わっていなくても、抜けたことは入る。
    let far = slot.position - Vec3::X * 0.5;
    pull_to(&mut vr, &mut ov, far);
    assert_eq!(hint(&mut ov), Some(DockHint::Attach));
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
    assert_eq!(hint(&mut ov), None);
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
    assert_eq!(hint(&mut ov), None);
    // 空いていても、はめられない画面には効かない。
    release(&mut vr, &mut ov, away);
    ov.set_parent(&mut vr.backend, 1, None);
    ov.set_dockable(other, false);
    controller(&mut vr, aim_at(away), GRAB);
    ov.tick(&mut vr);
    assert_eq!(hint(&mut ov), None);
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
    assert_eq!(hint(&mut ov), None);
    ov.set_hidden(&mut vr.backend, 0, false);
    ov.tick(&mut vr);
    assert_eq!(hint(&mut ov), Some(DockHint::Attach));
    let close = slot.position + Vec3::X * 0.05;
    pull_to(&mut vr, &mut ov, close);
    assert_eq!(hint(&mut ov), Some(DockHint::Release));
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
    // スロットに吸着させてから、グラブしたままダッシュボードを閉じる。
    let close = slot.position + Vec3::X * 0.05;
    pull_to(&mut vr, &mut ov, close);
    assert_eq!(hint(&mut ov), Some(DockHint::Release));
    ov.set_hidden(&mut vr.backend, 0, true);
    settle(&mut vr, &mut ov);
    assert!(ov.grabbed(1));
    assert_eq!(hint(&mut ov), None);
    let got = ov.panel(1).pose.position;
    assert!(got.abs_diff_eq(close.normalize(), 0.01), "{got}");
    // 開き直すと、また吸着する。
    ov.set_hidden(&mut vr.backend, 0, false);
    settle(&mut vr, &mut ov);
    assert_eq!(hint(&mut ov), Some(DockHint::Release));
}

/// プレビューのパネル（右手）を足す。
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
    ov.set_pointer(&mut vr.backend, ghost, Hand::Right, Pointer::Mark);
    ghost
}

/// プレビューの画像（今の解像度）が届いたことにする。
fn draw_ghost(vr: &mut Subsystems<MockBackend>, ov: &mut Overlay, ghost: PanelId) {
    let (w, h) = ov.panel(ghost).resolution;
    ov.submit(&mut vr.backend, ghost, w, h, &vec![0; (w * h * 4) as usize]);
}

#[test]
fn the_ghost_frames_the_slot_without_moving_and_waits_for_its_picture() {
    let (mut vr, mut ov) = docked(true);
    let ghost = add_ghost(&mut vr, &mut ov);
    // 起動時の画像（前の大きさ）は届いていても、グラブしたパネルに合わせた画像が届くまでは出さない（前の画像を一瞬見せない）。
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
    // 背景の縁より少し外まで、帯の分だけ上に伸び、Z ファイティングしないよう少し奥にある。
    let margin = design::PANEL.margin * 0.3 / 300.0;
    let rect = Vec2::new(0.4, 0.3) - Vec2::splat(2.0 * margin)
        + Vec2::splat(2.0 * design::PANEL.frame_pad / 1000.0);
    let band = DOCK_HINT_PX as f32 / 1000.0;
    let at = slot.position + Vec3::Y * band / 2.0 - Vec3::Z * GHOST_SINK;
    let res = (
        (rect.x * 1000.0).round() as u32,
        (rect.y * 1000.0).round() as u32 + DOCK_HINT_PX,
    );
    // 引いている間も、抜けて上下・左右に動かしている間も、プレビューは動かない（外れたナビゲーションバーの大きさに釣られない）。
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
            Motion::Enter.duration_ms() + 50,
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
        Motion::Exit.duration_ms() + 50,
    ));
    ov.tick(&mut vr);
    assert!(!vr.backend.overlays[ghost].visible);
}

/// 同じパネルをグラブし直すとプレビューの大きさは変わらず、UI 層は同じ画像を送り直さない。それでも、届いている画像でプレビューを出す。
#[test]
fn regrabbing_shows_the_ghost_again_without_a_new_picture() {
    let (mut vr, mut ov) = docked(false);
    let ghost = add_ghost(&mut vr, &mut ov);
    let slot = ov.panel(1).pose.position;
    controller(&mut vr, aim_at(slot), GRAB);
    ov.tick(&mut vr);
    draw_ghost(&mut vr, &mut ov, ghost);
    let wait = |m: Motion| {
        std::thread::sleep(std::time::Duration::from_millis(m.duration_ms() + 50));
    };
    // `faded` が `true` なら、離してプレビューが消えきってからグラブし直す。`false` なら、消えかけている間に素早くグラブし直す。
    for faded in [false, true, false] {
        ov.tick(&mut vr);
        wait(Motion::Enter);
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
            wait(Motion::Exit);
            ov.tick(&mut vr);
            assert!(!vr.backend.overlays[ghost].visible);
        }
        controller(&mut vr, aim_at(slot), GRAB);
        ov.tick(&mut vr);
        assert_eq!(hint(&mut ov), Some(DockHint::Pull));
    }
}

/// 手に持ったパネルをグラブしてダッシュボードへ運ぶ間、スロットとプレビューはドッキング後の大きさ（等倍の空間）で決まる: 吸着した位置の
/// まま、離すとプレビューどおりの大きさでドッキングする。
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
    ov.set_pointer(&mut vr.backend, ghost, Hand::Right, Pointer::Mark);
    ov.set_parent(&mut vr.backend, 1, None);
    ov.attach_to_hand(&mut vr.backend, 1, Hand::Left);
    let held_size = ov.panel(1).size;
    assert!(held_size.x < size.x);
    // 左手は見えないので、画面は置いた所に留まる。はまる所の横に置き直す。
    let away = Vec3::new(0.6f32.sin(), 0.0, -0.6f32.cos());
    ov.set_pose(1, Pose::new(away, Quat::IDENTITY));
    ov.tick(&mut vr);
    controller(&mut vr, aim_at(away), GRAB);
    ov.tick(&mut vr);
    assert!(ov.grabbed(1));
    pull_to(&mut vr, &mut ov, slot.position);
    assert_eq!(hint(&mut ov), Some(DockHint::Release));
    // 掴んでいる間はまだ手の空間の大きさ。はまる所の中心は、はめた後の中心。
    assert!(ov.panel(1).size.abs_diff_eq(held_size, 1e-5));
    let held = ov.panel(1).pose.position;
    assert!(
        held.abs_diff_eq(slot.position, 1e-3),
        "{held} {}",
        slot.position
    );
    // プレビューはドッキング後の面より大きい。
    let hands = &magnet(&mut ov).hands;
    let (_, width) = hands[&Hand::Right].ghost.at.unwrap();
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

/// 動きを止めている間は、吸着しても行き過ぎるアニメーションを付けず、その場でスロットへ移る。
#[test]
fn reduced_motion_catches_a_screen_in_one_tick() {
    // 手を近づけていき、吸着した tick でパネルがスロットからどれだけ離れているか。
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

/// 動きを止めている間は、スロットのプレビューもフェードインせず、すぐに出る。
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

/// スロットのプレビューにも UI の明るさを掛ける。出ている間に明るさを変えても、プレビューのフェードの不透明度は保つ。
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
