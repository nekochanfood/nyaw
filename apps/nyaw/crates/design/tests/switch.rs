use design::{Theme, components::switch, drive};
use gpui::{Context, IntoElement, Render, TestAppContext, Window, div, prelude::*, px};
use std::f32::consts::GOLDEN_RATIO;

struct View(bool);

impl Render for View {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().p(px(40.0)).child(switch(&Theme::DARK, "s", self.0))
    }
}

fn redraw(cx: &mut gpui::VisualTestContext) {
    cx.run_until_parked();
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
}

#[gpui::test]
fn knob_and_lane_follow_the_golden_ratio_and_the_knob_travels_its_height(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, _| View(false));
    cx.update(|_, cx| cx.set_global(design::Motion::default()));
    drive::hold();
    cx.simulate_resize(gpui::size(px(400.0), px(200.0)));
    redraw(cx);
    let whole = cx.debug_bounds("s").unwrap();
    let off = cx.debug_bounds("s-knob").unwrap();
    let (knob_w, knob_h) = (f32::from(off.size.width), f32::from(off.size.height));
    // ノブはスライダーのハンドルと同じ、高さ 20px で幅は高さの黄金比倍。
    assert_eq!(knob_h, 20.0);
    assert!((knob_w / knob_h - GOLDEN_RATIO).abs() < 0.01, "{knob_w}");
    // ノブの周りの余白（上下と同じ幅を左右にも取る）を除いた、ノブが動く範囲は、ノブの幅の黄金比倍。
    let pad = f32::from(off.top() - whole.top());
    assert_eq!(f32::from(off.left() - whole.left()), pad);
    let lane = f32::from(whole.size.width) - pad * 2.0;
    assert!((lane / knob_w - GOLDEN_RATIO).abs() < 0.01, "{lane}");

    // 入れると、動き終えたノブは右の余白に接し、移動距離はノブの高さと等しい。
    view.update(cx, |v, cx| {
        v.0 = true;
        cx.notify();
    });
    redraw(cx);
    drive::advance(std::time::Duration::from_secs(2));
    redraw(cx);
    let on = cx.debug_bounds("s-knob").unwrap();
    assert!((f32::from(whole.right() - on.right()) - pad).abs() < 0.01);
    assert!((f32::from(on.left() - off.left()) - knob_h).abs() < 0.01);
}
