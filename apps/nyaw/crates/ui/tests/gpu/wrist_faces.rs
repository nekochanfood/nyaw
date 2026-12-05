//! ウェブサイト用の書き出し: wrist の文字盤を、デザイン・時刻・パーソナルカラーを変えて [`COUNT`] 枚描き、テーマと言語ごとに
//! `apps/web/public/wrist/<テーマ>-<言語>/<番号>.png` へ書き出す（機能ページの特徴のカルーセルが水玉のように並べる）。
//! デザインはすべてを同じ回数ずつ、時刻と色は決まった種から作る乱数で選ぶ（書き出すたびに同じ絵になる）。
//! `cargo test -p ui --test gpu -- --ignored wrist_faces` で実行する。

use std::path::Path;
use std::time::Duration;

use design::{Accent, Mode};
use gpui::{AppContext, Context, IntoElement, Render, Window, div, prelude::*};
use preferences::{Language, WristDesign, WristFace};

/// 書き出す枚数（デザインの数の倍数にする）。
const COUNT: usize = 18;
/// 文字盤の直径（px）。サイトでは 1 つを 128px 前後で見せるので、2 倍の画素で足りる大きさにする。
const D: u32 = 256;
const LOOKS: [(&str, Mode, Language); 4] = [
    ("dark-en", Mode::Dark, Language::EN),
    ("dark-ja", Mode::Dark, Language::JA),
    ("light-ja", Mode::Light, Language::JA),
    ("light-en", Mode::Light, Language::EN),
];

/// 描く文字盤（グローバル）。窓はこれを読んで描く。
#[derive(Clone, Copy)]
struct Shown(WristDesign, (u32, u32, u32));

impl gpui::Global for Shown {}

struct Dial;

impl Render for Dial {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Shown(design, time) = *cx.global::<Shown>();
        div()
            .size_full()
            .child(wrist::preview_at(design, D as f32, time, cx))
    }
}

/// 決まった種から作る乱数（xorshift）。
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % u64::from(n)) as u32
    }
}

/// 書き出す文字盤: デザイン、時刻、パーソナルカラー。デザインは全種類を同じ回数ずつ、順番を混ぜる。
fn dials() -> Vec<(WristDesign, (u32, u32, u32), Accent)> {
    let mut rng = Rng(0x6e79_6177);
    let designs: Vec<WristDesign> = WristFace::ALL
        .iter()
        .flat_map(|f| f.designs().iter().copied())
        .collect();
    let mut order: Vec<WristDesign> = designs.iter().copied().cycle().take(COUNT).collect();
    for i in (1..order.len()).rev() {
        order.swap(i, rng.below(i as u32 + 1) as usize);
    }
    order
        .into_iter()
        .map(|design| {
            let time = (rng.below(24), rng.below(60), rng.below(60));
            let accent = Accent::PRESETS[rng.below(Accent::PRESETS.len() as u32) as usize].1;
            (design, time, accent)
        })
        .collect()
}

pub fn main() {
    if !crate::common::should_run("wrist_faces") {
        return;
    }
    let dials = dials();
    ui::application().run(move |cx| {
        ui::install(cx);
        design::font::install(cx);
        design::corner::install();
        cx.set_global(Shown(dials[0].0, dials[0].1));
        let window = ui::open_panel_window(cx, (D, D), |_, cx| cx.new(|_| Dial))
            .expect("cannot open panel window");
        cx.spawn(async move |cx| {
            for (look, mode, language) in LOOKS {
                let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../../web/public/wrist")
                    .join(look);
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).unwrap();
                for (i, &(design, time, accent)) in dials.iter().enumerate() {
                    cx.update(|cx| {
                        cx.set_global(mode);
                        cx.set_global(accent);
                        cx.set_global(Shown(design, time));
                        i18n::set_current(cx, language);
                        cx.refresh_windows();
                    });
                    // 読み戻しは 1 フレーム遅れのため、間隔を空けて複数回描画し、最後の画像を使用する。
                    let mut last = None;
                    for _ in 0..4 {
                        cx.background_executor()
                            .timer(Duration::from_millis(80))
                            .await;
                        let frame = cx
                            .update_window(window.into(), |_, window, cx| ui::capture(window, cx))
                            .expect("window is closed");
                        last = frame.ok().filter(|f| f.width == D);
                    }
                    let frame = last.expect("captured");
                    write_png(&frame, &dir.join(format!("{i}.png")));
                }
                println!("wrist_faces: {look} written ({COUNT})");
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}

fn write_png(frame: &ui::Frame, path: &Path) {
    let out = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    let mut png = png::Encoder::new(out, frame.width, frame.height);
    png.set_color(png::ColorType::Rgba);
    png.set_compression(png::Compression::High);
    png.write_header()
        .unwrap()
        .write_image_data(&frame.rgba)
        .unwrap();
}
