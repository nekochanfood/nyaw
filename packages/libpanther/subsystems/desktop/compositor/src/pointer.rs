//! ミラーリングから届くポインターの操作を、`wl_seat` のポインターへ送信する。ポインターの状態（指しているウィンドウ、アプリに伝えた位置）は
//! ここで管理する。固定と閉じ込めのプロトコルは [`lock`](super::lock) が扱う。
//!
//! VR のポインターは画面上の位置を直接指すため、移動量は指した位置の差分にする。固定したアプリが移動量を足していく
//! マウスカーソルは、指した位置と一致する。SDL はポインターがサーフェスに入った後に固定を要求するため、固定を有効にするときに、前の固定の
//! 間に伝えた位置との差分を移動量として送信する。送信しないと、別のウィンドウへ移って戻ったときにアプリのカーソルがずれる。

use super::*;

/// 面、その左上（`MotionEvent::location` の座標）、面の中の位置。
type Current = (WlSurface, Point<f64, Logical>, Point<f64, Logical>);

/// ポインターの状態。
#[derive(Default)]
pub(super) struct Pointing {
    /// ポインターが指しているウィンドウ（ダイアログを含む）と、指しているのがメニューかどうか。
    over: Option<(u64, bool)>,
    /// シートのポインターが最後に動いたミラーリングのウィンドウ。
    window: Option<u64>,
    /// ミラーリングのウィンドウごとの、最後のポインターの位置。両手が別のウィンドウを指すとき、押す前にシートのポインターを
    /// そのウィンドウへ戻すために使う。
    last_motion: HashMap<u64, (f32, f32)>,
    /// ポインターを受け取っているサーフェスと、その中の位置。
    current: Option<Current>,
    /// 固定しているサーフェスごとの、移動量で最後に伝えた位置。
    told: Vec<Told>,
}

struct Told {
    surface: WlSurface,
    at: Point<f64, Logical>,
    /// 記録の後で、ポインターがサーフェスを離れた。
    left: bool,
}

impl Pointing {
    /// 閉じたウィンドウの記録を捨てる。
    pub(super) fn forget_windows(&mut self, closed: &[u64]) {
        for id in closed {
            self.last_motion.remove(id);
        }
        self.window = self.window.filter(|id| !closed.contains(id));
    }
}

impl State {
    pub(super) fn pointer(&mut self, id: u64, event: PointerEvent) {
        let window = self
            .windows
            .iter()
            .find(|w| w.id == id)
            .map(|w| w.window.clone());
        if window.is_none() && !matches!(event, PointerEvent::Press(_, false)) {
            return;
        }
        let serial = SERIAL_COUNTER.next_serial();
        let time = self.time();
        let pointer = self.pointer.clone();
        match event {
            PointerEvent::Motion(x, y) => {
                self.shared.pointed.store(id, Ordering::Release);
                self.pointing.window = Some(id);
                let previous = self.pointing.last_motion.insert(id, (x, y));
                let Some(window) = window else { return };
                let geometry = window.geometry();
                let at = Point::<f64, Logical>::from((
                    position(x, geometry.size.w),
                    position(y, geometry.size.h),
                ));
                let location = geometry.loc.to_f64() + at;
                let under = self.surface_at(id, at);
                self.pointing.over = under.as_ref().map(|(owner, _, _, menu)| (*owner, *menu));
                let focus = under.map(|(_, surface, place, _)| (surface, place));
                // 移動量は、このウィンドウで直前に指した位置との差にする（モジュールの説明）。
                let delta = previous.map_or_else(Point::default, |(px, py)| {
                    at - Point::from((position(px, geometry.size.w), position(py, geometry.size.h)))
                });
                let motion = MotionEvent {
                    location,
                    serial,
                    time,
                };
                self.move_pointer(focus, &motion, delta);
            }
            PointerEvent::Press(button, down) => {
                // シートのポインターは1つなので、別の手が別のウィンドウの上で動かしたあとは、そのウィンドウを指して
                // いる。押す手のウィンドウへ戻してから押す（戻さないと、他方のウィンドウが押される）。
                if window.is_none() {
                    // 移動先が閉じていたら、別のサーフェスへ落とさずにシートの押下を解放する。
                    pointer.motion(
                        self,
                        None,
                        &MotionEvent {
                            location: pointer.current_location(),
                            serial,
                            time,
                        },
                    );
                } else if self.pointing.window != Some(id)
                    && let Some((x, y)) = self.pointing.last_motion.get(&id).copied()
                {
                    self.pointer(id, PointerEvent::Motion(x, y));
                }
                // 押した所のウィンドウ（ダイアログを含む）にフォーカスを移す。メニューを押したときは移さない
                // （メニューのフォーカスを外すと、アプリはメニューを閉じることがある）。
                match self.pointing.over {
                    Some((_, true)) => {}
                    Some((owner, false)) if down => self.focus(Some(owner)),
                    _ if down => self.focus(Some(self.front(id))),
                    _ => {}
                }
                pointer.button(
                    self,
                    &ButtonEvent {
                        serial,
                        time,
                        button: match button {
                            Button::Left => 0x110,
                            Button::Right => 0x111,
                            Button::Middle => 0x112,
                        },
                        state: if down {
                            smithay::backend::input::ButtonState::Pressed
                        } else {
                            smithay::backend::input::ButtonState::Released
                        },
                    },
                );
            }
            PointerEvent::Wheel(vertical, horizontal) => {
                use smithay::backend::input::{Axis, AxisSource};
                // 上・右が正の値を、Wayland の軸（下・右が正、1ノッチは15）にする。
                let mut frame = AxisFrame::new(time).source(AxisSource::Wheel);
                if vertical != 0 {
                    frame = frame
                        .value(Axis::Vertical, f64::from(-vertical) * 15.0)
                        .v120(Axis::Vertical, -vertical * 120);
                }
                if horizontal != 0 {
                    frame = frame
                        .value(Axis::Horizontal, f64::from(horizontal) * 15.0)
                        .v120(Axis::Horizontal, horizontal * 120);
                }
                pointer.axis(self, frame);
            }
        }
        pointer.frame(self);
    }

