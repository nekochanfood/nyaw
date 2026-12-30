//! 任意の直交輪郭を持つキー。描画とヒット判定に同じ角丸の輪郭を使う。
use crate::{Theme, font_size};
use gpui::{
    App, Bounds, ClickEvent, ContentMask, Div, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseUpEvent, PathBuilder, Pixels, Point, RenderOnce, SharedString, Stateful,
    StatefulInteractiveElement, StyleRefinement, Styled, Window, canvas, div, fill, point,
    prelude::*, px, rgba, size,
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
    /// 塗りの色の遷移（最初の描画までは無い）。
    fade: Option<super::Fade>,
    ink: Option<gpui::Hsla>,
}

/// 各頂点の手前・頂点・直後。短い辺では角丸が隣と交差しない半径に収める。
fn rounded_corners(outline: &[Position], radius: f32) -> Vec<(Position, Position, Position)> {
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

fn rounded_contains(outline: &[Position], radius: f32, at: Position) -> bool {
    row_spans(&rounded_polygon(outline, radius), at.1)
        .into_iter()
        .any(|(left, right)| at.0 >= left && at.0 < right)
}

/// 塗りの色を、状態 `index` の色 `target` へ遷移させ、今描く色を返す。押下・選択（`instant`）は押した手応えが遅れないよう即座に変え、
/// ホバーと戻りは [`super::Fade`] で補間する（ui の AGENT.md の「色」）。
fn fade_to(
    state: &gpui::Entity<State>,
    index: usize,
    target: u32,
    instant: bool,
    window: &mut Window,
    cx: &mut App,
) -> u32 {
    let now = crate::drive::now();
    // 押下・選択は、同じ色へのフェードの途中でも即座に変える（ホバーと押下が同じ色のテーマ）。
    let last = state.read(cx).fade;
    let fade = last.map_or(super::Fade::rest(target, index), |f| {
        f.toward(index, target, now, !instant, Theme::fading(cx))
    });
    let (color, moving) = fade.at(now);
    if moving {
        super::keep_drawing(window, cx);
    }
    if last != Some(fade) {
        state.update(cx, |s, _| s.fade = Some(fade));
    }
    color
}

#[derive(IntoElement)]
pub struct ShapedButton {
    id: SharedString,
    base: Stateful<Div>,
    outline: Rc<Vec<Position>>,
    radius: f32,
    /// 背景の色（ふだん・ホバー・押下）。
    surface: crate::Surface,
    colors: [u32; 3],
    /// 字とアイコンの色、波紋の色（ふだん・ホバー・押下）。
    inks: [u32; 3],
    selected: bool,
    /// 呼び出し側が持つホバーと押下（[`ShapedButton::pointer`]）。無ければポインターの位置から自分で判定する。
    pointer: Option<(bool, bool)>,
    /// 押せないプレビュー（[`ShapedButton::inert`]）。
    inert: bool,
    /// この描画では塗りを遷移させず、すぐに切り替える（[`ShapedButton::instant`]）。
    instant: bool,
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
        outline: Rc::new(outline),
        radius,
        surface: theme.surfaces.key,
        colors: [theme.key, theme.key_hover, theme.key_active],
        inks: [theme.neutral_text; 3],
        selected: false,
        pointer: None,
        inert: false,
        instant: false,
        click: None,
        press: None,
        release: None,
        tooltip: None,
        content: None,
    }
}

