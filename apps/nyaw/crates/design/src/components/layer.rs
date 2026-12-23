//! 動いている間、中身を組み立て直さずに使い回す層。画面の遷移のように、中身はそのままで位置と透明度だけが変わるもの
//! に使う（組み立てとレイアウトは、遷移の描画で最も重い）。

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

/// 親いっぱいに `render` の中身を出す。`moving`（親が位置か透明度だけを動かしている）の間は、前に描いたものを使い回す。
/// 中身のどこかが描き直しを頼んだとき、親が変わったとき（通知、ウィンドウの描き直し、大きさ）と、動いていないときは
/// 組み立て直す。使い回している間の位置は画面の画素に丸める。止まったら、`moving` を外して正しい位置に描く。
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
