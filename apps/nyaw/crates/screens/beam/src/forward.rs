//! ドラッグの表示。GPUI のドラッグ中は空のコンテナで、GPUI がプレビューをマウス位置（= 中心）に重ねて描く。配信の
//! ドラッグを面の外へ運んでいる間（`ui::PanelControl::forwarding`）は、指先に選択部分の複製を出す。ゲームへ送るものを
//! 持っていれば、指先を囲む円のグラデーションに、アイコン、見出し、文字（項目なら絵）を縦に並べる。中心はカーソルのために空ける。

use std::sync::Arc;

use design::{Theme, font_size, icons, radius, spacing};
use gpui::{Context, FontWeight, RenderImage, Window, div, img, prelude::*, px, rgba};
use kernel::desktop::Icon;
use kernel::{DropTarget, Hand};

use crate::DRAG_PX;

/// 背景の円の画像の画素数。拡大して表示する（滑らかな濃淡なので、小さくてよい）。
const GLOW_PX: u32 = 128;
/// 円の中心の不透明度と、そこから薄れ始める位置（半径に対する割合）。文字は薄れる前の範囲に置く。
const GLOW_ALPHA: f32 = 0.92;
const GLOW_CORE: f32 = 0.68;
/// 選択部分の複製の不透明度。
const COPY_ALPHA: f32 = 0.8;
/// 中心の上下に空ける高さ（px）。
const GAP: f32 = 36.0;
const ICON_PX: f32 = 80.0;
/// 持っている文字を表示する幅（px）と、表示する文字数の上限。
const TEXT_WIDTH: f32 = 240.0;
const TEXT_CHARS: usize = 40;
/// 運んでいる項目の絵の高さの上限（px）。
const ITEM_HEIGHT: f32 = 56.0;

pub struct DragLayer {
    hand: Hand,
    /// 背景の円の画像と、その色。
    glow: Option<(u32, Arc<RenderImage>)>,
    /// 選択部分の絵と、その画像。
    copy: Option<(Arc<Icon>, Arc<RenderImage>)>,
}

impl DragLayer {
    pub fn new(hand: Hand) -> Self {
        Self {
            hand,
            glow: None,
            copy: None,
        }
    }

    fn copy(&mut self, icon: &Arc<Icon>) -> Option<Arc<RenderImage>> {
        if self
            .copy
            .as_ref()
            .is_none_or(|(i, _)| !Arc::ptr_eq(i, icon))
        {
            self.copy = ui::render_image(icon.width, icon.height, icon.rgba.to_vec())
                .map(|image| (icon.clone(), image));
        }
        self.copy.as_ref().map(|(_, image)| image.clone())
    }

    fn glow(&mut self, color: u32) -> Option<Arc<RenderImage>> {
        if self.glow.as_ref().is_none_or(|(c, _)| *c != color) {
            self.glow =
                ui::render_image(GLOW_PX, GLOW_PX, glow_pixels(color)).map(|image| (color, image));
        }
        self.glow.as_ref().map(|(_, image)| image.clone())
    }
}

/// `color`（0xRRGGBBAA。不透明度は使わない）の、中心から縁へ透明になる円（乗算していない RGBA）。
fn glow_pixels(color: u32) -> Vec<u8> {
    let [r, g, b, _] = color.to_be_bytes();
    let half = GLOW_PX as f32 / 2.0;
    (0..GLOW_PX * GLOW_PX)
        .flat_map(|i| {
            let x = (i % GLOW_PX) as f32 + 0.5 - half;
            let y = (i / GLOW_PX) as f32 + 0.5 - half;
            let t = ((x.hypot(y) / half - GLOW_CORE) / (1.0 - GLOW_CORE)).clamp(0.0, 1.0);
            let alpha = GLOW_ALPHA * (1.0 - t * t * (3.0 - 2.0 * t));
            [r, g, b, (alpha * 255.0).round() as u8]
        })
        .collect()
}

/// 持っている文字の見出し。改行と連続する空白は 1 つの空白にし、長ければ省略する。
fn snippet(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(TEXT_CHARS) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}

