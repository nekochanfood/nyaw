//! 可変フォントの検証画面（[`VariableFontTest`]）。

use super::*;
use gpui::FontVariations;

/// 可変フォントの検証画面（`variable-font-test`）。本文フォントの3つの軸と文字の大きさをスライダー
/// （`variable-font-<軸のタグ>`・`variable-font-size`）で変えると、サンプル（`variable-font-preview`）に反映する。
/// `variable-font-normal`・`-display`・`-micro` で、配布元が名前を付けたオプティカルサイズに合わせる。
/// 下には、画面と同じ設定のウェイトの一覧（`variable-font-<ウェイト>`）を並べる。
pub struct VariableFontTest {
    pub weight: f32,
    pub optical_size: f32,
    pub punctuation: f32,
    pub size: f32,
}

/// スライダーで変える値。範囲はフォントの `fvar` に合わせる。
struct Control {
    id: &'static str,
    name: &'static str,
    min: f32,
    max: f32,
    value: fn(&mut VariableFontTest) -> &mut f32,
}

const CONTROLS: [Control; 4] = [
    Control {
        id: "variable-font-wght",
        name: "wght",
        min: 100.0,
        max: 800.0,
        value: |t| &mut t.weight,
    },
    Control {
        id: "variable-font-opsz",
        name: "opsz",
        min: 8.0,
        max: 32.0,
        value: |t| &mut t.optical_size,
    },
    Control {
        id: "variable-font-pnwd",
        name: "PNWD",
        min: 50.0,
        max: 100.0,
        value: |t| &mut t.punctuation,
    },
    Control {
        id: "variable-font-size",
        name: "px",
        min: 12.0,
        max: 64.0,
        value: |t| &mut t.size,
    },
];

/// 配布元が名前を付けたオプティカルサイズ。
const PRESETS: [(&str, &str, f32); 3] = [
    ("variable-font-normal", "Normal", 14.0),
    ("variable-font-display", "Display", 32.0),
    ("variable-font-micro", "Micro", 8.0),
];

impl VariableFontTest {
    pub fn spec(from: PanelId) -> PanelSpec {
        PanelSpec::spawn(from, |_, _, _| Self::new())
            .sized(TESTING_SIZE, TESTING_PX)
            .titled("testing.open.variable_font")
    }

    /// 画面の本文と同じ設定から始める。
    pub fn new() -> Self {
        Self {
            weight: FontWeight::NORMAL.0,
            optical_size: 14.0,
            punctuation: 83.0,
            size: 36.0,
        }
    }
}

/// 本文フォントで `text` を表示する。太字化と文字サイズの全体設定は反映しない。
fn sample(id: String, weight: f32, size: f32, text: impl Into<SharedString>) -> Div {
    div()
        .debug_selector(move || id)
        .text_exact()
        .font_family(design::font::FAMILY)
        .font_weight(FontWeight(weight))
        .text_size(px(size))
        .child(text.into())
}

impl Default for VariableFontTest {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for VariableFontTest {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let view = cx.entity().downgrade();
        let sliders = CONTROLS.map(|c| {
            let view = view.clone();
            let value = *(c.value)(self);
            row()
                .child(div().w(px(64.0)).child(c.name))
                .child(
                    components::slider(
                        &theme,
                        c.id,
                        (value - c.min) / (c.max - c.min),
                        move |v, _, cx| {
                            let _ = view.update(cx, |this, cx| {
                                // テキストシステムは軸の値の組ごとにフォントを保持し続けるため、整数に丸めて数を抑える
                                *(c.value)(this) = (c.min + v * (c.max - c.min)).round();
                                cx.notify();
                            });
                        },
                    )
                    .length(480.0),
                )
                .child(
                    div()
                        .debug_selector(move || format!("{}-value", c.id))
                        .child(format!("{value:.0}")),
                )
        });
        let presets = PRESETS.map(|(id, name, optical_size)| {
            let view = view.clone();
            themed_button(&theme, id, name, self.optical_size == optical_size).on_click(
                move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.optical_size = optical_size;
                        cx.notify();
                    });
                },
            )
        });
        // 一覧はスライダーに連動させず、画面と同じ設定で表示する。軸の値が変わるとウェイトの数だけフォントを再生成することになり、
        // 1つあたり約7ms かかるため
        let weights = (1..=8).map(|n| {
            let weight = n as f32 * 100.0;
            sample(
                format!("variable-font-{weight}"),
                weight,
                font_size::LG,
                format!("{weight} Weight 吾輩は猫である。名前は、まだ無い。0123456789"),
            )
        });
        components::card_panel(&theme)
            .flex()
            .flex_col()
            .gap(px(spacing::LG))
            .p(px(spacing::XL))
            .children(sliders)
            .child(row().children(presets))
            .child(
                sample(
                    "variable-font-preview".into(),
                    self.weight,
                    self.size,
                    "Hamburgefonstiv 0123 「吾輩は、猫である。」（名前は、まだ無い。）",
                )
                .font_variations(FontVariations::new(&[
                    ("opsz", self.optical_size),
                    ("PNWD", self.punctuation),
                ])),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(spacing::XS))
                    .children(weights),
            )
    }
}

#[cfg(test)]
mod tests;
