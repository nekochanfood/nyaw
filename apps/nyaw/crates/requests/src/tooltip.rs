//! ツールチップの要求。ホバー中の要素が [`Tooltips`] に文字を置き、フレームループが表示する手を決める。箱の見た目と
//! 描画はアプリが持つ（nyaw では `design` の箱を `beam` がカーソル側に描く）。

use std::collections::HashMap;

use gpui::{AnyWeakEntity, App, SharedString, Window, WindowId};

use crate::InputSource;

/// ツールチップの要求（GPUI のグローバル）。ウィンドウと手ごとに、ホバーしている要素（`id`）とその文字、持ち主。
/// 外れたら消す。どの手のカーソルに出すかはフレームループが決める。
#[derive(Default)]
pub struct Tooltips(pub HashMap<(WindowId, u8), (SharedString, SharedString, AnyWeakEntity)>);

impl gpui::Global for Tooltips {}

impl Tooltips {
    /// 持ち主が描かれなくなった要求を消す。ホバー中の要素が消えると（押して画面が変わったなど）GPUI は外れたことを
    /// 知らせないので、要素の状態（持ち主）が捨てられたかで見る。フレームループが毎フレーム呼ぶ。
    pub fn drop_stale(&mut self) {
        self.0.retain(|_, (_, _, owner)| owner.upgrade().is_some());
    }
}

/// 要素 `id` のポインタ入力から呼ぶ。入ったら `text` を置き、出たら（自分が置いたものなら）消す。
/// `owner` は要素が描かれている間だけ生きている状態（`use_keyed_state` の Entity）。
/// 隣の要素へ移ると、入る・出るの順が前後しても後から入った方が残る。
/// 出たときは、その手が置いた要求だけを消す。もう一方の手は同じ要素を指していることがある。
pub fn hover_tooltip(
    id: impl Into<SharedString>,
    text: SharedString,
    owner: AnyWeakEntity,
    hovered: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let w = window.window_handle().window_id();
    let source = cx.default_global::<InputSource>();
    // 配送が終わった後の GPUI の通知には、どの手が動いたかの情報が無い。
    if source.0.is_none() && source.1.contains(&w) {
        return;
    }
    let hand = source.0.unwrap_or(1);
    let id = id.into();
    let map = &mut cx.default_global::<Tooltips>().0;
    if hovered {
        map.insert((w, hand), (id, text, owner));
    } else {
        map.retain(|&(window, source), (i, _, _)| window != w || source != hand || *i != id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::AppContext;

    #[gpui::test]
    fn the_last_entered_element_owns_the_tooltip(cx: &mut gpui::TestAppContext) {
        let w = cx.add_empty_window();
        w.update(|window, cx| {
            let owner = cx.new(|_| ());
            let o = || owner.clone().into_any().downgrade();
            hover_tooltip("a", "A".into(), o(), true, window, cx);
            // 隣へ移ると、入るのが出るより先に届くことがある。
            hover_tooltip("b", "B".into(), o(), true, window, cx);
            hover_tooltip("a", "A".into(), o(), false, window, cx);
            let id = window.window_handle().window_id();
            assert_eq!(cx.global::<Tooltips>().0[&(id, 1)].1, "B");
            hover_tooltip("b", "B".into(), o(), false, window, cx);
            assert!(cx.global::<Tooltips>().0.is_empty());
        });
    }

    #[gpui::test]
    fn each_hand_keeps_its_own_tooltip(cx: &mut gpui::TestAppContext) {
        let w = cx.add_empty_window();
        w.update(|window, cx| {
            let owner = cx.new(|_| ());
            let id = window.window_handle().window_id();
            cx.default_global::<InputSource>().0 = Some(0);
            hover_tooltip(
                "shared",
                "Shared".into(),
                owner.clone().into_any().downgrade(),
                true,
                window,
                cx,
            );
            cx.default_global::<InputSource>().0 = Some(1);
            hover_tooltip(
                "shared",
                "Shared".into(),
                owner.clone().into_any().downgrade(),
                true,
                window,
                cx,
            );
            assert_eq!(cx.global::<Tooltips>().0[&(id, 0)].1, "Shared");
            assert_eq!(cx.global::<Tooltips>().0[&(id, 1)].1, "Shared");
            hover_tooltip(
                "shared",
                "Shared".into(),
                owner.clone().into_any().downgrade(),
                false,
                window,
                cx,
            );
            assert!(cx.global::<Tooltips>().0.contains_key(&(id, 0)));
            assert!(!cx.global::<Tooltips>().0.contains_key(&(id, 1)));
            cx.default_global::<InputSource>().0 = None;
            cx.default_global::<InputSource>().1.insert(id);
            hover_tooltip(
                "shared",
                "Deferred".into(),
                owner.into_any().downgrade(),
                true,
                window,
                cx,
            );
            assert!(!cx.global::<Tooltips>().0.contains_key(&(id, 1)));
        });
    }

    #[gpui::test]
    fn a_vanished_element_drops_its_tooltip(cx: &mut gpui::TestAppContext) {
        let w = cx.add_empty_window();
        let owner = w.update(|window, cx| {
            let owner = cx.new(|_| ());
            hover_tooltip(
                "a",
                "A".into(),
                owner.clone().into_any().downgrade(),
                true,
                window,
                cx,
            );
            cx.global_mut::<Tooltips>().drop_stale();
            assert_eq!(cx.global::<Tooltips>().0.len(), 1, "still drawn");
            owner
        });
        // 押して画面が変わり、ホバーが外れた知らせのないまま要素（の状態）が消えた。
        drop(owner);
        w.run_until_parked();
        w.update(|_, cx| {
            cx.global_mut::<Tooltips>().drop_stale();
            assert!(cx.global::<Tooltips>().0.is_empty());
        });
    }
}
