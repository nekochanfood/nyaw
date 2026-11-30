//! The UI language decides which embedded family draws each script: English draws Latin with Manrope and
//! Japanese with BIZ UDGothic, Japanese draws both with BIZ UDGothic, and monospace stays on 0xProto. A
//! fallback that cannot find an embedded family silently draws with a system font, so glyphs are compared.
//! The GUI event loop must run on the main thread, so this runs in main without the test harness.

#[cfg(any(windows, target_os = "linux"))]
pub fn main() {
    use std::{cell::Cell, rc::Rc};

    use design::font::{self, JAPANESE_FAMILY, LATIN_FAMILY, MONO_FAMILY};
    use gpui::{AppContext, Empty, Font, TextRun, Window, px};
    use ui::open_panel_window;

    const LATIN: &str = "Settings 0123";
    const KANA: &str = "吾輩は猫である。設定";

    /// Glyph ids and positions of `text` shaped with `font`.
    fn shape(text: &'static str, font: Font, window: &Window) -> Vec<(u32, f32)> {
        let run = TextRun {
            len: text.len(),
            font,
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window
            .text_system()
            .shape_line(text.into(), px(24.0), &[run], None)
            .runs
            .iter()
            .flat_map(|r| &r.glyphs)
            .map(|g| (g.id.0, f32::from(g.position.x)))
            .collect()
    }

    /// `family` alone, without the language's fallback chain.
    fn only(family: &'static str) -> Font {
        Font {
            family: family.into(),
            fallbacks: None,
            ..font::font()
        }
    }

    let done = Rc::new(Cell::new(false));
    let out = done.clone();
    ui::application().run(move |cx| {
        ui::install(cx);
        font::install(cx);
        let window = open_panel_window(cx, (100, 100), |_, cx| cx.new(|_| Empty))
            .expect("cannot open panel window");
        for (japanese, latin_family) in [(false, LATIN_FAMILY), (true, JAPANESE_FAMILY)] {
            font::set_japanese(japanese, cx);
            cx.update_window(window.into(), |_, w, _| {
                for (name, text, drawn, family) in [
                    ("text, Latin", LATIN, font::font(), latin_family),
                    ("text, Japanese", KANA, font::font(), JAPANESE_FAMILY),
                    ("mono, Latin", LATIN, font::mono(), MONO_FAMILY),
                    ("mono, Japanese", KANA, font::mono(), JAPANESE_FAMILY),
                ] {
                    assert_eq!(
                        shape(text, drawn, w),
                        shape(text, only(family), w),
                        "japanese={japanese}: {name} is drawn with {family}"
                    );
                }
                assert_ne!(
                    shape(LATIN, only(LATIN_FAMILY), w),
                    shape(LATIN, only(JAPANESE_FAMILY), w),
                    "the comparison can tell the families apart"
                );
            })
            .unwrap();
        }
        out.set(true);
        // Linux drops a quit requested before the event loop runs, so quit from a task.
        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(50))
                .await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    assert!(done.get());
    println!("font_language: ok");
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn main() {
    println!("font_language: skipped (non-Windows unsupported)");
}
