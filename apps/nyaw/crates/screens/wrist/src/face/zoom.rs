//! ズーム: 文字盤の縁ぎりぎりまで大きくした、2x2 の太い数字（書体は、字幅と高さがほぼ等しい Rubik Mono One）。
//! 数字は文字としてではなく、書体の輪郭を図形として描く。滑らかに拡大でき、大きさごとの文字画像も溜まらない。

use design::font;
use gpui::{Div, prelude::*};
use ttf_parser::{GlyphId, OutlineBuilder};

use super::{Face, lerp, mix};

/// 上段が時、下段が分（アクセントカラー）。
/// AOD は小さく、分も白い。通常の表示へ移るときは、数字が縁に届くまで拡大し、分がアクセントカラーに染まる。
pub fn zoom(f: &Face) -> Div {
    let grow = f.phase(0.0, 1.0);
    let height = lerp(HEIGHT.0, HEIGHT.1, grow);
    let digits = outlines(&f.clock("%H%M"), height);
    let main = f.theme.neutral_text;
    let minute = mix(main >> 8, f.theme.accent_solid >> 8, grow) << 8 | 0xff;
    f.frame().child(f.paint(move |pen| {
        for (i, digit) in digits.iter().enumerate() {
            pen.shape(digit, if i < 2 { main } else { minute });
        }
    }))
}

type Point = (f32, f32);

/// 数字の高さ（半径に対する割合）。（AOD, 通常の表示）通常の表示は、どの時刻でも縁で切れない最大の大きさ。
const HEIGHT: (f32, f32) = (0.5, 0.7);
/// 隣り合う数字の隙間（数字の高さに対する割合）。
const GAP: f32 = 0.06;

/// 時と分の 4 つの数字 `text` を、中央に寄せて 2x2 に並べた輪郭。
fn outlines(text: &str, height: f32) -> Vec<Vec<Vec<Point>>> {
    let face = ttf_parser::Face::parse(font::RUBIK_MONO_DIGITS, 0).expect("embedded font is valid");
    let glyph = |c: char| face.glyph_index(c).unwrap_or(GlyphId(0));
    // どの数字も「0」と同じ大きさの枠に置く。
    let zero = face
        .glyph_bounding_box(glyph('0'))
        .expect("0 has an outline");
    let k = height / f32::from(zero.height());
    let (width, gap) = (f32::from(zero.width()) * k, height * GAP / 2.0);
    let place = |(i, c): (usize, char)| {
        let glyph = glyph(c);
        let mut outline = Outline::default();
        let Some(b) = face.outline_glyph(glyph, &mut outline) else {
            return Vec::new();
        };
        let middle = f32::from(b.x_min + b.x_max) / 2.0;
        let x = (gap + width / 2.0) * if i % 2 == 0 { -1.0 } else { 1.0 };
        let bottom = if i < 2 { -gap } else { gap + height };
        let to_dial = |(px, py): Point| {
            let y = bottom - (py - f32::from(zero.y_min)) * k;
            (x + (px - middle) * k, y)
        };
        let contours = outline.contours.into_iter();
        contours
            .map(|c| c.into_iter().map(to_dial).collect())
            .collect()
    };
    text.chars().enumerate().map(place).collect()
}

/// 書体の輪郭を、細かい点の並びにする。
#[derive(Default)]
struct Outline {
    contours: Vec<Vec<Point>>,
}

impl Outline {
    /// 曲線 1 本あたりの点の数。
    const STEPS: usize = 16;

    fn curve(&mut self, at: impl Fn(Point, f32) -> Point) {
        let Some(contour) = self.contours.last_mut() else {
            return;
        };
        let Some(&from) = contour.last() else { return };
        contour.extend((1..=Self::STEPS).map(|i| at(from, i as f32 / Self::STEPS as f32)));
    }
}

fn between(a: Point, b: Point, t: f32) -> Point {
    (lerp(a.0, b.0, t), lerp(a.1, b.1, t))
}

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.contours.push(vec![(x, y)]);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        if let Some(contour) = self.contours.last_mut() {
            contour.push((x, y));
        }
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.curve(|from, t| {
            let c = (x1, y1);
            between(between(from, c, t), between(c, (x, y), t), t)
        });
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.curve(|from, t| {
            let (c, d) = ((x1, y1), (x2, y2));
            let (a, b, e) = (between(from, c, t), between(c, d, t), between(d, (x, y), t));
            between(between(a, b, t), between(b, e, t), t)
        });
    }

    fn close(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 全数字の輪郭の、中心から最も遠い点までの距離。
    fn reach(height: f32) -> Vec<f32> {
        // 時刻に無い並びも含めて、すべての数字をすべての場所に置く。
        ('0'..='9')
            .flat_map(|c| outlines(&c.to_string().repeat(4), height))
            .map(|digit| {
                assert!(!digit.is_empty(), "every digit has an outline");
                let points = digit.iter().flatten();
                points.map(|(x, y)| x.hypot(*y)).fold(0.0, f32::max)
            })
            .collect()
    }

    #[test]
    fn digits_come_close_to_the_rim_without_being_cut() {
        assert!(reach(HEIGHT.0).iter().all(|r| *r < 0.75));
        let awake = reach(HEIGHT.1).into_iter().fold(0.0, f32::max);
        assert!((0.95..0.98).contains(&awake), "{awake}");
    }
}
