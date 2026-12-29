//! 文字盤（円）の上に、線・円・円弧を描画するユーティリティ（[`Pen`]）。方向は12時から時計回りの周の割合、中心からの距離は半径に対する
//! 割合（負は反対側）、太さと半径は文字盤の基準寸法（実際のサイズへは `k` 倍する）。組み込みの文字盤（`wrist`）と、
//! プラグインの文字盤（`plugins` の図形）が使う。

use std::{f32::consts::TAU, sync::OnceLock};

use gpui::{
    App, Bounds, FillOptions, FillRule, Font, FontWeight, LineCap, PathBuilder, PathStyle, Pixels,
    Point, Radians, SharedString, StrokeOptions, TextAlign, TextRun, Window, fill, point, px, rgba,
    size,
};
use ttf_parser::{GlyphId, OutlineBuilder};

use crate::font;

pub struct Pen<'a> {
    window: &'a mut Window,
    center: Point<Pixels>,
    radius: f32,
    k: f32,
}

impl<'a> Pen<'a> {
    /// `bounds` の中央を中心とし、幅の半分を半径とする文字盤。`k` は基準の寸法に対する縮尺。
    pub fn new(window: &'a mut Window, bounds: Bounds<Pixels>, k: f32) -> Self {
        Self {
            window,
            center: bounds.center(),
            radius: f32::from(bounds.size.width) / 2.0,
            k,
        }
    }

    /// 太さ `width` の線。`round` なら両端を丸める（端の円を重ねずに1本の線で描画するため、半透明でも重なりが濃くならない）。
    fn line(&self, width: f32, round: bool) -> PathBuilder {
        PathBuilder::default().with_style(PathStyle::Stroke(StrokeOptions {
            line_width: width * self.k,
            line_cap: if round { LineCap::Round } else { LineCap::Butt },
            ..StrokeOptions::default()
        }))
    }

    fn at(&self, turn: f32, reach: f32) -> Point<Pixels> {
        let (a, r) = (turn * TAU, self.radius * reach);
        point(
            self.center.x + px(r * a.sin()),
            self.center.y - px(r * a.cos()),
        )
    }

    /// 方向 `turn` の放射状の線（中心からの距離 `from`〜`to`）。両端は角のまま。目盛りや直線の針に使用する。
    pub fn spoke(&mut self, turn: f32, from: f32, to: f32, width: f32, color: u32) {
        self.stroke_spoke(turn, from, to, width, false, color);
    }

    /// 両端の丸い [`Self::spoke`]。
    pub fn rounded_spoke(&mut self, turn: f32, from: f32, to: f32, width: f32, color: u32) {
        self.stroke_spoke(turn, from, to, width, true, color);
    }

    fn stroke_spoke(&mut self, turn: f32, from: f32, to: f32, width: f32, round: bool, color: u32) {
        let mut path = self.line(width, round);
        path.move_to(self.at(turn, from));
        path.line_to(self.at(turn, to));
        if let Ok(path) = path.build() {
            self.window.paint_path(path, rgba(color));
        }
    }

    /// 方向 `turn`・距離 `reach` の点を中心とした円。
    pub fn disc(&mut self, turn: f32, reach: f32, radius: f32, color: u32) {
        let (c, r) = (self.at(turn, reach), px(radius * self.k));
        let mut path = PathBuilder::fill();
        // 大きな円は、折れ目が見えないよう細かく分ける。
        let steps = (radius * self.k).clamp(32.0, 128.0) as usize;
        for i in 0..=steps {
            let a = i as f32 / steps as f32 * TAU;
            let p = point(c.x + r * a.cos(), c.y + r * a.sin());
            if i == 0 {
                path.move_to(p)
            } else {
                path.line_to(p)
            }
        }
        if let Ok(path) = path.build() {
            self.window.paint_path(path, rgba(color));
        }
    }

    /// 文字盤の全体を、上端・中央・下端の色 `[top, middle, bottom]` の縦のグラデーションで塗る。
    pub fn backdrop(&mut self, [top, middle, bottom]: [u32; 3]) {
        // GPUI のグラデーションは2色までなので、中央から下端への円の上に、上端の色が中央へ向けて透ける円を重ねる。パスの
        // グラデーションは、傾けても色の向きが変わらず、端で切れると縮む（文字盤を選ぶ画面で崩れる）ので、四角形で塗る。
        let side = px(self.radius * 2.0);
        let area = Bounds::centered_at(self.center, size(side, side));
        for (from, to) in [
            ((middle, 0.5), (bottom, 1.0)),
            ((top, 0.0), (top & !0xff, 0.5)),
        ] {
            let stop = |(color, at)| gpui::linear_color_stop(rgba(color), at);
            let colors = gpui::linear_gradient(180.0, stop(from), stop(to));
            self.window
                .paint_quad(fill(area, colors).corner_radii(px(self.radius)));
        }
    }

