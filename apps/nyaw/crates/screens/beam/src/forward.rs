//! ドラッグの表示。GPUI のドラッグ中は空のコンテナで、GPUI がプレビューをマウス位置（= 中心）に重ねて描画する。ミラーリングの
//! ドラッグを面の外へ運んでいる間（`ui::Dragged`）は、指先に選択部分の複製を出す。ゲームへ送るものを
//! 持っていれば、パネルの中央に文字（項目なら画像）を白で出し、その後ろに黒いやわらかい影を敷く。文字は1行で、
//! 収まらなければ省略する。下に「離して転送」のラベルを添える。表示はキャプチャー元の面の外でだけ出し、出入りはフェードする
//! （フェードアウトの間は、`gestures::GameDrag` が表示の幅を保つ）。

use std::sync::Arc;
use std::time::Instant;

use design::animation::{Animation, Motion};
use design::{Theme, font_size, radius, spacing};
use gestures::{DropTarget, Forwarding};
use gpui::{
    BoxShadow, Context, Div, RenderImage, SharedString, Window, div, hsla, img, point, prelude::*,
    px, rgba,
};
use kernel::desktop::Icon;
use kernel::{Hand, PanelId};

use crate::DRAG_PX;

/// 影の上の文字の色。影はアクセントカラーを使わず、常に黒にする。
const ON_SHADOW: u32 = 0xffff_ffff;
/// 影の濃さと、ぼかしの大きさ・広がり（px）。
const SHADOW_ALPHA: f32 = 0.4;
const SHADOW_BLUR: f32 = 40.0;
const SHADOW_SPREAD: f32 = 8.0;
/// 選択部分の複製の不透明度。
const COPY_ALPHA: f32 = 0.8;
/// 内容の周りの余白（px）。
const PAD: f32 = 14.0;
/// 運んでいるものの大きさの上限（px）。影のぼかしがパネルに収まる範囲に合わせる。文字は1行、画像は縦横に収める。
const CONTENT_W: f32 = 264.0;
const IMAGE_H: f32 = 120.0;
/// 下のラベルの高さ（px）と、内容との間隔。内容を中央に保つため、上にも同じ高さを空ける。
const LABEL_H: f32 = 18.0;
const LABEL_GAP: f32 = 8.0;
/// 別のミラーリングへ運ぶ選択部分の複製の文字の幅（px）と、表示する文字数の上限。
const TEXT_WIDTH: f32 = 240.0;
const TEXT_CHARS: usize = 40;

pub struct DragLayer {
    hand: Hand,
    panel: PanelId,
    /// 選択部分の画像と、その `RenderImage`。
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
            copy: None,
            shown: None,
            vis: 0.0,
            vis_to: 0.0,
            vis_anim: None,
            last: None,
        }
    }

    /// 1フレーム進める。`wanted` は出したい内容（無ければ消す）。遷移の途中なら `true`（次のフレームも描画する）。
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
        // 大きさ0の画像では、縮尺が無限大や NaN になるため出さない。
        if icon.width == 0 || icon.height == 0 {
            return None;
        }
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
}

/// 持っている文字の見出し。改行と連続する空白は1つの空白にし、長ければ省略する。
fn snippet(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(TEXT_CHARS) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}

