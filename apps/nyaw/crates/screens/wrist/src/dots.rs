//! ページの点: 並べた画面の数と、出している画面を示す。見た目と操作は bettaworx/ciel の Lightbox の点と同じで、黒い帯に
//! 白い点を並べ、出している画面の点だけ横に伸ばす。押すか、帯をなぞると、その位置の画面に切り替わる。画面をスワイプすると
//! 縁の外から滑り込み、スワイプと点の操作が [`HIDE_AFTER`] 無ければ縁の外へ隠れる。
//!
//! 帯と点は、文字盤の下側の縁に沿って曲げる。画面が増えたら帯は [`MAX_SPAN`] まで伸び、それ以上は点と余白を一緒に縮めて収める
//! （円の外へも、再生中の画面のボタンの上へも出ない）。

use std::f32::consts::TAU;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use design::animation::{Motion, Transition};
use design::dial::{Pen, fade};
use design::{drive, press};
use gpui::{
    Bounds, Context, DispatchPhase, Div, MouseButton, MouseDownEvent, MouseExitEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, SharedString, Task, Window, canvas, div,
    prelude::*,
};

use super::{Wrist, face::BASE};

/// 操作が無くなってから隠すまでの長さ。
pub(super) const HIDE_AFTER: Duration = Duration::from_millis(2500);
/// 出入り、点の伸び縮み、明るさの動き。
const MOTION: Motion = Motion::Hop;
/// 帯の中心線の、文字盤の中心からの距離と、押せる範囲の太さ（px）。見た目の帯はこれより細い。
const RADIUS: f32 = 166.0;
const HIT: f32 = 48.0;
/// 点の太さ、出している画面の点の長さ、点どうしの間隔、点の周りの余白（px。余白は帯の上下と両端で同じ）。
const DOT: f32 = 10.0;
const PILL: f32 = 26.0;
const GAP: f32 = 10.0;
const MARGIN: f32 = 12.0;
/// 帯の長さの上限（周の割合）。これより長いと、画面の下の方に置いたボタンに重なる。
const MAX_SPAN: f32 = 0.26;
/// 帯の黒と、点の白の濃さ（通常、指している間、出している画面）。
const GROUND: f32 = 0.6;
const REST: f32 = 0.4;
const HOVER: f32 = 0.8;
const WHITE: u32 = 0xffffffff;
const BLACK: u32 = 0x000000ff;

/// 点1つの、伸び（0が円、1が [`PILL`]）と明るさ。
struct Dot {
    wide: Transition,
    lit: Transition,
}

pub(super) struct Dots {
    /// どこまで出たか（0が縁の外、1が定位置）。
    shown: Transition,
    dots: Vec<Dot>,
    /// 指している点。
    hover: Option<usize>,
    /// 帯をなぞっている途中か。
    scrub: bool,
    /// 隠すまでのタイマー（置き換えると、前のものは止まる）。
    hide: Option<Task<()>>,
}

impl Default for Dots {
    fn default() -> Self {
        Self {
            shown: Transition::rest(0.0),
            dots: Vec::new(),
            hover: None,
            scrub: false,
            hide: None,
        }
    }
}

impl Dots {
    /// 出ているか（出入りの途中は、向かう先）。隠れている間は押せない。
    pub(super) fn visible(&self) -> bool {
        self.shown.target() == 1.0
    }
}

/// 帯と点の並び。方向は12時から時計回りの周の割合で、左の項目ほど大きい。
struct Layout {
    /// 帯の、中心線の長さ（周の割合）。中央は6時。
    span: f32,
    /// 点の縮尺（上限に収まらないときだけ1より小さい）。
    scale: f32,
    /// それぞれの点の範囲。
    dots: Vec<Range<f32>>,
}

/// `wide` は点ごとの伸び（0〜1）。
fn layout(wide: &[f32]) -> Layout {
    let around = TAU * RADIUS;
    let length = |w: f32| DOT + (PILL - DOT) * w;
    let full = 2.0 * MARGIN - GAP + wide.iter().map(|&w| length(w) + GAP).sum::<f32>();
    // ponytail: 上限を超えたら点を一様に縮める（およそ12枚までは等倍）。数十枚を並べるなら、近くの点だけを出す形にする。
    let scale = (MAX_SPAN * around / full).min(1.0);
    let turn = |x: f32| 0.5 + (full / 2.0 - x) * scale / around;
    let mut x = MARGIN;
    let dots = wide
        .iter()
        .map(|&w| {
            let from = x;
            x += length(w) + GAP;
            turn(from + length(w))..turn(from)
        })
        .collect();
    Layout {
        span: full * scale / around,
        scale,
        dots,
    }
}

/// `selected` 番目が伸びきったときの並び。
fn settled(count: usize, selected: usize) -> Layout {
    let wide: Vec<f32> = (0..count)
        .map(|i| if i == selected { 1.0 } else { 0.0 })
        .collect();
    layout(&wide)
}

