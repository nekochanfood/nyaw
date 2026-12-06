//! ドラッグの表示。GPUI のドラッグ中は空のコンテナで、GPUI がプレビューをマウス位置（= 中心）に重ねて描く。配信の
//! ドラッグを面の外へ運んでいる間（`ui::PanelControl::forwarding`）は、指先に選択部分の複製を出す。ゲームへ送るものを
//! 持っていれば、パネルの中央に文字（項目なら絵）を白で出し、その後ろに、中身の大きさに合わせた黒い放射状の
//! やわらかい影を敷く。中身はパネルに収まる大きさに合わせる。表示は取得元の面の外でだけ出し、出入りはフェードする（フェードアウトの間は、カーネルが表示の幅を保つ）。

use std::sync::Arc;
use std::time::Instant;

use design::animation::{Animation, Motion};
use design::{Theme, font_size, radius, spacing};
use gpui::{Context, ObjectFit, RenderImage, Window, div, img, prelude::*, px, relative, rgba};
use kernel::desktop::Icon;
use kernel::{DropTarget, Forwarding, Hand, PanelId};

use crate::DRAG_PX;

/// 背景の円の画像の画素数。拡大して表示する（滑らかな濃淡なので、小さくてよい）。
const GLOW_PX: u32 = 128;
/// 円の中心の不透明度と、そこから薄れ始める位置（半径に対する割合）。文字は薄れる前の範囲に置く。
const GLOW_ALPHA: f32 = 0.6;
const GLOW_CORE: f32 = 0.68;
/// 円の色（アクセントカラーは使わず、常に黒）と、その上の文字の色。
const GLOW_COLOR: u32 = 0x0000_00ff;
const ON_GLOW: u32 = 0xffff_ffff;
/// 選択部分の複製の不透明度。
const COPY_ALPHA: f32 = 0.8;
/// 影の円（楕円）を、中身の四隅が濃い部分の縁に載る大きさにするための、中身に対する倍率。
const SHADOW_SCALE: f32 = std::f32::consts::SQRT_2 / GLOW_CORE;
/// 中身の周りの余白（px）。影が中身の端で切れないように、影はこの余白も含めて広げる。
const PAD: f32 = 16.0;
/// 運んでいるものの大きさの上限（px）。影がパネルに収まる範囲に合わせる。
const FIT: f32 = DRAG_PX.0 as f32 / SHADOW_SCALE - 2.0 * PAD;
/// 持っている文字を表示する幅（px）と、表示する文字数の上限。選択部分の複製の文字は、円の外なので広く取る。
const TEXT_WIDTH: f32 = 240.0;
const TEXT_CHARS: usize = 40;

pub struct DragLayer {
    hand: Hand,
    panel: PanelId,
    /// 背景の円の画像。
    glow: Option<Arc<RenderImage>>,
    /// 選択部分の絵と、その画像。
    copy: Option<(Arc<Icon>, Arc<RenderImage>)>,
    /// 表示している内容。フェードアウトが終わるまで残す。
    shown: Option<Forwarding>,
    /// 表示の濃さ（0〜1）と、遷移先、遷移。
    vis: f32,
    vis_to: f32,
    vis_anim: Option<Animation>,
    last: Option<Instant>,
}

impl DragLayer {
    pub fn new(hand: Hand, panel: PanelId) -> Self {
        Self {
            hand,
            panel,
            glow: None,
            copy: None,
            shown: None,
            vis: 0.0,
            vis_to: 0.0,
            vis_anim: None,
            last: None,
        }
    }

    /// 1 フレーム進める。`wanted` は出したい内容（無ければ消す）。遷移の途中なら `true`（次のフレームも描く）。
    fn step(&mut self, now: Instant, wanted: Option<Forwarding>, animated: bool) -> bool {
        let dt = self
            .last
            .map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f32());
        self.last = Some(now);
        if let Some(a) = &mut self.vis_anim {
            self.vis = a.advance(dt);
            if a.is_done() {
                self.vis_anim = None;
            }
        }
        let (to, motion) = match wanted {
            Some(forwarding) => {
                self.shown = Some(forwarding);
                (1.0, Motion::Enter)
            }
            None => (0.0, Motion::Exit),
        };
        if self.vis_to != to {
            self.vis_to = to;
            if animated {
                self.vis_anim = Some(Animation::new(self.vis, to, motion));
            } else {
                (self.vis, self.vis_anim) = (to, None);
            }
        }
        if to == 0.0 && self.vis == 0.0 {
            self.shown = None;
        }
        self.vis_anim.is_some()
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

