//! プラグインのページ（[`PluginPage`]）。描画のたびにプラグインの `render` を呼び、失敗したら理由を表示する。

use design::components;
use design::{Theme, font, font_size, spacing};
use gpui::{
    App, BorrowAppContext, Context, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    Render, StatefulInteractiveElement, Styled, Window, div, px, rgba,
};
use kernel::PanelId;
use mlua::{Function, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use ui::PanelSpec;

use crate::{Drawn, Origin, Plugins, tree};

pub struct PluginPage {
    key: Rc<str>,
    panel: PanelId,
    /// 開いた時点のプラグインのディレクトリー（同じ ID を後から別のディレクトリーが使っても、このページには出さない）。
    dir: PathBuf,
    /// 入力欄ごとのフォーカス（ID → フォーカス。再描画をまたいで再利用する）。
    inputs: Rc<RefCell<HashMap<String, FocusHandle>>>,
    /// 余白を取るページの本体のスクロール（パネルに収まらないときに縦にスクロールする）。
    scroll: gpui::ScrollHandle,
}

/// パネル `from` の隣に、ディレクトリー `dir` のプラグイン `key` のページを開く（[`crate::Summary`] の値）。
/// `title` はナビゲーションバーの題名。開くまでに同じ ID を別のディレクトリーが使っても、そのプラグインは出さない。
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
            inputs: Rc::default(),
            scroll: gpui::ScrollHandle::new(),
        }
    })
    .titled_text(title)
}

/// ハンドラーの呼び出し先（プラグインと、UI ツリーを生成した読み込みの番号、操作する画面、入力欄のフォーカス）。
#[derive(Clone)]
pub(crate) struct Invoke {
    key: Rc<str>,
    generation: u64,
    origin: Origin,
    inputs: Rc<RefCell<HashMap<String, FocusHandle>>>,
}

impl Invoke {
    pub(crate) fn new(key: Rc<str>, generation: u64, origin: Origin) -> Self {
        Self {
            key,
            generation,
            origin,
            inputs: Rc::default(),
        }
    }
}

impl tree::Handler for Invoke {
    fn call(&self, f: &Function, args: Value, window: &mut Window, cx: &mut App) {
        let origin = Some(&self.origin);
        for url in crate::call(&self.key, self.generation, f, args, origin, cx) {
            design::link::open(url, window, cx);
        }
    }

    fn call_text(&self, f: &Function, text: String, window: &mut Window, cx: &mut App) {
        let origin = Some(&self.origin);
        for url in crate::call_text(&self.key, self.generation, f, &text, origin, cx) {
            design::link::open(url, window, cx);
        }
    }

    fn focus(&self, id: &str) -> Option<FocusHandle> {
        self.inputs.borrow().get(id).cloned()
    }

    fn edit(&self, focus: &FocusHandle, secret: bool, window: &mut Window, cx: &mut App) {
        let open = match secret {
            true => ui::keyboard::focus_secret_input,
            false => ui::keyboard::focus_input,
        };
        open(self.origin.panel, focus, window, cx);
    }
}

impl Render for PluginPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        // 一番外が `ui.layers` なら、余白を取らずにページ全体に重ねる（背景の画像など）。
        let mut padded = true;
        // カードの縁も、`ui.layers` で指定したテーマに合わせる。
        let mut card = theme;
        let body = match crate::render(&self.key, &self.dir, cx) {
            Ok(Drawn {
                node,
                generation,
                images,
                media,
            }) => {
                if let tree::Node::Layers { tone, .. } = &node {
                    padded = false;
                    card = tree::toned(&theme, *tone);
                }
                // 入力欄のフォーカスを用意し、無くなった入力欄のものは捨てる。
                let mut ids = Vec::new();
                node.input_ids(&mut ids);
                let mut inputs = self.inputs.borrow_mut();
                inputs.retain(|id, _| ids.contains(id));
                for id in ids {
                    inputs.entry(id).or_insert_with(|| cx.focus_handle());
                }
                drop(inputs);
                let origin = Origin {
                    panel: self.panel,
                    media,
                };
                let invoke = Invoke {
                    inputs: self.inputs.clone(),
                    ..Invoke::new(self.key.clone(), generation, origin)
                };
                tree::element(node, &theme, &invoke, &images)
            }
            Err(e) => error(&theme, i18n::t(cx, "plugins.error"), e),
        };
        // 余白を取るページは、パネルに収まらなければ縦にスクロールする（ページ全体に重ねる `ui.layers` は、
        // パネルいっぱいに描画するのでスクロールしない）。
        let body = if padded {
            div()
                .relative()
                .size_full()
                .min_h_0()
                .child(
                    div()
                        .id("plugin-page-body")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .p(px(spacing::XL))
                        .child(body),
                )
                .child(components::scrollbars(
                    &theme,
                    "plugin-page-bars",
                    &self.scroll,
                ))
                .into_any_element()
        } else {
            body
        };
        components::card_panel(&card).flex().flex_col().child(body)
    }
}

/// 停止したプラグインの理由（ファイル名と行番号を含む）。ファイルを修正するとリロードされて消える。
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