/// 文字盤の中心からの `at`（px）が、並び `layout` のどの点に当たるか（点と点の間は、近い方）。`clamp` なら、帯の外でも
/// 近い端の点にする（なぞっている途中）。
fn index_at(at: Point<f32>, layout: &Layout, clamp: bool) -> Option<usize> {
    let turn = (at.x.atan2(-at.y) / TAU).rem_euclid(1.0);
    let across = (at.x.hypot(at.y) - RADIUS).abs();
    if !clamp && (across > HIT / 2.0 || (turn - 0.5).abs() > layout.span / 2.0) {
        return None;
    }
    // 左から順に、次の点との境目より左にある最初の点。
    let last = layout.dots.len() - 1;
    let before = |pair: &[Range<f32>]| turn >= (pair[0].start + pair[1].end) / 2.0;
    Some(layout.dots.windows(2).position(before).unwrap_or(last))
}

impl Wrist {
    /// 点を出し、隠すまでの時間を数え直す。
    pub(super) fn reveal_dots(&mut self, cx: &mut Context<Self>) {
        self.move_dots(1.0, cx);
        self.dots.hide = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HIDE_AFTER).await;
            let _ = this.update(cx, |w, cx| w.move_dots(0.0, cx));
        }));
    }

    fn move_dots(&mut self, to: f32, cx: &mut Context<Self>) {
        if self.dots.shown.target() != to {
            (self.dots.shown).go(to, MOTION, drive::now(), drive::animated(cx));
            ui::notify(self.panel, cx);
        }
    }

    /// `ids` の画面（先頭は文字盤の `None`）を並べた点。文字盤全体に重ね、`selected` 番目を伸ばす。`strength` は
    /// 全体の濃さ（AOD へ移る間に消す）。
    pub(super) fn page_dots(
        &mut self,
        ids: Vec<Option<SharedString>>,
        selected: usize,
        strength: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (now, animated, count) = (drive::now(), drive::animated(cx), ids.len());
        let hover = self.dots.hover;
        let target = |i| {
            let wide = if i == selected { 1.0 } else { 0.0 };
            let lit = match () {
                _ if i == selected => 1.0,
                _ if hover == Some(i) => HOVER,
                _ => REST,
            };
            (wide, lit)
        };
        if self.dots.dots.len() != count {
            let dot = |i| {
                let (wide, lit) = target(i);
                Dot {
                    wide: Transition::rest(wide),
                    lit: Transition::rest(lit),
                }
            };
            self.dots.dots = (0..count).map(dot).collect();
        }
        let (shown, mut moving) = self.dots.shown.at(now);
        let (mut wide, mut lit) = (Vec::new(), Vec::new());
        for (i, dot) in self.dots.dots.iter_mut().enumerate() {
            let to = target(i);
            dot.wide.go(to.0, MOTION, now, animated);
            dot.lit.go(to.1, MOTION, now, animated);
            for (value, out) in [(&dot.wide, &mut wide), (&dot.lit, &mut lit)] {
                let (v, going) = value.at(now);
                out.push(v);
                moving |= going;
            }
        }
        if moving {
            drive::keep_drawing(window, cx);
        }
        let layout = layout(&wide);
        // 押した所は、伸び縮みの途中でも、伸びきったときの並びで決める。
        let places = Rc::new(settled(count, selected));
        let visible = self.dots.visible();
        let wrist = cx.weak_entity();
        let surface = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let k = f32::from(bounds.size.width) / BASE;
                if shown > 0.0 {
                    paint(
                        &mut Pen::new(window, bounds, k),
                        &layout,
                        &lit,
                        shown,
                        strength,
                    );
                }
                let at = move |p: Point<Pixels>| from_center(bounds, p, k);
                let w = wrist.clone();
                let screens = ids.clone();
                let spots = places.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let _ = w.update(cx, |w, cx| {
                        if w.dots.scrub {
                            // ボタンを押していない動きは、もう一方の手のもの。
                            if e.pressed_button == Some(MouseButton::Left) {
                                cx.stop_propagation();
                                w.reveal_dots(cx);
                                if let Some(i) = index_at(at(e.position), &spots, true) {
                                    w.pick(screens[i].clone(), cx);
                                }
                            }
                            return;
                        }
                        let hover = index_at(at(e.position), &spots, false).filter(|_| visible);
                        if hover.is_some() {
                            // 狙っている間に隠れないようにする。
                            w.reveal_dots(cx);
                            // タッチ操作でも、帯の上では画面のスワイプにせず、すぐになぞり始める。
                            press::immediate(cx);
                        }
                        if w.dots.hover != hover {
                            w.dots.hover = hover;
                            ui::notify(w.panel, cx);
                        }
                    });
                });
                // 後に描いたものから順に届くので、カルーセルがスワイプの候補にする前に受け取れる。
                let w = wrist.clone();
                window.on_mouse_event(move |e: &MouseDownEvent, phase, _, cx| {
                    if phase != DispatchPhase::Bubble || e.button != MouseButton::Left || !visible {
                        return;
                    }
                    let Some(i) = index_at(at(e.position), &places, false) else {
                        return;
                    };
                    cx.stop_propagation();
                    let _ = w.update(cx, |w, cx| {
                        w.dots.scrub = true;
                        w.reveal_dots(cx);
                        w.pick(ids[i].clone(), cx);
                    });
                });
                let w = wrist.clone();
                window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && e.button == MouseButton::Left {
                        let _ = w.update(cx, |w, cx| {
                            if std::mem::take(&mut w.dots.scrub) {
                                cx.stop_propagation();
                            }
                        });
                    }
                });
                window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        let _ = wrist.update(cx, |w, cx| {
                            w.dots.scrub = false;
                            if w.dots.hover.take().is_some() {
                                ui::notify(w.panel, cx);
                            }
                        });
                    }
                });
            },
        );
        div()
            .debug_selector(|| "wrist-dots".into())
            .absolute()
            .inset_0()
            .child(surface.size_full())
    }
}