    /// ポインターを動かす。サーフェスを固定しているアプリには移動量だけを、ほかのアプリには位置と移動量を送信する。
    fn move_pointer(
        &mut self,
        focus: Option<(WlSurface, Point<f64, Logical>)>,
        motion: &MotionEvent,
        delta: Point<f64, Logical>,
    ) {
        let pointer = self.pointer.clone();
        // ボタンを押している間、`smithay` はフォーカスを押したサーフェスに保つ。
        let held = pointer.grab_start_data().and_then(|g| g.focus);
        // 固定は、固定したサーフェスにポインターがあるか、そのサーフェスで押している間は続く（サーフェスを移ると `smithay` が解除する）。
        let locked = pointer.current_focus().is_some_and(|s| {
            let on = |f: &Option<(WlSurface, _)>| f.as_ref().is_some_and(|(f, _)| *f == s);
            (on(&focus) || on(&held)) && self.locked(&s)
        });
        if !locked {
            pointer.motion(self, focus.clone(), motion);
        }
        // 位置は、受け取っているサーフェスの座標で保持する（指しているサーフェスとは限らない）。
        let receiver = pointer.current_focus();
        self.pointing.current = [&focus, &held]
            .into_iter()
            .flatten()
            .find(|(s, _)| receiver.as_ref() == Some(s))
            .map(|(surface, origin)| (surface.clone(), *origin, motion.location - *origin));
        let mut delta = delta;
        if locked {
            // ウィンドウの大きさが変わっても、アプリに伝えた位置との差を送る。
            if let Some((surface, _, at)) = &self.pointing.current
                && let Some(told) = self.pointing.told.iter().find(|t| t.surface == *surface)
            {
                delta = *at - told.at;
            }
            self.remember_locked();
        } else {
            self.forget_locked();
            // ここで固定を有効にしたときは、差を送り済み。
            if self.activate_pointer() {
                return;
            }
        }
        self.send_delta(focus, delta);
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

    /// 固定中のサーフェスに伝えた位置を記録する。
    fn remember_locked(&mut self) {
        let Some((surface, _, at)) = self.pointing.current.clone() else {
            return;
        };
        self.pointing
            .told
            .retain(|t| t.surface.alive() && t.surface != surface);
        self.pointing.told.push(Told {
            surface,
            at,
            left: false,
        });
    }

    /// 位置を送った後に、使えなくなった記録を捨てる。面を離れずに固定をやめたアプリは、送った位置を使うので、記録との
    /// 差を送らない。面を離れたアプリは固定の間のカーソルを残していることがあるので、記録を残す（osu!lazer）。
    fn forget_locked(&mut self) {
        let focus = self.pointer.current_focus();
        self.pointing.told.retain_mut(|t| {
            if focus.as_ref() != Some(&t.surface) {
                t.left = true;
            }
            t.left
        });
    }

    /// ポインターのあるサーフェスの固定または閉じ込めを有効にする。固定を有効にしたら、前の固定の間に伝えた位置との差分を送信し、
    /// `true` を返す。
    pub(super) fn activate_pointer(&mut self) -> bool {
        let Some(surface) = self.pointer.current_focus() else {
            return false;
        };
        let current = self
            .pointing
            .current
            .clone()
            .filter(|(s, ..)| *s == surface);
        let locked = self.activate_constraint(&surface, current.as_ref().map(|(_, _, at)| *at));
        if locked && let Some((_, origin, at)) = current {
            let previous = self
                .pointing
                .told
                .iter()
                .find(|t| t.surface == surface)
                .map(|t| t.at);
            self.remember_locked();
            if let Some(previous) = previous {
                self.send_delta(Some((surface, origin)), at - previous);
            }
        }
        locked
    }
}

/// 0〜1の座標を、`size` ピクセルの範囲の位置にする。1は範囲の最後のピクセルの中に置く（範囲の外へ出てポインターが離れない
/// ように）。範囲の外（キャプチャー元の外へはみ出したメニューを指す値）は、そのまま外の位置にする。
fn position(v: f32, size: i32) -> f64 {
    let at = f64::from(v) * f64::from(size);
    if (0.0..=1.0).contains(&v) {
        at.min(f64::from(size) - 0.5).max(0.0)
    } else {
        at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_stay_inside_the_window_unless_they_point_outside() {
        assert_eq!(position(0.0, 64), 0.0);
        assert_eq!(position(0.5, 64), 32.0);
        assert_eq!(position(1.0, 64), 63.5);
        assert_eq!(position(1.5, 64), 96.0);
        assert_eq!(position(-0.25, 64), -16.0);
    }
}
