//! 文字盤（円）の上に、線、円、円弧を描く道具（[`Pen`]）。方向は 12 時から時計回りの周の割合、中心からの距離は半径に対する
//! 割合（負は反対側）、太さと半径は文字盤の基準の寸法（実際の大きさへは `k` 倍する）。組み込みの文字盤（`wrist`）と、
//! プラグインの文字盤（`plugins` の図形）が使う。

use std::f32::consts::TAU;

use gpui::{
    Bounds, LineCap, PathBuilder, PathStyle, Pixels, Point, StrokeOptions, Window, point, px, rgba,
};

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

    /// 太さ `width` の線。`round` なら両端を丸める（端の円を重ねずに 1 本の線で描くので、半透明でも重なりが濃くならない）。
    fn line(&self, width: f32, round: bool) -> PathBuilder {
        let options = StrokeOptions::default().with_line_width(width * self.k);
        let cap = if round { LineCap::Round } else { LineCap::Butt };
        PathBuilder::default().with_style(PathStyle::Stroke(options.with_line_cap(cap)))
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
        let mut path = gpui::PathBuilder::fill();
        for i in 0..=32 {
            let a = i as f32 / 32.0 * TAU;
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
        // 1 周を 96 本の線で近似する（文字盤の大きさでは折れ目が見えない）。
        let steps = ((span * 96.0).ceil() as usize).max(1);
        // 1 周なら輪として閉じる（終わりを始まりに重ねて描くと、半透明のとき継ぎ目が濃くなる）。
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
}