/// 文字盤の中心からの位置（基準の寸法）。
fn from_center(bounds: Bounds<Pixels>, at: Point<Pixels>, k: f32) -> Point<f32> {
    (at - bounds.center()).map(|v| f32::from(v) / k)
}

fn paint(pen: &mut Pen, layout: &Layout, lit: &[f32], shown: f32, strength: f32) {
    let (size, thickness) = (DOT * layout.scale, (DOT + 2.0 * MARGIN) * layout.scale);
    // 隠れている間は、帯の全体が縁の外に出る所まで外側へずらす。
    let away = (1.0 - shown) * (BASE / 2.0 - RADIUS + thickness / 2.0);
    let reach = (RADIUS + away) / (BASE / 2.0);
    let strength = strength * shown;
    // 両端の丸みの分だけ、線を短くする。
    let cap = |width: f32| width / 2.0 / (TAU * RADIUS);
    let half = layout.span / 2.0 - cap(thickness);
    let black = fade(BLACK, GROUND * strength);
    pen.rounded_arc(0.5 - half, 0.5 + half, reach, thickness, black);
    for (dot, lit) in layout.dots.iter().zip(lit) {
        let white = fade(WHITE, lit * strength);
        let (from, to) = (dot.start + cap(size), dot.end - cap(size));
        // 伸びていない点は、線にすると長さが無くて描かれないので円にする。
        if to - from > 1e-4 {
            pen.rounded_arc(from, to, reach, size, white);
        } else {
            pen.disc((from + to) / 2.0, reach, size / 2.0, white);
        }
    }
}

/// `count` 枚のうち `selected` 番目を出しているときの、`i` 番目の点の位置（文字盤の中心から px）。
#[cfg(test)]
pub(super) fn position(count: usize, selected: usize, i: usize) -> Point<f32> {
    let dot = &settled(count, selected).dots[i];
    let turn = (dot.start + dot.end) / 2.0 * TAU;
    gpui::point(RADIUS * turn.sin(), -RADIUS * turn.cos())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 何枚でも、帯は上限の長さと文字盤の円に収まり、点は左から順に重ならずに並び、その位置を押すとその項目に当たる。
    #[test]
    fn any_number_of_dots_fits_along_the_rim() {
        const { assert!(RADIUS + HIT / 2.0 < BASE / 2.0) };
        for count in [2, 3, 8, 11, 12, 30, 100] {
            for selected in [0, count / 2, count - 1] {
                let layout = settled(count, selected);
                assert!(layout.span <= MAX_SPAN + 1e-5, "{count}");
                let edge = 0.5 + layout.span / 2.0;
                assert!(layout.dots[0].end < edge && layout.dots[count - 1].start > 1.0 - edge);
                for pair in layout.dots.windows(2) {
                    assert!(pair[0].start > pair[1].end, "{count}");
                }
                for i in 0..count {
                    let at = position(count, selected, i);
                    assert_eq!(index_at(at, &layout, false), Some(i), "{count} {selected}");
                }
            }
        }
        assert_eq!(settled(12, 0).scale, 1.0, "12 枚までは縮めない");
    }

    #[test]
    fn scrubbing_past_the_ends_stays_on_the_last_dot() {
        let layout = settled(3, 0);
        for (x, i) in [(-150.0, 0), (150.0, 2)] {
            let at = gpui::point(x, 60.0);
            assert_eq!(index_at(at, &layout, false), None);
            assert_eq!(index_at(at, &layout, true), Some(i));
        }
    }
}
