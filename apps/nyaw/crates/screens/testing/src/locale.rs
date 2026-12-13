//! ローカライズを検証する画面（[`LocaleTest`]）。

use super::*;
use preferences::Preference;

/// ローカライズを検証する画面（`locale-test`）。
/// - `lang-en` / `lang-ja` で言語を切り替える（全パネルに反映され、設定ファイルの `i18n.language` に保存される。`Preference::Language`）。
///   ボタンの名前はその言語自体で表示する。現在の言語のボタンがハイライトされる。
/// - `locale-current` に現在の言語、`locale-missing` に翻訳の欠落（言語ごとにテーブルにないキー）を表示する。
/// - サンプル（`locale-samples`）: 長文の折り返し、プレースホルダー（`{count}`）、翻訳により長さの変わるボタン。
/// - `locale-table` に全キーを、言語ごとの文言と並べて表示する（現在の言語の列をハイライト）。欠落は赤字で `—`。
pub struct LocaleTest {
    pub table: ScrollHandle,
}

impl LocaleTest {
    pub fn new(_panel: PanelId) -> Self {
        Self {
            table: ScrollHandle::new(),
        }
    }
}

impl Render for LocaleTest {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let now = preferences::get(cx).language;
        let current = now;
        let switch = row().children(i18n::Lang::ALL.map(|l| {
            let id = format!("lang-{}", l.code());
            button(&theme, id, l.native_name(), l == current)
                .on_click(change(Preference::Language(l)))
        }));
        let missing: Vec<(i18n::Lang, Vec<&'static str>)> = i18n::Lang::ALL
            .into_iter()
            .map(|l| (l, i18n::missing(l)))
            .filter(|(_, keys)| !keys.is_empty())
            .collect();
        let missing = div()
            .debug_selector(|| "locale-missing".into())
            .flex()
            .flex_col()
            .gap(px(spacing::XS))
            .when(missing.is_empty(), |d| {
                d.text_color(rgba(theme.neutral_text_low))
                    .child(i18n::t(cx, "testing.locale.complete"))
            })
            .children(missing.into_iter().map(|(l, keys)| {
                div()
                    .text_color(rgba(theme.danger_text))
                    .child(i18n::tf(
                        cx,
                        "testing.locale.missing",
                        &[("language", &l.native_name()), ("count", &keys.len())],
                    ))
                    .child(div().text_size(px(font_size::SM)).child(keys.join(", ")))
            }));
        let samples = div()
            .debug_selector(|| "locale-samples".into())
            .flex()
            .flex_col()
            .gap(px(spacing::SM))
            .child(div().child(i18n::t(cx, "testing.locale.sample_long")))
            .child(div().child(i18n::tf(
                cx,
                "testing.locale.sample_count",
                &[("count", &3)],
            )))
            .child(row().child(button(
                &theme,
                "locale-sample-button",
                i18n::t(cx, "testing.locale.sample_button"),
                false,
            )));
        // 全キーの表: キーと、言語ごとの文言。
        let cell = |text: SharedString, strong: bool| {
            div()
                .flex_1()
                .min_w_0()
                .px(px(spacing::SM))
                .when(!strong, |d| d.text_color(rgba(theme.neutral_text_low)))
                .child(text)
        };
        let header = div()
            .flex()
            .py(px(spacing::XS))
            .font_weight(FontWeight::BOLD)
            .child(cell(i18n::t(cx, "testing.locale.key"), true))
            .children(i18n::Lang::ALL.map(|l| cell(l.native_name().into(), l == current)));
        let rows = i18n::keys().into_iter().map(|key| {
            div()
                .flex()
                .py(px(spacing::XS))
                .text_size(px(font_size::SM))
                .child(cell(key.into(), false))
                .children(i18n::Lang::ALL.map(|l| match i18n::get(l, key) {
                    Some(text) => cell(text.into(), l == current),
                    None => cell("—".into(), true).text_color(rgba(theme.danger_text)),
                }))
        });
        let table = div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .id("locale-table")
                    .debug_selector(|| "locale-table".into())
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.table)
                    .child(
                        components::elastic("pull-locale", &self.table)
                            .flex()
                            .flex_col()
                            .child(header)
                            .children(rows),
                    ),
            )
            .child(
                components::scrollbars(&theme, "locale-bars", &self.table).pulled_by("pull-locale"),
            );
        components::card_panel(&theme)
            .flex()
            .flex_col()
            .gap(px(spacing::MD))
            .p(px(spacing::XL))
            .text_color(rgba(theme.neutral_text))
            .child(switch)
            .child(
                div()
                    .debug_selector(|| "locale-current".into())
                    .child(i18n::tf(
                        cx,
                        "testing.locale.current",
                        &[("language", &current.native_name())],
                    )),
            )
            .child(missing)
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .child(i18n::t(cx, "testing.locale.samples")),
            )
            .child(samples)
            .child(table)
    }
}

#[cfg(test)]
mod tests;
