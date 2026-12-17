//! 掴んで並べ替える一覧。行の左端のつまみを掴んで上下に動かすと、その行が浮いて付いてきて、ほかの行が滑って場所を空ける。
//! 離した所に落ち着く。
//!
//! - 掴んだら、ポインタが一覧やパネルの外へ出ても離すまで追従する。VR では掴んだ手の入力だけで追従し、その手がパネルを
//!   指せなくなったら、動かした所までで離したことにする。
//! - 並びを変えるのは離したときの 1 回だけ（[`reorder_list`] の `on_move`）。動かしている間は見せるだけにする。
//! - 掴んでいる間は、ほかの手の押下では掴み直さない。掴んでいる間に行の並びがほかの操作で替わったら、掴みを取り消す
//!   （離したときに、古い位置の行を動かさない）。

use gpui::{
    App, Bounds, Div, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, SharedString, Window, canvas, deferred, div, prelude::*, px, rgba,
};
use requests::InputSource;

use super::{BUTTON_HEIGHT, panel_shadow};
use crate::{
    Theme,
    animation::{Motion, Transition},
    cue::{self, Cue},
    drive, font_size, radius,
};

#[derive(Default)]
struct State {
    /// 一覧の範囲。行の高さは、これを行の数で割る。
    bounds: Bounds<Pixels>,
    grab: Option<Grab>,
    /// 行ごとの、本来の位置からのずれ（px）。
    shifts: Vec<Transition>,
    /// 前に描いた行の並び（[`reorder_list`] の `order`）。
    order: u64,
}

#[derive(Clone, Copy)]
struct Grab {
    /// 掴んだ行。
    from: usize,
    /// 掴んだ手。ウィンドウの入力は `None`。
    hand: Option<u8>,
    /// 掴んだ所と、今のポインタの高さ。
    start: f32,
    y: f32,
}

/// 配送中の入力を送った VR の手。
fn source(cx: &App) -> Option<u8> {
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
}

/// 行 `rows` を縦に並べ、つまみで並べ替えられるようにする。`on_move(&(from, to))` は、離したときに `from` 番目の行を `to` 番目へ
/// 移す。`order` は行の並びを表す値（行の中身のハッシュなど）で、変わると掴みを取り消す。行は不透明な背景を持たなくてよい。
/// 1 行だけなら、つまみを出さない。
#[allow(clippy::too_many_arguments)]
pub fn reorder_list(
    theme: &Theme,
    window: &mut Window,
    cx: &mut App,
    id: &'static str,
    rows: Vec<Div>,
    order: u64,
    on_move: impl Fn(&(usize, usize), &mut Window, &mut App) + 'static,
) -> Div {
    let count = rows.len();
    let state = window.use_keyed_state(id, cx, |_, _| State::default());
    let (now, animated) = (drive::now(), drive::animated(cx));
    let (held, shifts) = state.update(cx, |s, _| {
        // 掴んでいる間に並びが替わったら掴みを取り消す。離して自分で並べ替えたあとは、`release` が残した着地のずれを
        // 保つ（0 に戻すと、行が離した所から移った先へ跳ぶ）。
        if s.shifts.len() != count || (s.order != order && s.grab.is_some()) {
            s.shifts = vec![Transition::rest(0.); count];
            s.grab = None;
        }
        s.order = order;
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
        (held, shifts)
    });
    if shifts.iter().any(|(_, moving)| *moving) {
        drive::keep_drawing(window, cx);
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
                    move |window: &mut Window, cx: &mut App| {
                        let moved = state.update(cx, |s, _| {
                            let grab = s.grab.take()?;
                            let (by, to) = s.held(grab, count);
                            // 並びが替わっても見た目が跳ばないように、離した所から本来の位置へ落ち着かせる。
                            let row = f32::from(s.bounds.size.height) / count as f32;
                            let left = by - (to as f32 - grab.from as f32) * row;
                            s.shifts = vec![Transition::rest(0.); count];
                            s.shifts[to] = Transition::rest(left);
                            (to != grab.from).then_some((grab.from, to))
                        });
                        cue::emit(Cue::Release, window, cx);
                        if let Some(moved) = &moved {
                            on_move(moved, window, cx);
                        }
                        window.refresh();
                    }
                };
                let (s, lost) = (state.clone(), release.clone());
                window.on_mouse_event(move |e: &MouseMoveEvent, _, window, cx| {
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
                    // ウィンドウの外へ出ただけのマウスは追従し続ける。手は、パネルを失うと離しが届かない。
                    if source(cx).is_some() && holds(s.read(cx), cx) {
                        exited(window, cx);
                    }
                });
                let s = state.clone();
                window.on_mouse_event(move |e: &MouseUpEvent, _, window, cx| {
                    if e.button == MouseButton::Left && holds(s.read(cx), cx) {
                        release(window, cx);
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
                .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, window, cx| {
                    // 戻るスワイプやスクロールを始めない。
                    cx.stop_propagation();
                    let (hand, y) = (source(cx), f32::from(e.position.y));
                    // ほかの手が掴んでいる間は掴み直さない（その手が離したときに、動かした行を落ち着かせる）。
                    let grabbed = state.update(cx, |s, _| {
                        if s.grab.is_some_and(|g| g.hand != hand) {
                            return false;
                        }
                        s.grab = Some(Grab {
                            from: i,
                            hand,
                            start: y,
                            y,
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
        let line = (i > 0 && held.is_none()).then(|| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(1.))
                .bg(rgba(theme.neutral_border_subtle))
        });
        let row = div()
            .relative()
            .flex()
            .items_center()
            .children(line)
            .children(handle)
            .child(row.flex_1().min_w_0());
        match grabbed {
            // ほかの行の上に浮かせる。元の場所は、同じ高さのまま空けておく。
            Some((_, (by, _))) => row
                .top(px(by))
                .rounded(px(radius::LG))
                .bg(rgba(theme.control_hover))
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
            };
            state.held(grab, 3)
        };
        assert_eq!(held(0, 40.), (40., 0));
        assert_eq!(held(0, 60.), (60., 1));
        assert_eq!(held(0, 900.), (200., 2));
        assert_eq!(held(2, -60.), (-60., 1));
        assert_eq!(held(1, -900.), (-100., 0));
    }
}
