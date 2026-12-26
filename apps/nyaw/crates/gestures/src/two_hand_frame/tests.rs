use super::*;
use crate::test_util::Tick;
use kernel::Subsystems;
use kernel::vr::{RawController, mock::MockBackend};

/// 正面 1m にパネルが1枚あり、枠を出せる状態。
fn setup() -> (Subsystems<MockBackend>, Overlay) {
    let (vr, mut ov) = crate::test_util::setup();
    ov.snapshot_mut().available = true;
    frame(&mut ov).set_enabled(true);
    (vr, ov)
}

fn frame(ov: &mut Overlay) -> &mut TwoHandFrame {
    ov.gestures_mut().get()
}

/// 写し取る要求（受け取ると空になる）。
fn requested(ov: &mut Overlay) -> Option<Area> {
    ov.snapshot_mut().area.take()
}

/// 枠の線のオーバーレイの番号。
fn overlay_id(ov: &mut Overlay) -> usize {
    frame(ov).view.as_ref().unwrap().surface.id().0 as usize
}

/// 両手のコントローラーを置く（`grip` は左右の握り）。手は下へ向け、パネル（正面）を指さない。右手を正面へ向けるときは
/// `aim_right` を `true` にする。
fn hands_aimed(
    vr: &mut Subsystems<MockBackend>,
    left: Vec3,
    right: Vec3,
    grip: (f32, f32),
    aim_right: bool,
) {
    let down = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    let raw = |hand, at: Vec3, g: f32| RawController {
        hand,
        profile: "valve/index_controller".into(),
        model: String::new(),
        aim: Pose::new(
            at,
            if aim_right && hand == Hand::Right {
                Quat::IDENTITY
            } else {
                down
            },
        ),
        inputs: vec![("squeeze/value".to_string(), g)],
    };
    vr.backend.frame.controllers = vec![
        raw(Hand::Left, left, grip.0),
        raw(Hand::Right, right, grip.1),
    ];
}

fn hands(vr: &mut Subsystems<MockBackend>, left: Vec3, right: Vec3, grip: (f32, f32)) {
    hands_aimed(vr, left, right, grip, false);
}

/// 両手を何も無い所で握ると枠が出て、手に合わせて大きさが変わり、片手を放すと最後に見せた枠が決まる。
#[test]
fn both_grips_frame_and_release_delivers_it() {
    let (mut vr, mut ov) = setup();
    // 両手とも下を向けて（パネルを指さずに）握る。
    let (l, r) = (Vec3::new(-0.2, -0.1, -0.5), Vec3::new(0.2, 0.1, -0.5));
    hands(&mut vr, l, r, (1.0, 1.0));
    ov.tick(&mut vr);
    let shape = frame(&mut ov).framing().expect("a frame");
    // フェードインが進んで、枠が見えるまで待つ。
    std::thread::sleep(std::time::Duration::from_millis(5));
    assert!((shape.size.x - 0.4).abs() < 0.05, "{shape:?}");
    assert!((shape.size.y - 0.2).abs() < 0.05, "{shape:?}");
    // 手を広げると枠も広がる。
    hands(&mut vr, l - Vec3::X * 0.1, r + Vec3::X * 0.1, (1.0, 1.0));
    ov.tick(&mut vr);
    let shown = frame(&mut ov).framing().unwrap();
    assert!(shown.size.x > shape.size.x + 0.1);
    assert!(requested(&mut ov).is_none());
    // 手を動かしながら片手を放しても、最後に見せた枠で決まる（見ていない範囲を写し取らない）。
    let (l, r) = (l + Vec3::Z * 0.1, r + Vec3::Z * 0.1);
    hands(&mut vr, l, r, (1.0, 0.0));
    ov.tick(&mut vr);
    assert!(frame(&mut ov).framing().is_none());
    assert_eq!(requested(&mut ov), Some(shown));
    // 握ったままの手で、すぐにパネルを掴まない。
    hands(&mut vr, l, r, (1.0, 0.0));
    ov.tick(&mut vr);
    assert!(!ov.grabbed(0));
}

