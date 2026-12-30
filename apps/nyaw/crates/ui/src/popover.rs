//! 選択肢や操作のメニューを、開いた画面とは別のパネル（子パネル）で表示するポップオーバー（[`popover_button`]）。

use super::*;
use crate::attach::MENU_LIFT;
use design::{Theme, components, spacing};
use gpui::{
    App, Bounds, ClickEvent, Context, Div, MouseButton, Pixels, SharedString, Size, Window, canvas,
    div, prelude::*, px,
};
use kernel::vr::Quat;
use kernel::{PanelCommand, PanelId, Pose, Vec2};
use std::{cell::Cell, rc::Rc};

type OnClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// ポップオーバーの行。選ぶと処理を実行し、ポップオーバーを閉じる。
#[derive(Clone)]
pub struct PopoverItem {
    id: SharedString,
    label: SharedString,
    kind: Kind,
    on_click: OnClick,
}

#[derive(Clone, Copy)]
enum Kind {
    Option { selected: bool },
    Action(&'static design::Icon),
}

impl PopoverItem {
    /// 選択肢の行（[`components::select_option`]）。
    pub fn option(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        selected: bool,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind: Kind::Option { selected },
            on_click: Rc::new(on_click),
        }
    }

    /// 操作の行（[`components::menu_item`]）。
    pub fn action(
        id: impl Into<SharedString>,
        glyph: &'static design::Icon,
        label: impl Into<SharedString>,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind: Kind::Action(glyph),
            on_click: Rc::new(on_click),
        }
    }
}

/// ポップオーバーの、開いたボタンに対する左右の揃え方。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PopoverAlign {
    /// 右端を揃える（行、行末のボタン）。
    End,
    /// 中央を揃える（単独のドロップダウン）。
    Center,
}

/// 押すと `items` のポップオーバーを開くボタン。`button` はパネル `panel` の画面に置く。ポップオーバーは `panel` の子パネルで、
/// 開いている間は `panel` だけを暗くし、`panel` への入力を止める。外側を押すと、何も選ばずに閉じる。
pub fn popover_button(
    button: components::Button,
    panel: PanelId,
    align: PopoverAlign,
    items: Vec<PopoverItem>,
) -> components::Button {
    let bounds = Rc::new(Cell::new(Bounds::default()));
    let measured = bounds.clone();
    button
        .relative()
        .child(
            canvas(move |b, _, _| measured.set(b), |_, _, _, _| {})
                .absolute()
                .inset_0(),
        )
        .on_click(move |_, window, cx| {
            let spec = spec(panel, bounds.get(), align, items.clone(), window, cx);
            crate::dialog::spawn(spec, cx);
        })
}

/// カードの範囲（開いた画面の px）。ボタンの `XS` 下に置き、画面からはみ出す分は内側へずらす。
fn place(
    button: Bounds<Pixels>,
    align: PopoverAlign,
    card: Size<Pixels>,
    view: Size<Pixels>,
) -> Bounds<Pixels> {
    let x = match align {
        PopoverAlign::End => button.right() - card.width,
        PopoverAlign::Center => button.center().x - card.width / 2.0,
    };
    let y = button.bottom() + px(spacing::XS);
    let inside = |at: Pixels, card: Pixels, view: Pixels| at.min(view - card).max(px(0.0));
    let origin = gpui::point(
        inside(x, card.width, view.width),
        inside(y, card.height, view.height),
    );
    Bounds::new(origin, card)
}

fn spec(
    panel: PanelId,
    button: Bounds<Pixels>,
    align: PopoverAlign,
    items: Vec<PopoverItem>,
    window: &Window,
    cx: &App,
) -> PanelSpec {
    let margin = 2.0 * components::PANEL_MARGIN;
    let view = window.viewport_size();
    // 解像度は整数なので、カードの大きさも整数にして、実際の表示と配置の計算を一致させる。
    let fit = |card: f32, view: Pixels| px(card.min(f32::from(view) - margin).ceil());
    let width = components::menu_width(window, items.iter().map(|i| i.label.clone()));
    let card = gpui::size(
        fit(width, view.width),
        fit(components::menu_height(items.len()), view.height),
    );
    let at = place(button, align, card, view).center();
    // 大きさはフレームループが書き込む。まだ無ければ 1px = 1mm とする。
    let m = cx
        .try_global::<PanelControl>()
        .and_then(|c| c.panels.get(&panel))
        .map(|p| p.size.x / f32::from(view.width))
        .filter(|&m| m > 0.0)
        .unwrap_or(0.001);
    // 開いた画面の中心から見た、ポップオーバーの中心（上が正）。
    let offset = Vec2::new(
        f32::from(at.x - view.width / 2.0),
        f32::from(view.height / 2.0 - at.y),
    ) * m;
    let (w, h) = (
        f32::from(card.width) + margin,
        f32::from(card.height) + margin,
    );
    PanelSpec::child(panel, true, move |panel, _, _| Popover { panel, items })
        .sized(Vec2::new(w, h) * m, (w as u32, h as u32))
        .offset(Pose::new(offset.extend(MENU_LIFT), Quat::IDENTITY))
        .without_nav_bar()
        .without_resize()
}

/// メニューの外枠となるカード（角丸を `MENU_RADIUS` に合わせたパネル）。
pub(crate) fn menu_card_panel(theme: &Theme) -> Div {
    components::card_panel(theme).rounded(px(components::MENU_RADIUS))
}

struct Popover {
    panel: PanelId,
    items: Vec<PopoverItem>,
}

impl Render for Popover {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        let panel = self.panel;
        let rows = self.items.iter().cloned().map(|item| {
            let row = match item.kind {
                Kind::Option { selected } => {
                    components::select_option(&theme, item.id, item.label, selected)
                }
                Kind::Action(glyph) => components::menu_item(&theme, item.id, glyph, item.label),
            };
            row.on_click(move |e, window, cx| {
                command(panel, PanelCommand::Close, cx);
                (item.on_click)(e, window, cx);
            })
        });
        let card = menu_card_panel(&theme).occlude().child(
            components::menu(&theme, rows)
                .id("popover")
                .max_h_full()
                .overflow_y_scroll(),
        );
        // カードの周りの影の余白もこのパネルの一部なので、押しても外側として扱われない。ここで閉じる。
        div()
            .relative()
            .size_full()
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                command(panel, PanelCommand::Close, cx)
            })
            .child(card)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, size};

    #[test]
    fn the_card_sits_under_its_button_and_stays_in_the_view() {
        let view = size(px(1000.0), px(700.0));
        let card = size(px(200.0), px(150.0));
        let button = |x, y| Bounds::new(point(px(x), px(y)), size(px(300.0), px(50.0)));
        let end = place(button(400.0, 100.0), PopoverAlign::End, card, view);
        assert_eq!(end.right(), px(700.0));
        assert_eq!(end.top(), px(150.0 + spacing::XS));
        let center = place(button(400.0, 100.0), PopoverAlign::Center, card, view);
        assert_eq!(center.center().x, px(550.0));
        // 下端と右端からはみ出す分は、内側へずらす。
        let low = place(button(850.0, 640.0), PopoverAlign::End, card, view);
        assert_eq!(low.bottom(), view.height);
        assert_eq!(low.right(), view.width);
        // 左端からはみ出す分も同じ。
        let left = place(button(-250.0, 100.0), PopoverAlign::End, card, view);
        assert_eq!(left.left(), px(0.0));
    }
}
