//! グラブして並べ替える一覧。行の左端のハンドルを押すか、行の他の箇所を動かさずに [`HOLD`] 押し続けるとグラブする（タッチは長押しを
//! 待ってから押下になるため、行の押下で即座にグラブする）。上下に動かすと、
//! その行が浮いて追従し、他の行が滑ってスペースを空ける。離した位置に収束する。
//!
//! - ハンドルはグラブ専用のため、タッチ操作でも長押しを待たずに押す（`press::immediate`）。
//! - 長押しでグラブしたら、離しても行内のボタンを押したことにせず、グラブした手の押下では戻るスワイプも始めない（[`Claimed`]）。
//!   他の手の戻るスワイプは止めない。グラブした手を離せば、一覧が描画されていなくても（他の手でページを移った等）解除する。
//! - グラブしたら、ポインターが一覧やパネルの外へ出ても離すまで追従する。VR ではハンドトラッキングやコントローラーの入力のうちグラブした側（左右いずれか）の入力だけで追従し、その手がパネルを
//!   指せなくなったら、動かした所までで離したことにする。
//! - 並び順を変えるのは離したときの1回のみ（[`reorder_list`] の `on_move`）。ドラッグ中は表示のみ更新する。離したときに
//!   並びが掴んだときと違えば（同じ入力のまとまりの中で、ほかの手が並べ替えたなど）、並びを変えない。
//! - 離したときは、どの行も今見えている位置から新しい場所へ滑らせる（動いている途中の行も跳ばない）。
//! - 掴んでいる間は、ほかの手の押下では掴み直さない。掴んでいる間に行の並びがほかの操作で替わったら、掴みを取り消す
//!   （離したときに、古い位置の行を動かさない）。取り消したときも、長押しで止めた戻るスワイプを返す。

use gpui::{
    App, Bounds, DispatchPhase, Div, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, SharedString, Window, WindowId, canvas, deferred, div, prelude::*,
    px, rgba,
};
use requests::InputSource;
use std::time::{Duration, Instant};

use super::{BUTTON_HEIGHT, panel_shadow};
use crate::{
    Theme,
    animation::{Motion, Transition},
    cue::{self, Cue},
    drive, font_size, press, radius,
};

/// 行のつまみ以外の所を、動かさずにこれだけ押し続けると掴む（タッチの長押しでマウスの押下になるまでの時間と同じ）。
pub const HOLD: Duration = Duration::from_millis(400);

/// 長押しで掴んでいる間はこれ以上動いても掴みを続け、これより前に動いたら長押しをやめる（px）。
const SLOP: f32 = 12.0;

/// 行の中を長押しして掴んでいる手（ウィンドウと、配送中の入力を送った VR の手。ウィンドウの入力は `None`。GPUI の
/// グローバル）。押したときに戻るスワイプの候補になっているので、ナビゲーションが見て、その手の押下をスワイプにしない。
#[derive(Default)]
pub(crate) struct Claimed(Vec<(WindowId, Option<u8>)>);

impl gpui::Global for Claimed {}

impl Claimed {
    fn claim(window: &Window, hand: Option<u8>, cx: &mut App) {
        let key = (window.window_handle().window_id(), hand);
        let claimed = &mut cx.default_global::<Self>().0;
        if !claimed.contains(&key) {
            claimed.push(key);
        }
    }

    /// `hand` の掴みを解く（掴んでいなければ何もしない）。
    pub(crate) fn release(window: WindowId, hand: Option<u8>, cx: &mut App) {
        if cx.has_global::<Self>() {
            cx.global_mut::<Self>().0.retain(|&c| c != (window, hand));
        }
    }

    /// `hand` が `window` で行を掴んでいる。
    pub(crate) fn holds(window: WindowId, hand: Option<u8>, cx: &App) -> bool {
        cx.try_global::<Self>()
            .is_some_and(|c| c.0.contains(&(window, hand)))
    }
}

