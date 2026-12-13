//! 読み込んだプラグインの一覧（`--plugins=<dir>`）。ページを持つものは隣に開き、止まったものは理由を出す。

use super::*;

/// プラグインの欄。`panel` は開くページの隣にするパネル。
pub(crate) fn plugin_section(theme: &Theme, panel: PanelId, cx: &App) -> Div {
    let list = ::plugins::list(cx);
    let body = if list.is_empty() {
        div()
            .text_color(rgba(theme.neutral_text_low))
            .child(i18n::t(cx, "testing.plugins.none"))
    } else {
        div()
            .flex()
            .flex_col()
            .gap(px(spacing::SM))
            .children(list.into_iter().map(|p| plugin_row(theme, panel, p, cx)))
    };
    section(theme, i18n::t(cx, "testing.section.plugins")).child(body)
}

fn plugin_row(theme: &Theme, panel: PanelId, p: ::plugins::Summary, cx: &App) -> Div {
    let state = match (&p.page, &p.error) {
        (_, Some(error)) => div()
            .text_size(px(font_size::SM))
            .text_color(rgba(theme.danger_text))
            .child(error.clone())
            .into_any_element(),
        (Some(title), None) => {
            let (key, dir, title) = (p.key.clone(), p.dir.clone(), title.clone());
            button(
                theme,
                format!("plugin-open-{}", p.key),
                i18n::t(cx, "testing.plugins.open"),
                false,
            )
            .on_click(move |_, _, cx| {
                let spec =
                    ::plugins::page_spec(panel, key.clone(), dir.clone(), title.clone(), |_, _| {});
                cx.default_global::<PanelControl>().spawns.push(spec);
            })
            .into_any_element()
        }
        (None, None) => div().into_any_element(),
    };
    row()
        .justify_between()
        .child(div().font_weight(FontWeight::BOLD).child(p.name))
        .child(state)
}
