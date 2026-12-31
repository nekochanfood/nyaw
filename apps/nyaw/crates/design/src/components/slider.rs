//! スライダー。軸（既定は横、[`Slider::vertical`] で縦）に沿ってハンドルをつかんで動かす。値は 0..=1。
//!
//! - グラブしたら、ポインターがスライダーやパネルの外へ出ても離すまで追従する（ウィンドウ全体で移動とボタン離しを監視する）。
//!   離したのに通知が来なかったときは、ボタンを押していない移動イベントが来た時点で離したとみなす。
//! - VR ではハンドトラッキングやコントローラーの入力のうち、グラブした側（左右いずれか）の入力だけで追従・解放する。その手がパネルを指せなくなった（追跡が切れた等）ときも解放する。
//! - ハンドルを押すと値は動かさずにグラブする。溝を押すとハンドルがそこへ移り、そのままグラブする。値はポインターの絶対位置から
//!   決まり、相対的な移動量では動かさない。
//! - タッチ操作でも長押しを待たずに押下する（`press::immediate`）。グラブ中は、その手のレーザーを隠し、
//!   同じウィンドウの他の要素はポインターに反応しない。
//! - 指のスライド: 押下より先にスクロールとして届く入力（届く位置は押した所に固定）は、ハンドルの上で始まったものだけが
//!   ハンドルを動かし、外側のスクロールやスクロールバーへは流さない。動き量は始点からの合計を指の位置とみなし、
//!   ハンドルが指に付いてくる（行き過ぎても指が戻れば戻る）。ハンドル以外の場所のスクロールはそのままページへ流れる。
//! - ハンドルは端が半円の横長で、幅は高さの黄金比倍（縦のスライダーでも向きは同じ）。
//! - ハンドルにホバーしているかグラブしている間は、ハンドルの周囲にリングを表示する。リングは太さが変わって、ハンドルの縁から外へ広がり、
//!   縁へ引っ込む。
//! - 効果音（`design::cue`）: ハンドルに触れるとホバー音、つかむ・離すでそれぞれの音、動かして目盛りを越えるたびに刻み音。
//! - 埋まった側（始点からハンドルまで）は `accent_solid`、残りは色を付けない。
//! - シークバー用の見た目（[`Slider::seek`]）では、指していない間はハンドルの無い無彩色のバーにする。バーのどこかを指すか
//!   つかむと、ハンドルが現れ、埋まった側にアクセント色が付いて、ふつうのスライダーになる。

use gpui::{
    App, Bounds, BoxShadow, IntoElement, MouseButton, MouseDownEvent, MouseExitEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, RenderOnce, ScrollDelta, ScrollEvent,
    SharedString, TouchPhase, Window, anchored, canvas, deferred, div, prelude::*, px, relative,
    rgba,
};
use std::rc::Rc;

use super::source;
use crate::{
    Theme,
    animation::{Motion, Transition},
    cue::{self, Cue, TICKS},
    drive, press, radius,
};

/// ハンドルの高さ。
pub(super) const HANDLE: f32 = 20.0;
/// ハンドルの幅（高さの黄金比倍）。
pub(super) const HANDLE_WIDTH: f32 = HANDLE * std::f32::consts::GOLDEN_RATIO;
/// スライダーの軸に沿った長さの下限（ハンドルの可動範囲が無くならない長さ）。
pub(super) const MIN_LENGTH: f32 = HANDLE_WIDTH * 2.0;
/// 溝の太さ。
const GROOVE: f32 = 6.0;
/// ホバー中・グラブ中のハンドルの周囲のリングの太さ。
const HALO: f32 = 5.0;
/// シークバーの、押せる範囲の高さ。
const SEEK_HEIGHT: f32 = 32.0;
/// シークバーのハンドルが現れ始めるときの大きさ（割合）。
const SEEK_HANDLE_FROM: f32 = 0.5;

