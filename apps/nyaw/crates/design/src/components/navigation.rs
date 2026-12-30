//! 画面の積み重ね（push 遷移）。設定の段階的開示のように、選んだ項目の詳しい画面を右から重ねて出す。
//!
//! - 積むと新しい画面が右から入り、現在の画面を左へ押し出す（2枚は隙間なく並んで一緒に動く）。戻すと逆に右へ押し戻す。
//!   積み下ろしは呼び出し側が自分の `Vec` で行い、コンポーネントは前の描画との差（増減）からアニメーションを決める。
//! - スワイプバック: 1枚以上積んでいるとき、押したまま左から右へ動かすと、指に付いて上の画面が右へ抜け、下の画面が左から引っ張られて入ってくる
//!   （戻るボタンと同じ向き。積むと右から入るので、戻すときは右へ払う）。
//!   幅の半分を越えるか、勢いよく払って離すと `on_back` を呼ぶ（呼び出し側が下ろすと、離した所から右へ抜ける）。
//!   足りなければ元に戻る。
//!   - タッチ（指のスライド = ピクセル単位のスクロール）とマウス（押したまま動かす）のどちらでも動く。
//!   - 中の要素が先に受け取って止めたもの（スライダーのハンドルなど）は奪わない。縦にスクロールする一覧は
//!     横の動きを縦に読み替えないよう `restrict_scroll_to_axis()` を付ける。
//!   - スワイプ中は子要素を覆い、離したときに下にあったボタンが押されたことにしない。
//!   - [`Navigation::without_swipe_back`] で無効化できる（ボタンだけで戻る画面。ウィザードなど）。
//! - パネルをグラブしている手（グリップ）のポインターは無視する。オーバーレイはグラブ中の手のイベントを送らず、グラブした瞬間に
//!   その手の `MouseExited` だけが届く。ボタンを押していない動き・離脱（別の手のもの）ではスワイプを止めない。
//! - [`crate::Motion`] が無ければ（テスト）動きは即座に終わる。

use std::{rc::Rc, time::Instant};

use gpui::{
    AnyElement, App, Bounds, DispatchPhase, ElementId, IntoElement, MouseButton, MouseDownEvent,
    MouseExitEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, RenderOnce, ScrollDelta,
    ScrollEvent, TouchPhase, Window, canvas, div, prelude::*, px,
};

use super::keep_drawing;
use crate::Theme;

/// スワイプと決めるまでのマウスの動き（px）。タッチは UI 層が同じだけ待ってから送ってくる。
const SLOP: f32 = 12.0;
/// 離したときにこれ以上進んでいれば戻る（幅に対する割合）。
const COMMIT: f32 = 0.5;
/// 離す直前の1イベントの右向きの移動量（px）がこれ以上なら、半分に届かなくても払ったとみなして戻る。
const FLING: f32 = 8.0;

/// 押してから離すまでのジェスチャ。
#[derive(Clone, Copy, Debug, PartialEq)]
enum Gesture {
    Idle,
    /// マウスで押した（まだスワイプと決まっていない）。押した位置。
    Pressed(Point<Pixels>),
    /// スワイプ中。上の画面の右へのずれ（px）と、直近の動き（px / イベント）。
    /// `start` はマウスのとき押した位置の x（タッチは `None`。動き量を足していく）。
    Swiping {
        offset: f32,
        velocity: f32,
        start: Option<f32>,
    },
    /// タッチのスワイプを離した後。UI 層の慣性のスクロールが続くので、次の指のスライドまで飲み込む。
    Coasting,
}

/// 上の画面の右へのずれ（幅に対する割合。0 = 定位置、1 = 抜けた）の動き。
type Slide = crate::animation::Transition;

struct State<P> {
    /// 前の描画での積み重ね。
    shown: Vec<P>,
    /// 下ろされて抜けていく途中の画面。
    leaving: Option<P>,
    slide: Slide,
    gesture: Gesture,
    /// 直近の描画での範囲。
    bounds: Bounds<Pixels>,
    /// 今の動きがスワイプから始まった（指に付いて全幅で動く。フェードしない）。抜けきるか定位置に戻るまで続く。
    swiped: bool,
    /// スワイプの候補（[`Gesture::Pressed`]）にした押下を送った VR の手（ウィンドウの入力は `None`）。
    pressed_by: Option<u8>,
}

