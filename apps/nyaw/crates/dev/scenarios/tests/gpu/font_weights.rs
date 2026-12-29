//! The embedded variable font draws each weight we use (NORMAL / MEDIUM / BOLD) heavier than the last, and follows its
//! other axes. A text system that ignores an axis silently draws the font's default, which is Thin.
//! The GUI event loop must run on the main thread, so this runs in main without the test harness.

#[cfg(any(windows, target_os = "linux"))]
pub fn main() {
    use std::{cell::RefCell, rc::Rc, time::Duration};

    use gpui::{
        AppContext, Context, FontVariations, FontWeight, IntoElement, ParentElement, Render,
        Styled, Window, div, rgb,
    };
    use ui::{PanelRoot, capture, open_panel_window};

    const TEXT: &str = "Weight 吾輩は猫である。設定を開く";
    const RES: (u32, u32) = (440, 60);
    const WEIGHTS: [FontWeight; 3] = [FontWeight::NORMAL, FontWeight::MEDIUM, FontWeight::BOLD];
    struct Line(FontWeight);
    impl Render for Line {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .bg(rgb(0xffffff))
                .text_color(rgb(0x000000))
                .text_size(gpui::px(24.0))
                .font_weight(self.0)
                .child(TEXT)
        }
    }

    // the width of `text` and the font it is drawn with
    let shape = |text: &'static str, axes: &[(&str, f32)], w: &Window| {
        let run = gpui::TextRun {
            len: text.len(),
            font: gpui::Font {
                variations: FontVariations::new(axes),
                ..design::font::font()
            },
            ..Default::default()
        };
        let line = w
            .text_system()
            .shape_line(text.into(), gpui::px(24.0), &[run], None);
        (f32::from(line.width), line.runs[0].font_id)
    };

    let result = Rc::new(RefCell::new(Vec::new()));
    let out = result.clone();
    ui::application().run(move |cx| {
        // `PanelRoot` の包み方（フォントなど）は、本番と同じ nyaw の動作にする。
        ui::install(cx);
        design::font::install(cx);
        let windows: Vec<_> = WEIGHTS
            .into_iter()
            .map(|weight| {
                open_panel_window(cx, RES, |_, cx| {
                    let v = cx.new(|_| Line(weight)).into();
                    cx.new(|_| PanelRoot::new(v))
                })
                .expect("cannot open panel window")
            })
            .collect();
        windows[0]
            .update(cx, |_, w, _| {
                let (normal, font) = shape("Weight 猫、犬。", &[], w);
                assert_eq!(
                    shape("Weight 猫、犬。", &[("opsz", 14.0), ("PNWD", 83.0)], w).0,
                    normal,
                    "the UI uses the Normal optical size"
                );
                let display = shape("Weight", &[("opsz", 32.0)], w).0;
                assert!(display < shape("Weight", &[], w).0, "Display is tighter");
                let half = shape("、。", &[("PNWD", 50.0)], w).0;
                assert!(half < shape("、。", &[], w).0, "half-width punctuation");
                // laying out more text must not add fonts: glyphs are cached per font
                for (text, axes) in [("別の文", &[][..]), ("もう一つ", &[])] {
                    assert_eq!(shape(text, axes, w).1, font, "{text}");
                }
                let axes = [("wght", 437.0), ("opsz", 27.0)];
                assert_eq!(shape("一つ目", &axes, w).1, shape("二つ目", &axes, w).1);
            })
            .unwrap();
        cx.spawn(async move |cx| {
            for window in windows {
                // resizing is applied asynchronously, so wait until the readback has the real size (up to 5 s)
                for _ in 0..100 {
                    cx.background_executor()
                        .timer(Duration::from_millis(50))
                        .await;
                    let f = cx
                        .update_window(window.into(), |_, w, cx| capture(w, cx))
                        .unwrap()
                        .expect("cannot read back from GPU");
                    if f.width > 1 {
                        out.borrow_mut().push(f);
                        break;
                    }
                }
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });

    let frames = result.take();
    let [normal, medium, bold] = &frames[..] else {
        panic!("rendered {} of 3 windows", frames.len());
    };
    // ink = darkness summed over the frame; a heavier face puts down more of it
    let ink = |f: &ui::Frame| -> u64 {
        f.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| 255 - p[0] as u64)
            .sum()
    };
    let (n, m, b) = (ink(normal), ink(medium), ink(bold));
    assert!(n > 0, "the NORMAL line has ink");
    assert!(
        n < m && m < b,
        "each weight is heavier than the last: {n} / {m} / {b}"
    );
    println!("font_weights: ok ({n} / {m} / {b})");
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn main() {
    println!("font_weights: skipped (non-Windows unsupported)");
}