#[derive(Default)]
struct State {
    /// 一覧の範囲。行の高さは、これを行の数で割る。
    bounds: Bounds<Pixels>,
    grab: Option<Grab>,
    /// 行ごとの、本来の位置からのずれ（px）。
    shifts: Vec<Transition>,
    /// 前に描いた行の並び（[`reorder_list`] の `order`）。
    order: u64,
    /// 行のつまみ以外の所を押して、長押しを待っている。
    pending: Option<Pending>,
}

#[derive(Clone, Copy)]
struct Pending {
    from: usize,
    hand: Option<u8>,
    at: Point<Pixels>,
    /// この時刻まで動かさずに押し続けたら掴む。
    due: Instant,
}

#[derive(Clone, Copy)]
struct Grab {
    /// 掴んだ行。
    from: usize,
    /// 掴んだ手。ウィンドウの入力は `None`。
    hand: Option<u8>,
    /// グラブした箇所と、現在のポインターの Y 座標。
    start: f32,
    y: f32,
    /// 掴んだときの行の並び（[`reorder_list`] の `order`）。
    order: u64,
}

/// 配送中の入力を送った VR の手。
pub(crate) fn source(cx: &App) -> Option<u8> {
    cx.try_global::<InputSource>().and_then(|s| s.0)
}

impl State {
    /// `count` 行のときの、掴んだ行のずれと、今離したら入る位置。
    fn held(&self, grab: Grab, count: usize) -> (f32, usize) {
        // ponytail: どの行も同じ高さとみなす。高さの違う行を並べるなら、行ごとに測る。
        let row = f32::from(self.bounds.size.height) / count as f32;
        if row <= 0. {
            return (0., grab.from);
        }
        let (up, down) = (grab.from as f32 * row, (count - 1 - grab.from) as f32 * row);
        let by = (grab.y - grab.start).clamp(-up, down);
        (by, (grab.from as f32 + by / row).round() as usize)
    }

    /// `from` 番目の行を `by` 動かした所で離し、`to` 番目へ移したときの、新しい並びでの行ごとのずれ。どの行も今見えている
    /// 位置から動き出す（滑っている途中の行も、新しい位置からのオフセットに直す。滑り終えていれば0）。
    fn landing(
        &self,
        from: usize,
        to: usize,
        by: f32,
        count: usize,
        now: Instant,
    ) -> Vec<Transition> {
        let row = f32::from(self.bounds.size.height) / count.max(1) as f32;
        let mut shifts = vec![Transition::rest(0.); count];
        for (i, shift) in self.shifts.iter().enumerate().take(count) {
            let (at, place) = if i == from {
                (by, to)
            } else if from < i && i <= to {
                (shift.at(now).0, i - 1)
            } else if to <= i && i < from {
                (shift.at(now).0, i + 1)
            } else {
                (shift.at(now).0, i)
            };
            shifts[place] = Transition::rest(at + (i as f32 - place as f32) * row);
        }
        shifts
    }
}

