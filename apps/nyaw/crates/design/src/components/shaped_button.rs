//! 任意の直交輪郭を持つキー。描画とヒット判定に同じ角丸の輪郭を使う。
use crate::{Theme, font_size};
use gpui::{
    App, Bounds, ClickEvent, ContentMask, Div, InteractiveElement, Interactivity, IntoElement,
    MouseButton, MouseDownEvent, MouseUpEvent, PathBuilder, Pixels, Point, RenderOnce,
    SharedString, Stateful, StatefulInteractiveElement, StyleRefinement, Styled, Window, canvas,
    div, fill, point, prelude::*, px, rgba, size,
};
use std::{rc::Rc, time::Instant};

type Position = (f32, f32);
type Click = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type Press = Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>;
type Release = Rc<dyn Fn(&MouseUpEvent, &mut Window, &mut App)>;

#[derive(Clone, Copy, Default)]
struct State {
    bounds: Bounds<Pixels>,
    hover: bool,
    pressed: bool,
    /// 押せる間に輪郭の中で押したか（マウスのクリックはこの押下からのものだけを受ける）。
    armed: bool,
    ripple: Option<(Point<Pixels>, Instant)>,
}

/// 各頂点の手前・頂点・直後。短い辺では角丸が隣と交差しない半径に収める。
pub fn rounded_corners(outline: &[Position], radius: f32) -> Vec<(Position, Position, Position)> {
    let mut corners = Vec::new();
    for (index, &vertex) in outline.iter().enumerate() {
        let before = outline[(index + outline.len() - 1) % outline.len()];
        let after = outline[(index + 1) % outline.len()];
        let a = ((before.0 - vertex.0).powi(2) + (before.1 - vertex.1).powi(2)).sqrt();
        let b = ((after.0 - vertex.0).powi(2) + (after.1 - vertex.1).powi(2)).sqrt();
        let r = radius.max(0.).min(a / 2.).min(b / 2.);
        let toward = |p: Position, d: f32| {
            if d == 0. {
                vertex
            } else {
                (
                    vertex.0 + (p.0 - vertex.0) * r / d,
                    vertex.1 + (p.1 - vertex.1) * r / d,
                )
            }
        };
        corners.push((toward(before, a), vertex, toward(after, b)));
    }
    corners
}

fn rounded_polygon(outline: &[Position], radius: f32) -> Vec<Position> {
    let mut polygon = Vec::new();
    for (start, control, end) in rounded_corners(outline, radius) {
        for step in 0..=16 {
            let t = step as f32 / 16.;
            let s = 1. - t;
            polygon.push((
                s * s * start.0 + 2. * s * t * control.0 + t * t * end.0,
                s * s * start.1 + 2. * s * t * control.1 + t * t * end.1,
            ));
        }
    }
    polygon
}

fn row_spans(polygon: &[Position], y: f32) -> Vec<(f32, f32)> {
    let mut crossings = Vec::new();
    for (index, &a) in polygon.iter().enumerate() {
        let b = polygon[(index + 1) % polygon.len()];
        if (a.1 > y) != (b.1 > y) {
            crossings.push((b.0 - a.0) * (y - a.1) / (b.1 - a.1) + a.0);
        }
    }
    crossings.sort_by(f32::total_cmp);
    crossings
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| (p[0], p[1]))
        .collect()
}

pub fn rounded_contains(outline: &[Position], radius: f32, at: Position) -> bool {
    row_spans(&rounded_polygon(outline, radius), at.1)
        .into_iter()
        .any(|(left, right)| at.0 >= left && at.0 < right)
}

#[derive(IntoElement)]
pub struct ShapedButton {
    id: SharedString,
    base: Stateful<Div>,
    outline: Vec<Position>,
    radius: f32,
    /// 背景の色（ふだん・ホバー・押下）。
    colors: [u32; 3],
    /// 字とアイコンの色、波紋の色（ふだん・ホバー・押下）。
    inks: [u32; 3],
    selected: bool,
    /// 押せない見本（[`ShapedButton::inert`]）。
    inert: bool,
    click: Option<Click>,
    press: Option<Press>,
    release: Option<Release>,
    tooltip: Option<SharedString>,
    content: Option<gpui::AnyElement>,
}

