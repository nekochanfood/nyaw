//! 見た目の確認用: wrist の文字盤が AOD から通常の表示へ移る途中を、デザインごとに 5 段階（`awake` が 0・0.25・0.5・0.75・1）
//! 並べて実 GPU で描画し、`target/tmp/look-aod-<テーマ>.bmp` に書き出す。1 行にデザインを 2 つ並べ、それぞれ左端が AOD。
//! 組み込みのデザインの後ろは、例のプラグインの文字盤（大きな数字と、図形で描く針と輪）。その後ろは、時刻で変わるもの
//! （スカイの空の色と、ズームの数字の形）。一番下は、選ぶ画面と同じ並べ方で傾けたスカイ（空の色も一緒に傾くこと）。
//! AOD の地がどのテーマでも黒く、アクセントカラーが無いことを検査し、通常の表示の黒・白・アクセントカラーの面積の割合を出力する（配分の目安は
//! wrist の AGENT.md。動きと見た目は画像を目視確認する）。

use std::{cell::RefCell, rc::Rc, time::Duration};

use design::{Mode, Theme, components};
use gpui::{AppContext, Context, IntoElement, Render, Window, div, prelude::*, px, rgba};
use ui::{capture, open_panel_window};

const STAGES: [f32; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];
/// 文字盤の直径と間隔。
const D: f32 = 160.0;
const GAP: f32 = 8.0;
/// 1 行に並べるデザインの数、デザインの数（組み込みの 10 個と、例のプラグインの文字盤）、時刻を変えた文字盤も含めた行の数。
const ACROSS: usize = 2;
const FACES: usize = 12;
const ROWS: usize = 7;
const PX: (u32, u32) = (
    ((ACROSS * STAGES.len()) as f32 * (D + GAP) + GAP) as u32,
    ((ROWS + 2) as f32 * (D + GAP) + GAP) as u32,
);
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
        let mut faces: Vec<_> = choices
            .flat_map(|design| {
                STAGES.map(|awake| wrist::preview_at(design, D, awake, [10, 9, 36], cx))
            })
            .collect();
        assert_eq!(faces.len(), FACES * STAGES.len());
        use preferences::WristDesign::{Sky, Zoom};
        let skies = [0, 5, 6, 12, 17, 18, 19].map(|hour| (Sky, [hour, 20, 0]));
        let digits = [[20, 49, 0], [17, 38, 0], [6, 52, 0]].map(|time| (Zoom, time));
        for (design, time) in skies.into_iter().chain(digits) {
            faces.push(wrist::preview_at(design.into(), D, 1.0, time, cx));
        }
        let tilted = components::carousel(
            "look-aod-tilted",
            5,
            2,
            components::arc(D),
            |i, side, _, cx| {
                let time = [
                    [6, 20, 0],
                    [17, 20, 0],
                    [12, 20, 0],
                    [18, 20, 0],
                    [19, 20, 0],
                ][i];
                wrist::preview_at(Sky.into(), side, 1.0, time, cx).into_any_element()
            },
            |_, _, _| {},
        );
        div()
            .size_full()
            .bg(rgba(theme.background))
            .p(px(GAP))
            .flex()
            .flex_wrap()
            .content_start()
            .gap(px(GAP))
            .children(faces)
            .child(tilted)
    }
}

/// `column` 列 `row` 行の文字盤（円の中）で、黒・白・アクセントカラー（色味のある画素）が占める割合（%）。
fn shares(frame: &ui::Frame, column: usize, row: usize) -> [f32; 3] {
    // モニターの表示倍率の分だけ、画像は大きい。
    let k = frame.width as f32 / PX.0 as f32;
    let center = |i: usize| (GAP + i as f32 * (D + GAP) + D / 2.0) * k;
    let mut count = [0u32; 3];
    for (i, p) in frame.rgba.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (i % frame.width as usize, i / frame.width as usize);
        let (dx, dy) = (
            x as f32 + 0.5 - center(column),
            y as f32 + 0.5 - center(row),
        );
        if dx.hypot(dy) > D / 2.0 * k {
            continue;
        }
        let (low, high) = (p[..3].iter().min().unwrap(), p[..3].iter().max().unwrap());
        let kind = match () {
            _ if high - low > 0x40 => 2,
            _ if *high > 0x7f => 1,
            _ => 0,
        };
        count[kind] += 1;
    }
    count.map(|n| n as f32 * 100.0 / count.iter().sum::<u32>() as f32)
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
        let examples = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../plugins/examples");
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
                    last = frame.ok();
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
        // AOD の文字盤の、縁に近い地の色（目盛りや文字の無い 7 時半の方向）。
        for i in 0..FACES {
            let (column, row) = (i % ACROSS * STAGES.len(), i / ACROSS);
            let center = |i: usize| GAP + i as f32 * (D + GAP) + D / 2.0;
            let k = frame.width as f32 / PX.0 as f32;
            let (x, y) = ((center(column) - D * 0.3) * k, (center(row) + D * 0.3) * k);
            let at = (y as usize * frame.width as usize + x as usize) * 4;
            let ground = u32::from_be_bytes(frame.rgba[at..at + 4].try_into().unwrap());
            assert_eq!(
                ground,
                design::scale::BLACK,
                "{name} face {i}: the AOD is black"
            );
            let [.., accent] = shares(&frame, column, row);
            assert_eq!(accent, 0.0, "{name} face {i}: no accent color in the AOD");
            let [base, main, accent] = shares(&frame, column + STAGES.len() - 1, row);
            println!("look_aod: {name} face {i}: {base:.1} : {main:.1} : {accent:.1}");
        }
        println!("look_aod: {name} ok");
    }
}
