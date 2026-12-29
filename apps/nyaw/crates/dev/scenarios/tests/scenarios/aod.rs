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

/// The gray of the "3" on the 2024 face when awake.
const LIT: u32 = 0x8f8f8f;

/// The middle of that "3" (the bar at its right end): black in the AOD, [`LIT`] when awake. The test rasterizer paints
/// only rectangles, and those digits are made of them.
fn digit(kit: &mut VrKit<Wrist>) -> u32 {
    let b = kit.bounds("dial-net.chanfoo.nyaw.extras.watch/2024");
    let reach = f32::from(b.size.width) / 2.0 * 0.66;
    kit.vr_color_at_px(Vec2::new(
        f32::from(b.center().x) + reach + 10.0,
        f32::from(b.center().y),
    ))
}

/// Whether the blue of `color` (0xRRGGBB) lies strictly between black and `to`.
fn between(color: u32, to: u32) -> bool {
    (1..to & 0xff).contains(&(color & 0xff))
}

#[gpui::test]
fn the_watch_dims_until_it_is_looked_at(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, cx| Wrist::new(0, cx));
    kit.app(|cx| {
        plugins::load_bundled(cx);
        cx.default_global::<preferences::State>()
            .current
            .wrist_design = preferences::WristChoice::bundled("2024");
    });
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
    assert!(!kit.kernel.status(0).gazed);
    assert_eq!(digit(&mut kit), 0, "dark while nobody looks");

    kit.hand(Hand::Left).move_hand(raised()).hand(Hand::Right);
    assert!(kit.kernel.status(0).gazed, "looking at the watch");
    run_for(&mut kit, Duration::from_millis(150));
    let waking = digit(&mut kit);
    assert!(between(waking, LIT), "lights up gradually: {waking:06x}");
    run_for(&mut kit, Duration::from_millis(300));
    assert_eq!(digit(&mut kit), LIT, "lit while looked at");

    kit.hand(Hand::Left).move_hand(lowered()).hand(Hand::Right);
    run_for(&mut kit, Duration::from_millis(500));
    let dimming = digit(&mut kit);
    assert!(between(dimming, LIT), "fades out slowly: {dimming:06x}");
    run_for(&mut kit, Duration::from_millis(1000));
    assert_eq!(digit(&mut kit), 0, "dark again");
}