impl Render for DragLayer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(forwarding) = cx
            .try_global::<ui::PanelControl>()
            .and_then(|c| c.forwarding.get(&self.hand))
            .cloned()
        else {
            return div().size_full();
        };
        let theme = Theme::current(cx);
        if forwarding.target == DropTarget::Window {
            // 選択部分の複製だけを出す。絵は取得元と同じ縮尺（大きければパネルに収める）。絵が無ければ文字を出す。
            let copy = forwarding.image.as_ref().and_then(|icon| {
                let image = self.copy(icon)?;
                let (w, h) = (icon.width as f32, icon.height as f32);
                let fit = (DRAG_PX.0 as f32 / w).min(DRAG_PX.1 as f32 / h).min(1.0);
                Some(
                    img(image)
                        .w(px(w * fit))
                        .h(px(h * fit))
                        .opacity(COPY_ALPHA)
                        .into_any_element(),
                )
            });
            let copy = copy.or_else(|| {
                forwarding.text.as_ref().map(|text| {
                    // 幅の上限は内側に付ける。余白のある要素に付けると、省略されずに端で切れる。
                    div()
                        .px(px(spacing::MD))
                        .py(px(spacing::SM))
                        .rounded(px(radius::MD))
                        .bg(rgba(theme.tooltip))
                        .text_color(rgba(theme.on_tooltip))
                        .text_size(px(font_size::SM))
                        .opacity(COPY_ALPHA)
                        .child(
                            div()
                                .max_w(px(TEXT_WIDTH))
                                .line_clamp(2)
                                .child(snippet(text)),
                        )
                        .into_any_element()
                })
            });
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .font(design::font::font())
                .children(copy);
        }
        let (glyph, key, fill, on) = if forwarding.target == DropTarget::Cancel {
            (&icons::X, "forward.cancel", theme.tooltip, theme.on_tooltip)
        } else {
            (
                &icons::PAPER_PLANE_TILT,
                "forward.send",
                theme.accent_solid,
                theme.on_accent,
            )
        };
        let item = forwarding
            .image
            .as_ref()
            .filter(|_| forwarding.text.is_none())
            .and_then(|icon| {
                let image = self.copy(icon)?;
                let (w, h) = (icon.width as f32, icon.height as f32);
                let fit = (TEXT_WIDTH / w).min(ITEM_HEIGHT / h).min(1.0);
                Some(img(image).w(px(w * fit)).h(px(h * fit)))
            });
        let half = px(DRAG_PX.1 as f32 / 2.0);
        let above = div()
            .h(half)
            .flex()
            .flex_col()
            .items_center()
            .justify_end()
            .pb(px(GAP))
            .child(design::icon(glyph).size(px(ICON_PX)).color(rgba(on)));
        let below = div()
            .h(half)
            .flex()
            .flex_col()
            .items_center()
            .pt(px(GAP))
            .gap(px(spacing::SM))
            .child(
                div()
                    .text_size(px(font_size::LG))
                    .font_weight(FontWeight::BOLD)
                    .whitespace_nowrap()
                    .child(i18n::t(cx, key)),
            )
            // 文字が無ければ、運んでいる項目の絵。
            .child(match &forwarding.text {
                Some(text) => div()
                    .w(px(TEXT_WIDTH))
                    .text_size(px(font_size::SM))
                    .text_center()
                    .line_clamp(2)
                    .child(snippet(text))
                    .into_any_element(),
                None => div().children(item).into_any_element(),
            });
        div()
            .size_full()
            .relative()
            .font(design::font::font())
            .text_color(rgba(on))
            .children(
                self.glow(fill)
                    .map(|image| img(image).absolute().size_full()),
            )
            .child(div().absolute().size_full().child(above).child(below))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_glow_is_opaque_in_the_middle_and_clear_at_the_edge() {
        let pixels = glow_pixels(0x1020_30ff);
        let at = |x: u32, y: u32| &pixels[((y * GLOW_PX + x) * 4) as usize..][..4];
        assert_eq!(at(GLOW_PX / 2, GLOW_PX / 2), [0x10, 0x20, 0x30, 235]);
        assert_eq!(at(0, GLOW_PX / 2)[3], 0);
        assert_eq!(at(0, 0)[3], 0);
    }

    #[test]
    fn the_carried_text_is_shown_on_one_line_and_shortened() {
        assert_eq!(snippet(" a\n\n b\tc "), "a b c");
        let long = snippet(&"あ".repeat(TEXT_CHARS + 1));
        assert_eq!(long, format!("{}…", "あ".repeat(TEXT_CHARS)));
    }
}