/// フェードインで見える不透明度になる前（出した次の tick）に放した枠は、写し取らない。
#[test]
fn a_frame_released_before_it_shows_is_not_delivered() {
    let (mut vr, mut ov) = setup();
    let (l, r) = (Vec3::new(-0.2, -0.1, -0.5), Vec3::new(0.2, 0.1, -0.5));
    hands(&mut vr, l, r, (1.0, 1.0));
    ov.tick(&mut vr);
    let id = overlay_id(&mut ov);
    assert_eq!(vr.backend.overlays[id].alpha, 0.0, "starts invisible");
    hands(&mut vr, l, r, (1.0, 0.0));
    ov.tick(&mut vr);
    assert!(frame(&mut ov).framing().is_none());
    assert!(requested(&mut ov).is_none());
}

/// 写し取りの途中（[`Snapshot::busy`]）は、両手を握っても新しい枠を出さない。出している枠は、放せば渡す。
#[test]
fn paused_framing_starts_no_new_frame() {
    let (mut vr, mut ov) = setup();
    let (l, r) = (Vec3::new(-0.2, -0.1, -0.5), Vec3::new(0.2, 0.1, -0.5));
    hands(&mut vr, l, r, (1.0, 1.0));
    ov.tick(&mut vr);
    assert!(frame(&mut ov).framing().is_some());
    // 出している枠は止めない。
    ov.snapshot_mut().busy = true;
    std::thread::sleep(std::time::Duration::from_millis(5));
    hands(&mut vr, l, r, (1.0, 1.0));
    ov.tick(&mut vr);
    let shown = frame(&mut ov).framing().expect("the frame keeps going");
    hands(&mut vr, l, r, (1.0, 0.0));
    ov.tick(&mut vr);
    assert_eq!(requested(&mut ov), Some(shown));
    // 放した後は、握り直しても出さない。
    hands(&mut vr, l, r, (0.0, 0.0));
    ov.tick(&mut vr);
    hands(&mut vr, l, r, (1.0, 1.0));
    ov.tick(&mut vr);
    assert!(frame(&mut ov).framing().is_none());
    // 写し取りを終えたら、握り直せば出る。
    ov.snapshot_mut().busy = false;
    hands(&mut vr, l, r, (0.0, 0.0));
    ov.tick(&mut vr);
    hands(&mut vr, l, r, (1.0, 1.0));
    ov.tick(&mut vr);
    assert!(frame(&mut ov).framing().is_some());
}