    /// 輪郭 `contours`（中心を原点に、半径に対する割合で右と下が正の点の並び）の中を塗る。逆向きに回る輪郭は穴になり、
    /// 同じ向きの重なりは塗りつぶす。
    pub fn shape(&mut self, contours: &[Vec<(f32, f32)>], color: u32) {
        let rule = FillOptions {
            fill_rule: FillRule::NonZero,
        };
        let mut path = PathBuilder::default().with_style(PathStyle::Fill(rule));
        for contour in contours {
            for (i, &(x, y)) in contour.iter().enumerate() {
                let p = self.center + point(px(x * self.radius), px(y * self.radius));
                if i == 0 {
                    path.move_to(p)
                } else {
                    path.line_to(p)
                }
            }
            path.close();
        }
        if let Ok(path) = path.build() {
            self.window.paint_path(path, rgba(color));
        }
    }

    /// 太い数字 `n`（0〜9。フォントは、字幅と高さがほぼ等しい Rubik Mono One）を、中央の位置 `at` と高さ `height`（どちらも半径に
    /// 対する割合）で描く。文字としてではなくフォントの輪郭を図形として描くので、滑らかに拡大でき、大きさごとの文字画像も
    /// 溜まらない。どの数字も「0」と同じ高さの枠に置く。
    pub fn digit(&mut self, n: usize, at: (f32, f32), height: f32, color: u32) {
        let place = |&(x, y): &Spot| (at.0 + x * height, at.1 + y * height);
        let contours = digit(n).iter();
        let contours: Vec<_> = contours.map(|c| c.iter().map(place).collect()).collect();
        self.shape(&contours, color);
    }

    /// 中心から `reach` までの扇形を、方向 `from` から時計回りに `to` まで塗る。
    pub fn sector(&mut self, from: f32, to: f32, reach: f32, color: u32) {
        let steps = (((to - from) * 96.0).ceil() as usize).max(1);
        let rim = (0..=steps).map(|i| {
            let a = (from + (to - from) * i as f32 / steps as f32) * TAU;
            (reach * a.sin(), -reach * a.cos())
        });
        self.shape(&[std::iter::once((0.0, 0.0)).chain(rim).collect()], color);
    }

    /// ドット列 `rows`（1行1文字列。`#` が点）を、方向 `turn`・距離 `reach` の点を中央にして、一辺 `dot` の正方形で描画する。
    pub fn dots(&mut self, turn: f32, reach: f32, rows: &[&str], dot: f32, color: u32) {
        let dot = px(dot * self.k);
        let columns = rows.iter().map(|r| r.len()).max().unwrap_or(0);
        let corner = self.at(turn, reach)
            - point(
                dot * (columns as f32 / 2.0),
                dot * (rows.len() as f32 / 2.0),
            );
        for (y, row) in rows.iter().enumerate() {
            // 横に連続するドットは1つの四角形にまとめる（継ぎ目が出ない）。
            let mut x = 0;
            for run in row.split_inclusive(' ') {
                let lit = run.trim_end().len();
                if lit > 0 {
                    let at = corner + point(dot * x as f32, dot * y as f32);
                    let area = Bounds::new(at, size(dot * lit as f32, dot));
                    self.window.paint_quad(fill(area, rgba(color)));
                }
                x += run.len();
            }
        }
    }

    /// 中心から `reach` の円周のうち、方向 `from` から時計回りに `to` までの円弧（太さ `width`）。`to` が `from` 以下なら
    /// 描かない。進み具合のリングなどに使う。
    pub fn arc(&mut self, from: f32, to: f32, reach: f32, width: f32, color: u32) {
        self.stroke_arc(from, to, reach, width, false, color);
    }

    /// 両端の丸い [`Self::arc`]。
    pub fn rounded_arc(&mut self, from: f32, to: f32, reach: f32, width: f32, color: u32) {
        self.stroke_arc(from, to, reach, width, true, color);
    }