/// 黒い、広がらずにぼかすだけの影。
fn shadow(alpha: f32, blur: f32, spread: f32) -> BoxShadow {
    BoxShadow {
        color: hsla(0.0, 0.0, 0.0, alpha),
        offset: point(px(0.0), px(0.0)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    }
}

impl DragLayer {
    /// 別のミラーリングへ運ぶ間の表示。選択部分の複製だけを出す。画像はキャプチャー元と同じ縮尺（大きければパネルに収める）。画像が無ければ
    /// 文字を出す。
    fn window_copy(&mut self, forwarding: &Forwarding, vis: f32, theme: &Theme) -> Div {
        let copy = forwarding.image.as_ref().and_then(|icon| {
            let image = self.copy(icon)?;
            let (w, h) = (icon.width as f32, icon.height as f32);
            let fit = (DRAG_PX.0 as f32 / w).min(DRAG_PX.1 as f32 / h).min(1.0);
            Some(
                img(image)
                    .debug_selector(|| "forward-copy".into())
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
                    .debug_selector(|| "forward-copy".into())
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
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .font(design::font::font())
            .children(copy)
    }

    /// ゲームへ送る間の表示。文字（無ければ運んでいる項目の画像）を、影の上のコンテナの中央に出し、下にラベルを添える。
    fn game_card(&mut self, forwarding: &Forwarding, vis: f32, label: SharedString) -> Div {
        // 文字は1行で、収まらなければ省略する。画像は収まる大きさに合わせる（小さければ拡大する）。
        let content = match (&forwarding.text, &forwarding.image) {
            (Some(text), _) => Some(
                div()
                    .debug_selector(|| "forward-content".into())
                    .max_w(px(CONTENT_W))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(font_size::SM))
                    .child(snippet(text))
                    .into_any_element(),
            ),
            (None, Some(icon)) => self.copy(icon).map(|image| {
                let (w, h) = (icon.width as f32, icon.height as f32);
                let fit = (CONTENT_W / w).min(IMAGE_H / h);
                img(image)
                    .debug_selector(|| "forward-content".into())
                    .w(px(w * fit))
                    .h(px(h * fit))
                    .rounded(px(radius::SM))
                    .into_any_element()
            }),
            (None, None) => None,
        };
        // 影は内容（と余白とラベル）のコンテナに付ける。上にコンテナの下のラベルと同じ高さを空けて、内容を中央に保つ。
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .opacity(vis)
            .font(design::font::font())
            .text_color(rgba(ON_SHADOW))
            .child(div().h(px(LABEL_H + LABEL_GAP)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .p(px(PAD))
                    .rounded(px(radius::LG))
                    .shadow(vec![
                        shadow(SHADOW_ALPHA, SHADOW_BLUR, SHADOW_SPREAD),
                        shadow(SHADOW_ALPHA, SHADOW_BLUR / 2.0, 0.0),
                    ])
                    .children(content)
                    .child(
                        div()
                            .h(px(LABEL_H))
                            .mt(px(LABEL_GAP))
                            .text_size(px(font_size::SM))
                            .opacity(0.8)
                            .child(label),
                    ),
            )
    }
}

impl Render for DragLayer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 取得元の面の中（取り消す場所）では出さない。
        let wanted = ui::Dragged::by(self.hand, cx)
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
        if forwarding.target == DropTarget::Window {
            let theme = Theme::current(cx);
            self.window_copy(&forwarding, self.vis, &theme)
        } else {
            // 拡張が足りず送れない環境でも、表示は変えない。離した後に、ダイアログで案内する（`ui::game_drop`）。
            // ゲームを特定できなくても送るものとして扱うので（`gestures::GameDrag::set_blocked`）、この表示になる。
            let label = i18n::t(cx, "mirroring.forward.send");
            self.game_card(&forwarding, self.vis, label)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn a_zero_sized_image_is_not_copied() {
        let mut layer = DragLayer::new(Hand::Right, 0);
        let icon = Arc::new(Icon {
            width: 0,
            height: 0,
            rgba: Vec::new().into(),
        });
        assert!(layer.copy(&icon).is_none());
    }

    #[test]
    fn the_carried_text_is_shown_on_one_line_and_shortened() {
        assert_eq!(snippet(" a\n\n b\tc "), "a b c");
        let long = snippet(&"あ".repeat(TEXT_CHARS + 1));
        assert_eq!(long, format!("{}…", "あ".repeat(TEXT_CHARS)));
    }

    #[test]
    fn a_preview_at_the_character_limit_is_not_ellipsized() {
        let line = "猫".repeat(39) + "🐈";
        assert_eq!(snippet(&line), line);
        assert_eq!(snippet(&(line.clone() + "次")), line + "…");
    }

    #[test]
    fn a_window_preview_switches_to_the_game_preview_without_fading_again() {
        let mut layer = DragLayer::new(Hand::Right, 0);
        let now = Instant::now();
        let window = Forwarding {
            text: Some("selection".into()),
            image: None,
            target: DropTarget::Window,
        };
        let game = Forwarding {
            target: DropTarget::Game,
            ..window.clone()
        };

        assert!(!layer.step(now, Some(window), false));
        assert!(!layer.step(now, Some(game.clone()), true));
        assert_eq!(layer.shown, Some(game));
        assert_eq!(layer.vis, 1.0);
    }

    #[test]
    fn a_drag_that_reappears_during_fade_out_replaces_the_preview() {
        let mut layer = DragLayer::new(Hand::Right, 0);
        let now = Instant::now();
        let ms = std::time::Duration::from_millis;
        let game = Forwarding {
            text: Some("game".into()),
            image: None,
            target: DropTarget::Game,
        };
        let window = Forwarding {
            text: Some("window".into()),
            image: None,
            target: DropTarget::Window,
        };

        assert!(!layer.step(now, Some(game), false));
        assert_eq!(layer.vis, 1.0);
        assert!(layer.step(now, None, true));
        assert!(layer.step(now + ms(50), Some(window.clone()), true));
        assert_eq!(layer.shown.as_ref(), Some(&window));
        assert!(layer.vis > 0.0 && layer.vis < 1.0);
        assert!(!layer.step(now + ms(2000), Some(window.clone()), true));
        assert_eq!(layer.shown, Some(window));
        assert_eq!(layer.vis, 1.0);
    }

    #[test]
    fn without_animation_the_preview_hides_on_the_same_frame() {
        let mut layer = DragLayer::new(Hand::Right, 0);
        let now = Instant::now();
        let forwarding = Forwarding {
            text: Some("hello".into()),
            image: None,
            target: DropTarget::Game,
        };
        layer.step(now, Some(forwarding), false);

        assert!(!layer.step(now, None, false));
        assert_eq!(layer.vis, 0.0);
        assert!(layer.shown.is_none());
    }

    /// 運んでいるものを、全体が見えている状態で描くだけの画面。
    struct Shown(DragLayer, Forwarding);

    impl Render for Shown {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let theme = Theme::current(cx);
            match self.1.target {
                DropTarget::Window => self.0.window_copy(&self.1, 1.0, &theme),
                _ => self.0.game_card(&self.1, 1.0, "Send".into()),
            }
        }
    }

    /// `text` と `size` の画像を `target` へ運ぶ間の、内容の大きさ（px）。出さなければ `None`。
    fn drawn(
        target: DropTarget,
        text: Option<&str>,
        size: Option<(u32, u32)>,
        cx: &mut gpui::TestAppContext,
    ) -> Option<(f32, f32)> {
        let image = size.map(|(width, height)| {
            Arc::new(Icon {
                width,
                height,
                rgba: vec![255; (width * height * 4) as usize].into(),
            })
        });
        let forwarding = Forwarding {
            text: text.map(Into::into),
            image,
            target,
        };
        cx.update(ui::install);
        let (_, cx) = cx.add_window_view(|_, _| Shown(DragLayer::new(Hand::Right, 0), forwarding));
        cx.simulate_resize(gpui::size(px(DRAG_PX.0 as f32), px(DRAG_PX.1 as f32)));
        cx.run_until_parked();
        let name = match target {
            DropTarget::Window => "forward-copy",
            _ => "forward-content",
        };
        let bounds = cx.debug_bounds(name)?;
        let center = px(DRAG_PX.0 as f32 / 2.0);
        assert!((bounds.center().x - center).abs() < px(1.0), "{bounds:?}");
        Some((bounds.size.width.into(), bounds.size.height.into()))
    }

    /// 別のミラーリングへ運ぶ画像は、キャプチャー元と同じ大きさで出し、パネルに入らないときだけ縮める。画像があれば文字は出さない。
    #[gpui::test]
    fn a_window_copy_keeps_the_size_of_the_source(cx: &mut gpui::TestAppContext) {
        let to = DropTarget::Window;
        assert_eq!(drawn(to, None, Some((100, 50)), cx), Some((100.0, 50.0)));
        assert_eq!(
            drawn(to, Some("text"), Some((800, 200)), cx),
            Some((400.0, 100.0))
        );
        let (width, _) = drawn(to, Some(&"long text ".repeat(20)), None, cx).unwrap();
        assert!(width <= TEXT_WIDTH + 2.0 * spacing::MD, "{width}");
        // 出せない画像なら、文字で代える。
        assert!(drawn(to, Some("text"), Some((0, 0)), cx).is_some());
        assert_eq!(drawn(to, None, None, cx), None);
    }

    /// ゲームへ送る画像は、縦横の上限に収まる大きさへ合わせる（小さければ拡大する）。文字があれば文字を優先する。
    #[gpui::test]
    fn a_game_card_fits_the_picture_and_prefers_text(cx: &mut gpui::TestAppContext) {
        let to = DropTarget::Game;
        assert_eq!(drawn(to, None, Some((10, 10)), cx), Some((120.0, 120.0)));
        assert_eq!(drawn(to, None, Some((528, 100)), cx), Some((264.0, 50.0)));
        let (width, height) = drawn(to, Some("hi"), Some((10, 10)), cx).unwrap();
        assert!(width < 120.0 && height < 120.0, "{width} {height}");
        let (width, _) = drawn(to, Some(&"あ".repeat(100)), None, cx).unwrap();
        assert!(width <= CONTENT_W, "{width}");
        assert_eq!(drawn(to, None, None, cx), None);
    }
}
