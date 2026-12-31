//! The embedded variable font draws each weight we use (NORMAL / MEDIUM / BOLD) heavier than the last, and follows its
//! other axes. A text system that ignores an axis silently draws the font's default, which is Thin. The same goes for the
//! Chinese font, which is a fallback behind Inter.
//! The GUI event loop must run on the main thread, so this runs in main without the test harness.

#[cfg(any(windows, target_os = "linux"))]
pub fn main() {
    use std::{cell::RefCell, rc::Rc, time::Duration};

    use gpui::{
        AppContext, Context, FontVariations, FontWeight, IntoElement, ParentElement, Render,
        Styled, Window, div, rgb,
    };
    use ui::{PanelRoot, capture, open_panel_window};

    const RES: (u32, u32) = (440, 60);
    const WEIGHTS: [FontWeight; 3] = [FontWeight::NORMAL, FontWeight::MEDIUM, FontWeight::BOLD];
    let lines = [
        (i18n::Lang::JA, "Weight 吾輩は猫である。設定を開く"),
        (i18n::Lang::ZH_HANS, "“完成”关闭练习窗口并结束教程…"),
    ];
    struct Line(gpui::Font, FontWeight, &'static str);
    impl Render for Line {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .bg(rgb(0xffffff))
                .text_color(rgb(0x000000))
                .text_size(gpui::px(24.0))
                .font(self.0.clone())
                .font_weight(self.1)
                .child(self.2)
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
        let mut windows = Vec::new();
        for (language, text) in lines {
            design::font::set_locale_fonts(language.font_families(), cx);
            for weight in WEIGHTS {
                let window = open_panel_window(cx, RES, |_, cx| {
                    let v = cx.new(|_| Line(design::font::font(), weight, text)).into();
                    cx.new(|_| PanelRoot::new(v))
                });
                windows.push(window.expect("cannot open panel window"));
            }
        }
        design::font::set_locale_fonts(&[], cx);
        windows[0]
            .update(cx, |_, w, cx| {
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

                // Latin text looks the same in every language, and Chinese keeps its full-width punctuation
                let latin = shape("Settings 60 FPS", &[], w).0;
                for language in [i18n::Lang::EN, i18n::Lang::ZH_HANS, i18n::Lang::ZH_HANT] {
                    design::font::set_locale_fonts(language.font_families(), cx);
                    let width = shape("Settings 60 FPS", &[], w).0;
                    assert!(
                        (width - latin).abs() < 0.1,
                        "{language:?}: {width} / {latin}"
                    );
                    if language != i18n::Lang::EN {
                        assert_eq!(shape("“…”", &[], w).0, 72.0, "{language:?}");
                    }
                }
                design::font::set_locale_fonts(&[], cx);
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
    assert_eq!(
        frames.len(),
        lines.len() * WEIGHTS.len(),
        "rendered windows"
    );
    // ink = darkness summed over the frame; a heavier face puts down more of it
    let ink = |f: &ui::Frame| -> u64 {
        f.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| 255 - p[0] as u64)
            .sum()
    };
    for ((language, _), frames) in lines.iter().zip(frames.chunks(WEIGHTS.len())) {
        let (n, m, b) = (ink(&frames[0]), ink(&frames[1]), ink(&frames[2]));
        assert!(n > 0, "the NORMAL line has ink");
        assert!(
            n < m && m < b,
            "{language:?}: each weight is heavier than the last: {n} / {m} / {b}"
        );
        println!("font_weights: ok ({language:?}: {n} / {m} / {b})");
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn main() {
    println!("font_weights: skipped (non-Windows unsupported)");
}