    fn stroke_arc(&mut self, from: f32, to: f32, reach: f32, width: f32, round: bool, color: u32) {
        let span = (to - from).min(1.0);
        if span <= 0.0 {
            return;
        }
        // 1周を96本の線分で近似する（文字盤サイズでは折れ目が見えない）。
        let steps = ((span * 96.0).ceil() as usize).max(1);
        // 1周ならリングとして閉じる（終端を始点に重ねて描画すると、半透明時に継ぎ目が濃くなる）。
        let ring = span >= 1.0;
        let mut path = self.line(width, round && !ring);
        let last = if ring { steps - 1 } else { steps };
        for i in 0..=last {
            let p = self.at(from + span * i as f32 / steps as f32, reach);
            if i == 0 {
                path.move_to(p)
            } else {
                path.line_to(p)
            }
        }
        if ring {
            path.close();
        }
        if let Ok(path) = path.build() {
            self.window.paint_path(path, rgba(color));
        }
    }
}

/// 0xRRGGBBAA の不透明度に `t`（0〜1）を掛けた色。[`Pen`] で描く線や円を薄くするのに使う。
pub fn fade(color: u32, t: f32) -> u32 {
    let alpha = ((color & 0xff) as f32 * t.clamp(0.0, 1.0)).round() as u32;
    color & !0xff | alpha
}

/// `0xRRGGBB` の2色を `t`（0〜1）で混ぜる。
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    [16, 8, 0].into_iter().fold(0, |color, shift| {
        let part = |c: u32| (c >> shift & 0xff) as f32;
        color << 8 | lerp(part(a), part(b), t).round() as u32
    })
}

/// `from` から `to` へ `t`（0〜1）だけ進んだ値。
pub fn lerp(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

/// フォントの大文字と数字の高さ（フォントサイズに対する割合）。
pub const CAP_HEIGHT: f32 = 0.73;

/// 文字盤に置く文字。[`Text::paint`] で描く。
pub struct Text {
    pub text: SharedString,
    pub font: Font,
    /// フォントサイズ（基準の寸法）。
    pub size: f32,
    pub color: u32,
    /// 文字の中央の、中心からの方向（周の割合）と距離（半径に対する割合。負は反対側）。
    pub turn: f32,
    pub reach: f32,
    /// 文字の中央を軸に時計回りに回す量（周の割合）。
    pub spin: f32,
    pub bend: Bend,
    /// 配置位置を、文字の中央ではなく左端に合わせる（曲げない文字だけ）。
    pub start: bool,
}

/// 文字を円周に沿って曲げるか。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Bend {
    None,
    /// 文字の頭を外側に向け、時計回りに並べる（文字盤の上側で正立する）。
    Over,
    /// 文字の頭を内側に向け、反時計回りに並べる（文字盤の下側で正立する）。
    Under,
}

impl Text {
    /// 文字の中央を、中心を原点とする位置（半径に対する割合で右と下が正）に置く。
    pub fn at(self, x: f32, y: f32) -> Self {
        let (turn, reach) = Self::polar(x, y);
        Self {
            turn,
            reach,
            ..self
        }
    }

    /// 中心を原点とする位置の、方向（周の割合）と距離。
    pub fn polar(x: f32, y: f32) -> (f32, f32) {
        (x.atan2(-y) / TAU, x.hypot(y))
    }

    /// 中心に正立させて置く文字。配置位置と向きは、呼び出し側がほかのフィールドで変える。
    pub fn new(text: impl Into<SharedString>, size: f32, weight: FontWeight, color: u32) -> Self {
        Self {
            text: text.into(),
            font: Font {
                weight,
                ..font::font()
            },
            size,
            color,
            turn: 0.0,
            reach: 0.0,
            spin: 0.0,
            bend: Bend::None,
            start: false,
        }
    }