impl ShapedButton {
    /// ホバーと押下で、危険な操作の色（赤の塗りと、その上で読める字の色）にする。ふだんの色は変えない。閉じるボタンなど。
    pub fn danger_on_hover(mut self, theme: &Theme) -> Self {
        self.colors = [
            self.colors[0],
            theme.danger_solid,
            theme.danger_solid_active,
        ];
        self.inks = [theme.neutral_text, theme.on_danger, theme.on_danger];
        self
    }
    /// 押せないプレビューにする（設定プレビューの閉じるボタン等）。ホバー・押下・波紋・ツールチップに反応しない。
    /// 選択中（[`ShapedButton::selected`]）は操作ではなく状態なので、プレビューでも押下色で描画する。
    pub fn inert(mut self) -> Self {
        self.inert = true;
        self
    }
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
    /// `instant` なら、この描画では塗りを遷移させずに切り替える。字の色を同時に替える呼び出し側が、塗りと字が
    /// 遷移の途中で同じ色にならないように使う（選択を外すときもフェードしない）。
    pub fn instant(mut self, instant: bool) -> Self {
        self.instant = instant;
        self
    }
    /// 塗りの色（ふだん・ホバー・押下）を替える。字の色は替えない。
    pub fn colors(mut self, colors: [u32; 3]) -> Self {
        self.colors = colors;
        self
    }
    /// ホバーと押下の見た目を呼び出し側が決める。GPUI のマウスはウィンドウに1つなので、両手のレーザーのように
    /// ポインターが複数あるときに、ポインターごとの状態をまとめて渡す。押下・波紋・ツールチップの扱いは変えない。
    pub fn pointer(mut self, hovered: bool, pressed: bool) -> Self {
        self.pointer = Some((hovered, pressed));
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
// `InteractiveElement`・`StatefulInteractiveElement` は実装しない。外から登録した `on_click` などのリスナーは、押せない
// プレビュー（`inert`）の扱いと輪郭の内外判定を通らずに呼ばれてしまうため、操作は `on_click`・`on_press`・`on_release` で受ける。
impl Styled for ShapedButton {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl RenderOnce for ShapedButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| State::default());
        let current = *state.read(cx);
        // 押せないプレビューはホバーと押下の色にしない。
        let live = !self.inert;
        let (hovered, pressed) = self.pointer.unwrap_or((current.hover, current.pressed));
        let state_index = if self.selected || (live && pressed) {
            2
        } else if live && hovered {
            1
        } else {
            0
        };
        let ink = self.inks[state_index];
        let target = self.colors[state_index];
        let animated = crate::drive::animated(cx);
        // 押せないプレビューはアニメーションしない（押下中にプレビューへ再描画しても、戻りの遷移で描画し続けない）。
        let instant = state_index == 2 || !animated || !live || self.instant;
        let color = fade_to(&state, state_index, target, instant, window, cx);
        let surface = self.surface;
        let outline = Rc::clone(&self.outline);
        let radius = surface.radius.map_or(self.radius, f32::from);
        // 押せないプレビューへ再描画したボタンは、押していた間の波紋も描かない（次の描画も要求しない）。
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
        // 塗りの遷移の途中は、新しい字の色が今の塗りの上で読めるまで、表示中の字の色を保つ（明るい塗りの上の白い ×）。
        let base = if self.inks[1..].iter().any(|&i| i != self.inks[0]) {
            let target_ink = rgba(ink).into();
            let shown = super::ink_to_show(
                target_ink,
                current.ink.unwrap_or(target_ink),
                rgba(color),
                color == target,
                false,
            );
            if current.ink != Some(shown) {
                state.update(cx, |s, _| s.ink = Some(shown));
            }
            self.base.text_color(shown)
        } else {
            self.base
        };
        let mut base = base.child(
            canvas(
                move |bounds, _, cx| paint_state.update(cx, |s, _| s.bounds = bounds),
                move |bounds, _, window, _| {
                    let paint_clipped = |window: &mut Window,
                                         quad: gpui::PaintQuad,
                                         polygon: &[Position],
                                         top: u32,
                                         bottom: u32| {
                        for y in top..bottom {
                            for (left, right) in row_spans(polygon, y as f32 + 0.5) {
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
                    };
                    if let Some(role) = surface.material {
                        let paint = gpui::material(
                            rgba(color),
                            role,
                            state_index as f32,
                            rgba(surface.accent),
                        );
                        let quad = fill(bounds, paint).corner_radii(px(radius));
                        if matches!(outline.as_slice(), [(0., 0.), (_, 0.), _, (0., _)]) {
                            window.paint_quad(quad);
                        } else {
                            let polygon = rounded_polygon(&outline, radius);
                            paint_clipped(
                                window,
                                quad,
                                &polygon,
                                0,
                                f32::from(bounds.size.height).ceil() as u32,
                            );
                        }
                    } else {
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
                            paint_clipped(window, quad, &polygon, top, bottom);
                        }
                    }
                },
            )
            .absolute()
            .inset_0(),
        );
        if surface.shadow.is_some() {
            base = surface.apply_shape(base.rounded(px(radius)));
        }
        if let Some(content) = self.content {
            base = base.child(content);
        }
        if self.inert {
            // 押せるボタンをホバー中に押せないプレビューへ再描画したときは、登録済みのツールチップとホバーをクリーンアップする。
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
        let outline = Rc::clone(&self.outline);
        let hover_state = state.clone();
        let id = self.id.clone();
        let tip = self.tooltip.clone();
        // ツールチップの持ち主（要素が描かれなくなったら要求を消す。`Tooltips::drop_stale`）。
        let owner = state.clone().into_any().downgrade();
        // ホバーを呼び出し側が持つ（`pointer`）ときは、自分のホバーで再描画しない（両手で指すと GPUI の1つのマウスが
        // 手ごとに飛び、毎フレーム全体を再描画してしまう）。
        let tracks_hover = self.pointer.is_none();
        base = base.on_mouse_move(move |event, window, cx| {
            let bounds = hover_state.read(cx).bounds;
            let at = event.position - bounds.origin;
            let hover = rounded_contains(&outline, radius, (at.x.into(), at.y.into()));
            if tracks_hover && hover_state.read(cx).hover != hover {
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
                if tracks_hover {
                    window.refresh();
                }
            }
        });
        let press = state.clone();
        let outline = Rc::clone(&self.outline);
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
                // マウスのクリックは、押せる間に輪郭の中で押した分だけを受ける（押せないプレビューだった間の押下は使わない）。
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
        // 押した後に押せないプレビューへ再描画し、離す前に押せるボタンへ戻しても、その押下はクリックにしない。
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
        // 再描画の予約は、フレームループの代わりに毎回空にしてから確認する。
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
    /// ホバーと押下（`pointer`）を切り替えて再描画し、再描画継続を要求した（色を補間している）かを返す関数を作る。
    fn pointer_sample(
        cx: &mut gpui::TestAppContext,
        style: fn(ShapedButton) -> ShapedButton,
    ) -> (
        &mut gpui::VisualTestContext,
        impl Fn((bool, bool), &mut gpui::VisualTestContext) -> bool,
    ) {
        struct Sample(Rc<Cell<(bool, bool)>>, fn(ShapedButton) -> ShapedButton);
        impl Render for Sample {
            fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                let (hovered, pressed) = self.0.get();
                div().child(
                    (self.1)(shaped_button(
                        &Theme::DARK,
                        "sample",
                        vec![(0., 0.), (80., 0.), (80., 80.), (0., 80.)],
                        8.,
                    ))
                    .w(px(80.))
                    .h(px(80.))
                    .pointer(hovered, pressed),
                )
            }
        }
        cx.update(|cx| cx.set_global(crate::Motion::default()));
        crate::drive::hold();
        let pointer = Rc::new(Cell::new((false, false)));
        let shared = pointer.clone();
        let (view, cx) = cx.add_window_view(move |_, _| Sample(shared, style));
        cx.run_until_parked();
        let animating = move |next: (bool, bool), cx: &mut gpui::VisualTestContext| {
            cx.update(|_, cx| cx.global_mut::<crate::Motion>().animating.clear());
            pointer.set(next);
            cx.update(|_, cx| view.update(cx, |_, cx| cx.notify()));
            cx.run_until_parked();
            cx.update(|_, cx| !cx.global::<crate::Motion>().animating.is_empty())
        };
        (cx, animating)
    }
    #[gpui::test]
    fn hover_fades_but_press_changes_at_once(cx: &mut gpui::TestAppContext) {
        let (cx, animating) = pointer_sample(cx, |b| b);
        // ホバーは色を補間するため、描き続ける。押下は即座に押下の色にする。
        assert!(animating((true, false), cx));
        assert!(!animating((true, true), cx));
        // 離して戻る色も補間する。補間が終われば描き続けない。
        assert!(animating((false, false), cx));
        crate::drive::advance(std::time::Duration::from_secs(1));
        assert!(!animating((false, false), cx));
    }
    #[gpui::test]
    fn press_cuts_a_hover_fade_to_the_same_color(cx: &mut gpui::TestAppContext) {
        // ホバーと押下が同じ色（プラグインのテーマで指定できる）。
        let (cx, animating) =
            pointer_sample(cx, |b| b.colors([0x000000ff, 0xff0000ff, 0xff0000ff]));
        assert!(animating((true, false), cx));
        assert!(!animating((true, true), cx));
    }
    #[gpui::test]
    fn a_button_that_changes_its_ink_still_fades_its_fill(cx: &mut gpui::TestAppContext) {
        // 字は塗りの上で読める色を保つ（`ink_to_show`）ため、塗りはフェードで移せる。
        let (cx, animating) = pointer_sample(cx, |b| b.danger_on_hover(&Theme::LIGHT));
        assert!(animating((true, false), cx));
        assert!(!animating((true, true), cx));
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
