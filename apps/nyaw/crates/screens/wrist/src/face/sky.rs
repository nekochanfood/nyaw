//! スカイ: 背景が、時刻に合わせた空の色のグラデーションになる。

use chrono::Timelike;
use gpui::{Div, FontWeight, prelude::*};

use super::{Face, Text, fade, lerp, mix};

/// 1 日の空の色。（時刻, 上端・中央・下端の色 0xRRGGBB, 星の明るさ）で、間は直線でつなぐ。白い文字が読めるよう、
/// 文字の載る上端から秒の下端までは明るくしすぎない。
const DAY: [(f32, [u32; 3], f32); 12] = [
    (0.0, [0x02040e, 0x080e28, 0x141d42], 1.0),
    (4.0, [0x03061a, 0x0c1434, 0x1f2a58], 1.0),
    (5.2, [0x101a42, 0x4a3c74, 0xc8705c], 0.35),
    (6.3, [0x2b4d8c, 0x9a6484, 0xe49d5b], 0.0),
    (8.0, [0x1c62b4, 0x3a86cc, 0x83a8bc], 0.0),
    (12.0, [0x0c4fae, 0x2478cc, 0x79b3d9], 0.0),
    (15.5, [0x1656a8, 0x3a7dc0, 0x98adb5], 0.0),
    (17.0, [0x274a90, 0x94627a, 0xf09e4b], 0.0),
    (18.0, [0x1c2560, 0x833f6c, 0xf26a44], 0.05),
    (19.0, [0x0b1238, 0x32265c, 0x8c4468], 0.5),
    (20.5, [0x04071c, 0x0e1638, 0x242c5c], 1.0),
    (24.0, [0x02040e, 0x080e28, 0x141d42], 1.0),
];

/// `hour` 時（小数）の空の色（0xRRGGBBAA）と、星の明るさ。
fn at(hour: f32) -> ([u32; 3], f32) {
    let next = (DAY.iter().position(|d| d.0 > hour)).unwrap_or(DAY.len() - 1);
    let (a, b) = (DAY[next - 1], DAY[next]);
    let t = (hour - a.0) / (b.0 - a.0);
    let colors = std::array::from_fn(|i| mix(a.1[i], b.1[i], t) << 8 | 0xff);
    (colors, lerp(a.2, b.2, t))
}

/// 日付（上）と秒（下）の、中心からの距離（半径に対する割合）と、文字の大きさ。
const SECONDS: (f32, f32) = (0.45, 22.0);

/// 日付と時刻を中央より少し上に重ね（時刻の幅は文字盤の幅の半分）、秒を日付と上下対称の位置に置く。夜は星が出る。
/// AOD は黒地の中央に時刻だけ。通常の表示へ移るときは、夜が明けるように空の色が下から上へ差し、時刻が上がって日付と秒が
/// 現れる。
pub fn sky(f: &Face) -> Div {
    const STARS: usize = 70;

    let main = f.theme.neutral_text;
    let (colors, stars) = at(f.now.hour() as f32 + f.now.minute() as f32 / 60.0);
    let dawn = [f.phase(0.4, 1.0), f.phase(0.2, 0.8), f.phase(0.0, 0.6)];
    let lit = std::array::from_fn(|i| mix(0, colors[i] >> 8, dawn[i]) << 8 | 0xff);
    let stars = stars * dawn[0];
    let ground = f.paint(move |pen| {
        if dawn[2] > 0.0 {
            pen.backdrop(lit);
        }
        if stars > 0.0 {
            for i in 0..STARS {
                // 偏りなく散らばる、決まった位置（黄金比と、それに似た比の端数）。下ほど空が明るいので、星は薄くする。
                let part = |ratio: f32| (i as f32 * ratio).fract();
                let (turn, reach) = (part(0.618_034), part(0.754_878).sqrt() * 0.96);
                let height = 0.5 + reach * (turn * std::f32::consts::TAU).cos() / 2.0;
                let bright = stars * lerp(0.35, 1.0, part(0.569_84)) * height.sqrt();
                pen.disc(
                    turn,
                    reach,
                    lerp(0.7, 1.9, part(0.324_718)),
                    fade(main, bright),
                );
            }
        }
    });
    let time = Text {
        reach: lerp(0.0, 0.2, f.phase(0.0, 0.8)),
        ..Text::new(f.clock("%-H:%M"), 74.0, FontWeight::BOLD, main)
    };
    let shown = f.phase(0.4, 1.0);
    let date = Text {
        reach: SECONDS.0,
        ..Text::new(
            f.date.clone(),
            SECONDS.1,
            FontWeight::MEDIUM,
            fade(main, shown),
        )
    };
    let seconds = Text {
        turn: 0.5,
        reach: SECONDS.0,
        ..Text::new(
            f.clock("%S"),
            SECONDS.1,
            FontWeight::MEDIUM,
            fade(main, shown),
        )
    };
    (f.frame().child(ground))
        .child(f.text(time))
        .child(f.text(date))
        .child(f.text(seconds))
}

#[cfg(test)]
mod tests {
    use super::super::BASE;
    use super::*;

    #[test]
    fn the_sky_follows_the_day_and_joins_at_midnight() {
        assert_eq!(at(0.0).0, DAY[0].1.map(|c| c << 8 | 0xff));
        assert_eq!(
            DAY[0].1,
            DAY[DAY.len() - 1].1,
            "日付が変わっても色が飛ばない"
        );
        assert_eq!((at(12.0).1, at(23.99).1), (0.0, 1.0), "星は夜だけ");
        assert!(DAY.windows(2).all(|d| d[0].0 < d[1].0));
    }

    /// 1 日のどの時刻でも、最も下にある秒の下端の空は、白い大きな文字が読める暗さ（コントラスト比 3 以上）。
    #[test]
    fn white_digits_stay_readable_all_day() {
        for minute in 0..24 * 60 {
            let ([_, middle, bottom], _) = at(minute as f32 / 60.0);
            let edge = SECONDS.0 + SECONDS.1 / BASE;
            let sky = mix(middle >> 8, bottom >> 8, edge);
            let linear = |shift: u32| {
                let c = (sky >> shift & 0xff) as f32 / 255.0;
                ((c + 0.055) / 1.055).powf(2.4)
            };
            let light = 0.2126 * linear(16) + 0.7152 * linear(8) + 0.0722 * linear(0);
            let contrast = 1.05 / (light + 0.05);
            assert!(contrast >= 3.0, "{minute}: {contrast}");
        }
    }
}