impl<P> State<P> {
    fn width(&self) -> f32 {
        f32::from(self.bounds.size.width).max(1.0)
    }

    /// 今の上の画面のずれ（割合）と、動いているか。
    fn offset(&self, now: Instant) -> (f32, bool) {
        match self.gesture {
            Gesture::Swiping { offset, .. } => ((offset / self.width()).clamp(0.0, 1.0), false),
            _ => self.slide.at(now),
        }
    }

    /// スワイプを始められるか: 積んであり、積み下ろしの動きの途中でない。
    fn can_swipe(&self, now: Instant) -> bool {
        self.shown.len() > 1 && self.leaving.is_none() && !self.slide.at(now).1
    }

    /// 指を離した。戻るなら `true`（その場で止め、呼び出し側が下ろすのを待つ）。足りなければ元へ戻り始める。
    fn release(&mut self, now: Instant, animated: bool) -> bool {
        let Gesture::Swiping {
            offset, velocity, ..
        } = self.gesture
        else {
            return false;
        };
        self.gesture = Gesture::Idle;
        let t = (offset / self.width()).clamp(0.0, 1.0);
        self.slide = Slide::rest(t);
        let back = t >= COMMIT || (velocity >= FLING && t > 0.0);
        if !back {
            self.slide
                .go(0.0, crate::animation::Motion::Return, now, animated);
        }
        back
    }
}

type Render<P> = Rc<dyn Fn(&P, &mut Window, &mut App) -> AnyElement>;
type OnBack = Rc<dyn Fn(&mut Window, &mut App)>;

/// [`navigation`] で作る。
#[derive(IntoElement)]
pub struct Navigation<P: Clone + PartialEq + 'static> {
    id: &'static str,
    stack: Vec<P>,
    render: Render<P>,
    on_back: OnBack,
    /// 画面の地（上の画面が下の画面を隠す）。
    surface: crate::Surface,
    background: u32,
    /// 表示枠の右の角丸（px）。親の角丸に合わせる。
    right_radius: f32,
    /// 積み下ろしで画面が動く距離（幅に対する割合）を抑え、代わりに透明度を入れ替える。指に付くスワイプは常に全幅。
    fade_shift: Option<f32>,
    /// スワイプバックを受け付ける。
    swipe: bool,
    /// 画面のコンテンツが時刻によって変化している。
    changing: bool,
}

impl<P: Clone + PartialEq + 'static> Navigation<P> {
    /// 積み下ろしを、幅の `shift` 倍だけ動きながら重なって入れ替わる（フェード）動きにする。
    pub fn fading(mut self, shift: f32) -> Self {
        self.fade_shift = Some(shift);
        self
    }

    /// スワイプバックを受け付けない（ページは指に付いて動かない。戻るのはボタンだけ）。
    pub fn without_swipe_back(mut self) -> Self {
        self.swipe = false;
        self
    }

    /// 画面の子要素に渡す値（補間中の色など）が時刻によって変化している間は `true` にする。遷移中も子要素を
    /// 再利用せず、毎フレーム構築する（[`super::layer`]）。子要素が自ら再描画を要求する場合は不要。
    pub fn changing(mut self, changing: bool) -> Self {
        self.changing = changing;
        self
    }

    /// 画面の背景色（既定はパネル背景）。カードの上に配置する場合はカードの色を指定する。
    pub fn background(mut self, color: u32) -> Self {
        self.background = color;
        self
    }

    /// 表示枠の右の角を丸め、移動中の画面もその角に沿って切り抜く。
    pub fn rounded_right(mut self, radius: f32) -> Self {
        self.right_radius = radius;
        self
    }
}

