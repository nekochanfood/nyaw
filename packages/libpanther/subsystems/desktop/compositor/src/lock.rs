//! ポインターの固定（`zwp_pointer_constraints_v1`）と相対移動（`zwp_relative_pointer_v1`）。
//!
//! この2つが無いと、SDL のアプリは相対モードを有効にできない。osu!lazer（高精度マウス）は、その後に別のウィンドウ
//! へ移って戻ると、ポインターの移動を反映しなくなる。

use smithay::{
    delegate_pointer_constraints, delegate_relative_pointer,
    wayland::pointer_constraints::{
        PointerConstraint, PointerConstraintsHandler, with_pointer_constraint,
    },
};

use super::*;

impl State {
    /// サーフェスがポインターを固定しているか判定する。
    pub(super) fn locked(&self, surface: &WlSurface) -> bool {
        with_pointer_constraint(surface, &self.pointer, |c| {
            c.is_some_and(|c| c.is_active() && matches!(*c, PointerConstraint::Locked(_)))
        })
    }

    /// サーフェスが固定または閉じ込めを要求していれば有効にする。固定を有効にしたら `true`。`at` はサーフェス内のポインターの位置で、
    /// 範囲を指定した要求は、位置が範囲に入るまで有効にしない。閉じ込めは、VR のポインターがウィンドウの外へ出ないため
    /// 追加の処理は不要。
    pub(super) fn activate_constraint(
        &self,
        surface: &WlSurface,
        at: Option<Point<f64, Logical>>,
    ) -> bool {
        let at = at.map(|at| at.to_i32_floor::<i32>());
        with_pointer_constraint(surface, &self.pointer, |c| {
            let inside = |c: &PointerConstraint| {
                c.region()
                    .is_none_or(|region| at.is_some_and(|at| region.contains(at)))
            };
            c.filter(|c| !c.is_active() && inside(c)).is_some_and(|c| {
                c.activate();
                matches!(*c, PointerConstraint::Locked(_))
            })
        })
    }
}

impl PointerConstraintsHandler for State {
    fn new_constraint(&mut self, surface: &WlSurface, pointer: &PointerHandle<Self>) {
        if pointer.current_focus().as_ref() == Some(surface) {
            self.activate_pointer();
        }
    }

    /// VR のポインターの位置はアプリが指定できない。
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
