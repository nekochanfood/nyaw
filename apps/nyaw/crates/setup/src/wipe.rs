//! 最初の画面のイントロで、地の色が中央から広がる丸でブランドの色へ塗り替わる様子（ウェブサイトの `.brand-wipe`、
//! `apps/web/src/layout/brandWipe.ts`）。丸の外は通常のテーマのカードの色、内はブランド化されたテーマの地の色。
//! 丸（[`crate::bubbles`]）は、ブランドの色になった側にだけ見せる（サイトの `.brand-mask`）。

use std::f32::consts::TAU;

use gpui::{
    Bounds, ContentMask, IntoElement, PathBuilder, Pixels, RenderOnce, Styled, Window, canvas,
    fill, point, px, rgba, size,
};

/// 丸の外周を折れ線にする分割数。
const STEPS: usize = 96;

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
        canvas(
            |_, _, _| (),
            move |bounds: Bounds<Pixels>, _, window, _| {
                if progress >= 1.0 {
                    return;
                }
                let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let radius = progress.max(0.0) * w.hypot(h) / 2.0;
                window.with_content_mask(
                    Some(ContentMask {
                        bounds,
                        ..Default::default()
                    }),
                    |window| {
                        if veil {
                            paint_outside(bounds, radius, from, window);
                        } else {
                            window.paint_quad(fill(bounds, rgba(from)));
                            if radius > 0.0 {
                                let centre = bounds.center();
                                let disc = Bounds::new(
                                    centre - point(px(radius), px(radius)),
                                    size(px(radius * 2.0), px(radius * 2.0)),
                                );
                                window.paint_quad(fill(disc, rgba(to)).corner_radii(px(radius)));
                            }
                        }
                    },
                );
            },
        )
        .absolute()
        .inset_0()
        .size_full()
    }
}

/// `bounds` から、中央の半径 `radius` の丸を除いた部分を塗る。外周を回ってから、左上の隅から丸へ橋を渡して丸の外周を
/// 逆向きに回り、橋を戻る 1 本の輪郭にする（塗りつぶしの規則によらず穴になる）。丸は `bounds` に収める。
fn paint_outside(bounds: Bounds<Pixels>, radius: f32, color: u32, window: &mut Window) {
    let (x, y) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let on_circle = |a: f32| {
        point(
            px((cx + radius * a.cos()).clamp(x, x + w)),
            px((cy + radius * a.sin()).clamp(y, y + h)),
        )
    };
    // 橋は、左上の隅へ向かう向き（丸の外周のうち、隅にいちばん近い点）から渡す
    let corner = (y - cy).atan2(x - cx);
    let mut path = PathBuilder::fill();
    path.move_to(point(px(x), px(y)));
    path.line_to(point(px(x + w), px(y)));
    path.line_to(point(px(x + w), px(y + h)));
    path.line_to(point(px(x), px(y + h)));
    path.line_to(point(px(x), px(y)));
    path.line_to(on_circle(corner));
    for i in 1..=STEPS {
        path.line_to(on_circle(corner - TAU * i as f32 / STEPS as f32));
    }
    path.line_to(point(px(x), px(y)));
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, rgba(color));
    }
}
