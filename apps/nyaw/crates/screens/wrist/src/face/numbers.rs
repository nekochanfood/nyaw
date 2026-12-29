//! ナンバー（既定）: 正立した数字と丸い針の、アナログの文字盤。

use chrono::Timelike;
use gpui::{Div, FontWeight, prelude::*};

use super::{Face, Text, fade, mix};

/// 正立した1〜12の数字と、数字に重ならない長さの時針と分針。秒針は分針より少し長く、数字の内側の縁まで伸びる。
/// 今の時の数字は、アクセントカラーの丸に載せる。
/// AOD は時針と分針、今の時の数字だけ。通常の表示へ移るときは、今の時の数字の後ろに丸が広がり、残りの数字がその両隣から
/// 反対側へ順に浮かび上がる。
pub fn numbers(f: &Face) -> Div {
    /// 数字の中心までの距離と、今の時の丸の半径。
    const TRACK: f32 = 0.83;
    const BADGE: f32 = 27.0;
    /// 時針と分針の長さ。分針の先は、丸の内側の縁のすぐ手前に来る。
    const HOUR: f32 = 0.41;
    const MINUTE: f32 = 0.63;

    let (main, accent) = (f.theme.neutral_text, f.theme.accent_solid);
    let [hour, minute, second] = f.hands();
    let now = f.now.hour() as usize % 12;
    let (badge, sweep) = (f.phase(0.0, 0.4), f.phase(0.5, 1.0));
    let numerals = (0..12).map(|i| {
        // 今の時から、近いほうの向きに数えて何個離れているか（0〜6）。
        let away = (i + 12 - now) % 12;
        let from = away.min(12 - away) as f32 * 0.1;
        let color = if i == now {
            mix(main >> 8, f.theme.on_accent >> 8, badge) << 8 | 0xff
        } else {
            fade(main, f.phase(from, from + 0.4))
        };
        let numeral = if i == 0 { 12 } else { i };
        f.text(Text {
            turn: i as f32 / 12.0,
            reach: TRACK,
            ..Text::new(numeral.to_string(), 34.0, FontWeight::MEDIUM, color)
        })
    });
    let disc = f.paint(move |pen| {
        if badge > 0.0 {
            pen.disc(now as f32 / 12.0, TRACK, BADGE * badge, accent);
        }
    });
    let hands = f.paint(move |pen| {
        for (turn, length) in [(hour, HOUR), (minute, MINUTE)] {
            pen.rounded_spoke(turn, 0.0, length, 16.0, main);
        }
        if sweep > 0.0 {
            let color = fade(accent, sweep);
            pen.rounded_spoke(second, -0.12, 0.74, 4.0, color);
            pen.disc(0.0, 0.0, 8.0, color);
        }
    });
    // 秒針と重なっても読めるよう、数字は針より手前に置く。
    (f.frame().child(hands)).child(disc).children(numerals)
}
