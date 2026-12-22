//! 見た目の確認用: wrist の文字盤が AOD から通常の表示へ移る途中を、デザインごとに 5 段階（`awake` が 0・0.25・0.5・0.75・1）
//! 並べて実 GPU で描画し、`target/tmp/look-aod-<テーマ>.bmp` に書き出す（1 行が 1 デザイン、左が AOD）。最後の 2 行は、例の
//! プラグインの文字盤（大きな数字と、図形で描く針と輪）。
//! AOD の地がどのテーマでも黒く、通常の表示ではテーマのカードの色になることを検査する（動きの見た目は画像を目視確認する）。

use std::{cell::RefCell, rc::Rc, time::Duration};

use design::{Mode, Theme};
use gpui::{AppContext, Context, IntoElement, Render, Window, div, prelude::*, px, rgba};
use ui::{capture, open_panel_window};

const STAGES: [f32; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];
/// 文字盤の直径と間隔。
const D: f32 = 120.0;
const GAP: f32 = 8.0;
const PX: (u32, u32) = (
    (STAGES.len() as f32 * (D + GAP) + GAP) as u32,
    (ROWS as f32 * (D + GAP) + GAP) as u32,
);
/// 組み込みの 9 つのデザインと、例のプラグインの文字盤。
const ROWS: usize = 11;
const PLUGIN_FACES: [&str; 2] = [
    "net.chanfoo.nyaw.example.big-clock/big",
    "net.chanfoo.nyaw.example.analog/hands",
];

struct Stages;

impl Render for Stages {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let designs = preferences::WristFace::ALL.iter().flat_map(|f| f.designs());
        let plugins = PLUGIN_FACES.map(|f| preferences::WristChoice::plugin(f).unwrap());
        let choices = designs.map(|&d| d.into()).chain(plugins);
        let rows = choices.map(|design| {
            let stages = STAGES.map(|awake| wrist::preview_at(design, D, awake, cx));
            div().flex().gap(px(GAP)).children(stages)
        });
        div()
            .size_full()
            .bg(rgba(theme.background))
            .p(px(GAP))
            .flex()
            .flex_col()
            .gap(px(GAP))
            .children(rows.collect::<Vec<_>>())
    }
}

pub fn main() {
    if !crate::common::should_run("look_aod") {
        return;
    }
    let shots = Rc::new(RefCell::new(Vec::new()));
    let out = shots.clone();
    ui::application().run(move |cx| {
        design::font::install(cx);
        design::corner::install();
        let examples = concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugins/examples");
        for name in ["big-clock", "analog"] {
            let dir = std::path::Path::new(examples).join(name);
            plugins::load_now(&dir, plugins::Source::Dev, cx);
        }
        for face in PLUGIN_FACES {
            assert!(
                plugins::faces(cx).iter().any(|f| f.name == face),
                "{face} is loaded"
            );
        }
        let window = open_panel_window(cx, PX, |_, cx| cx.new(|_| Stages))
            .expect("cannot open panel window");
        cx.spawn(async move |cx| {
            for mode in [Mode::Dark, Mode::Light] {
                cx.update(|cx| cx.set_global(design::Scheme::of(mode)));
                // 読み戻しは 1 フレーム遅れのため、間隔を空けて複数回描画し、最後の画像を使用する。
                let mut last = None;
                for _ in 0..6 {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    let frame = cx
                        .update_window(window.into(), |_, window, cx| capture(window, cx))
                        .expect("window is closed");
                    last = frame.ok().filter(|f| f.width == PX.0);
                }
                out.borrow_mut().push((mode, last.expect("captured")));
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });

    let shots = shots.take();
    assert_eq!(shots.len(), 2);
    for (mode, frame) in shots {
        let name = format!("{mode:?}").to_lowercase();
        crate::look::save(&frame, &format!("target/tmp/look-aod-{name}.bmp"));
        // 各行の左端（AOD）と右端（通常）の文字盤の、縁に近い地の色（目盛りや文字の無い 7 時半の方向）。
        let pixel = |column: usize, row: usize| {
            let center = |i: usize| GAP + i as f32 * (D + GAP) + D / 2.0;
            let (x, y) = (center(column) - D * 0.3, center(row) + D * 0.3);
            let at = (y as usize * frame.width as usize + x as usize) * 4;
            u32::from_be_bytes(frame.rgba[at..at + 4].try_into().unwrap()) | 0xff
        };
        let card = Theme::of(mode).card | 0xff;
        for row in 0..ROWS {
            assert_eq!(
                pixel(0, row),
                design::scale::BLACK | 0xff,
                "{name} row {row}: AOD is black"
            );
            assert_eq!(
                pixel(4, row),
                card,
                "{name} row {row}: awake uses the card color"
            );
        }
        println!("look_aod: {name} ok");
    }
}
