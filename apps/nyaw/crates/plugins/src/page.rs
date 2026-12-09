//! プラグインのページ（[`PluginPage`]）。描くたびにプラグインの `render` を呼び、失敗したら理由を出す。

use design::components;
use design::{Theme, font, font_size, spacing};
use gpui::{
    App, BorrowAppContext, Context, InteractiveElement, IntoElement, ParentElement, Render, Styled,
    Window, div, px, rgba,
};
use kernel::PanelId;
use mlua::{Function, Value};
use std::rc::Rc;
use ui::PanelSpec;

use crate::{Plugins, tree};

pub struct PluginPage {
    key: Rc<str>,
}

/// パネル `from` の隣に、プラグイン `key` のページを開く。`title` はナビゲーションバーの題名。
pub fn page_spec(from: PanelId, key: String, title: String) -> PanelSpec {
    PanelSpec::spawn(from, move |panel, _, cx: &mut Context<PluginPage>| {
        let view = cx.weak_entity();
        let watched = key.clone();
        cx.update_global::<Plugins, _>(|p, _| p.views.push((watched, panel, view)));
        PluginPage { key: key.into() }
    })
    .titled_text(title)
}

#[derive(Clone)]
struct Invoke(Rc<str>);

impl tree::Handler for Invoke {
    fn call(&self, f: &Function, args: Value, _: &mut Window, cx: &mut App) {
        crate::call(&self.0, f, args, cx);
    }
}

impl Render for PluginPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let body = match crate::render(&self.key, cx) {
            Ok(node) => tree::element(node, &theme, &Invoke(self.key.clone())),
            Err(e) => error(&theme, i18n::t(cx, "plugins.error"), e),
        };
        components::card_panel(&theme)
            .p(px(spacing::XL))
            .flex()
            .flex_col()
            .child(body)
    }
}

/// 止まったプラグインの理由（ファイルの名前と行を含む）。ファイルを直すと読み直して消える。
fn error(theme: &Theme, title: gpui::SharedString, message: String) -> gpui::AnyElement {
    div()
        .debug_selector(|| "plugin-error".into())
        .flex()
        .flex_col()
        .gap(px(spacing::SM))
        .child(
            div()
                .text_size(px(font_size::LG))
                .text_color(rgba(theme.danger_text))
                .child(title),
        )
        .child(
            div()
                .font(font::mono())
                .text_size(px(font_size::SM))
                .text_color(rgba(theme.neutral_text))
                .child(message),
        )
        .into_any_element()
}
