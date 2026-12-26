//! アニメーション中、子要素を再構築せずに再利用するレイヤー。画面遷移のように、内容はそのままで位置と透明度だけが変わる要素
//! に使う（要素構築とレイアウトは遷移描画で最も重い）。

use std::rc::Rc;

use gpui::{AnyElement, App, Context, ElementId, StyleRefinement, Window, prelude::*};

type Content = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

struct Layer(Content);

impl Render for Layer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let render = self.0.clone();
        render(window, cx)
    }
}

/// 親いっぱいに `render` の子要素を描画する。`moving`（親が位置または透明度のみ変更中）の間は、前回の描画結果を再利用する。
/// 子要素側が再描画を要求したとき、親が変更されたとき（通知、ウィンドウ再描画、サイズ変更）、および静止中は
/// 再構築する。再利用中の位置は画面のピクセルに丸める。停止したら `moving` を解除して正確な位置に描画する。
pub fn layer(
    id: impl Into<ElementId>,
    moving: bool,
    render: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let render: Content = Rc::new(render);
    let layer = window.use_keyed_state(id, cx, |_, _| Layer(render.clone()));
    layer.update(cx, |layer, _| layer.0 = render);
    layer
        .layer(StyleRefinement::default().size_full(), moving)
        .into_any_element()
}