    fn glow(&mut self) -> Option<Arc<RenderImage>> {
        if self.glow.is_none() {
            self.glow = ui::render_image(GLOW_PX, GLOW_PX, glow_pixels(GLOW_COLOR));
        }
        self.glow.clone()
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
        // 取得元の面の中（取り消す場所）では出さない。
        let wanted = cx
            .try_global::<ui::PanelControl>()
            .and_then(|c| c.forwarding.get(&self.hand))
            .filter(|f| f.target != DropTarget::Cancel)
            .cloned();
        let animated = design::drive::animated(cx);
        let busy = self.step(Instant::now(), wanted, animated);
        cx.default_global::<ui::PanelControl>()
            .panels
            .entry(self.panel)
            .or_default()
            .live = busy;
        let Some(forwarding) = self.shown.clone() else {
            return div().size_full();
        };
        let vis = self.vis;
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
                        .opacity(COPY_ALPHA * vis)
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
                        .opacity(COPY_ALPHA * vis)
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
        // 文字が無ければ、運んでいる項目の絵。円に収まる大きさに合わせる（小さければ拡大する）。
        let content = match (&forwarding.text, &forwarding.image) {
            (Some(text), _) => Some(
                div()
                    .max_w(px(FIT))
                    .text_size(px(font_size::SM))
                    .text_center()
                    .line_clamp(3)
                    .child(snippet(text))
                    .into_any_element(),
            ),
            (None, Some(icon)) => self.copy(icon).map(|image| {
                let (w, h) = (icon.width as f32, icon.height as f32);
                let fit = (FIT / w).min(FIT / h);
                img(image).w(px(w * fit)).h(px(h * fit)).into_any_element()
            }),
            (None, None) => None,
        };
        // 影は中身（と余白）を拡大した楕円で、中身の後ろに敷く。
        let grow = (SHADOW_SCALE - 1.0) / 2.0;
        let shadow = self.glow().map(|image| {
            img(image)
                .object_fit(ObjectFit::Fill)
                .absolute()
                .left(relative(-grow))
                .top(relative(-grow))
                .w(relative(SHADOW_SCALE))
                .h(relative(SHADOW_SCALE))
        });
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .opacity(vis)
            .font(design::font::font())
            .text_color(rgba(ON_GLOW))
            .child(
                div()
                    .relative()
                    .p(px(PAD))
                    .children(shadow)
                    .child(div().relative().children(content)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_glow_is_opaque_in_the_middle_and_clear_at_the_edge() {
        let pixels = glow_pixels(0x1020_30ff);
        let at = |x: u32, y: u32| &pixels[((y * GLOW_PX + x) * 4) as usize..][..4];
        assert_eq!(at(GLOW_PX / 2, GLOW_PX / 2), [0x10, 0x20, 0x30, 153]);
        assert_eq!(at(0, GLOW_PX / 2)[3], 0);
        assert_eq!(at(0, 0)[3], 0);
    }

    #[test]
    fn the_display_fades_in_and_keeps_its_content_until_it_has_faded_out() {
        let sending = Forwarding {
            text: Some("hi".into()),
            image: None,
            target: DropTarget::Game,
        };
        let mut layer = DragLayer::new(Hand::Right, 0);
        let t0 = Instant::now();
        let ms = std::time::Duration::from_millis;
        assert!(layer.step(t0, Some(sending.clone()), true));
        assert_eq!(layer.vis, 0.0);
        assert!(layer.step(t0 + ms(100), Some(sending.clone()), true));
        assert!(layer.vis > 0.0 && layer.vis < 1.0);
        assert!(!layer.step(t0 + ms(2000), Some(sending.clone()), true));
        assert_eq!(layer.vis, 1.0);
        // 消す指示の後も、薄れ終わるまで内容を残す。
        assert!(layer.step(t0 + ms(2000), None, true));
        assert!(layer.shown.is_some());
        assert!(!layer.step(t0 + ms(4000), None, true));
        assert!(layer.shown.is_none());
    }

    #[test]
    fn the_carried_text_is_shown_on_one_line_and_shortened() {
        assert_eq!(snippet(" a\n\n b\tc "), "a b c");
        let long = snippet(&"あ".repeat(TEXT_CHARS + 1));
        assert_eq!(long, format!("{}…", "あ".repeat(TEXT_CHARS)));
    }
}