/// 枠を見せられなかったとき、頭の追跡を失ったとき、握りの入力が途絶えたときは、放しても写し取らない。
#[test]
fn a_failed_frame_is_not_delivered() {
    let (l, r) = (Vec3::new(-0.2, -0.1, -0.5), Vec3::new(0.2, 0.1, -0.5));
    let failures: [fn(&mut MockBackend); 4] = [
        |_| {},
        |vr| vr.reject_overlays = true,
        |vr| vr.frame.hmd_lost = true,
        |vr| vr.frame.controllers[1].inputs.clear(),
    ];
    for (i, fail) in failures.into_iter().enumerate() {
        let (mut vr, mut ov) = setup();
        // 失敗する送信は、枠を出す前から失敗させる。
        if i == 1 {
            hands(&mut vr, l, r, (1.0, 1.0));
            ov.tick(&mut vr);
            fail(&mut vr.backend);
            hands(&mut vr, l, r + Vec3::X * 0.1, (1.0, 1.0));
        } else {
            hands(&mut vr, l, r, (1.0, 1.0));
            ov.tick(&mut vr);
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
        ov.tick(&mut vr);
        assert!(frame(&mut ov).framing().is_some());
        hands(&mut vr, l, r, (1.0, 0.0));
        fail(&mut vr.backend);
        ov.tick(&mut vr);
        assert!(frame(&mut ov).framing().is_none());
        assert_eq!(requested(&mut ov).is_some(), i == 0, "{i}");
    }
}

#[test]
fn losing_a_hand_discards_the_frame() {
    let (mut vr, mut ov) = setup();
    hands(
        &mut vr,
        Vec3::new(-0.2, -0.1, -0.5),
        Vec3::new(0.2, 0.1, -0.5),
        (1.0, 1.0),
    );
    ov.tick(&mut vr);
    assert!(frame(&mut ov).framing().is_some());

    vr.backend.frame.controllers.pop();
    ov.tick(&mut vr);
    assert!(frame(&mut ov).framing().is_none());
    assert!(requested(&mut ov).is_none());
}

#[test]
fn frame_surface_is_in_front_of_panels_and_uses_physical_size() {
    let (mut vr, mut ov) = setup();
    for (half_width, half_height) in [(0.2, 0.1), (1.0, 0.25)] {
        hands(
            &mut vr,
            Vec3::new(-half_width, -half_height, -0.5),
            Vec3::new(half_width, half_height, -0.5),
            (1.0, 1.0),
        );
        ov.tick(&mut vr);
        let shape = frame(&mut ov).framing().unwrap();
        let frame = &vr.backend.overlays[overlay_id(&mut ov)];
        assert!(frame.visible);
        assert!(frame.sort > vr.backend.overlays[0].sort);
        assert_eq!(frame.width_m, shape.size.x);
        assert_eq!(frame.height_m, Some(shape.size.y));
        let texture = frame.texture.as_ref().unwrap();
        let aspect = texture.width as f32 / texture.height as f32;
        assert!((aspect - shape.size.x / shape.size.y).abs() < 0.05);
        if half_width == 1.0 {
            assert_eq!(texture.width, FRAME_MAX_PX);
        } else {
            assert!(texture.width < FRAME_MAX_PX);
        }
    }
}

/// 枠を出せるようにしていなければ、両手を握っても出ない。
#[test]
fn the_gesture_is_off_unless_enabled() {
    let (mut vr, mut ov) = setup();
    frame(&mut ov).set_enabled(false);
    hands(
        &mut vr,
        Vec3::new(-0.2, 1.2, -0.5),
        Vec3::new(0.2, 1.4, -0.5),
        (1.0, 1.0),
    );
    ov.tick(&mut vr);
    assert!(frame(&mut ov).framing().is_none());
}

/// 片手でパネルを掴んでいる間に、もう片手を握っても枠は出さない（ほかの操作と重ねない）。
#[test]
fn a_grabbed_panel_blocks_the_frame() {
    let (mut vr, mut ov) = setup();
    // 右手でパネル（正面 1m）を指して握る。
    hands_aimed(
        &mut vr,
        Vec3::new(-0.2, -0.5, 0.0),
        Vec3::ZERO,
        (0.0, 1.0),
        true,
    );
    ov.tick(&mut vr);
    assert!(ov.grabbed(0));
    hands_aimed(
        &mut vr,
        Vec3::new(-0.2, -0.5, 0.0),
        Vec3::ZERO,
        (1.0, 1.0),
        true,
    );
    ov.tick(&mut vr);
    assert!(frame(&mut ov).framing().is_none());
}

/// 枠の線は四隅だけで、辺の中ほどと内側は透明。角は丸めるので、隅の一番外のピクセルも透明。
#[test]
fn the_frame_draws_only_rounded_corners() {
    let (w, h) = (400u32, 200u32);
    let line = 6;
    let img = outline((w, h), line);
    let alpha = |x: u32, y: u32| img[((y * w + x) * 4 + 3) as usize];
    let mid = line / 2;
    // 四隅の辺の上は塗る（左上、右上、左下、右下）。
    for (x, y) in [
        (30, mid),
        (w - 31, mid),
        (30, h - 1 - mid),
        (w - 31, h - 1 - mid),
    ] {
        assert!(alpha(x, y) > 200, "({x}, {y})");
    }
    // 辺の中ほど、内側、丸めた角の一番外は透明。
    assert_eq!(alpha(w / 2, mid), 0);
    assert_eq!(alpha(mid, h / 2), 0);
    assert_eq!(alpha(w / 2, h / 2), 0);
    assert_eq!(alpha(0, 0), 0);
    // 事前乗算アルファ: 色は不透明度を超えない（縁の半透明のピクセルが白く光らない）。
    for px in img.as_chunks::<4>().0 {
        assert!(px[0] <= px[3], "{px:?}");
    }
}

/// 線の届かない所を飛ばしても、全ピクセルを調べて塗ったときと同じ画像になる（腕の端の丸みも欠けない）。
#[test]
fn the_frame_skips_only_untouched_pixels() {
    for ((w, h), line) in [
        ((400, 200), 6),
        ((2048, 2048), 15),
        ((2048, 1024), 18),
        ((120, 60), 18),
        ((54, 54), 18),
        ((7, 9), 2),
        ((2048, 103), 15),
    ] {
        let corner = Corner::new(w, h, line);
        let mut full = vec![0; (w * h * 4) as usize];
        for py in 0..h {
            for px in 0..w {
                let x = (px as f32 + 0.5).min(w as f32 - px as f32 - 0.5);
                let y = (py as f32 + 0.5).min(h as f32 - py as f32 - 0.5);
                let coverage = corner.coverage(x, y);
                if coverage > 0.0 {
                    let a = (230.0 * coverage).round() as u8;
                    let i = ((py * w + px) * 4) as usize;
                    full[i..i + 4].copy_from_slice(&[a, a, a, a]);
                }
            }
        }
        assert!(outline((w, h), line) == full, "{w}x{h} line {line}");
    }
    // 腕の端の丸み（中心線の端から半径の内側）も塗る。
    let img = outline((400, 200), 6);
    assert!(img[((3 * 400 + 48) * 4 + 3) as usize] > 0);
}

/// 画像のピクセル数が同じでも、線の太さが変われば再描画する（ピクセル数が上限にかかる大きさで、枠を広げていく）。
#[test]
fn the_frame_redraws_when_the_line_changes() {
    let (mut vr, mut ov) = setup();
    let mut previous = None;
    let mut same_size_redrawn = 0;
    for i in 0..24 {
        let half = (0.86 + i as f32 * 0.01) / 2.0;
        hands(
            &mut vr,
            Vec3::new(-half, -half, -0.5),
            Vec3::new(half, half, -0.5),
            (1.0, 1.0),
        );
        ov.tick(&mut vr);
        let (px, line) = raster(frame(&mut ov).framing().unwrap().size);
        let texture = vr.backend.overlays[overlay_id(&mut ov)]
            .texture
            .as_ref()
            .unwrap();
        assert_eq!((texture.width, texture.height), px);
        assert!(texture.rgba == outline(px, line), "line {line} at {px:?}");
        if previous.is_some_and(|(p, l)| p == px && l != line) {
            same_size_redrawn += 1;
        }
        previous = Some((px, line));
    }
    assert!(same_size_redrawn > 0);
}

/// 枠の線は、太さ（m）を保ったまま、手元で粗く見えない密度で描く。
#[test]
fn the_frame_is_drawn_finely_with_a_steady_line() {
    let (mut vr, mut ov) = setup();
    hands(
        &mut vr,
        Vec3::new(-0.15, -0.1, -0.5),
        Vec3::new(0.15, 0.1, -0.5),
        (1.0, 1.0),
    );
    ov.tick(&mut vr);
    let texture = vr.backend.overlays[overlay_id(&mut ov)]
        .texture
        .as_ref()
        .unwrap();
    // 30cm の枠を 2000px/m 以上で描く。
    assert!(texture.width >= 600, "{}", texture.width);
}

/// フラッシュは枠の線をちょうど覆う（線の塗るピクセルはすべて塗り、外側の縁の丸みより外は塗らない）。
#[test]
fn flash_covers_the_frame_exactly() {
    for size in [
        Vec2::new(0.3, 0.2),
        Vec2::new(0.05, 0.05),
        Vec2::new(1.2, 0.08),
    ] {
        let (px, line) = raster(size);
        let (w, h) = (px.0 as usize, px.1 as usize);
        let (frame, flash) = (outline(px, line), flash_pixels(px, line));
        let alpha = |pixels: &[u8], x: usize, y: usize| pixels[(y * w + x) * 4 + 3];
        for y in 0..h {
            for x in 0..w {
                assert!(
                    alpha(&flash, x, y) >= alpha(&frame, x, y),
                    "{size} at ({x}, {y})"
                );
            }
        }
        // 辺の端と中央まで塗り、四隅の角（丸みの外）は透明。
        assert_eq!(alpha(&flash, w / 2, 0), 255);
        assert_eq!(alpha(&flash, 0, h / 2), 255);
        assert_eq!(alpha(&flash, w / 2, h / 2), 255);
        for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
            assert_eq!(alpha(&flash, x, y), 0, "{size} at ({x}, {y})");
        }
        // 角の対角線上で、塗り始めるピクセルは線と同じ。
        let first = |pixels: &[u8]| (0..w.min(h)).find(|&i| alpha(pixels, i, i) > 0);
        assert_eq!(first(&flash), first(&frame), "{size}");
        // フラッシュは黒（全ピクセルの RGB が0）。
        for px in flash.as_chunks::<4>().0 {
            assert_eq!(&px[..3], &[0, 0, 0], "{size}: {px:?}");
        }
    }
}

