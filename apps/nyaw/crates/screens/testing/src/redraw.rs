//! 再描画テストの画面（[`RedrawTest`]）。

use super::*;

/// 再描画テスト（Android の開発者向けオプションの「表示面の更新を表示」に相当）を切り替える画面（`redraw-test`）。
/// - `redraw-elements`: GPUI がビューを組み直して描いた範囲（キャッシュをそのまま使ったビューを除く）を、描くたびに点滅させる。
/// - `redraw-textures`: VR へ送るテクスチャが変わったパネル全体を点滅させる。
///
/// 塗りはフレームループが送出する絵に重ねる（[`PanelControl::flash_elements`]・[`PanelControl::flash_textures`]）。
/// どのパネルにも効き、この画面を閉じても続く。
pub struct RedrawTest {}

impl RedrawTest {
    pub fn new(_panel: PanelId) -> Self {
        Self {}
    }
}

impl Render for RedrawTest {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let (elements, textures) = cx
            .try_global::<PanelControl>()
            .map_or((false, false), |c| (c.flash_elements, c.flash_textures));
        components::card_panel(&theme)
            .flex()
            .flex_col()
            .gap(px(spacing::SM))
            .p(px(spacing::XL))
            .text_color(rgba(theme.neutral_text))
            .child(
                components::switch_item(
                    &theme,
                    "redraw-elements",
                    &design::icons::SQUARES_FOUR,
                    i18n::t(cx, "testing.redraw.elements"),
                    elements,
                )
                .on_click(|_, _, cx| {
                    let c = cx.default_global::<PanelControl>();
                    c.flash_elements = !c.flash_elements;
                }),
            )
            .child(
                components::switch_item(
                    &theme,
                    "redraw-textures",
                    &design::icons::IMAGE,
                    i18n::t(cx, "testing.redraw.textures"),
                    textures,
                )
                .on_click(|_, _, cx| {
                    let c = cx.default_global::<PanelControl>();
                    c.flash_textures = !c.flash_textures;
                }),
            )
            .child(
                div()
                    .pt(px(spacing::SM))
                    .text_color(rgba(theme.neutral_text_low))
                    .child(i18n::t(cx, "testing.redraw.hint")),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::*;

    /// 各行は、フレームループが読む切り替え（`PanelControl`）を押すたびに反転する。
    #[gpui::test]
    fn switches_toggle_the_flash(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| RedrawTest::new(0));
        cx.run_until_parked();
        let flags = |cx: &mut gpui::VisualTestContext| {
            cx.update(|_, cx| {
                let c = cx.default_global::<PanelControl>();
                (c.flash_elements, c.flash_textures)
            })
        };
        let click = |cx: &mut gpui::VisualTestContext, id: &'static str| {
            let at = cx.debug_bounds(id).unwrap().center();
            cx.simulate_click(at, Modifiers::none());
        };
        assert_eq!(flags(cx), (false, false));
        click(cx, "redraw-elements");
        assert_eq!(flags(cx), (true, false));
        click(cx, "redraw-textures");
        assert_eq!(flags(cx), (true, true));
        click(cx, "redraw-elements");
        assert_eq!(flags(cx), (false, true));
    }
}