/// 行 `rows` を縦に並べ、つまみで並べ替えられるようにする。`on_move(&(from, to))` は、離したときに `from` 番目の行を `to` 番目へ
/// 移す。`order` は現在の行順序を表す値（行コンテンツのハッシュ等）を返し、描画時に変わっていればグラブを取り消し、離すときに
/// グラブ時と違えば並びを変えない。行は不透明な背景を持たなくてよい
/// （グラブした行は、カード（[`super::card`]）と同じ色で浮かせる）。
/// 1行だけならハンドルを出さず、長押しでもグラブしない。
#[allow(clippy::too_many_arguments)]
pub fn reorder_list(
    theme: &Theme,
    window: &mut Window,
    cx: &mut App,
    id: &'static str,
    rows: Vec<Div>,
    order: impl Fn(&mut App) -> u64 + 'static,
    on_move: impl Fn(&(usize, usize), &mut Window, &mut App) + 'static,
) -> Div {
    let count = rows.len();
    let current = order;
    let order = current(cx);
    let state = window.use_keyed_state(id, cx, |_, _| State::default());
    let (now, animated) = (drive::now(), drive::animated(cx));
    let (held, shifts, wait, claimed, cancelled) = state.update(cx, |s, _| {
        // 掴んでいる間に並びが替わったら掴みを取り消す。離して自分で並べ替えたあとは、`release` が残した着地のずれを
        // 保つ（0に戻すと、行が離した所から移った先へ跳ぶ）。
        let mut cancelled = None;
        if s.shifts.len() != count
            || (s.order != order && (s.grab.is_some() || s.pending.is_some()))
        {
            s.shifts = vec![Transition::rest(0.); count];
            cancelled = s.grab.take().map(|grab| grab.hand);
            s.pending = None;
        }
        s.order = order;
        // 長押しの時刻が来たらグラブする。まだなら、その時刻に再描画する。
        let mut wait = None;
        let mut claimed = None;
        if let Some(p) = s.pending {
            if now >= p.due {
                s.pending = None;
                let y = f32::from(p.at.y);
                s.grab = Some(Grab {
                    from: p.from,
                    hand: p.hand,
                    start: y,
                    y,
                    order,
                });
                claimed = Some(p.hand);
            } else {
                wait = Some(p.due);
            }
        }
        let held = s.grab.map(|grab| (grab.from, s.held(grab, count)));
        let row = f32::from(s.bounds.size.height) / count.max(1) as f32;
        for (i, shift) in s.shifts.iter_mut().enumerate() {
            let to = match held {
                Some((from, (_, to))) if from < i && i <= to => -row,
                Some((from, (_, to))) if to <= i && i < from => row,
                _ => 0.,
            };
            shift.go(to, Motion::Move, now, animated);
        }
        let shifts: Vec<_> = s.shifts.iter().map(|shift| shift.at(now)).collect();
        (held, shifts, wait, claimed, cancelled)
    });
    // 取り消した掴みは離しが届かないので、ここで戻るスワイプを返す。
    if let Some(hand) = cancelled {
        Claimed::release(window.window_handle().window_id(), hand, cx);
    }
    if shifts.iter().any(|(_, moving)| *moving) {
        drive::keep_drawing(window, cx);
    }
    if let Some(due) = wait {
        drive::draw_at(due, window, cx);
    }
    if let Some(hand) = claimed {
        Claimed::claim(window, hand, cx);
        cue::emit(Cue::Grab, window, cx);
        // 掴んだ行を浮かせて描く。
        window.refresh();
    }

    let watch = {
        let state = state.clone();
        let bounds = state.clone();
        canvas(
            move |b, _, cx| bounds.update(cx, |s, _| s.bounds = b),
            move |_, _, window, _| {
                let holds = |s: &State, cx: &App| s.grab.is_some_and(|g| g.hand == source(cx));
                let release = {
                    let state = state.clone();
                    let on_move = std::rc::Rc::new(on_move);
                    let current = std::rc::Rc::new(current);
                    move |window: &mut Window, cx: &mut App| {
                        Claimed::release(window.window_handle().window_id(), source(cx), cx);
                        let order = current(cx);
                        let now = drive::now();
                        let moved = state.update(cx, |s, _| {
                            let grab = s.grab.take()?;
                            let (by, to) = s.held(grab, count);
                            // 掴んだ後に並びが替わっていたら、古い位置の行を動かさない。
                            let to = if grab.order == order { to } else { grab.from };
                            s.shifts = s.landing(grab.from, to, by, count, now);
                            (to != grab.from).then_some((grab.from, to))
                        });
                        cue::emit(Cue::Release, window, cx);
                        if let Some(moved) = &moved {
                            on_move(moved, window, cx);
                        }
                        window.refresh();
                    }
                };
                // 長押しを待っている手が、動かすか離すかパネルを外れたら、待つのをやめる。
                let waits = |s: &State, cx: &App| s.pending.is_some_and(|p| p.hand == source(cx));
                let (s, lost) = (state.clone(), release.clone());
                window.on_mouse_event(move |e: &MouseMoveEvent, _, window, cx| {
                    if waits(s.read(cx), cx) {
                        let moved = s.read(cx).pending.is_some_and(|p| {
                            let d = e.position - p.at;
                            f32::from(d.x).hypot(f32::from(d.y)) > SLOP
                        });

                        if moved || e.pressed_button != Some(MouseButton::Left) {
                            s.update(cx, |s, _| s.pending = None);
                        }
                        return;
                    }
                    if !holds(s.read(cx), cx) {
                        return;
                    }
                    // 離した知らせが来ないまま、押していない動きが来た。
                    if e.pressed_button != Some(MouseButton::Left) {
                        return lost(window, cx);
                    }
                    s.update(cx, |s, _| {
                        if let Some(grab) = &mut s.grab {
                            grab.y = e.position.y.into();
                        }
                    });
                    window.refresh();
                });
                let (s, exited) = (state.clone(), release.clone());
                window.on_mouse_event(move |_: &MouseExitEvent, _, window, cx| {
                    if waits(s.read(cx), cx) {
                        s.update(cx, |s, _| s.pending = None);
                    }
                    // ウィンドウの外へ出ただけのマウスは追従し続ける。手は、パネルを失うと離しが届かない。
                    if source(cx).is_some() && holds(s.read(cx), cx) {
                        exited(window, cx);
                    }
                });
                let s = state.clone();
                window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || e.button != MouseButton::Left {
                        return;
                    }
                    if waits(s.read(cx), cx) {
                        s.update(cx, |s, _| s.pending = None);
                    }
                    if holds(s.read(cx), cx) {
                        release(window, cx);
                        // 掴んでいた行の中のボタンを、離したことで押さない。
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .size_full()
    };

    let rows = rows.into_iter().enumerate().map(|(i, row)| {
        let grabbed = held.filter(|(from, _)| *from == i);
        let handle = (count > 1).then(|| {
            let state = state.clone();
            let name: SharedString = format!("{id}-handle-{i}").into();
            div()
                .id(name.clone())
                .debug_selector(move || name.to_string())
                .flex_none()
                .w(px(BUTTON_HEIGHT))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    crate::icon(&crate::icons::DOTS_SIX_VERTICAL)
                        .weight(crate::Weight::Bold)
                        .size(px(font_size::LG))
                        .color(rgba(match grabbed {
                            Some(_) => theme.neutral_text,
                            None => theme.neutral_text_low,
                        })),
                )
                .on_mouse_move(|_, _, cx| press::immediate(cx))
                .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, window, cx| {
                    // 戻るスワイプやスクロールを始めない。
                    cx.stop_propagation();
                    let (hand, y) = (source(cx), f32::from(e.position.y));
                    // ほかの手が掴んでいる間は掴み直さない（その手が離したときに、動かした行を落ち着かせる）。
                    let grabbed = state.update(cx, |s, _| {
                        if s.grab.is_some_and(|g| g.hand != hand) {
                            return false;
                        }
                        // ほかの手が行を押して長押しを待っていても、つまみで掴んだらその待ちはやめる。
                        s.pending = None;
                        s.grab = Some(Grab {
                            from: i,
                            hand,
                            start: y,
                            y,
                            order: s.order,
                        });
                        true
                    });
                    if !grabbed {
                        return;
                    }
                    cue::emit(Cue::Grab, window, cx);
                    window.refresh();
                })
        });
        // 行の間の線は、掴んでいる間も、動いた先で一番上に来た行を除いて引く。浮いている行には引かない。
        let slot = match held {
            Some((from, (_, to))) if from < i && i <= to => i - 1,
            Some((from, (_, to))) if to <= i && i < from => i + 1,
            _ => i,
        };
        let line = (slot > 0 && grabbed.is_none()).then(|| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(1.))
                .bg(rgba(theme.neutral_border_subtle))
        });
        let wait = state.clone();
        let row = div()
            .relative()
            .flex()
            .items_center()
            .when(count > 1, |row| {
                row.on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, window, cx| {
                    let hand = source(cx);
                    // タッチは長押しを待ってから押下になるので、もう待たずに掴む。
                    let held = press::held(cx);
                    let grabbed = wait.update(cx, |s, _| {
                        if s.grab.is_some() {
                            return false;
                        }
                        if held {
                            let y = f32::from(e.position.y);
                            s.grab = Some(Grab {
                                from: i,
                                hand,
                                start: y,
                                y,
                                order: s.order,
                            });
                        } else {
                            s.pending = Some(Pending {
                                from: i,
                                hand,
                                at: e.position,
                                due: drive::now() + HOLD,
                            });
                        }
                        held
                    });
                    if grabbed {
                        Claimed::claim(window, hand, cx);
                        cue::emit(Cue::Grab, window, cx);
                    }
                    window.refresh();
                })
            })
            .children(line)
            .children(handle)
            .child(row.flex_1().min_w_0());
        match grabbed {
            // ほかの行の上に浮かせる。元の場所は、同じ高さのまま空けておく。
            Some((_, (by, _))) => row
                .top(px(by))
                .rounded(px(radius::LG))
                // 一覧のカードと同じ色のまま、影で浮かせる。
                .bg(rgba(theme.card))
                .shadow(panel_shadow())
                .map(|row| deferred(row).into_any_element()),
            None => row.top(px(shifts[i].0)).into_any_element(),
        }
    });
    div()
        .relative()
        .flex()
        .flex_col()
        .children(rows)
        .child(watch)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 行の高さの半分を越えて動かすと、隣の行と入れ替わる。一覧の外へは出ない。
    #[test]
    fn a_held_row_takes_the_nearest_place() {
        let state = State {
            bounds: Bounds::new(gpui::point(px(0.), px(0.)), gpui::size(px(100.), px(300.))),
            ..State::default()
        };
        let held = |from, by| {
            let (start, hand) = (50., None);
            let y = start + by;
            let grab = Grab {
                from,
                hand,
                start,
                y,
                order: 0,
            };
            state.held(grab, 3)
        };
        assert_eq!(held(0, 40.), (40., 0));
        assert_eq!(held(0, 60.), (60., 1));
        assert_eq!(held(0, 900.), (200., 2));
        assert_eq!(held(2, -60.), (-60., 1));
        assert_eq!(held(1, -900.), (-100., 0));
    }

    /// 離したときは、どの行も今見えている位置から新しい場所へ滑る。隣へ滑っている途中の行も跳ばない。
    #[test]
    fn rows_land_from_where_they_are_seen() {
        let now = Instant::now();
        let mut state = State {
            bounds: Bounds::new(gpui::point(px(0.), px(0.)), gpui::size(px(100.), px(300.))),
            shifts: vec![Transition::rest(0.); 3],
            ..State::default()
        };
        // 先頭の行を60下げ、2行目が上へ40まで滑ったところで離す。
        state.shifts[1] = Transition::rest(-40.);
        let at = |shifts: Vec<Transition>| shifts.iter().map(|s| s.at(now).0).collect::<Vec<_>>();
        // 新しい並びでは、2行目が先頭（本来の位置から60下に見えている）、グラブした行が2番目（40上に見えている）。
        assert_eq!(at(state.landing(0, 1, 60., 3, now)), [60., -40., 0.]);
        // 並びを変えなかったときは、どの行も見えている所から元の場所へ戻る。
        assert_eq!(at(state.landing(0, 0, 60., 3, now)), [60., -40., 0.]);
    }

    /// 掴みは手ごとで、ほかの手の押下は止めない。離した手の掴みだけ解く。
    #[gpui::test]
    fn claims_belong_to_the_hand_that_grabbed(cx: &mut gpui::TestAppContext) {
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            let id = window.window_handle().window_id();
            Claimed::claim(window, Some(0), cx);
            assert!(Claimed::holds(id, Some(0), cx));
            assert!(!Claimed::holds(id, Some(1), cx));
            assert!(!Claimed::holds(id, None, cx));
            Claimed::release(id, Some(1), cx);
            assert!(Claimed::holds(id, Some(0), cx));
            Claimed::release(id, Some(0), cx);
            assert!(!Claimed::holds(id, Some(0), cx));
        });
    }
}
