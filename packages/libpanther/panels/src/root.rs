//! パネルのコンテンツを包むルートビュー（[`PanelRoot`]）。

use super::*;

/// パネルのコンテンツを包むルートビュー。包み方はアプリが決める（[`Shell::root`]）。
pub struct PanelRoot(AnyView, Option<PanelId>);

impl PanelRoot {
    /// パネルを特定しないルート（レーザーなどの表示専用のパネル、単体の検証）。
    pub fn new(view: AnyView) -> Self {
        Self(view, None)
    }

    /// パネル `panel` のルート。
    pub fn of(panel: PanelId, view: AnyView) -> Self {
        Self(view, Some(panel))
    }

    pub fn view(&self) -> AnyView {
        self.0.clone()
    }
}

impl Render for PanelRoot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        shell(cx).root(self.1, self.0.clone(), window, cx)
    }
}
