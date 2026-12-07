//! 最初の画面のイントロで、地の色が中央から広がる丸でブランドの色へ塗り替わる様子（ウェブサイトの `.brand-wipe`、
//! `apps/web/src/layout/brandWipe.ts`）。丸の外は通常のテーマのカードの色、内はブランド化されたテーマの地の色。
//! 丸（[`crate::bubbles`]）は、ブランドの色になった側にだけ見せる（サイトの `.brand-mask`）。

use std::f32::consts::{FRAC_PI_2, TAU};

use design::radius;
use gpui::{
    Bounds, IntoElement, ParentElement, PathBuilder, Pixels, RenderOnce, Styled, Window, canvas,
    div, fill, point, px, rgba, size,
};

/// 丸の外周を折れ線にする分割数。
const STEPS: usize = 96;
/// 外周の角 1 つを折れ線にする分割数。
const CORNER_STEPS: usize = 12;

/// 地の色の塗り替え 1 枚。丸の前に置くと地を塗り、丸の後に置くと、丸のうちブランドの色になっていない側を覆う。
#[derive(IntoElement)]
pub(crate) struct Wipe {
    /// 丸の外の色。
    pub from: u32,
    /// 丸の内の色。
    pub to: u32,
    /// 丸の大きさ（0 は何も塗り替わっていない、1 は四隅まで届いた）。
    pub progress: f32,
    /// `true` なら、丸の外だけを `from` で覆う（丸の後に置く）。`false` なら、地全体を塗る（丸の前に置く）。
    pub veil: bool,
}

impl RenderOnce for Wipe {
    fn render(self, _: &mut Window, _: &mut gpui::App) -> impl IntoElement {
        let Wipe {
            from,
            to,
            progress,
            veil,
        } = self;
        let layer = canvas(
            |_, _, _| (),
            move |bounds: Bounds<Pixels>, _, window, _| {
                if progress >= 1.0 {
                    return;
                }
                let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let radius = progress.max(0.0) * w.hypot(h) / 2.0;
                if veil {
                    paint_outside(bounds, radius, from, window);
                } else if radius > 0.0 {
                    let disc = Bounds::new(
                        bounds.center() - point(px(radius), px(radius)),
                        size(px(radius * 2.0), px(radius * 2.0)),
                    );
                    window.paint_quad(fill(disc, rgba(to)).corner_radii(px(radius)));
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full();
        // 親のパネルの角丸の切り抜きは、ナビゲーションの中では効かないので、パネルと同じ角丸で切り抜き直す
        let clip = div()
            .absolute()
            .inset_0()
            .rounded(px(radius::XL))
            .overflow_hidden()
            .clip_rounded();
        // 塗り替えを終えたら何も置かない（ブランド化されたテーマの地が見える）
        if progress >= 1.0 {
            clip
        } else if veil {
            clip.child(layer)
        } else {
            clip.bg(rgba(from)).child(layer)
        }
    }
}

/// `bounds` の角丸の長方形（半径 [`radius::XL`]。パネルと同じ）から、中央の半径 `radius` の丸を除いた部分を塗る。パスは
/// 角丸の切り抜きが効かないので、外周を角丸の折れ線で作る。外周を回ってから、橋を渡して丸の外周を逆向きに回り、橋を戻る
/// 1 本の輪郭にする（塗りつぶしの規則によらず穴になる）。丸は `bounds` に収める。
fn paint_outside(bounds: Bounds<Pixels>, radius: f32, color: u32, window: &mut Window) {
    let (x, y) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let r = radius::XL.min(w / 2.0).min(h / 2.0);
    // 外周（時計回り）。上の辺の左の端から始め、角ごとに四分円を折れ線で回る
    let mut outer = Vec::new();
    for (corner, (ox, oy)) in [
        (x + w - r, y + r),
        (x + w - r, y + h - r),
        (x + r, y + h - r),
        (x + r, y + r),
    ]
    .into_iter()
    .enumerate()
    {
        for i in 0..=CORNER_STEPS {
            let a = (corner as f32 - 1.0) * FRAC_PI_2 + FRAC_PI_2 * i as f32 / CORNER_STEPS as f32;
            outer.push(point(px(ox + r * a.cos()), px(oy + r * a.sin())));
        }
    }
    let on_circle = |a: f32| {
        point(
            px((cx + radius * a.cos()).clamp(x, x + w)),
            px((cy + radius * a.sin()).clamp(y, y + h)),
        )
    };
    // 橋は、外周の始点へ向かう向き（丸の外周のうち、始点にいちばん近い点）から渡す
    let start = outer[0];
    let toward = (f32::from(start.y) - cy).atan2(f32::from(start.x) - cx);
    let mut path = PathBuilder::fill();
    path.move_to(start);
    for &p in &outer[1..] {
        path.line_to(p);
    }
    path.line_to(start);
    path.line_to(on_circle(toward));
    for i in 1..=STEPS {
        path.line_to(on_circle(toward - TAU * i as f32 / STEPS as f32));
    }
    path.line_to(start);
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, rgba(color));
    }
}
