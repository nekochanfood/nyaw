use super::*;
use crate::test_util::*;

/// 右手を握っている間、両手の操作を止める。
#[derive(Debug, Default)]
struct HoldWhileGripping {
    placed: u32,
}

impl Gesture for HoldWhileGripping {
    fn input(&mut self, overlay: &mut Overlay, frame: &Frame) {
        if frame.controllers.iter().any(|c| c.grab) {
            overlay.hold_hands();
        }
    }

    fn place(&mut self, _: &mut Overlay, _: &mut dyn VrBackend, _: Instant) {
        self.placed += 1;
    }
}

/// 両手の操作を止めると、指していたパネルから離れ、握ってもパネルを掴まない。止めるのをやめても、握り直すまで掴まない。
#[test]
fn a_gesture_takes_the_hands_from_the_panels() {
    let (mut vr, mut ov) = setup();
    ov.gestures_mut().get::<HoldWhileGripping>();
    controller(&mut vr, Pose::IDENTITY, &[]);
    ov.tick(&mut vr);
    assert!(ov.hand_free(Hand::Right) && ov.pointed(0));
    controller(&mut vr, Pose::IDENTITY, &[("squeeze/value", 1.0)]);
    assert!(kinds(&ov.tick(&mut vr)).contains(&PointerEvent::Leave));
    assert!(!ov.grabbed(0) && ov.was_gripping(Hand::Right));
    assert!(ov.tick(&mut vr).is_empty(), "leaves only once");
    controller(&mut vr, Pose::IDENTITY, &[]);
    ov.tick(&mut vr);
    assert!(ov.hand_free(Hand::Right) && ov.pointed(0));
    assert_eq!(ov.gestures_mut().get::<HoldWhileGripping>().placed, 4);
}

/// 手へ一瞬で移ったパネルの見せ方を引き受ける。
#[derive(Debug, Default)]
struct HideBar(Vec<PanelId>);

impl Gesture for HideBar {
    fn jumped(&mut self, _: &mut Overlay, panel: PanelId) -> bool {
        self.0.push(panel);
        true
    }

    fn view(&mut self, overlay: &mut Overlay, vr: &mut dyn VrBackend, _: Instant) {
        for &id in &self.0 {
            let view = View {
                pose: Some(at(0.0, 0.0, -3.0)),
                shift: Vec3::Y,
                zoom: 0.5,
                opacity: 0.25,
                bar: 0.0,
            };
            overlay.set_view(vr, id, Some(view));
        }
    }
}

/// 見せ方を変えたパネルは、実際の姿勢と大きさを保ったまま、決めた姿勢、大きさ、濃さで見える。
#[test]
fn a_gesture_changes_how_a_panel_looks_after_a_jump() {
    let (mut vr, mut ov) = setup();
    ov.gestures_mut().get::<HideBar>();
    ov.set_animated(&mut vr.backend, 0, false);
    ov.submit(&mut vr.backend, 0, 1, 1, &[255; 4]);
    ov.attach_to_hand(&mut vr.backend, 0, Hand::Left);
    ov.tick(&mut vr);
    let (p, shown) = (ov.panel(0), &vr.backend.overlays[0]);
    assert!(p.pose.position.z > -3.0);
    assert!((shown.pose.position).abs_diff_eq(Vec3::new(0.0, 1.0, -3.0), 1e-5));
    assert!((shown.width_m - p.size.x / 2.0).abs() < 1e-5);
    assert_eq!(shown.alpha, 0.25);
}
