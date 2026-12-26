//! `Entity::layer`（`vendor/gpui`）が動いている間に再利用する画像は、その場所で再構築した画像と同じである。実プラットフォーム + GPU。

pub fn main() {
    use std::{cell::RefCell, rc::Rc, time::Duration};

    use gpui::{
        AppContext, Context, Entity, IntoElement, Render, StyleRefinement, Styled, Window, div,
        prelude::*, px, rgb,
    };
    use ui::{capture, open_panel_window};

    const RES: (u32, u32) = (400, 300);
    /// 大きい絵文字（40px 四方）の顔が出ていると言えるピクセルの数。
    const EMOJI: usize = 500;

    /// 描画方法の違うもの（文字、カラーの絵文字、パスのアイコン、影、グループ、角丸でクリッピングするスクロール）を1つずつ並べる。
    struct Page {
        renders: usize,
    }
    impl Render for Page {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.renders += 1;
            let theme = design::Theme::current(cx);
            div()
                .size_full()
                .p(px(12.5))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .text_color(rgb(0xffffff))
                .child(design::emoji_text("設定 Settings, fi 😀👍🏽"))
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(design::emoji("😀").size(px(40.0)))
                        .child(design::icon(&design::icons::MONITOR).size(px(40.0)))
                        .child(design::components::switch(&theme, "switch", true)),
                )
                .child(
                    div()
                        .w(px(180.0))
                        .p(px(8.0))
                        .rounded(px(12.0))
                        .shadow_lg()
                        .bg(rgb(0x404040))
                        .border_1()
                        .border_color(rgb(0x8080ff))
                        .underline()
                        .child("underlined"),
                )
                .child(
                    div()
                        .p(px(8.0))
                        .bg(rgb(0xffff00))
                        .text_color(rgb(0x000000))
                        .opacity(0.5)
                        .opacity_group()
                        .child("faded as one"),
                )
                .child(
                    div()
                        .id("scroll")
                        .h(px(60.0))
                        .overflow_y_scroll()
                        .rounded(px(16.0))
                        .clip_rounded()
                        .bg(rgb(0x203040))
                        .children((0..8).map(|i| format!("row {i}"))),
                )
        }
    }

    /// 角丸で切り抜いた枠の中で、`page` を (`x`, `y`) と透明度 `opacity` に置く。
    struct Root {
        page: Entity<Page>,
        x: f32,
        y: f32,
        opacity: f32,
        moving: bool,
    }
    impl Render for Root {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let page = self.page.clone();
            div().size_full().p(px(10.0)).bg(rgb(0x101010)).child(
                div()
                    .size_full()
                    .relative()
                    .overflow_hidden()
                    .rounded(px(24.0))
                    .clip_rounded()
                    .bg(rgb(0x303030))
                    .child(
                        div()
                            .absolute()
                            .size_full()
                            .left(px(self.x))
                            .top(px(self.y))
                            .opacity(self.opacity)
                            .child(page.layer(StyleRefinement::default().size_full(), self.moving)),
                    ),
            )
        }
    }

    /// 絵文字の顔の色のピクセルの数。ページの他要素にはない色。
    fn emoji_pixels(frame: &ui::Frame) -> usize {
        let face = |p: &&[u8]| p[0] > 0xc0 && p[1] > 0x80 && p[2] < 0x70;
        frame.rgba.chunks(4).filter(face).count()
    }

    let checked = Rc::new(RefCell::new(Vec::new()));
    let out = checked.clone();
    ui::application().run(move |cx| {
        ui::install(cx);
        design::font::install(cx);
        let window = open_panel_window(cx, RES, |_, cx| {
            cx.new(|cx| Root {
                page: cx.new(|_| Page { renders: 0 }),
                x: 0.0,
                y: 0.0,
                opacity: 1.0,
                moving: false,
            })
        })
        .expect("cannot open panel window");
        cx.spawn(async move |cx| {
            // 絵文字の SVG は、描画後に別のスレッドで1つずつ読み込まれる。そろう（増えなくなる）まで待つ。
            let (mut seen, mut steady) = (0, 0);
            for _ in 0..400 {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                let frame = cx
                    .update_window(window.into(), |_, window, cx| capture(window, cx))
                    .expect("window is closed");
                let now = frame.map_or(0, |f| emoji_pixels(&f));
                steady = if now == seen { steady + 1 } else { 0 };
                seen = now;
                if seen > EMOJI && steady >= 10 {
                    break;
                }
            }
            println!("moving_layer: {seen} pixels of the emoji");
            if seen <= EMOJI {
                cx.update(|cx| cx.quit());
                return;
            }
            // 配置して1枚描画し、その画像と、ここまでに構築した回数を返す。
            let mut shot = |x: f32, y: f32, opacity: f32, moving: bool| {
                cx.update_window(window.into(), |root, window, cx| {
                    let root = root.downcast::<Root>().expect("root view");
                    root.update(cx, |r, _| {
                        (r.x, r.y, r.opacity, r.moving) = (x, y, opacity, moving)
                    });
                    window.redraw_view(root.entity_id());
                    let frame = capture(window, cx).expect("cannot capture");
                    (frame, root.read(cx).page.read(cx).renders)
                })
                .expect("window is closed")
            };
            for (x, y, opacity) in [
                (40.0, 0.0, 1.0),
                (-73.0, 0.0, 0.6),
                (210.0, 0.0, 0.25),
                (0.0, 55.0, 0.9),
                (0.0, -121.0, 1.0),
            ] {
                let (_, recorded) = shot(3.0, 2.0, 1.0, true);
                let (moved, after) = shot(x, y, opacity, true);
                let (rendered, _) = shot(x, y, opacity, false);
                let worst = moved
                    .rgba
                    .iter()
                    .zip(&rendered.rgba)
                    .map(|(a, b)| a.abs_diff(*b))
                    .max();
                let lit = rendered.rgba.chunks(4).filter(|p| p[0] > 0x60).count();
                out.borrow_mut().push((x, y, after - recorded, worst, lit));
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });

    let checked = checked.take();
    assert_eq!(
        checked.len(),
        5,
        "the emoji appear, and every place is drawn"
    );
    for (x, y, renders, worst, lit) in checked {
        println!("moving_layer: at ({x}, {y}): {renders} renders, off by {worst:?}, {lit} lit");
        assert!(lit > 100, "something of the page is seen");
        assert_eq!(renders, 0, "the picture is reused");
        // 透明度を掛ける順番の違いで、丸めが1段だけずれることがある。
        assert!(worst.is_some_and(|d| d <= 1), "at ({x}, {y})");
    }
}