pub fn shaped_button(
    theme: &Theme,
    id: impl Into<SharedString>,
    outline: Vec<Position>,
    radius: f32,
) -> ShapedButton {
    let id = id.into();
    let selector = id.clone();
    ShapedButton {
        id: id.clone(),
        base: div()
            .id(id)
            .debug_selector(move || selector.to_string())
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .text_color(rgba(theme.neutral_text))
            .text_size(px(font_size::MD))
            .font_weight(gpui::FontWeight::BOLD),
        outline,
        radius,
        colors: [theme.key, theme.key_hover, theme.key_active],
        inks: [theme.neutral_text; 3],
        selected: false,
        inert: false,
        click: None,
        press: None,
        release: None,
        tooltip: None,
        content: None,
    }
}

impl ShapedButton {
    /// ホバーと押下で、危険な操作の色（赤の塗りと、その上で読める字の色）にする。閉じるボタンなど。
    pub fn danger_on_hover(mut self, theme: &Theme) -> Self {
        self.colors = [theme.key, theme.danger_solid, theme.danger_solid_active];
        self.inks = [theme.neutral_text, theme.on_danger, theme.on_danger];
        self
    }
    /// 押せない見本にする（設定のプレビューの閉じるボタンなど）。ホバー・押下・波紋・ツールチップに反応しない。
    /// 選択中（[`ShapedButton::selected`]）は操作ではなく状態なので、見本でも押下色で描く。
    pub fn inert(mut self) -> Self {
        self.inert = true;
        self
    }
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
    pub fn on_click(
        mut self,
        click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.click = Some(Box::new(click));
        self
    }
    pub fn on_press(
        mut self,
        press: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.press = Some(Box::new(press));
        self
    }
    pub fn on_release(
        mut self,
        release: impl Fn(&MouseUpEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.release = Some(Rc::new(release));
        self
    }
    pub fn content(mut self, content: impl IntoElement) -> Self {
        self.content = Some(content.into_any_element());
        self
    }
    pub fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.tooltip = Some(text.into());
        self
    }
}
impl Styled for ShapedButton {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}
impl InteractiveElement for ShapedButton {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}
impl StatefulInteractiveElement for ShapedButton {}