/// 枠はフェードインして出て、放すと最後の形のままフェードアウトしてから隠れる。
#[test]
fn the_frame_fades_in_and_out() {
    let (mut vr, mut ov) = setup();
    let (l, r) = (Vec3::new(-0.2, -0.1, -0.5), Vec3::new(0.2, 0.1, -0.5));
    hands(&mut vr, l, r, (1.0, 1.0));
    ov.tick(&mut vr);
    let id = overlay_id(&mut ov);
    assert!(vr.backend.overlays[id].visible);
    assert!(vr.backend.overlays[id].alpha < 1.0, "fades in");
    std::thread::sleep(std::time::Duration::from_millis(
        Motion::Enter.duration_ms() + 50,
    ));
    ov.tick(&mut vr);
    assert_eq!(vr.backend.overlays[id].alpha, 1.0);
    let shown = vr.backend.overlays[id].pose;
    // 放すと、すぐには消さず、同じ所で薄くなっていく。
    hands(&mut vr, l, r, (1.0, 0.0));
    ov.tick(&mut vr);
    assert!(frame(&mut ov).framing().is_none());
    std::thread::sleep(std::time::Duration::from_millis(
        Motion::Exit.duration_ms() / 2,
    ));
    ov.tick(&mut vr);
    let o = &vr.backend.overlays[id];
    assert!(o.visible && o.alpha > 0.0 && o.alpha < 1.0, "{o:?}");
    assert_eq!(o.pose, shown);
    std::thread::sleep(std::time::Duration::from_millis(
        Motion::Exit.duration_ms() + 50,
    ));
    ov.tick(&mut vr);
    assert!(!vr.backend.overlays[id].visible);
}