#[derive(Clone, Copy)]
struct State {
    /// 直近の描画での、スライダー全体の範囲。
    bounds: Bounds<Pixels>,
    /// グラブ中（ハンドルの中心からポインターまでの px）。
    grab: Option<f32>,
    /// つかんだ手（[`source`]）。
    hand: Option<u8>,
    /// 指のスライド中: (始めたときのハンドルの中心, 始点からの指の移動量の合計)。
    slide: Option<(f32, f32)>,
    /// 現在の値（同一フレーム内で連続して届く入力が、再描画前の値に戻らないよう保持する）。
    value: f32,
    /// ハンドルに触れている。
    hovered: bool,
    /// リングの出具合 0..=1。
    halo: Transition,
    /// シークバーのどこかを指しているかと、スライダーの見た目への変わり具合 0..=1。
    over: bool,
    reveal: Transition,
}

type OnChange = Rc<dyn Fn(f32, &mut Window, &mut App)>;
type OnRelease = Rc<dyn Fn(f32, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Slider {
    id: SharedString,
    value: f32,
    vertical: bool,
    /// 軸に沿った長さ（px）。`None` は親いっぱい（[`Slider::fill`]）。
    length: Option<f32>,
    /// 空いた側（まだ埋まっていない溝）。
    track_style: crate::Surface,
    knob_style: crate::Surface,
    groove: u32,
    fill: u32,
    knob: u32,
    /// シークバー用の見た目のとき、指していない間の埋まった側の色。
    seek: Option<u32>,
    on_change: OnChange,
    on_release: Option<OnRelease>,
}

/// `value`（0..=1）を軸に沿って動かすスライダー。動かすたびに `on_change` が新しい値で呼ばれる。
/// 全体は `{id}`、ハンドルは `{id}-handle` で指せる。
pub fn slider(
    theme: &Theme,
    id: impl Into<SharedString>,
    value: f32,
    on_change: impl Fn(f32, &mut Window, &mut App) + 'static,
) -> Slider {
    Slider {
        id: id.into(),
        value: value.clamp(0.0, 1.0),
        vertical: false,
        length: Some(200.0),
        track_style: theme.surfaces.track,
        knob_style: theme.surfaces.knob,
        groove: theme.groove,
        fill: theme.accent_solid,
        // つまみはどのテーマでも白（カードの色に紛れないよう、影で縁取る）。ホバー時もグラブ時も色は変えず、周囲のリングで示す。
        knob: crate::scale::WHITE,
        seek: None,
        on_change: Rc::new(on_change),
        on_release: None,
    }
}

impl Slider {
    /// 縦にする（値0が下）。
    pub fn vertical(mut self) -> Self {
        self.vertical = true;
        self
    }

    /// 軸に沿った長さ（px）。
    pub fn length(mut self, length: f32) -> Self {
        self.length = Some(length.max(MIN_LENGTH));
        self
    }

    /// 軸に沿って親いっぱいに広がる（ハンドルが動ける最小の長さは保つ。横に並べるなら `div().flex_1()` などに入れる）。
    pub fn fill(mut self) -> Self {
        self.length = None;
        self
    }

    /// シークバー用の見た目にする（横だけ。親いっぱいに広がる）。画像の上にも置けるよう、溝は文字の色を薄めて描く。
    pub fn seek(mut self, theme: &Theme) -> Self {
        self.track_style = crate::Surface::default();
        self.groove = theme.neutral_text_low & !0xff | 0x55;
        self.seek = Some(theme.neutral_text);
        self.vertical = false;
        self.fill()
    }

    /// ハンドルを離したときに、そのときの値で呼ぶ（グラブ操作・指スライドのどちらでも、1回の操作に1回）。ドラッグ中は
    /// 表示のみ更新し、確定した値を離したときに反映したい場合に使う（確定すると配置が変わる要素など）。
    pub fn on_release(mut self, on_release: impl Fn(f32, &mut Window, &mut App) + 'static) -> Self {
        self.on_release = Some(Rc::new(on_release));
        self
    }
}

/// 軸に沿った長さ（描いた範囲から。親いっぱいのときも実際の長さ）。
fn span(b: &Bounds<Pixels>, vertical: bool) -> f32 {
    f32::from(if vertical {
        b.size.height
    } else {
        b.size.width
    })
}

/// スライダーの始点（横は左端、縦は下端）から測ったポインターの位置。
fn along(b: &Bounds<Pixels>, vertical: bool, p: Point<Pixels>) -> f32 {
    if vertical {
        f32::from(b.origin.y + b.size.height - p.y)
    } else {
        f32::from(p.x - b.origin.x)
    }
}

/// 軸に沿ったハンドルの長さ。
fn extent(vertical: bool) -> f32 {
    if vertical { HANDLE } else { HANDLE_WIDTH }
}

/// 長さ `length` のスライダーで、値が `value` のときのハンドルの中心（始点から）。
fn center(length: f32, vertical: bool, value: f32) -> f32 {
    extent(vertical) / 2.0 + value * (length - extent(vertical))
}

/// ハンドルの中心が `along` にあるときの値。
fn value_at(length: f32, vertical: bool, along: f32) -> f32 {
    ((along - extent(vertical) / 2.0) / (length - extent(vertical))).clamp(0.0, 1.0)
}

/// 値がいる目盛り（0..=[`TICKS`]）。
fn tick(value: f32) -> u8 {
    (value * f32::from(TICKS)).round() as u8
}

impl RenderOnce for Slider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Slider {
            id,
            value,
            vertical,
            length,
            track_style,
            knob_style,
            groove: groove_color,
            fill,
            knob,
            seek,
            on_change,
            on_release,
        } = self;
        let state = window.use_keyed_state(id.clone(), cx, |_, _| State {
            bounds: Bounds::default(),
            grab: None,
            hand: None,
            slide: None,
            value: 0.0,
            hovered: false,
            halo: Transition::rest(0.0),
            over: false,
            reveal: Transition::rest(0.0),
        });
        // 離した（グラブ・スライドが終了した）ことを通知する。
        let released = {
            let state = state.clone();
            move |window: &mut Window, cx: &mut App| {
                cue::emit(Cue::Release, window, cx);
                if let Some(on_release) = &on_release {
                    let value = state.read(cx).value;
                    on_release(value, window, cx)
                }
            }
        };
        let (now, animated) = (drive::now(), drive::animated(cx));
        // つかんでいる間は自分の値が正（呼び出し側が反映するまでの間に戻らない）。
        let (shown, grabbed, hovered, (halo, spreading), (reveal, revealing)) =
            state.update(cx, |s, _| {
                if s.grab.is_none() {
                    s.value = value;
                }
                let (to, motion) = if s.hovered || s.grab.is_some() {
                    (1.0, Motion::Enter)
                } else {
                    (0.0, Motion::Exit)
                };
                s.halo.go(to, motion, now, animated);
                let (to, motion) = if s.over || s.grab.is_some() || s.slide.is_some() {
                    (1.0, Motion::Enter)
                } else {
                    (0.0, Motion::Exit)
                };
                s.reveal.go(to, motion, now, animated);
                let reveal = if seek.is_some() {
                    s.reveal.at(now)
                } else {
                    (1.0, false)
                };
                (s.value, s.grab.is_some(), s.hovered, s.halo.at(now), reveal)
            });
        // シークバーは、指していない間は文字の色で埋める。
        let filled_color = seek.map_or(fill, |rest| super::mix(rest, fill, reveal));
        let knob_state = if grabbed {
            2.0
        } else if hovered {
            1.0
        } else {
            0.0
        };
        if spreading || revealing {
            drive::keep_drawing(window, cx);
        }

        // 値を変える（変わったときだけ通知する）。
        let set = {
            let (state, on_change) = (state.clone(), on_change.clone());
            move |v: f32, window: &mut Window, cx: &mut App| {
                let v = v.clamp(0.0, 1.0);
                let old = state.update(cx, |s, _| std::mem::replace(&mut s.value, v));
                if old != v {
                    if tick(old) != tick(v) {
                        cue::emit(Cue::Tick(tick(v)), window, cx);
                    }
                    on_change(v, window, cx);
                }
                window.refresh();
            }
        };

        // グラブを開始する（ハンドルの中心からポインターまでが `offset` px）。グラブ中の押下は受けない（同じ tick に両手が
        // 押すと、覆いが描かれる前に2つ目が届く）。開始したら `true`。
        let begin = {
            let state = state.clone();
            move |offset: f32, window: &mut Window, cx: &mut App| {
                cx.stop_propagation();
                if state.read(cx).grab.is_some() {
                    return false;
                }
                let hand = source(cx);
                state.update(cx, |s, _| (s.grab, s.hand) = (Some(offset), hand));
                cue::emit(Cue::Grab, window, cx);
                press::grabbed(cx);
                window.refresh();
                true
            }
        };
        // ハンドルをグラブする。ポインターがハンドルの中心からずれていた分は保つ（グラブした瞬間に値は動かない）。
        let press = {
            let (state, begin) = (state.clone(), begin.clone());
            move |e: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                let (b, v) = {
                    let s = state.read(cx);
                    (s.bounds, s.value)
                };
                let center = center(span(&b, vertical), vertical, v);
                begin(along(&b, vertical, e.position) - center, window, cx);
            }
        };
        // 溝を押したら、ハンドルの中心をそこへ移してつかむ。
        let jump = {
            let (state, set) = (state.clone(), set.clone());
            move |e: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                let b = state.read(cx).bounds;
                if begin(0.0, window, cx) {
                    let at = along(&b, vertical, e.position);
                    set(value_at(span(&b, vertical), vertical, at), window, cx);
                }
            }
        };
        // 指のスライド（ハンドルの上で始まったもの）。ホイールの目盛りはページへ流す。
        let slide = {
            let (state, set, released) = (state.clone(), set.clone(), released.clone());
            move |e: &ScrollEvent, window: &mut Window, cx: &mut App| {
                let ScrollDelta::Pixels(d) = e.delta else {
                    return;
                };
                // 始まりはハンドルの上だけ。届く位置は押した所に固定でハンドルは指から先へ動くので、始まった後は全体で受ける。
                let (b, v, sliding) = {
                    let s = state.read(cx);
                    (s.bounds, s.value, s.slide.is_some())
                };
                let length = span(&b, vertical);
                let from_center = along(&b, vertical, e.position) - center(length, vertical, v);
                if !sliding && from_center.abs() > extent(vertical) / 2.0 {
                    return;
                }
                cx.stop_propagation();
                match e.touch_phase {
                    TouchPhase::Started | TouchPhase::Moved => {
                        if !sliding {
                            cue::emit(Cue::Grab, window, cx);
                        }
                        let d = f32::from(if vertical { -d.y } else { d.x });
                        let (base, moved) = state.update(cx, |s, _| {
                            let (base, moved) =
                                s.slide.unwrap_or((center(length, vertical, s.value), 0.0));
                            s.slide = Some((base, moved + d));
                            (base, moved + d)
                        });
                        set(value_at(length, vertical, base + moved), window, cx);
                    }
                    _ => {
                        // 離した後の惰性でも届くので、滑らせていたときだけ通知する。
                        if state.update(cx, |s, _| s.slide.take()).is_some() {
                            released(window, cx);
                        }
                    }
                }
            }
        };

        // ハンドルに触れたら鳴らす。つかんでいる間は下の `watch` が指したままにする。
        let handle_id: SharedString = format!("{id}-handle").into();
        let touch = {
            let (state, id) = (state.clone(), handle_id.clone());
            move |window: &mut Window, cx: &mut App| {
                if state.read(cx).grab.is_none() {
                    cue::hover(&id, window, cx);
                }
            }
        };
        let hover = {
            let (state, touch) = (state.clone(), touch.clone());
            move |hovered: &bool, window: &mut Window, cx: &mut App| {
                state.update(cx, |s, _| s.hovered = *hovered);
                if *hovered {
                    touch(window, cx);
                }
                window.refresh();
            }
        };

        // 長さが決まっていなくても描けるよう、位置は割合で置く。ハンドルの中心が動く範囲（両端からハンドルの半分だけ内側）を
        // `travel` とし、その中で始点から値の割合までを `done`（埋まった側。始点の端まで伸ばす）にして、ハンドルは
        // `done` の終わり（= ハンドルの中心）に置く。シークバーは、指していない間は内側に寄せず、値の割合の所まで埋める。
        let half = px(extent(vertical) / 2.0 * reveal);
        let rest = relative(1.0 - shown);
        let cross = match (vertical, seek) {
            (true, _) => HANDLE_WIDTH,
            (false, None) => HANDLE,
            (false, Some(_)) => SEEK_HEIGHT,
        };
        // シークバーのハンドルは、大きくなりながら現れる。
        let scale = SEEK_HANDLE_FROM + (1.0 - SEEK_HANDLE_FROM) * reveal;
        let (width, height) = (HANDLE_WIDTH * scale, HANDLE * scale);
        let groove = (cross - GROOVE) / 2.0;
        // ハンドル外側のリング。影の広がりは角丸が追従せず、全体の角丸もスーパーエリプスなので、円の枠で描画する。
        // 内側の縁はハンドルの縁に付けたまま、太さだけを変える。
        let spread = HALO * halo;
        let ring = (spread > 0.0).then(|| {
            div()
                .debug_selector({
                    let n = format!("{handle_id}-halo");
                    move || n
                })
                .absolute()
                .top(px(-spread - 1.0))
                .left(px(-spread - 1.0))
                .w(px(width + spread * 2.0))
                .h(px(height + spread * 2.0))
                .rounded(px(radius::FULL))
                .circular_corners()
                .border(px(spread))
                .border_color(rgba((fill & !0xff) | 0x59))
        });
        let mut track = div()
            .absolute()
            .rounded(px(radius::FULL))
            .map(|d| track_style.apply(d, groove_color, 0.0));
        let mut travel = div().absolute();
        let mut done = div().absolute();
        let mut filled = div()
            .absolute()
            .rounded(px(radius::FULL))
            .bg(rgba(filled_color));
        let mut handle = div()
            .id(handle_id.clone())
            .debug_selector({
                let n = handle_id.clone();
                move || n.to_string()
            })
            .absolute()
            .w(px(width))
            .h(px(height))
            .when(reveal < 1.0, |d| d.opacity(reveal))
            .rounded(px(radius::FULL))
            .circular_corners()
            .border_1()
            .border_color(rgba(0x0000001f))
            .shadow(vec![BoxShadow {
                color: gpui::hsla(0.0, 0.0, 0.0, 0.25),
                offset: gpui::point(px(0.0), px(1.0)),
                blur_radius: px(4.0),
                spread_radius: px(0.0),
                inset: false,
            }])
            .map(|d| knob_style.apply(d, knob, knob_state))
            .children(ring)
            .on_mouse_down(MouseButton::Left, press)
            .on_mouse_move(move |_, window, cx| touch(window, cx))
            .on_hover(hover);
        if vertical {
            track = track.left(px(groove)).w(px(GROOVE)).top_0().bottom_0();
            travel = travel.left_0().right_0().top(half).bottom(half);
            done = done.left_0().right_0().bottom(-half).top(rest);
            filled = filled.left(px(groove)).w(px(GROOVE)).top_0().bottom_0();
            handle = handle.left_0().top(px(-height / 2.0));
        } else {
            track = track.top(px(groove)).h(px(GROOVE)).left_0().right_0();
            travel = travel.top_0().bottom_0().left(half).right(half);
            done = done.top_0().bottom_0().left(-half).right(rest);
            filled = filled.top(px(groove)).h(px(GROOVE)).left_0().right_0();
            handle = handle
                .top(px((cross - height) / 2.0))
                .right(px(-width / 2.0));
        }

        // 範囲を保持し、グラブ中はウィンドウのどこでもポインターに追従する（パネルの外でも維持）。
        let watch = {
            let state = state.clone();
            canvas(
                {
                    let state = state.clone();
                    move |bounds, _, cx| state.update(cx, |s, _| s.bounds = bounds)
                },
                move |_, _, window, _| {
                    let (s, set, lost) = (state.clone(), set.clone(), released.clone());
                    let handle_id = handle_id.clone();
                    // VR ではハンドトラッキングの入力を含め、グラブ中の側（左右いずれか）の入力時のみ位置を返す（もう一方の手の移動や離しは無視する）。
                    let held =
                        |state: &State, cx: &App| state.grab.filter(|_| state.hand == source(cx));
                    window.on_mouse_event(move |e: &MouseMoveEvent, _, window, cx| {
                        let Some(grab) = held(s.read(cx), cx) else {
                            return;
                        };
                        if e.pressed_button != Some(MouseButton::Left) {
                            s.update(cx, |s, _| s.grab = None);
                            lost(window, cx);
                            window.refresh();
                            return;
                        }
                        // ハンドルはポインターに遅れて追従するため、ホバー音を繰り返さないよう指したままにする。
                        cue::hold(&handle_id, window, cx);
                        let b = s.read(cx).bounds;
                        let p = along(&b, vertical, e.position);
                        set(value_at(span(&b, vertical), vertical, p - grab), window, cx);
                    });
                    let (s, exited) = (state.clone(), released.clone());
                    window.on_mouse_event(move |_: &MouseExitEvent, _, window, cx| {
                        // ウィンドウの外へ出ただけのマウスは追従し続ける。手は、パネルを失うと離しが届かない。
                        if source(cx).is_some() && held(s.read(cx), cx).is_some() {
                            s.update(cx, |s, _| s.grab = None);
                            exited(window, cx);
                            window.refresh();
                        }
                    });
                    let (s, released) = (state.clone(), released.clone());
                    window.on_mouse_event(move |e: &MouseUpEvent, _, window, cx| {
                        if e.button == MouseButton::Left && held(s.read(cx), cx).is_some() {
                            s.update(cx, |s, _| s.grab = None);
                            released(window, cx);
                            window.refresh();
                        }
                    });
                },
            )
            .absolute()
            .size_full()
        };

        let root = div()
            .id(id.clone())
            .debug_selector(move || id.to_string())
            .relative()
            .flex_none();
        let root = match (vertical, length) {
            (false, Some(l)) => root.w(px(l)).h(px(HANDLE)),
            (false, None) => root.w_full().min_w(px(MIN_LENGTH)).h(px(cross)),
            (true, Some(l)) => root.w(px(HANDLE_WIDTH)).h(px(l)),
            (true, None) => root.w(px(HANDLE_WIDTH)).h_full().min_h(px(MIN_LENGTH)),
        };
        // つかんでいる間は、ウィンドウ全体を覆って、ほかの要素がホバーやスクロールに反応しないようにする
        // （追従と離しはウィンドウ全体の `watch` が受けるので、覆っても届く）。
        let shield = grabbed.then(|| {
            let size = window.viewport_size();
            let cover = div().w(size.width).h(size.height).occlude();
            deferred(anchored().position(Point::default()).child(cover)).with_priority(usize::MAX)
        });

        // シークバーのどこかを指したら、スライダーの見た目にする。
        let root = root.when(seek.is_some(), |d| {
            let state = state.clone();
            d.on_hover(move |over: &bool, window, cx| {
                state.update(cx, |s, _| s.over = *over);
                window.refresh();
            })
        });

        root.children(shield)
            .on_mouse_down(MouseButton::Left, jump)
            .on_mouse_move(|_, _, cx| press::immediate(cx))
            .on_scroll(slide)
            .child(track)
            .child(travel.child(done.child(filled).when(reveal > 0.0, |d| d.child(handle))))
            .child(watch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_spans_the_handle_travel() {
        // ハンドルの中心が端から軸に沿った長さの半分だけ内側にあるとき、0と1。
        for vertical in [false, true] {
            let half = extent(vertical) / 2.0;
            assert_eq!(value_at(200.0, vertical, half), 0.0);
            assert_eq!(value_at(200.0, vertical, 200.0 - half), 1.0);
            assert_eq!(value_at(200.0, vertical, -50.0), 0.0);
            assert_eq!(value_at(200.0, vertical, 900.0), 1.0);
            assert!((value_at(200.0, vertical, 100.0) - 0.5).abs() < 1e-6);
        }
    }
}
