//! 大きな見出し（ヒーロー）の開き具合。内容が一番上にあるときにさらに引くと、見出しの下に大きなタイトルの領域が開く。
//! 途中で止まると、開くか閉じるかの近いほうへ寄る。開き具合は内容のスクロール位置とは別に持つので、内容があふれない画面でも、
//! 画面の中の一覧だけがスクロールする画面でも同じように動く。

use std::{cell::Cell, rc::Rc, time::Duration, time::Instant};

use design::animation::{Motion, Transition};
use design::{components, drive};
use gpui::{
    App, Bounds, DispatchPhase, HitboxBehavior, IntoElement, ScrollHandle, ScrollWheelEvent,
    Styled, TouchPhase, Window, canvas, point, px,
};

/// 開ききったときに、内容が下がる量（px）。
pub(crate) const HEIGHT: f32 = 112.0;
/// 入力がこれだけ途切れると、止まったとみなす（ホイールとスティックに離すシグナルは無い）。
const IDLE: Duration = Duration::from_millis(150);

#[derive(Clone, Copy)]
struct State {
    /// 開いている量（px、0〜[`HEIGHT`]）。
    open: Transition,
    /// 最後に入力で動いた時刻。寄せ始めたら `None`。
    moved: Option<Instant>,
    /// 指がスライド中。手を止めても寄せない。
    touching: bool,
    /// 内側の受け口が見送った入力か。外側の受け口が同じ入力をもう一度見ないようにする。
    passed: bool,
}

/// 1画面ぶんの開き具合。複製は同じ値を指す（[`ScrollHandle`] と同じ）。
#[derive(Clone)]
pub(crate) struct Hero(Rc<Cell<State>>);

impl Default for Hero {
    fn default() -> Self {
        Self(Rc::new(Cell::new(State {
            open: Transition::rest(0.0),
            moved: None,
            touching: false,
            passed: false,
        })))
    }
}

/// 開き具合 `open`（px）での、見出しの小さなタイトルと大きなタイトルの不透明度。小さいほうが消えてから大きいほうが現れる。
pub(crate) fn title_alphas(open: f32) -> (f32, f32) {
    let p = open / HEIGHT;
    (
        ((0.35 - p) / 0.3).clamp(0.0, 1.0),
        ((p - 0.35) / 0.35).clamp(0.0, 1.0),
    )
}

/// 縦の入力 `d`（正 = 引き下げる）を受けたあとの開き具合と、内容へ回す残り。見出しが受け取らないなら `None`。
fn pull(open: f32, d: f32, at_top: bool) -> Option<(f32, f32)> {
    if (d > 0.0 && at_top && open < HEIGHT) || (d < 0.0 && open > 0.0) {
        let next = (open + d).clamp(0.0, HEIGHT);
        Some((next, (open + d - next).min(0.0)))
    } else {
        None
    }
}

impl Hero {
    /// 今の開き具合（px）。
    pub(crate) fn open(&self) -> f32 {
        self.0.get().open.at(drive::now()).0
    }

    /// 描画するたびに呼ぶ。止まっていれば近いほうへ寄せ、動いている間は再描画を要求する。返す値は [`Self::open`]。
    pub(crate) fn tick(&self, window: &mut Window, cx: &mut App) -> f32 {
        let mut s = self.0.get();
        let now = drive::now();
        if let Some(moved) = s.moved.filter(|_| !s.touching) {
            if now.saturating_duration_since(moved) < IDLE {
                drive::draw_at(moved + IDLE, window, cx);
            } else {
                let to = if s.open.at(now).0 < HEIGHT / 2.0 {
                    0.0
                } else {
                    HEIGHT
                };
                s.open.go(to, Motion::Move, now, drive::animated(cx));
                s.moved = None;
                self.0.set(s);
            }
        }
        let (open, moving) = s.open.at(now);
        if moving {
            components::keep_drawing(window, cx);
        }
        open
    }

    /// ホイールと指のスライドの受け口。`scroll` は内容のスクロール位置。GPUI は後に描いたものから入力を渡すので、
    /// `inner` は内容より先に受け取る所（スクロールする要素の子か、一覧の後ろ）に、もう1つは画面全体の一番後ろに置く
    /// （見出しなど、内容の外を指しているとき用）。
    pub(crate) fn receiver(
        &self,
        scroll: &ScrollHandle,
        inner: bool,
    ) -> impl IntoElement + Styled + use<> {
        let (hero, area, scroll) = (self.clone(), scroll.clone(), scroll.clone());
        canvas(
            move |bounds: Bounds<_>, window, _| {
                let bounds = if inner { area.bounds() } else { bounds };
                window.insert_hitbox(bounds, HitboxBehavior::Normal)
            },
            move |_, hitbox, window, _| {
                let view = window.current_view();
                window.on_mouse_event(move |e: &ScrollWheelEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble
                        && hitbox.should_handle_scroll(window)
                        && hero.wheel(e, &scroll, inner, window)
                    {
                        cx.stop_propagation();
                        cx.notify(view);
                    }
                });
            },
        )
        .absolute()
    }

    /// 入力を受け取ったら `true`。
    fn wheel(
        &self,
        e: &ScrollWheelEvent,
        scroll: &ScrollHandle,
        inner: bool,
        window: &Window,
    ) -> bool {
        let mut s = self.0.get();
        if !inner && std::mem::take(&mut s.passed) {
            self.0.set(s);
            return false;
        }
        let now = drive::now();
        let was_touching = s.touching;
        s.touching = match e.touch_phase {
            TouchPhase::Started => true,
            TouchPhase::Ended | TouchPhase::Cancelled => false,
            _ => s.touching,
        };
        let d = e.delta.pixel_delta(window.line_height());
        let dy = if d.y.abs() > d.x.abs() {
            f32::from(d.y)
        } else {
            0.0
        };
        let at = scroll.offset();
        let pulled = pull(s.open.at(now).0, dy, at.y >= px(-0.5));
        if let Some((open, rest)) = pulled {
            s.open = Transition::rest(open);
            s.moved = Some(now);
            if rest < 0.0 {
                scroll.set_offset(point(at.x, at.y + px(rest)));
            }
        }
        // 指を離したら、寄せ始めるために再描画する。
        let released = was_touching && !s.touching && s.moved.is_some();
        let used = pulled.is_some() || released;
        s.passed = inner && !used;
        self.0.set(s);
        used
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hero_takes_the_pull_only_at_the_top_and_gives_the_rest_back() {
        assert_eq!(pull(0.0, 30.0, true), Some((30.0, 0.0)));
        assert_eq!(pull(0.0, 30.0, false), None, "the content scrolls first");
        assert_eq!(pull(100.0, 30.0, true), Some((HEIGHT, 0.0)));
        assert_eq!(pull(HEIGHT, 30.0, true), None);
        assert_eq!(pull(30.0, -50.0, true), Some((0.0, -20.0)));
        assert_eq!(pull(0.0, -50.0, true), None);
    }

    #[test]
    fn the_titles_never_show_together() {
        assert_eq!(title_alphas(0.0), (1.0, 0.0));
        assert_eq!(title_alphas(HEIGHT), (0.0, 1.0));
        for i in 0..=100 {
            let (small, big) = title_alphas(HEIGHT * i as f32 / 100.0);
            assert_eq!(small.min(big), 0.0, "{i}%");
        }
    }
}
