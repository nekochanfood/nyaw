//! アナログ文字盤: 針で時刻を示す。デザインごとに題材とした時計（シンプルな時計・ドレスウォッチ・駅の時計）が異なる。
//! いずれも秒針と中心の軸はアクセントカラー。日付は 6 時側に小さく表示する。
//! AOD は時針と分針だけ（鉄道時計は時の目盛りも薄く残す）。通常の表示へ移るときの見せ方はデザインごとに異なる（ミニマルは目盛りが
//! 縁から伸びる、ドレスは数字が 12 時から順に浮かぶ、鉄道時計は秒針が 12 時から今の秒へ追いつく）。

use design::{font, font_size};
use gpui::{Div, prelude::*, rgba};

use super::{BASE, Face, fade};

/// 6 時側（中心と目盛りの間）の、控えめな色の日付。AOD では出さない（`shown` は見せる度合い 0〜1）。
fn date(f: &Face, shown: f32) -> Div {
    f.date()
        .opacity(shown)
        .absolute()
        .top(f.px(BASE * 0.66))
        .text_size(f.px(font_size::MD))
        .text_color(rgba(f.theme.neutral_text_low))
}

/// ミニマル: 12 本の短い目盛りと、先端の丸い針のみ。
pub fn minimal(f: &Face) -> Div {
    let t = f.theme;
    let (ink, low, accent) = (t.neutral_text, t.neutral_text_low, t.accent_solid);
    let [hour, minute, second] = f.hands();
    let (grow, extend) = (f.phase(0.0, 0.7), f.phase(0.4, 1.0));
    let hands = f.paint(move |pen| {
        if grow > 0.0 {
            for i in 0..12 {
                let (from, width) = if i % 3 == 0 { (0.76, 6.0) } else { (0.83, 4.0) };
                // 目盛りは縁の端から内側へ伸びる。
                let from = 0.9 - (0.9 - from) * grow;
                pen.rounded_spoke(i as f32 / 12.0, from, 0.9, width, low);
            }
        }
        pen.rounded_spoke(hour, 0.0, 0.48, 12.0, ink);
        pen.rounded_spoke(minute, 0.0, 0.72, 8.0, ink);
        // 秒針は反対側へ少し延長し、中心軸で固定する。通常の表示へ移るときは軸から両側へ伸びる。
        if extend > 0.0 {
            pen.rounded_spoke(second, -0.16 * extend, 0.8 * extend, 3.0, accent);
            pen.disc(0.0, 0.0, 8.0 * extend, accent);
        }
    });
    f.frame().child(date(f, f.phase(0.3, 1.0))).child(hands)
}

/// ドレス: セリフ体のローマ数字（12・3・6・9）と、細い目盛り・細い針。
pub fn dress(f: &Face) -> Div {
    let t = f.theme;
    let (ink, low, accent) = (t.neutral_text, t.neutral_text_low, t.accent_solid);
    let [hour, minute, second] = f.hands();
    // 数字は 12 時から時計回りに 1 つずつ、少し下から浮かび上がる。
    let numerals = [(0, "XII"), (3, "III"), (6, "VI"), (9, "IX")].map(|(at, numeral)| {
        let shown = f.phase(at as f32 * 0.05, at as f32 * 0.05 + 0.55);
        f.label(at as f32 / 12.0, 0.7, numeral)
            .mt(f.px(12.0 * (1.0 - shown)))
            .opacity(shown)
            .font(font::serif())
            .text_size(f.px(40.0))
    });
    let (low, accent) = (
        fade(low, f.phase(0.2, 0.8)),
        fade(accent, f.phase(0.6, 1.0)),
    );
    let hands = f.paint(move |pen| {
        for i in 0..60 {
            // 数字のある位置には目盛りを描画しない。
            if i % 15 != 0 {
                let (from, width) = if i % 5 == 0 { (0.82, 2.5) } else { (0.89, 1.5) };
                pen.spoke(i as f32 / 60.0, from, 0.92, width, low);
            }
        }
        pen.rounded_spoke(hour, 0.0, 0.46, 7.0, ink);
        pen.rounded_spoke(minute, 0.0, 0.74, 5.0, ink);
        pen.spoke(second, -0.18, 0.82, 2.0, accent);
        pen.disc(0.0, 0.0, 6.0, accent);
    });
    f.frame()
        .children(numerals)
        .child(date(f, f.phase(0.4, 1.0)).top(f.px(BASE * 0.6)))
        .child(hands)
}

/// 鉄道時計: 駅の時計のような太い目盛りと、直線の太い針。秒針の先端に円が付く。
pub fn railway(f: &Face) -> Div {
    let t = f.theme;
    let (ink, accent) = (t.neutral_text, t.accent_solid);
    let [hour, minute, second] = f.hands();
    // AOD でも時の目盛りは薄く残し、分の目盛りは通常の表示へ移るときに太る。秒針は 12 時から今の秒まで回って追いつく。
    let (index, thin, sweep) = (
        fade(ink, 0.35 + 0.65 * f.awake),
        f.phase(0.0, 0.6),
        f.phase(0.2, 1.0),
    );
    let hands = f.paint(move |pen| {
        for i in 0..60 {
            if i % 5 == 0 {
                pen.spoke(i as f32 / 60.0, 0.72, 0.94, 9.0, index);
            } else if thin > 0.0 {
                pen.spoke(i as f32 / 60.0, 0.87, 0.94, 3.0 * thin, ink);
            }
        }
        pen.spoke(hour, -0.12, 0.54, 16.0, ink);
        pen.spoke(minute, -0.12, 0.86, 11.0, ink);
        if sweep > 0.0 {
            let (second, accent) = (second * sweep, fade(accent, sweep * 3.0));
            pen.spoke(second, -0.2, 0.6, 4.0, accent);
            pen.disc(second, 0.6, 18.0, accent);
            pen.disc(0.0, 0.0, 7.0, accent);
        }
    });
    f.frame().child(date(f, f.phase(0.3, 1.0))).child(hands)
}
