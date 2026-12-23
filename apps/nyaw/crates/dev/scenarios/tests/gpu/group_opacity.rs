//! `opacity_group` (vendor/gpui) fades an element and its children as one image: what is on top does not let
//! what is under it show through. Real platform + GPU.

pub fn main() {
    use std::{cell::RefCell, rc::Rc, time::Duration};

    use gpui::{
        AppContext, Context, IntoElement, Render, Styled, Window, div, prelude::*, px, rgb,
    };
    use ui::{capture, open_panel_window};

    const RES: (u32, u32) = (200, 104);
    /// On a black ground, a yellow box faded to half with a black "icon" in it, built from a path and a quad.
    struct Faded(bool);
    impl Render for Faded {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let group = self.0;
            div().size_full().bg(rgb(0x000000)).child(
                div()
                    .absolute()
                    .left(px(20.0))
                    .top(px(20.0))
                    .w(px(160.0))
                    .h(px(64.0))
                    .bg(rgb(0xffff00))
                    .opacity(0.5)
                    .when(group, |d| d.opacity_group())
                    .child(
                        div()
                            .absolute()
                            .left(px(20.0))
                            .top(px(16.0))
                            .size(px(32.0))
                            .bg(rgb(0x000000)),
                    )
                    .child(
                        design::icon(&design::icons::MONITOR)
                            .weight(design::Weight::Fill)
                            .size(px(32.0))
                            .color(rgb(0x000000)),
                    ),
            )
        }
    }

    let frames = Rc::new(RefCell::new(Vec::new()));
    let out = frames.clone();
    ui::application().run(move |cx| {
        for group in [false, true] {
            let out = out.clone();
            let window = open_panel_window(cx, RES, move |_, cx| cx.new(|_| Faded(group)))
                .expect("cannot open panel window");
            cx.spawn(async move |cx| {
                for _ in 0..100 {
                    cx.background_executor()
                        .timer(Duration::from_millis(50))
                        .await;
                    let frame = cx
                        .update_window(window.into(), |_, window, cx| capture(window, cx))
                        .expect("window is closed");
                    if matches!(&frame, Ok(f) if f.width == RES.0) {
                        out.borrow_mut().push((group, frame.unwrap()));
                        break;
                    }
                }
            })
            .detach();
        }
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_secs(6)).await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    });

    let at = |f: &ui::Frame, x: u32, y: u32| -> [u8; 3] {
        let i = ((y * f.width + x) * 4) as usize;
        [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2]]
    };
    let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2);
    let frames = frames.take();
    assert_eq!(frames.len(), 2, "both windows were captured");
    for (group, f) in frames {
        // The box around the child is half yellow either way.
        let ground = at(&f, 150, 52);
        assert!(near(ground, [128, 128, 0]), "group={group}: box {ground:?}");
        // The black child: black as a group; faded alone it lets half of the faded box through.
        let child = at(&f, 55, 52);
        let expected = if group { [0, 0, 0] } else { [64, 64, 0] };
        assert!(near(child, expected), "group={group}: child {child:?}");
        // The icon (a path) likewise.
        let icon = at(&f, 36, 33);
        assert!(near(icon, expected), "group={group}: icon {icon:?}");
        println!("group_opacity: group={group} ok");
    }
}
