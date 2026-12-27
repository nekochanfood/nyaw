//! E2E for the pointer mode (mouse / touch emulation). Operates the PointerTest screen with the VR laser.
//! The kit's default is mouse (moving while held is a drag). Switching to touch makes moving while held a swipe,
//! and releasing without moving a tap.

use gpui::{
    Context, IntoElement, Render, ScrollHandle, TestAppContext, Window, div, prelude::*, px, rgb,
};
use kernel::{PointerMode, Setting};
use testing::PointerTest;
use testkit::{Action, Driver, Vec2, VrKit};

/// Presses toward the bottom of `swipe-list`, moves up gradually by 1/2 of its height, and releases.
fn swipe_up(kit: &mut VrKit<PointerTest>) {
    let b = kit.bounds("swipe-list");
    let (x, y0, h) = (
        f32::from(b.center().x),
        f32::from(b.center().y),
        f32::from(b.size.height),
    );
    kit.point_at(Vec2::new(x, y0 + h / 4.0))
        .press(Action::Select);
    for i in 1..=8 {
        kit.point_at(Vec2::new(x, y0 + h / 4.0 - h / 2.0 * i as f32 / 8.0));
    }
    kit.up();
}

fn scrolled(kit: &mut VrKit<PointerTest>) -> f32 {
    kit.read(|v| f32::from(v.list.offset().y))
}

#[gpui::test]
fn mouse_mode_drags_and_does_not_swipe(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| PointerTest::default());
    assert_eq!(
        kit.kernel.pointer_mode(),
        PointerMode::Mouse,
        "mouse by default"
    );
    kit.drag("drag-chip", "drop-zone");
    assert_eq!(kit.read(|v| v.dropped), 1);
    swipe_up(&mut kit);
    assert_eq!(
        scrolled(&mut kit),
        0.0,
        "with the mouse, moving while held does not scroll"
    );
    kit.click("tap-me");
    assert_eq!(kit.read(|v| v.taps), 1);
}

#[gpui::test]
fn touch_mode_swipes_and_taps(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| PointerTest::default());
    kit.kernel.set(Setting::PointerMode(PointerMode::Touch));

    swipe_up(&mut kit);
    let s = scrolled(&mut kit);
    assert!(s < -50.0, "scrolls down following the finger ({s})");
    kit.click("tap-me");
    assert_eq!(kit.read(|v| v.taps), 1, "releasing without moving is a tap");
    kit.drag("drag-chip", "drop-zone");
    assert_eq!(kit.read(|v| v.dropped), 0, "touch does not make a drag");
}

const ROW_BG: u32 = 0x202020;
const ROW_HOVER: u32 = 0x3060c0;

/// A list whose rows light up while hovered.
#[derive(Default)]
struct HoverList(ScrollHandle);

impl Render for HoverList {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("hover-list")
            .debug_selector(|| "hover-list".into())
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.0)
            .children((0..200usize).map(|i| {
                div()
                    .id(i)
                    .h(px(40.0))
                    .bg(rgb(ROW_BG))
                    .hover(|s| s.bg(rgb(ROW_HOVER)))
            }))
    }
}

/// The row under the pointer is the highlighted one while the list follows the finger, while it glides on after the
/// release, and once it has stopped under a hand that holds still. The row where the press began is not.
#[gpui::test]
fn hover_stays_under_the_pointer_while_swiping(cx: &mut TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, _| HoverList::default());
    kit.kernel.set(Setting::PointerMode(PointerMode::Touch));
    let c = kit.bounds("hover-list").center();
    let at = |dy: f32| Vec2::new(c.x.into(), f32::from(c.y) + dy);
    let check = |kit: &VrKit<HoverList>, dy: f32, when: &str| {
        assert_eq!(kit.vr_color_at_px(at(dy)), ROW_HOVER, "pointer, {when}");
        assert_eq!(kit.vr_color_at_px(at(0.0)), ROW_BG, "press, {when}");
    };
    kit.point_at(at(0.0)).press(Action::Select);
    for i in 1..=10 {
        kit.point_at(at(-20.0 * i as f32));
        if i >= 4 {
            check(&kit, -20.0 * i as f32, "swiping");
        }
    }
    kit.up();
    let offset = |kit: &mut VrKit<HoverList>| kit.read(|v| f32::from(v.0.offset().y));
    let released = offset(&mut kit);
    for _ in 0..10 {
        kit.step();
        check(&kit, -200.0, "gliding");
    }
    kit.settle().settle();
    let stopped = offset(&mut kit);
    assert!(stopped < released - 40.0, "glided on past a row");
    kit.step();
    assert_eq!(offset(&mut kit), stopped, "has stopped");
    check(&kit, -200.0, "stopped");
}
