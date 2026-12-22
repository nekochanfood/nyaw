//! アンティーク: 古い懐中時計のような、細いローマ数字と細い針の静かな文字盤。

use std::f32::consts::TAU;

use design::{dial::Pen, font};
use gpui::{Div, FontWeight, prelude::*};

use super::{BASE, Face, Text, fade};

/// 4 時は、時計の慣習に合わせて IV ではなく IIII と書く。
const NUMERALS: [&str; 12] = [
    "XII", "I", "II", "III", "IIII", "V", "VI", "VII", "VIII", "IX", "X", "XI",
];

/// 縁に分の線路（2 本の細い輪と、その間の目盛り）、内側にローマ数字、6 時側に小さな秒針を置く。
/// AOD は時針と分針だけ。通常の表示へ移るときは、何も動かさず、数字、線路、秒針の順に静かに浮かび上がる。
pub fn antique(f: &Face) -> Div {
    /// 分の線路の、内側と外側の輪の距離。
    const RAILS: (f32, f32) = (0.91, 0.955);
    /// 小さな秒の文字盤の、中心までの距離と、半径。
    const SMALL: (f32, f32) = (0.36, 0.2);

    let (main, accent) = (f.theme.neutral_text, f.theme.accent_solid);
    let [hour, minute, second] = f.hands();
    let (letters, rails, seconds) = (f.phase(0.0, 0.6), f.phase(0.2, 0.8), f.phase(0.4, 1.0));

    let numerals = NUMERALS.iter().enumerate().map(|(i, &numeral)| {
        let turn = i as f32 / 12.0;
        f.text(Text {
            font: font::serif(),
            turn,
            reach: 0.76,
            // 数字の足を中心に向ける。
            spin: turn,
            ..Text::new(
                numeral,
                35.0,
                FontWeight::NORMAL,
                fade(main, 0.85 * letters),
            )
        })
    });
    let track = f.paint(move |pen| {
        if rails > 0.0 {
            let color = fade(main, 0.6 * rails);
            pen.arc(0.0, 1.0, RAILS.0, 1.2, color);
            pen.arc(0.0, 1.0, RAILS.1, 1.2, color);
            for i in 0..60 {
                let width = if i % 5 == 0 { 4.0 } else { 1.2 };
                pen.spoke(i as f32 / 60.0, RAILS.0, RAILS.1, width, color);
            }
        }
        if seconds > 0.0 {
            let at = (0.0, SMALL.0);
            let color = fade(main, 0.45 * seconds);
            pen.shape(&ring(at, SMALL.1, 1.2 / (BASE / 2.0)), color);
            for i in 0..12 {
                let inner = if i % 3 == 0 { 0.76 } else { 0.88 };
                let mark = blade(at, i as f32 / 12.0, &[(inner, 0.02), (1.0, 0.02)], SMALL.1);
                pen.shape(&[mark], color);
            }
            let hand = blade(at, second, &[(0.0, 0.045), (0.86, 0.02)], SMALL.1);
            pen.shape(&[hand, circle(at, 0.014, false)], fade(accent, seconds));
        }
    });
    let hands = f.paint(move |pen| {
        hour_hand(pen, hour, main);
        minute_hand(pen, minute, main);
        pen.disc(0.0, 0.0, 6.0, main);
    });
    (f.frame().children(numerals)).child(track).child(hands)
}

type Point = (f32, f32);

/// 時針: 途中に丸い輪が付き、その先は先端まで細くなる。
fn hour_hand(pen: &mut Pen, turn: f32, color: u32) {
    const LENGTH: f32 = 0.55;
    /// 輪の中心までの距離、外側の半径、太さ。
    const EYE: (f32, f32, f32) = (0.31, 0.05, 0.018);
    let (at, radius, width) = EYE;
    let (sin, cos) = (turn * TAU).sin_cos();
    let mut contours = ring((at * sin, -at * cos), radius, width);
    // 軸と先は、輪の太さの中で終える（穴にはみ出さない）。
    let rim = radius - width / 2.0;
    contours.push(blade(
        (0.0, 0.0),
        turn,
        &[(0.0, 0.011), (at - rim, 0.008)],
        1.0,
    ));
    contours.push(blade(
        (0.0, 0.0),
        turn,
        &[(at + rim, 0.012), (LENGTH, 0.001)],
        1.0,
    ));
    pen.shape(&contours, color);
}

/// 分針: 途中が縦長のひし形にふくらんで中が抜け、その先は先端まで長く細くなる。
fn minute_hand(pen: &mut Pen, turn: f32, color: u32) {
    /// ひし形の中心までの距離と、縦横の半分。
    const DIAMOND: (f32, f32, f32) = (0.458, 0.083, 0.032);
    let (at, half, swell) = DIAMOND;
    let outline = [
        (0.0, 0.011),
        (at - half, 0.007),
        (at, swell),
        (at + half, 0.009),
        (0.88, 0.001),
    ];
    let (reach, inner) = (half * 0.62, swell * 0.56);
    let hole = [(at - reach, 0.0), (at, inner), (at + reach, 0.0)];
    let mut hole = blade((0.0, 0.0), turn, &hole, 1.0);
    hole.reverse();
    pen.shape(&[blade((0.0, 0.0), turn, &outline, 1.0), hole], color);
}

/// `origin` から方向 `turn` に伸びる、左右対称の細長い形。`along` は `origin` からの距離と、そこでの幅の半分の並びで、
/// どちらも `scale` 倍する。
fn blade(origin: Point, turn: f32, along: &[(f32, f32)], scale: f32) -> Vec<Point> {
    let (sin, cos) = (turn * TAU).sin_cos();
    let place = |(reach, side): (f32, f32)| {
        let (reach, side) = (reach * scale, side * scale);
        (
            origin.0 + reach * sin + side * cos,
            origin.1 - reach * cos + side * sin,
        )
    };
    let left = along.iter().map(|&(reach, half)| (reach, -half));
    let right = along.iter().rev().copied();
    left.chain(right).map(place).collect()
}

/// `center` を中心とする半径 `radius` の輪。太さ `width` は内側へ取る。
fn ring(center: Point, radius: f32, width: f32) -> Vec<Vec<Point>> {
    vec![
        circle(center, radius, false),
        circle(center, radius - width, true),
    ]
}

/// 円の輪郭。[`blade`] と同じ時計回りで、`hole` なら逆に回って穴になる。
fn circle((x, y): Point, radius: f32, hole: bool) -> Vec<Point> {
    let step = if hole { -TAU } else { TAU } / 64.0;
    (0..64)
        .map(|i| (i as f32 * step).sin_cos())
        .map(|(sin, cos)| (x + radius * cos, y + radius * sin))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 符号付き面積（右と下が正の座標では、時計回りが正）。
    fn area(contour: &[Point]) -> f32 {
        let next = contour.iter().cycle().skip(1);
        (contour.iter().zip(next))
            .map(|(a, b)| a.0 * b.1 - b.0 * a.1)
            .sum::<f32>()
            / 2.0
    }

    /// 針の部品は同じ向きに回り（重なりが抜けない）、輪の穴だけ逆に回る。
    #[test]
    fn only_the_hole_winds_backwards() {
        for turn in [0.0, 0.3, 0.8] {
            assert!(area(&blade((0.1, 0.2), turn, &[(0.0, 0.1), (1.0, 0.1)], 1.0)) > 0.0);
        }
        let ring = ring((0.3, 0.3), 0.2, 0.05);
        assert!(area(&ring[0]) > 0.0 && area(&ring[1]) < 0.0);
    }
}
