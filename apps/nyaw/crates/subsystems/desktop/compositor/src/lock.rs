//! ポインタの固定（`zwp_pointer_constraints_v1`）と相対移動（`zwp_relative_pointer_v1`）。
//!
//! この 2 つが無いと、SDL のアプリは相対モードを有効にできない。osu!lazer（高精度マウス）は、その後に別のウィンドウ
//! へ移って戻ると、ポインタの移動を反映しなくなる。
//!
//! nyaw のポインタは画面上の位置を直接指すので、移動量は指した位置の差にする。固定したアプリが移動量を足していく
//! カーソルは、指した位置と一致する。SDL はポインタが面に入った後に固定を頼むので、固定を有効にするときに、前の固定の
//! 間に伝えた位置との差を移動量として送る。送らないと、別のウィンドウへ移って戻ったときに、アプリのカーソルがずれる。

use smithay::{
    delegate_pointer_constraints, delegate_relative_pointer,
    wayland::pointer_constraints::{
        PointerConstraint, PointerConstraintsHandler, with_pointer_constraint,
    },
};

use super::*;

/// 面、その左上（`MotionEvent::location` の座標）、面の中の位置。
type Current = (WlSurface, Point<f64, Logical>, Point<f64, Logical>);

/// ポインタの位置の記録（面の左上からの位置）。
#[derive(Default)]
pub(super) struct Positions {
    /// 今のポインタの位置。
    current: Option<Current>,
    /// 固定している面ごとの、移動量で最後に伝えた位置。
    locked: Vec<Told>,
}

struct Told {
    surface: WlSurface,
    at: Point<f64, Logical>,
    /// 記録の後で、ポインタが面を離れた。
    left: bool,
}

impl State {
    /// ポインタを動かす。面を固定しているアプリには移動量だけを、ほかのアプリには位置と移動量を送る。
    pub(super) fn move_pointer(
        &mut self,
        focus: Option<(WlSurface, Point<f64, Logical>)>,
        motion: &MotionEvent,
        delta: Point<f64, Logical>,
    ) {
        let pointer = self.pointer.clone();
        // ボタンを押している間、smithay はフォーカスを押した面に保つ。
        let held = pointer.grab_start_data().and_then(|g| g.focus);
        // 固定は、固定した面にポインタがあるか、その面で押している間は続く（面を移ると smithay が解除する）。
        let locked = pointer.current_focus().is_some_and(|s| {
            let on = |f: &Option<(WlSurface, _)>| f.as_ref().is_some_and(|(f, _)| *f == s);
            (on(&focus) || on(&held)) && self.locked(&s)
        });
        if !locked {
            pointer.motion(self, focus.clone(), motion);
        }
        // 位置は、受け取っている面の座標で覚える（指している面とは限らない）。
        let receiver = pointer.current_focus();
        self.positions.current = [&focus, &held]
            .into_iter()
            .flatten()
            .find(|(s, _)| receiver.as_ref() == Some(s))
            .map(|(surface, origin)| (surface.clone(), *origin, motion.location - *origin));
        let mut delta = delta;
        if locked {
            // ウィンドウの大きさが変わっても、アプリに伝えた位置との差を送る。
            if let Some((surface, _, at)) = &self.positions.current
                && let Some(told) = self.positions.locked.iter().find(|t| t.surface == *surface)
            {
                delta = *at - told.at;
            }
            self.remember_locked();
        } else {
            self.forget_locked();
            // ここで固定を有効にしたときは、差を送り済み。
            if self.activate_constraint() {
                return;
            }
        }
        self.send_delta(focus, delta);
    }

    fn locked(&self, surface: &WlSurface) -> bool {
        with_pointer_constraint(surface, &self.pointer, |c| {
            c.is_some_and(|c| c.is_active() && matches!(*c, PointerConstraint::Locked(_)))
        })
    }

    fn send_delta(
        &mut self,
        focus: Option<(WlSurface, Point<f64, Logical>)>,
        delta: Point<f64, Logical>,
    ) {
        if delta == Point::default() {
            return;
        }
        let pointer = self.pointer.clone();
        let utime = self.started.elapsed().as_micros() as u64;
        pointer.relative_motion(
            self,
            focus,
            &RelativeMotionEvent {
                delta,
                delta_unaccel: delta,
                utime,
            },
        );
        pointer.frame(self);
    }

    /// 固定中の面に伝えた位置を覚える。
    fn remember_locked(&mut self) {
        let Some((surface, _, at)) = self.positions.current.clone() else {
            return;
        };
        self.positions
            .locked
            .retain(|t| t.surface.alive() && t.surface != surface);
        self.positions.locked.push(Told {
            surface,
            at,
            left: false,
        });
    }

    /// 位置を送った後に、使えなくなった記録を捨てる。面を離れずに固定をやめたアプリは、送った位置を使うので、記録との
    /// 差を送らない。面を離れたアプリは固定の間のカーソルを残していることがあるので、記録を残す（osu!lazer）。
    fn forget_locked(&mut self) {
        let focus = self.pointer.current_focus();
        self.positions.locked.retain_mut(|t| {
            if focus.as_ref() != Some(&t.surface) {
                t.left = true;
            }
            t.left
        });
    }

    /// ポインタのある面が固定か閉じ込めを頼んでいれば、有効にする。固定を有効にしたら `true`。閉じ込めは、nyaw の
    /// ポインタがウィンドウの外へ出ないので、追加の処理は要らない。
    fn activate_constraint(&mut self) -> bool {
        let Some(surface) = self.pointer.current_focus() else {
            return false;
        };
        // 範囲を指定した固定や閉じ込めは、ポインタが範囲に入るまで有効にしない。
        let at = self
            .positions
            .current
            .as_ref()
            .filter(|(s, ..)| *s == surface)
            .map(|(_, _, at)| at.to_i32_floor::<i32>());
        let activated = with_pointer_constraint(&surface, &self.pointer, |c| {
            let inside = |c: &PointerConstraint| {
                c.region()
                    .is_none_or(|region| at.is_some_and(|at| region.contains(at)))
            };
            c.filter(|c| !c.is_active() && inside(c)).is_some_and(|c| {
                c.activate();
                matches!(*c, PointerConstraint::Locked(_))
            })
        });
        let Some((current, origin, at)) = self.positions.current.clone() else {
            return activated;
        };
        if !activated || current != surface {
            return activated;
        }
        let previous = self
            .positions
            .locked
            .iter()
            .find(|t| t.surface == surface)
            .map(|t| t.at);
        self.remember_locked();
        if let Some(previous) = previous {
            self.send_delta(Some((surface, origin)), at - previous);
        }
        true
    }
}

impl PointerConstraintsHandler for State {
    fn new_constraint(&mut self, surface: &WlSurface, pointer: &PointerHandle<Self>) {
        if pointer.current_focus().as_ref() == Some(surface) {
            self.activate_constraint();
        }
    }

    /// nyaw のポインタの位置はアプリが指定できない。
    fn cursor_position_hint(
        &mut self,
        _surface: &WlSurface,
        _pointer: &PointerHandle<Self>,
        _location: Point<f64, Logical>,
    ) {
    }
}

delegate_relative_pointer!(State);
delegate_pointer_constraints!(State);