    /// `bounds` の中央を中心とし、幅の半分を半径とする文字盤に描く。`k` は基準の寸法に対する縮尺（[`Pen::new`] と同じ）。
    pub fn paint(&self, bounds: Bounds<Pixels>, k: f32, window: &mut Window, cx: &mut App) {
        let size = px(self.size * k);
        let radius = f32::from(bounds.size.width) / 2.0;
        // 曲げて置くときは1文字ずつ、そうでなければ全体を1つのブロックとして置く。
        let pieces: Vec<String> = if self.bend == Bend::None {
            vec![self.text.to_string()]
        } else {
            self.text.chars().map(String::from).collect()
        };
        let lines = pieces.into_iter().map(|piece| {
            let run = TextRun {
                len: piece.len(),
                font: self.font.clone(),
                color: rgba(self.color).into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            (window.text_system()).shape_line(piece.into(), size, &[run], None)
        });
        let lines: Vec<_> = lines.collect();
        let total: f32 = lines.iter().map(|l| f32::from(l.width())).sum();
        let mut from = -total / 2.0;
        for line in lines {
            let width = f32::from(line.width());
            // ブロックの中央から、この文字の中央までの円周の割合。
            let along = (from + width / 2.0) / (radius * self.reach).max(1.0) / TAU;
            from += width;
            let (turn, spin) = match self.bend {
                Bend::None => (self.turn, self.spin),
                Bend::Over => (self.turn + along, self.turn + along),
                Bend::Under => (self.turn - along, self.turn - along + 0.5),
            };
            let (sin, cos) = (turn * TAU).sin_cos();
            let r = radius * self.reach;
            let mut center = bounds.center() + point(px(r * sin), px(-r * cos));
            if self.start {
                center.x += line.width() / 2.0;
            }
            // 大文字と数字の高さの中央を `center` に合わせる（行の中央は、フォントの上下の余白の分だけずれる）。
            let baseline = (size + line.ascent - line.descent) / 2.0;
            let origin = point(
                center.x - line.width() / 2.0,
                center.y + size * (CAP_HEIGHT / 2.0) - baseline,
            );
            window.with_rotation(center, Radians(spin * TAU), |window| {
                let _ = line.paint(origin, size, TextAlign::Left, None, window, cx);
            });
        }
    }
}

/// 中心を原点とする位置（半径に対する割合で、右と下が正）。
type Spot = (f32, f32);

/// Rubik Mono One の数字 `digit`（0〜9）の輪郭。「0」の高さを1とし、文字の左右の中央と「0」の上下の中央を原点にする
/// （右と下が正）。
fn digit(digit: usize) -> &'static [Vec<Spot>] {
    static DIGITS: OnceLock<[Vec<Vec<Spot>>; 10]> = OnceLock::new();
    &DIGITS.get_or_init(|| {
        let face =
            ttf_parser::Face::parse(font::RUBIK_MONO_DIGITS, 0).expect("embedded font is valid");
        let glyph = |c: char| face.glyph_index(c).unwrap_or(GlyphId(0));
        let zero = (face.glyph_bounding_box(glyph('0'))).expect("0 has an outline");
        let (height, bottom) = (f32::from(zero.height()), f32::from(zero.y_min));
        std::array::from_fn(|i| {
            let mut outline = Outline::default();
            let Some(b) = face.outline_glyph(glyph((b'0' + i as u8) as char), &mut outline) else {
                return Vec::new();
            };
            let middle = f32::from(b.x_min + b.x_max) / 2.0;
            let place = |(x, y): Spot| ((x - middle) / height, 0.5 - (y - bottom) / height);
            let contours = outline.contours.into_iter();
            contours
                .map(|c| c.into_iter().map(place).collect())
                .collect()
        })
    })[digit]
}

/// [`Pen::digit`] で数字 `n` を中央 `at`・高さ `height` に描いたときの、中心から最も遠い点までの距離（縁で切れないことの検査に使う）。
pub fn digit_reach(n: usize, at: (f32, f32), height: f32) -> f32 {
    let points = digit(n).iter().flatten();
    let far = points.map(|(x, y)| (at.0 + x * height).hypot(at.1 + y * height));
    far.fold(0.0, f32::max)
}

/// フォントの輪郭を、細かい点のリストにする。
#[derive(Default)]
struct Outline {
    contours: Vec<Vec<Spot>>,
}

impl Outline {
    /// 曲線1本あたりの点の数。
    const STEPS: usize = 16;

    fn curve(&mut self, at: impl Fn(Spot, f32) -> Spot) {
        let Some(contour) = self.contours.last_mut() else {
            return;
        };
        let Some(&from) = contour.last() else { return };
        contour.extend((1..=Self::STEPS).map(|i| at(from, i as f32 / Self::STEPS as f32)));
    }
}

fn between(a: Spot, b: Spot, t: f32) -> Spot {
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

    #[test]
    fn fade_scales_only_the_alpha() {
        assert_eq!(fade(0x112233ff, 0.0), 0x11223300);
        assert_eq!(fade(0x112233ff, 1.0), 0x112233ff);
        assert_eq!(fade(0x11223380, 0.5), 0x11223340);
        assert_eq!(fade(0x112233ff, 7.0), 0x112233ff, "1 を超えたら 1");
    }

    /// どの数字にも輪郭があり、「0」の高さの枠に収まる。
    #[test]
    fn digits_share_the_height_of_zero() {
        for n in 0..10 {
            let points = || digit(n).iter().flatten();
            let wide = points().map(|p| p.0.abs()).fold(0.0, f32::max);
            let tall = points().map(|p| p.1.abs()).fold(0.0, f32::max);
            assert!((0.2..0.6).contains(&wide), "{n}: {wide}");
            assert!((0.45..0.53).contains(&tall), "{n}: {tall}");
        }
    }
}
