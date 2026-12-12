//! The watch dims to its always-on display (AOD) while nobody looks at it, and lights up again when the wrist is raised
//! to the face. Checked on the texture the VR panel actually shows, through the production frame loop.

use std::time::Duration;

use gpui::TestAppContext;
use kernel::vr::{Quat, Vec3};
use kernel::{Device, Hand, PanelCommand, Pose, Vec2};
use testkit::VrKit;
use wrist::Wrist;

fn lowered() -> Pose {
    Pose::new(Vec3::new(-0.2, -0.7, -0.1), Quat::IDENTITY)
}

/// The left hand held so the watch faces the head, 0.4m in front and a little below.
fn raised() -> Pose {
    let at = Vec3::new(0.0, -0.25, -0.4);
    let watch = Pose::new(at, Quat::from_rotation_arc(Vec3::Z, -at.normalize()));
    watch * wrist::watch_offset(Hand::Left).inverse()
}

/// Advances the animation clock by `by` and draws a few frames (the texture the panel shows lags a frame behind).
fn run_for(kit: &mut VrKit<Wrist>, by: Duration) {
    design::drive::advance(by);
    kit.step().step().step();
}

/// The dial's background near its rim (toward half past seven, where no design draws marks or text).
fn dial_ground(kit: &VrKit<Wrist>) -> u32 {
    kit.vr_color_at_px(Vec2::new(224.0 - 120.0, 224.0 + 120.0))
}

/// Whether `color` (0xRRGGBB, gray) lies strictly between `from` and `to`.
fn between(color: u32, from: u32, to: u32) -> bool {
    let (c, a, b) = (color & 0xff, from & 0xff, to & 0xff);
    a.min(b) < c && c < a.max(b)
}

#[gpui::test]
fn the_watch_dims_until_it_is_looked_at(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, cx| Wrist::new(0, cx));
    // Fades run as in production (the kit switches instantly without this), on a clock the test moves.
    kit.app(|cx| cx.set_global(design::Motion::default()));
    design::drive::hold();
    let offset = wrist::watch_offset(Hand::Left);
    kit.kernel.apply(
        0,
        PanelCommand::Attach(Device::Controller(Hand::Left), offset),
    );
    kit.hand(Hand::Left).move_hand(lowered()).hand(Hand::Right);
    kit.step().step();
    let black = design::scale::BLACK >> 8;
    let card = design::Theme::DARK.card >> 8;
    assert!(!kit.kernel.status(0).gazed);
    assert_eq!(dial_ground(&kit), black, "dark while nobody looks");

    kit.hand(Hand::Left).move_hand(raised()).hand(Hand::Right);
    assert!(kit.kernel.status(0).gazed, "looking at the watch");
    run_for(&mut kit, Duration::from_millis(150));
    let waking = dial_ground(&kit);
    assert!(
        between(waking, black, card),
        "lights up gradually: {waking:06x}"
    );
    run_for(&mut kit, Duration::from_millis(300));
    assert_eq!(dial_ground(&kit), card, "lit while looked at");

    kit.hand(Hand::Left).move_hand(lowered()).hand(Hand::Right);
    run_for(&mut kit, Duration::from_millis(500));
    let dimming = dial_ground(&kit);
    assert!(
        between(dimming, black, card),
        "fades out slowly: {dimming:06x}"
    );
    run_for(&mut kit, Duration::from_millis(1000));
    assert_eq!(dial_ground(&kit), black, "dark again");
}
