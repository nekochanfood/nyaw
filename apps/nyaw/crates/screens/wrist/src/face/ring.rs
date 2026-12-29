//! リング: 大きな時刻を、秒の分だけ埋まる円弧で囲んだ文字盤。

use gpui::{Div, FontWeight, prelude::*};

use super::{BASE, CAP_HEIGHT, Face, Text, fade, lerp};

/// 日付と時刻を上下に並べ、2つを合わせて上下の中央に置く。縁に沿った秒のリングは、12時から時計回りに、1分で1周埋まる。埋まった側が
/// アクセントカラー。
/// AOD は中央に時刻だけ。通常の表示へ移るときは、リングの埋まった側が12時から今の秒まで伸び、時刻が日付の分だけ下がる。リングの溝と
/// 日付は、その場で浮かび上がる。
pub fn ring(f: &Face) -> Div {
    /// リングの中心線までの距離と、太さ。
    const RING: f32 = 0.93;
    const WIDTH: f32 = 10.0;
    /// 時刻と日付の文字の大きさと、2つの中央どうしの間隔。
    const TIME: f32 = 104.0;
    const DATE: f32 = 26.0;
    const APART: f32 = 0.38;
    /// 日付の上端から時刻の下端までが上下の中央に来る、時刻の位置。
    const DOWN: f32 = (APART - CAP_HEIGHT * (TIME - DATE) / BASE) / 2.0;

    let (main, accent) = (f.theme.neutral_text, f.theme.accent_solid);
    let (shown, run) = (f.phase(0.0, 0.5), f.phase(0.0, 1.0));
    let time = Text::new(f.clock("%-H:%M"), TIME, FontWeight::BOLD, main);
    let face = (f.frame()).child(f.text(time.at(0.0, lerp(0.0, DOWN, run))));
    if shown == 0.0 {
        return face;
    }
    let color = fade(main, 0.7 * shown);
    let date = Text::new(f.date.clone(), DATE, FontWeight::MEDIUM, color).at(0.0, DOWN - APART);
    let [.., second] = f.hands();
    let ring = f.paint(move |pen| {
        pen.arc(0.0, 1.0, RING, WIDTH, fade(main, 0.2 * shown));
        // 0秒でも、端の丸みの分は点として残す。
        let filled = (second * run).max(0.001);
        pen.rounded_arc(0.0, filled, RING, WIDTH, fade(accent, shown));
    });
    face.child(f.text(date)).child(ring)
}