/// 写し取れないランタイムでは、両手を握っても枠を出さず、パネルの操作も止めない。写し取ったら、決めた枠を黒くフラッシュさせる。
#[test]
fn the_frame_follows_the_snapshot_state() {
    let (mut vr, mut ov) = setup();
    let (l, r) = (Vec3::new(-0.2, -0.1, -0.5), Vec3::new(0.2, 0.1, -0.5));
    ov.snapshot_mut().available = false;
    hands(&mut vr, l, r, (1.0, 1.0));
    ov.tick(&mut vr);
    assert!(frame(&mut ov).framing().is_none() && !ov.snapshot_mut().wanted);
    ov.snapshot_mut().available = true;
    hands(&mut vr, l, r, (0.0, 0.0));
    ov.tick(&mut vr);
    hands(&mut vr, l, r, (1.0, 1.0));
    ov.tick(&mut vr);
    assert!(ov.snapshot_mut().wanted && ov.snapshot_mut().prepare);
    hands(&mut vr, l, r, (0.0, 0.0));
    ov.tick(&mut vr);
    assert!(!ov.snapshot_mut().prepare);
    ov.snapshot_mut().taken = true;
    ov.tick(&mut vr);
    assert!(frame(&mut ov).view.as_ref().unwrap().flash && !ov.snapshot_mut().taken);
    let texture = vr.backend.overlays[overlay_id(&mut ov)]
        .texture
        .as_ref()
        .unwrap();
    let center = ((texture.height / 2 * texture.width + texture.width / 2) * 4) as usize;
    assert_eq!(&texture.rgba[center..center + 4], &[0, 0, 0, 255]);
}