impl RenderOnce for ShapedButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| State::default());
        let current = *state.read(cx);
        // 押せない見本は、ホバーと押下の色にしない。
        let live = !self.inert;
        let state_index = if self.selected || (live && current.pressed) {
            2
        } else if live && current.hover {
            1
        } else {
            0
        };
        let (color, ink) = (self.colors[state_index], self.inks[state_index]);
        let outline = self.outline.clone();
        let radius = self.radius;
        let animated = crate::drive::animated(cx);
        // 押せない見本へ描き直したボタンは、押していた間の波紋も描かない（次の描画も頼まない）。
        let ripple = current
            .ripple
            .filter(|_| animated && live)
            .filter(|(_, start)| {
                super::ripple_frame(
                    crate::drive::now()
                        .saturating_duration_since(*start)
                        .as_secs_f32()
                        * 1000.,
                    0.,
                )
                .is_some()
            });
        if ripple.is_some() {
            super::keep_drawing(window, cx);
        }
        let paint_state = state.clone();
        // ふだんの字の色は呼び出し側の指定（`text_color`）に任せ、状態で色を変えるボタンだけが上書きする。
        let base = if self.inks[1..].iter().any(|&i| i != self.inks[0]) {
            self.base.text_color(rgba(ink))
        } else {
            self.base
        };
        let mut base = base.child(
            canvas(
                move |bounds, _, cx| paint_state.update(cx, |s, _| s.bounds = bounds),
                move |bounds, _, window, _| {
                    let mut path = PathBuilder::fill();
                    let at = |(x, y): Position| bounds.origin + point(px(x), px(y));
                    let corners = rounded_corners(&outline, radius);
                    if let Some((start, _, _)) = corners.first() {
                        path.move_to(at(*start));
                    }
                    for (start, control, end) in corners {
                        path.line_to(at(start));
                        path.curve_to(at(end), at(control));
                    }
                    path.close();
                    if let Ok(path) = path.build() {
                        window.paint_path(path, rgba(color));
                    }
                    if let Some((origin, start)) = ripple {
                        let local = origin - bounds.origin;
                        let reach = outline
                            .iter()
                            .map(|&(x, y)| (x - f32::from(local.x)).hypot(y - f32::from(local.y)))
                            .fold(0., f32::max);
                        if let Some((r, alpha)) = super::ripple_frame(
                            crate::drive::now()
                                .saturating_duration_since(start)
                                .as_secs_f32()
                                * 1000.,
                            reach,
                        ) {
                            let circle = Bounds::new(
                                origin - point(px(r), px(r)),
                                size(px(2. * r), px(2. * r)),
                            );
                            let quad = fill(circle, rgba(ink & !0xff | u32::from(alpha)))
                                .corner_radii(px(r));
                            let polygon = rounded_polygon(&outline, radius);
                            // 長方形のマスクを 1px の帯に分け、段付き Enter の凹みでも波紋を輪郭内に収める。
                            let top = (f32::from(local.y) - r).floor().max(0.) as u32;
                            let bottom = (f32::from(local.y) + r)
                                .ceil()
                                .min(bounds.size.height.into())
                                as u32;
                            for y in top..bottom {
                                for (left, right) in row_spans(&polygon, y as f32 + 0.5) {
                                    let mask = Bounds::new(
                                        bounds.origin + point(px(left), px(y as f32)),
                                        size(px(right - left), px(1.)),
                                    );
                                    window.with_content_mask(
                                        Some(ContentMask::from_bounds(mask)),
                                        |window| window.paint_quad(quad.clone()),
                                    );
                                }
                            }
                        }
                    }
                },
            )
            .absolute()
            .inset_0(),
        );
        if let Some(content) = self.content {
            base = base.child(content);
        }
        if self.inert {
            // 押せるボタンをホバー中に押せない見本へ描き直したときは、置いていたツールチップとホバーを片付ける。
            let owner = state.entity_id();
            if let Some(tips) = cx.try_global::<super::Tooltips>()
                && tips.0.values().any(|(_, _, o)| o.entity_id() == owner)
            {
                cx.global_mut::<super::Tooltips>()
                    .0
                    .retain(|_, (_, _, o)| o.entity_id() != owner);
            }
            // 押していた間の波紋も消し、押せるボタンへ戻したときに続きを描かないようにする。
            // 押していた分は、押せるボタンへ戻したときのクリックにも使わない。
            if current.hover || current.pressed || current.armed || current.ripple.is_some() {
                state.update(cx, |s, _| {
                    s.hover = false;
                    s.pressed = false;
                    s.armed = false;
                    s.ripple = None;
                });
            }
            return base;
        }
        let outline = self.outline.clone();
        let hover_state = state.clone();
        let id = self.id.clone();
        let tip = self.tooltip.clone();
        // ツールチップの持ち主（要素が描かれなくなったら要求を消す。`Tooltips::drop_stale`）。
        let owner = state.clone().into_any().downgrade();
        base = base.on_mouse_move(move |event, window, cx| {
            let bounds = hover_state.read(cx).bounds;
            let at = event.position - bounds.origin;
            let hover = rounded_contains(&outline, radius, (at.x.into(), at.y.into()));
            if hover_state.read(cx).hover != hover {
                hover_state.update(cx, |s, _| s.hover = hover);
                window.refresh();
            }
            if let Some(tip) = &tip {
                super::hover_tooltip(id.clone(), tip.clone(), owner.clone(), hover, window, cx);
            }
        });
        let leave = state.clone();
        let id = self.id;
        let tip = self.tooltip;
        let owner = state.clone().into_any().downgrade();
        base = base.on_hover(move |hover, window, cx| {
            if !hover {
                leave.update(cx, |s, _| {
                    s.hover = false;
                    s.pressed = false;
                });
                if let Some(tip) = &tip {
                    super::hover_tooltip(id.clone(), tip.clone(), owner.clone(), false, window, cx);
                }
                window.refresh();
            }
        });
        let press = state.clone();
        let outline = self.outline.clone();
        let on_press = self.press;
        base = base.on_mouse_down(MouseButton::Left, move |event, window, cx| {
            let at = event.position - press.read(cx).bounds.origin;
            let pressed = rounded_contains(&outline, radius, (at.x.into(), at.y.into()));
            press.update(cx, |s, _| {
                s.pressed = pressed;
                s.armed = pressed;
                if pressed && animated {
                    s.ripple = Some((event.position, crate::drive::now()));
                }
            });
            window.refresh();
            if pressed && let Some(on_press) = &on_press {
                on_press(event, window, cx);
            }
        });
        let up = state.clone();
        let on_release = self.release.clone();
        base = base.on_mouse_up(MouseButton::Left, move |event, window, cx| {
            up.update(cx, |s, _| s.pressed = false);
            window.refresh();
            if let Some(on_release) = &on_release {
                on_release(event, window, cx);
            }
        });
        let up_out = state.clone();
        let on_release_out = self.release;
        base = base.on_mouse_up_out(MouseButton::Left, move |event, window, cx| {
            up_out.update(cx, |s, _| s.pressed = false);
            window.refresh();
            if let Some(on_release) = &on_release_out {
                on_release(event, window, cx);
            }
        });
        if let Some(click) = self.click {
            let outline = self.outline;
            base = base.on_click(move |event, window, cx| {
                // マウスのクリックは、押せる間に輪郭の中で押した分だけを受ける（押せない見本だった間の押下は使わない）。
                let armed = state.update(cx, |s, _| std::mem::take(&mut s.armed));
                if matches!(event, gpui::ClickEvent::Mouse(_)) && !armed {
                    return;
                }
                let at = event.position() - state.read(cx).bounds.origin;
                if rounded_contains(&outline, radius, (at.x.into(), at.y.into())) {
                    click(event, window, cx);
                }
            });
        }
        base
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, rc::Rc};

    struct Sample;
    impl Render for Sample {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div().p(px(20.)).child(
                shaped_button(
                    &Theme::DARK,
                    "stepped",
                    vec![
                        (0., 0.),
                        (88., 0.),
                        (88., 120.),
                        (16., 120.),
                        (16., 56.),
                        (0., 56.),
                    ],
                    8.,
                )
                .w(px(88.))
                .h(px(120.)),
            )
        }
    }

    #[gpui::test]
    fn ripple_starts_on_the_key_but_not_in_the_enter_notch(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| cx.set_global(crate::Motion::default()));
        let (_, cx) = cx.add_window_view(|_, _| Sample);
        cx.run_until_parked();
        let origin = cx.debug_bounds("stepped").unwrap().origin;
        cx.simulate_mouse_down(
            origin + point(px(4.), px(90.)),
            MouseButton::Left,
            gpui::Modifiers::none(),
        );
        cx.run_until_parked();
        assert!(cx.update(|_, cx| cx.global::<crate::Motion>().animating.is_empty()));
        cx.simulate_mouse_up(
            origin + point(px(4.), px(90.)),
            MouseButton::Left,
            gpui::Modifiers::none(),
        );
        cx.simulate_mouse_down(
            origin + point(px(50.), px(90.)),
            MouseButton::Left,
            gpui::Modifiers::none(),
        );
        cx.run_until_parked();
        assert!(cx.update(|_, cx| !cx.global::<crate::Motion>().animating.is_empty()));
    }

    #[gpui::test]
    fn press_is_sent_even_when_pointer_releases_outside(cx: &mut gpui::TestAppContext) {
        struct Key(Rc<Cell<usize>>);
        impl Render for Key {
            fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                let presses = self.0.clone();
                div().child(
                    shaped_button(
                        &Theme::DARK,
                        "key",
                        vec![(0., 0.), (80., 0.), (80., 80.), (0., 80.)],
                        8.,
                    )
                    .w(px(80.))
                    .h(px(80.))
                    .on_press(move |_, _, _| presses.set(presses.get() + 1)),
                )
            }
        }
        let presses = Rc::new(Cell::new(0));
        let (_, cx) = cx.add_window_view(|_, _| Key(presses.clone()));
        cx.run_until_parked();
        let at = cx.debug_bounds("key").unwrap().center();
        cx.simulate_mouse_down(at, MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_up(
            at + point(px(100.), px(0.)),
            MouseButton::Left,
            gpui::Modifiers::none(),
        );
        assert_eq!(presses.get(), 1);
    }
    #[gpui::test]
    fn an_inert_button_ignores_presses(cx: &mut gpui::TestAppContext) {
        struct Sample(Rc<Cell<usize>>);
        impl Render for Sample {
            fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                let presses = self.0.clone();
                div().child(
                    shaped_button(
                        &Theme::DARK,
                        "sample",
                        vec![(0., 0.), (80., 0.), (80., 80.), (0., 80.)],
                        8.,
                    )
                    .w(px(80.))
                    .h(px(80.))
                    .on_press(move |_, _, _| presses.set(presses.get() + 1))
                    .inert(),
                )
            }
        }
        cx.update(|cx| cx.set_global(crate::Motion::default()));
        let presses = Rc::new(Cell::new(0));
        let (_, cx) = cx.add_window_view(|_, _| Sample(presses.clone()));
        cx.run_until_parked();
        let at = cx.debug_bounds("sample").unwrap().center();
        cx.simulate_mouse_move(at, None, gpui::Modifiers::none());
        cx.simulate_mouse_down(at, MouseButton::Left, gpui::Modifiers::none());
        cx.run_until_parked();
        assert_eq!(presses.get(), 0);
        // 波紋も出さない。
        assert!(cx.update(|_, cx| cx.global::<crate::Motion>().animating.is_empty()));
    }
    #[gpui::test]
    fn turning_inert_while_hovered_drops_the_tooltip(cx: &mut gpui::TestAppContext) {
        struct Sample(Rc<Cell<bool>>);
        impl Render for Sample {
            fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                let button = shaped_button(
                    &Theme::DARK,
                    "sample",
                    vec![(0., 0.), (80., 0.), (80., 80.), (0., 80.)],
                    8.,
                )
                .w(px(80.))
                .h(px(80.))
                .tooltip("tip");
                div().child(if self.0.get() { button.inert() } else { button })
            }
        }
        cx.update(|cx| cx.set_global(crate::Motion::default()));
        let inert = Rc::new(Cell::new(false));
        let (view, cx) = cx.add_window_view(|_, _| Sample(inert.clone()));
        cx.run_until_parked();
        let at = cx.debug_bounds("sample").unwrap().center();
        cx.simulate_mouse_move(at, None, gpui::Modifiers::none());
        cx.run_until_parked();
        let tips = |cx: &mut gpui::VisualTestContext| {
            cx.update(|_, cx| {
                cx.try_global::<super::super::Tooltips>()
                    .map_or(0, |t| t.0.len())
            })
        };
        assert_eq!(tips(cx), 1);
        inert.set(true);
        cx.update(|_, cx| view.update(cx, |_, cx| cx.notify()));
        cx.run_until_parked();
        assert_eq!(tips(cx), 0);
    }
    #[gpui::test]
    fn a_press_made_before_turning_inert_does_not_click_later(cx: &mut gpui::TestAppContext) {
        struct Sample(Rc<Cell<bool>>, Rc<Cell<usize>>);
        impl Render for Sample {
            fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                let clicks = self.1.clone();
                let button = shaped_button(
                    &Theme::DARK,
                    "sample",
                    vec![(0., 0.), (80., 0.), (80., 80.), (0., 80.)],
                    8.,
                )
                .w(px(80.))
                .h(px(80.))
                .on_click(move |_, _, _| clicks.set(clicks.get() + 1));
                div().child(if self.0.get() { button.inert() } else { button })
            }
        }
        let (inert, clicks) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(0)));
        let (view, cx) = cx.add_window_view(|_, _| Sample(inert.clone(), clicks.clone()));
        cx.run_until_parked();
        let at = cx.debug_bounds("sample").unwrap().center();
        let set = |inert_now: bool, cx: &mut gpui::VisualTestContext| {
            inert.set(inert_now);
            cx.update(|_, cx| view.update(cx, |_, cx| cx.notify()));
            cx.run_until_parked();
        };
        // 押せる間に押して離すと、クリックになる。
        cx.simulate_click(at, gpui::Modifiers::none());
        assert_eq!(clicks.get(), 1);
        // 押した後に押せない見本へ描き直し、離す前に押せるボタンへ戻しても、その押下はクリックにしない。
        cx.simulate_mouse_down(at, MouseButton::Left, gpui::Modifiers::none());
        set(true, cx);
        set(false, cx);
        cx.simulate_mouse_up(at, MouseButton::Left, gpui::Modifiers::none());
        assert_eq!(clicks.get(), 1);
        cx.simulate_click(at, gpui::Modifiers::none());
        assert_eq!(clicks.get(), 2);
    }
    #[gpui::test]
    fn a_ripple_cut_by_turning_inert_does_not_come_back(cx: &mut gpui::TestAppContext) {
        struct Sample(Rc<Cell<bool>>);
        impl Render for Sample {
            fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                let button = shaped_button(
                    &Theme::DARK,
                    "sample",
                    vec![(0., 0.), (80., 0.), (80., 80.), (0., 80.)],
                    8.,
                )
                .w(px(80.))
                .h(px(80.));
                div().child(if self.0.get() { button.inert() } else { button })
            }
        }
        cx.update(|cx| cx.set_global(crate::Motion::default()));
        crate::drive::hold();
        let inert = Rc::new(Cell::new(false));
        let (view, cx) = cx.add_window_view(|_, _| Sample(inert.clone()));
        cx.run_until_parked();
        let at = cx.debug_bounds("sample").unwrap().center();
        cx.simulate_mouse_down(at, MouseButton::Left, gpui::Modifiers::none());
        cx.run_until_parked();
        let animating = |cx: &mut gpui::VisualTestContext| {
            cx.update(|_, cx| !cx.global::<crate::Motion>().animating.is_empty())
        };
        assert!(animating(cx));
        // 描き直しの予約は、フレームループの代わりに毎回空にしてから確かめる。
        let redraw = |inert_now: bool, cx: &mut gpui::VisualTestContext| {
            cx.update(|_, cx| cx.global_mut::<crate::Motion>().animating.clear());
            inert.set(inert_now);
            cx.update(|_, cx| view.update(cx, |_, cx| cx.notify()));
            cx.run_until_parked();
        };
        redraw(true, cx);
        assert!(!animating(cx));
        // 波紋の時間が残っているうちに押せるボタンへ戻しても、切った波紋の続きは描かない。
        redraw(false, cx);
        assert!(!animating(cx));
    }
    #[test]
    fn corners_and_notch_use_the_same_rounded_outline() {
        let outline = [
            (0., 0.),
            (88., 0.),
            (88., 120.),
            (16., 120.),
            (16., 56.),
            (0., 56.),
        ];
        for radius in [0., 4., 12., 40.] {
            assert!(rounded_contains(&outline, radius, (50., 90.)));
            assert!(!rounded_contains(&outline, radius, (4., 90.)));
        }
        assert!(rounded_contains(&outline, 0., (1., 1.)));
        assert!(!rounded_contains(&outline, 12., (1., 1.)));
        assert!(rounded_contains(&outline, 12., (16., 16.)));
        let polygon = rounded_polygon(&outline, 12.);
        assert_eq!(row_spans(&polygon, 30.), [(0., 88.)]);
        assert_eq!(row_spans(&polygon, 90.), [(16., 88.)]);
        assert!(row_spans(&polygon, 1.)[0].0 > 0.);
    }
}