/// `stack`（先頭がルート画面。空にしない）の一番上を表示する。`render` が画面1枚の子要素を構築する。
/// スワイプバックで戻るときに `on_back` が呼ばれるので、呼び出し側は `stack.pop()` する。
/// 全体は `{id}`、一番上の画面は `{id}-top`、動いている間に隣に並ぶ下の画面は `{id}-below` で指せる。
pub fn navigation<P: Clone + PartialEq + 'static>(
    theme: &Theme,
    id: &'static str,
    stack: &[P],
    render: impl Fn(&P, &mut Window, &mut App) -> AnyElement + 'static,
    on_back: impl Fn(&mut Window, &mut App) + 'static,
) -> Navigation<P> {
    assert!(!stack.is_empty(), "navigation needs a root page");
    Navigation {
        id,
        stack: stack.to_vec(),
        render: Rc::new(render),
        on_back: Rc::new(on_back),
        surface: crate::Surface {
            material: theme.surfaces.panel.material,
            accent: theme.surfaces.panel.accent,
            ..Default::default()
        },
        background: theme.background,
        right_radius: 0.0,
        fade_shift: None,
        swipe: true,
        changing: false,
    }
}

impl<P: Clone + PartialEq + 'static> RenderOnce for Navigation<P> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Navigation {
            id,
            stack,
            render,
            on_back,
            surface,
            background,
            right_radius,
            fade_shift,
            swipe,
            changing,
        } = self;
        let animated = crate::drive::animated(cx);
        let now = crate::drive::now();
        let state = window.use_keyed_state(id, cx, {
            let stack = stack.clone();
            move |_, _| State {
                shown: stack,
                leaving: None,
                slide: Slide::rest(0.0),
                gesture: Gesture::Idle,
                bounds: Bounds::default(),
                swiped: false,
                pressed_by: None,
            }
        });

        // 前の描画からの積み下ろしで動きを決める。
        let (t, moving, top, below, swiping) = state.update(cx, |s, _| {
            use crate::animation::Motion::{Page, Return};
            if stack.len() > s.shown.len() {
                // 積んだ: 右から入る。
                s.leaving = None;
                s.swiped = false;
                s.gesture = Gesture::Idle;
                s.slide = Slide::rest(1.0);
                s.slide.go(0.0, Page, now, animated);
            } else if stack.len() < s.shown.len() {
                // 下ろした: 今の位置（スワイプで離した所）から右へ抜ける。
                let (cur, _) = s.offset(now);
                s.leaving = s.shown.last().cloned();
                s.gesture = Gesture::Idle;
                s.slide = Slide::rest(cur);
                // ボタンで下ろしたとき（定位置から）は画面の動き。スワイプで離した所からは、続きを短く。
                s.slide
                    .go(1.0, if cur == 0.0 { Page } else { Return }, now, animated);
            }
            s.shown = stack.clone();
            let swiping = matches!(s.gesture, Gesture::Swiping { .. });
            let (t, moving) = s.offset(now);
            if !moving && !swiping {
                if s.leaving.take().is_some() || t == 0.0 {
                    // 抜けきった・定位置にいる。次の積み下ろしはフェードを使う。
                    s.swiped = false;
                    s.slide = Slide::rest(0.0);
                } else if t != 0.0 {
                    // 戻ると離したのに下ろされなかった。元へ戻る。
                    s.slide.go(0.0, Return, now, animated);
                }
            }
            let (t, moving) = s.offset(now);
            // (画面, 積み重ねの段)。段は要素の状態（スクロール位置など）の鍵にする。
            let n = stack.len();
            let (top, below) = match s.leaving.clone() {
                Some(p) => ((p, n), Some((stack[n - 1].clone(), n - 1))),
                None => (
                    (stack[n - 1].clone(), n - 1),
                    (t > 0.0 && n > 1).then(|| (stack[n - 2].clone(), n - 2)),
                ),
            };
            (t, moving, top, below, swiping)
        });
        if moving {
            keep_drawing(window, cx);
        }
        let (width, swiped) = {
            let s = state.read(cx);
            (s.width(), s.swiped)
        };

        // 範囲を保持し、ウィンドウ全体で入力を監視する。最初の子のため、キャプチャー段階では子要素より先、
        // バブル段階では子要素より後に呼ばれる（子要素が伝播を止めたイベントは届かない）。
        let watch = canvas(
            {
                let state = state.clone();
                move |bounds, _, cx| state.update(cx, |s, _| s.bounds = bounds)
            },
            move |_, _, window, _| {
                if !swipe {
                    return;
                }
                let s = state.clone();
                let back = on_back.clone();
                // スワイプの継続中は画面を動かすだけなので、子要素は再描画しない（[`super::layer`]）。
                let view = window.current_view();
                window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
                    let ScrollDelta::Pixels(d) = e.delta else {
                        return;
                    };
                    let (dx, dy) = (f32::from(d.x), f32::from(d.y));
                    let now = crate::drive::now();
                    let gesture = s.read(cx).gesture;
                    match (phase, gesture, e.touch_phase) {
                        // スワイプ中・離した後の慣性は子要素へ伝播させない。
                        (DispatchPhase::Capture, Gesture::Swiping { .. }, TouchPhase::Ended) => {
                            cx.stop_propagation();
                            let animated = crate::drive::animated(cx);
                            let go = s.update(cx, |s, _| {
                                let go = s.release(now, animated);
                                s.gesture = Gesture::Coasting;
                                go
                            });
                            if go {
                                back(window, cx);
                            }
                            window.refresh();
                        }
                        (DispatchPhase::Capture, Gesture::Swiping { .. }, _) => {
                            cx.stop_propagation();
                            s.update(cx, |s, _| {
                                if let Gesture::Swiping {
                                    offset, velocity, ..
                                } = &mut s.gesture
                                {
                                    *offset = (*offset + dx).max(0.0);
                                    *velocity = *velocity * 0.5 + dx * 0.5;
                                }
                            });
                            window.redraw_view(view);
                        }
                        (DispatchPhase::Capture, Gesture::Coasting, TouchPhase::Ended) => {
                            cx.stop_propagation();
                        }
                        (DispatchPhase::Capture, Gesture::Coasting, _) => {
                            s.update(cx, |s, _| s.gesture = Gesture::Idle);
                        }
                        // 指のスライドの始まりが右向き（左から右）なら奪う（中の要素が止めていなければ）。
                        (DispatchPhase::Bubble, Gesture::Idle, TouchPhase::Started)
                            if dx > dy.abs()
                                && s.read(cx).bounds.contains(&e.position)
                                && s.read(cx).can_swipe(now) =>
                        {
                            cx.stop_propagation();
                            s.update(cx, |s, _| {
                                s.swiped = true;
                                s.gesture = Gesture::Swiping {
                                    offset: dx,
                                    velocity: 0.0,
                                    start: None,
                                }
                            });
                            window.refresh();
                        }
                        _ => {}
                    }
                });
                let st = state.clone();
                window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                    let now = crate::drive::now();
                    // 行を掴んだ手の押下は、その手が動く前でもスワイプの候補から外す（ほかの手の押下を候補にできる）。
                    let window_id = window.window_handle().window_id();
                    let s = st.read(cx);
                    if matches!(s.gesture, Gesture::Pressed(_))
                        && super::reorder::Claimed::holds(window_id, s.pressed_by, cx)
                    {
                        st.update(cx, |s, _| s.gesture = Gesture::Idle);
                    }
                    let s = st.read(cx);
                    if phase == DispatchPhase::Bubble
                        && e.button == MouseButton::Left
                        && matches!(s.gesture, Gesture::Idle | Gesture::Coasting)
                        && s.bounds.contains(&e.position)
                        && s.can_swipe(now)
                    {
                        let hand = super::reorder::source(cx);
                        st.update(cx, |s, _| {
                            s.gesture = Gesture::Pressed(e.position);
                            s.pressed_by = hand;
                        });
                    }
                });
                let st = state.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                    // ボタンを押していない移動は別の手のもの（GPUI のマウスは1つ）。押している間のみ処理する。
                    if phase != DispatchPhase::Capture
                        || e.pressed_button != Some(MouseButton::Left)
                    {
                        return;
                    }
                    // 一覧の行を長押しして掴んだ（[`super::reorder::Claimed`]）。その手の押下はスワイプにせず、その手の動きも
                    // 見ない。ほかの手の押下は、そのままスワイプにできる。
                    let window_id = window.window_handle().window_id();
                    let s = st.read(cx);
                    if super::reorder::Claimed::holds(window_id, s.pressed_by, cx) {
                        if matches!(s.gesture, Gesture::Pressed(_)) {
                            st.update(cx, |s, _| s.gesture = Gesture::Idle);
                        }
                        return;
                    }
                    if super::reorder::Claimed::holds(window_id, super::reorder::source(cx), cx) {
                        return;
                    }
                    let x = f32::from(e.position.x);
                    match st.read(cx).gesture {
                        Gesture::Pressed(at) => {
                            let d = e.position - at;
                            let (dx, dy) = (f32::from(d.x), f32::from(d.y));
                            if dx.hypot(dy) <= SLOP {
                                return;
                            }
                            st.update(cx, |s, _| {
                                s.gesture = if dx > dy.abs() {
                                    s.swiped = true;
                                    Gesture::Swiping {
                                        offset: dx,
                                        velocity: 0.0,
                                        start: Some(f32::from(at.x)),
                                    }
                                } else {
                                    // 右向きでない動きでは諦めず、ここを起点に置き直して右への動きを待つ。長押しの間の
                                    // 手ブレや、手ブレ抑えで遅れたレーザーが手に追いつく分で、最初の動きが右とは限らない。
                                    Gesture::Pressed(e.position)
                                }
                            });
                            window.refresh();
                        }
                        Gesture::Swiping {
                            offset,
                            start: Some(start),
                            ..
                        } => {
                            cx.stop_propagation();
                            let next = (x - start).max(0.0);
                            st.update(cx, |s, _| {
                                if let Gesture::Swiping {
                                    offset: o,
                                    velocity,
                                    ..
                                } = &mut s.gesture
                                {
                                    *velocity = *velocity * 0.5 + (next - offset) * 0.5;
                                    *o = next;
                                }
                            });
                            window.redraw_view(view);
                        }
                        _ => {}
                    }
                });
                // 離した・押したまま外れた（その手でパネルを掴んだ）。外れたのが押していない手なら別の手なので続ける。
                let release = {
                    let (st, back) = (state.clone(), on_back.clone());
                    move |window: &mut Window, cx: &mut App| {
                        let s = st.read(cx);
                        match s.gesture {
                            Gesture::Pressed(_) => st.update(cx, |s, _| s.gesture = Gesture::Idle),
                            Gesture::Swiping { start: Some(_), .. } => {
                                let animated = crate::drive::animated(cx);
                                let now = crate::drive::now();
                                if st.update(cx, |s, _| s.release(now, animated)) {
                                    back(window, cx);
                                }
                                window.refresh();
                            }
                            _ => {}
                        }
                    }
                };
                let (up, st_up, st_exit) = (release.clone(), state.clone(), state.clone());
                // 行を掴んだ手を離した（パネルを外れた）ら、その掴みも解く。一覧が描かれなくなって（ほかの手でページを
                // 移ったなど）一覧が離しを受け取れなくても、次の戻るスワイプを止めない。ジェスチャを終えるのは、それを
                // 始めた手の離し（外れ）だけ（ほかの手で行を掴んだまま、別の手でスワイプしている）。
                window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && e.button == MouseButton::Left {
                        let (window_id, hand) = (
                            window.window_handle().window_id(),
                            super::reorder::source(cx),
                        );
                        super::reorder::Claimed::release(window_id, hand, cx);
                        if st_up.read(cx).pressed_by == hand {
                            up(window, cx);
                        }
                    }
                });
                window.on_mouse_event(move |e: &MouseExitEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture
                        && e.pressed_button == Some(MouseButton::Left)
                    {
                        let hand = super::reorder::source(cx);
                        // マウスはウィンドウの外でも一覧が追い続けるので、外れたのが VR の手のときだけ解く。
                        if hand.is_some() {
                            let window_id = window.window_handle().window_id();
                            super::reorder::Claimed::release(window_id, hand, cx);
                        }
                        if st_exit.read(cx).pressed_by == hand {
                            release(window, cx);
                        }
                    }
                });
            },
        )
        .absolute()
        .size_full();

        let page = |p: &P, level: usize, x: f32, alpha: f32, window: &mut Window, cx: &mut App| {
            let (p, render) = (p.clone(), render.clone());
            let content = super::layer(
                // 同じビューに積み重ねを2つ配置しても、画面を取り違えない。
                (ElementId::from((id, level)), "content"),
                (moving || swiping) && !changing,
                move |window, cx| render(&p, window, cx),
                window,
                cx,
            );
            let mut d = div()
                .id(("nav-page", level))
                .absolute()
                .top_0()
                .bottom_0()
                .w_full()
                .left(px(x))
                .rounded_r(px(right_radius))
                .when(background != 0, |d| surface.apply(d, background, 0.0))
                .child(content);
            if alpha < 1.0 {
                d = d.opacity(alpha);
            }
            d
        };
        // フェードの動きは積み下ろしだけ（スワイプは指に付いて全幅で動く）。
        let fade = fade_shift.filter(|_| !swiped && !swiping);
        let (top_x, below_x, top_a, below_a) = match fade {
            Some(shift) => {
                let d = shift * width;
                (t * d, -(1.0 - t) * d, 1.0 - t, t)
            }
            None => (t * width, -(1.0 - t) * width, 1.0, 1.0),
        };
        let mut root = div()
            .id(id)
            .debug_selector(move || id.into())
            .relative()
            .size_full()
            .overflow_hidden()
            .rounded_r(px(right_radius))
            .clip_rounded()
            .child(watch);
        if let Some((b, level)) = &below {
            // 下の画面は上の画面の隣に並ぶ（押し出す・引っ張る）。上の画面が抜けきると定位置。
            root = root.child(
                page(b, *level, below_x, below_a, window, cx)
                    .debug_selector(move || format!("{id}-below")),
            );
        }
        let (top, level) = top;
        root = root.child(
            page(&top, level, top_x, top_a, window, cx).debug_selector(move || format!("{id}-top")),
        );
        if swiping {
            // スワイプ中は子要素を覆う（離したときにボタンの上でもクリック扱いにせずホバーを消す）。
            root = root.child(div().id("nav-shield").absolute().size_full().occlude());
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(width: f32, offset: f32, velocity: f32) -> State<u8> {
        State {
            shown: vec![0, 1],
            leaving: None,
            slide: Slide::rest(0.0),
            gesture: Gesture::Swiping {
                offset,
                velocity,
                start: None,
            },
            bounds: Bounds::new(Point::default(), gpui::size(px(width), px(100.0))),
            swiped: true,
            pressed_by: None,
        }
    }

    #[test]
    fn release_goes_back_past_half_or_on_a_fling() {
        let now = Instant::now();
        assert!(state(400.0, 210.0, 0.0).release(now, false));
        assert!(state(400.0, 40.0, FLING).release(now, false), "fling");
        let mut s = state(400.0, 150.0, 1.0);
        assert!(!s.release(now, false), "too short");
        assert_eq!(s.slide.at(now), (0.0, false), "snaps back");
        assert_eq!(s.gesture, Gesture::Idle);
    }

    #[test]
    fn root_page_cannot_be_swiped() {
        let now = Instant::now();
        let mut s = state(400.0, 0.0, 0.0);
        assert!(s.can_swipe(now));
        s.shown = vec![0];
        assert!(!s.can_swipe(now));
    }

    #[test]
    fn slide_eases_toward_its_target() {
        let now = Instant::now();
        let mut s = Slide::rest(1.0);
        s.go(0.0, crate::animation::Motion::Enter, now, true);
        let (t, moving) = s.at(now + std::time::Duration::from_millis(50));
        assert!(moving && t > 0.0 && t < 1.0, "{t}");
        assert_eq!(s.at(now + std::time::Duration::from_secs(1)), (0.0, false));
        s.go(1.0, crate::animation::Motion::Return, now, false);
        assert_eq!(s.at(now), (1.0, false), "no motion: instant");
    }
}
