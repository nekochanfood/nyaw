//! プラグインのページ（[`PluginPage`]）。描くたびにプラグインの `render` を呼び、失敗したら理由を出す。

use design::components;
use design::{Theme, font, font_size, spacing};
use gpui::{
    App, BorrowAppContext, Context, InteractiveElement, IntoElement, ParentElement, Render, Styled,
    Window, div, prelude::FluentBuilder, px, rgba,
};
use kernel::PanelId;
use mlua::{Function, Value};
use std::path::PathBuf;
use std::rc::Rc;
use ui::PanelSpec;

use crate::{Plugins, tree};

pub struct PluginPage {
    key: Rc<str>,
    panel: PanelId,
    /// 開いたときのプラグインのフォルダー（同じ ID を後から別のフォルダーが使っても、このページには出さない）。
    dir: PathBuf,
}

/// パネル `from` の隣に、フォルダー `dir` のプラグイン `key` のページを開く（[`crate::Summary`] の値）。
/// `title` はナビゲーションバーの題名。開くまでに同じ ID を別のフォルダーが使っても、そのプラグインは出さない。
/// 開いたら、そのパネルを `opened` に渡す。
pub fn page_spec(
    from: PanelId,
    key: String,
    dir: PathBuf,
    title: String,
    opened: impl FnOnce(PanelId, &mut App) + 'static,
) -> PanelSpec {
    PanelSpec::spawn(from, move |panel, _, cx: &mut Context<PluginPage>| {
        opened(panel, cx);
        let view = cx.weak_entity();
        let watched = key.clone();
        cx.update_global::<Plugins, _>(|p, _| p.views.push((watched, panel, view)));
        PluginPage {
            key: key.into(),
            panel,
            dir,
        }
    })
    .titled_text(title)
}

/// ハンドラの呼び先（プラグインと、描画木を作った読み込みの番号、ページのパネル）。
#[derive(Clone)]
struct Invoke(Rc<str>, u64, PanelId);

impl tree::Handler for Invoke {
    fn call(&self, f: &Function, args: Value, _: &mut Window, cx: &mut App) {
        crate::call(&self.0, self.1, f, args, Some(self.2), cx);
    }
}

impl Render for PluginPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        // 一番外が `ui.layers` なら、余白を取らずにページ全体に重ねる（背景の画像など）。
        let mut padded = true;
        let body = match crate::render(&self.key, &self.dir, cx) {
            Ok((node, generation, images)) => {
                padded = !matches!(node, tree::Node::Layers { .. });
                let invoke = Invoke(self.key.clone(), generation, self.panel);
                tree::element(node, &theme, &invoke, &images)
            }
            Err(e) => error(&theme, i18n::t(cx, "plugins.error"), e),
        };
        components::card_panel(&theme)
            .when(padded, |d| d.p(px(spacing::XL)))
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
