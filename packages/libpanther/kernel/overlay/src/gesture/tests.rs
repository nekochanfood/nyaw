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
