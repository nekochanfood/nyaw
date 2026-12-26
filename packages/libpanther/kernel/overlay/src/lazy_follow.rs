//! LazyFollow: パネルをユーザーの向く方向へ緩やかに追従させる。
//!
//! - [`LazyFollow::hud`] では頭の位置と回転すべてに短い遅れで追従し、視界内の同じ位置に戻る。
//! - 既定では、起きている間は水平方向（ヨー）のみ参照。ピッチ・ロールは無視し、パネルは直立のまま頭方向（水平）を向く。HMD の高さには追従する。
//!   寝転がっている間は、頭の上をパネルの上とし、顔の正面に追従する（[`Pose::leveled`]）。
//!   頭より低い・高い所に置くパネルは、[`LazyFollow::facing_head`] で面を頭の位置へ傾けられる（頭のピッチは見ない）。
//! - 緩追従: 不感帯（[`LazyFollow::dead_zone`]）内は静止、外れると滑らかに回転して追従する。
//!   小さな首振りではパネルが移動しない。
//! - 歩行にも追従。頭から前方へ一定距離（[`LazyFollow::distance`]）を保つ位置へ遅延追従する。
//!
//! ステートフルな純粋計算のため、ランタイムなしでテスト可能。パネルへの適用は `Overlay::set_lazy_follow`。

use crate::{Mat3, Pose, Quat, Vec3};

/// 向きの不感帯（rad、25°）。ユーザーの向きとパネル方位の差がこれを超えると追従開始。
const DEAD_ZONE: f32 = 0.436;
/// 追従停止の差（rad、2°）。開始閾値より小さくしてヒステリシスで往復を防止。
const REST: f32 = 0.035;
/// 向きが差の63%を埋める時定数（秒）。
const TURN_TAU: f32 = 0.6;
/// 位置（距離・高さ）が差の63%を埋める時定数（秒）。
const MOVE_TAU: f32 = 0.3;

/// [`crate::Overlay::set_lazy_follow`] で設定する追従パラメーターと現在の状態。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LazyFollow {
    /// 頭から前方（起きている間は水平方向）に保つ距離（m）。
    pub distance: f32,
    /// 頭の高さからの上下のオフセット（m。上が正）。既定は0（HMD と同じ高さ）。寝転がっている間は頭の上方向を上とする。
    pub height: f32,
    /// 向きの不感帯（rad）。
    pub dead_zone: f32,
    /// 向き追従の時定数（秒）。大きいほど緩やか。
    pub turn_tau: f32,
    /// 位置追従の時定数（秒）。
    pub move_tau: f32,
    /// 面を頭の位置へ向ける（上下にも傾ける）。`false` なら上下には傾けず、頭の方を向く。
    pub facing_head: bool,
    state: Option<State>,
    hud: bool,
    smoothed_head: Option<Pose>,
}

/// 追従の現在状態: パネルの位置と、追従の向き。
#[derive(Debug, Clone, Copy, PartialEq)]
struct State {
    position: Vec3,
    /// 頭から見たパネルの方向（前方 `-Z`）と、パネルを立てる上方向（`+Y`）。[`Pose::leveled`] の向きを追う。
    frame: Quat,
    /// 向きの追従中（不感帯を出てからほぼ追従完了まで）。
    chasing: bool,
}

impl LazyFollow {
    /// 頭から `distance` m の距離で HMD の高さに配置する。
    pub fn new(distance: f32) -> Self {
        Self {
            distance,
            height: 0.0,
            dead_zone: DEAD_ZONE,
            turn_tau: TURN_TAU,
            move_tau: MOVE_TAU,
            facing_head: false,
            state: None,
            hud: false,
            smoothed_head: None,
        }
    }

    /// 視界基準で位置と傾きを保つ。小さな動きも滑らかに追い、急な振り向きでは遅れを制限する。
    pub fn hud(mut self) -> Self {
        self.hud = true;
        self.with_time_constants(0.075, 0.05)
    }

    fn step_hud(&mut self, head: &Pose, dt: f32) -> Pose {
        let previous = self.smoothed_head.unwrap_or(*head);
        let delta = (previous.position - head.position) * (1.0 - blend(dt, self.move_tau));
        let position = head.position + delta.clamp_length_max(0.03);
        let angle = previous.orientation.angle_between(head.orientation);
        let lag = (1.0 - blend(dt, self.turn_tau)).min(6f32.to_radians() / angle.max(1e-6));
        let orientation = head.orientation.slerp(previous.orientation, lag);
        let anchor = Pose::new(position, orientation);
        self.smoothed_head = Some(anchor);
        let tilt = if self.facing_head {
            Quat::from_rotation_x(self.height.atan2(self.distance))
        } else {
            Quat::IDENTITY
        };
        anchor * Pose::new(Vec3::new(0.0, self.height, -self.distance), tilt)
    }

    /// 頭の高さからのオフセット（m）。
    pub fn at_height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    /// 面を頭の位置へ向け、頭より低い・高い所では上下にも傾ける（下に置くパネルが垂直すぎて見にくくならない）。
    /// 起きている間の傾きは頭とパネルの位置だけで決まり、頭のピッチ・ロールは見ない。
    pub fn facing_head(mut self) -> Self {
        self.facing_head = true;
        self
    }

    /// 向きの不感帯（rad）。
    pub fn with_dead_zone(mut self, dead_zone: f32) -> Self {
        self.dead_zone = dead_zone;
        self
    }

    /// 向き・位置の追従時定数（秒）。小さいほど高速に追従（テストでの短縮用など）。
    pub fn with_time_constants(mut self, turn: f32, movement: f32) -> Self {
        (self.turn_tau, self.move_tau) = (turn, movement);
        self
    }

    /// 1フレーム進めてパネルの新しい姿勢を返す。初回は追従せず頭の正面に即座に配置する。
    pub fn step(&mut self, head: &Pose, dt: f32) -> Pose {
        if self.hud {
            return self.step_hud(head, dt);
        }
        let up = head.panel_up();
        // 起きたまま真上・真下を見ている間は水平の向きが決まらないので、今の向きを保つ。
        let look = (head.forward().cross(up).length() > 1e-3).then(|| head.leveled().orientation);
        let mut state = match self.state {
            Some(mut state) => {
                let off = look.map_or(0.0, |q| state.frame.angle_between(q));
                if off > self.dead_zone {
                    state.chasing = true;
                } else if off < REST {
                    state.chasing = false;
                }
                let k = blend(dt, self.turn_tau);
                if let Some(look) = look.filter(|_| state.chasing) {
                    state.frame = state.frame.slerp(look, k);
                } else if up == Vec3::Y {
                    // 起き上がった後に、不感帯の分の傾きを残さない。
                    let level = Quat::from_rotation_arc(state.frame * Vec3::Y, up);
                    state.frame = Quat::IDENTITY.slerp(level, k) * state.frame;
                }
                state.position = state
                    .position
                    .lerp(self.target(head, state.frame), blend(dt, self.move_tau));
                state
            }
            None => {
                let frame = look.unwrap_or(Quat::IDENTITY);
                State {
                    position: self.target(head, frame),
                    frame,
                    chasing: false,
                }
            }
        };
        state.frame = state.frame.normalize();
        self.state = Some(state);
        // 追従の上方向を保ったまま、頭の方を向く。頭が真上・真下にある場合のみ向きを維持。
        let up = state.frame * Vec3::Y;
        let to_head = head.position - state.position;
        let rise = to_head.dot(up);
        let flat = to_head - up * rise;
        let z = flat.try_normalize().unwrap_or(state.frame * Vec3::Z);
        let x = up.cross(z);
        // 頭の位置へ傾ける: 上方向に沿って立てた面を、パネルの左右の軸の周りに、頭を見上げる・見下ろす角度だけ起こす。
        let tilt = if self.facing_head {
            Quat::from_axis_angle(x, -rise.atan2(flat.length().max(1e-3)))
        } else {
            Quat::IDENTITY
        };
        Pose::new(
            state.position,
            tilt * Quat::from_mat3(&Mat3::from_cols(x, up, z)),
        )
    }

    /// 追従の向き `frame` で、頭から前方へ `distance`、上へ `height` の位置。
    fn target(&self, head: &Pose, frame: Quat) -> Vec3 {
        head.position + frame * Vec3::new(0.0, self.height, -self.distance)
    }
}

/// 時定数 `tau` の指数追従における `dt` 秒での進行割合（0〜1）。
fn blend(dt: f32, tau: f32) -> f32 {
    1.0 - (-dt / tau.max(1e-3)).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(x: f32, y: f32, z: f32, yaw: f32) -> Pose {
        // yaw は +X 方向を正とする（`bearing` と同じ規約）。
        Pose::new(Vec3::new(x, y, z), Quat::from_rotation_y(-yaw))
    }

    fn settle(lf: &mut LazyFollow, h: &Pose) -> Pose {
        let mut p = lf.step(h, 0.011);
        for _ in 0..2000 {
            p = lf.step(h, 0.011);
        }
        p
    }

    #[test]
    fn hud_stays_low_in_the_view_through_pitch_roll_and_translation() {
        let mut follow = LazyFollow::new(0.9).at_height(-0.4).facing_head().hud();
        let head = Pose::new(
            Vec3::Y,
            Quat::from_rotation_x(-1.0) * Quat::from_rotation_z(0.4),
        );
        let local = head.inverse() * follow.step(&head, 0.011);
        let offset = Vec3::new(0.0, -0.4, -0.9);
        assert!(local.position.abs_diff_eq(offset, 1e-5));
        assert!((local.orientation * Vec3::Z).abs_diff_eq(-offset.normalize(), 1e-5));
        let turned = Pose::new(Vec3::X, Quat::from_rotation_y(2.0));
        let moving = turned.inverse() * follow.step(&turned, 0.011);
        let error = moving.position.distance(offset);
        assert!(error > 0.001 && error < 0.14);
        let settled = turned.inverse() * settle(&mut follow, &turned);
        assert!(settled.position.abs_diff_eq(offset, 1e-4));
    }

    #[test]
    fn starts_in_front_of_the_head_at_head_height_facing_it() {
        let mut lf = LazyFollow::new(1.5);
        let p = lf.step(&head(0.0, 1.6, 0.0, 0.0), 0.011);
        assert!(
            p.position.abs_diff_eq(Vec3::new(0.0, 1.6, -1.5), 1e-4),
            "{:?}",
            p.position
        );
        // 表面（`+Z`）が頭の方（`+Z`）を向く。
        assert!((p.orientation * Vec3::Z).abs_diff_eq(Vec3::Z, 1e-4));
    }

    #[test]
    fn small_head_turns_are_ignored_but_a_big_turn_is_followed() {
        let mut lf = LazyFollow::new(1.0);
        let start = lf.step(&head(0.0, 1.6, 0.0, 0.0), 0.011);
        // 不感帯内（10°）: 移動しない。
        let small = settle(&mut lf, &head(0.0, 1.6, 0.0, 10f32.to_radians()));
        assert!(
            small.position.abs_diff_eq(start.position, 1e-3),
            "{:?}",
            small.position
        );
        // 不感帯外（90°）: 向いた方向へ回り込む（追従完了すると正面）。
        let big = settle(&mut lf, &head(0.0, 1.6, 0.0, 90f32.to_radians()));
        assert!(
            big.position.abs_diff_eq(Vec3::new(1.0, 1.6, 0.0), 5e-2),
            "{:?}",
            big.position
        );
    }

    #[test]
    fn follows_walking_at_a_constant_distance_and_height() {
        let mut lf = LazyFollow::new(1.2);
        lf.step(&head(0.0, 1.6, 0.0, 0.0), 0.011);
        // 歩行してしゃがむ（高さに追従する）。
        let h = head(3.0, 1.1, -2.0, 0.0);
        let p = settle(&mut lf, &h);
        let flat = Vec3::new(
            p.position.x - h.position.x,
            0.0,
            p.position.z - h.position.z,
        );
        assert!((flat.length() - 1.2).abs() < 1e-2, "{}", flat.length());
        assert!(
            (p.position.y - 1.1).abs() < 1e-2,
            "高さ不一致 {}",
            p.position.y
        );
    }

    #[test]
    fn looking_up_or_tilting_the_head_does_not_move_or_tilt_the_panel() {
        let mut lf = LazyFollow::new(1.0);
        let flat = lf.step(&head(0.0, 1.6, 0.0, 0.0), 0.011);
        // 見上げて首を傾ける。
        let tilted = Pose::new(
            Vec3::new(0.0, 1.6, 0.0),
            Quat::from_rotation_x(0.4) * Quat::from_rotation_z(0.3),
        );
        let p = settle(&mut lf, &tilted);
        assert!(p.position.abs_diff_eq(flat.position, 1e-2));
        // パネルは直立を維持（上が `+Y`）。
        assert!((p.orientation * Vec3::Y).abs_diff_eq(Vec3::Y, 1e-4));
    }

    /// 頭の位置へ向けるパネルは、頭より下に置くと上へ傾き、面が頭の位置を向く。頭のピッチでは傾かない。
    #[test]
    fn a_panel_facing_the_head_tilts_up_from_below() {
        let mut lf = LazyFollow::new(0.9).at_height(-0.3).facing_head();
        let h = head(0.0, 1.6, 0.0, 0.0);
        let p = lf.step(&h, 0.011);
        let normal = p.orientation * Vec3::Z;
        let to_head = (h.position - p.position).normalize();
        assert!(normal.abs_diff_eq(to_head, 1e-4), "{normal:?} {to_head:?}");
        // 上へ傾く（法線が上を向き、上の軸は奥へ倒れる）。左右の軸は水平のまま。
        assert!(normal.y > 0.2);
        assert!((p.orientation * Vec3::X).y.abs() < 1e-4);
        // 見上げても、傾きは変わらない。
        let up = Pose::new(h.position, Quat::from_rotation_x(0.5));
        let q = settle(&mut lf, &up);
        assert!((q.orientation * Vec3::Z).abs_diff_eq(normal, 1e-3));
    }

    /// 寝転がると、起きている間に置いたパネルも顔の正面へ来る。起き上がると、傾きを残さず直立に戻る。
    #[test]
    fn lying_down_brings_the_panel_in_front_of_the_face_and_sitting_up_levels_it() {
        use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};
        let sitting = head(0.0, 1.2, 0.0, 0.4);
        for (name, lying) in [
            ("仰向け", Quat::from_rotation_x(FRAC_PI_2)),
            (
                "仰向けで首を回す",
                Quat::from_rotation_x(FRAC_PI_2) * Quat::from_rotation_y(FRAC_PI_4),
            ),
            ("右が下", Quat::from_rotation_z(-FRAC_PI_2)),
            ("左が下", Quat::from_rotation_z(FRAC_PI_2)),
        ] {
            let lying = Pose::new(Vec3::new(0.0, 0.3, 0.5), lying);
            for started_lying in [false, true] {
                let mut lf = LazyFollow::new(1.0).at_height(-0.2).facing_head();
                if !started_lying {
                    settle(&mut lf, &sitting);
                }
                let p = lying.inverse() * settle(&mut lf, &lying);
                let expected = Vec3::new(0.0, -0.2, -1.0);
                assert!(
                    p.position.abs_diff_eq(expected, 4e-2),
                    "{name}: {}",
                    p.position
                );
                assert!((p.orientation * Vec3::Z).dot(-p.position.normalize()) > 0.999);
                assert!(
                    (p.orientation * Vec3::X).abs_diff_eq(Vec3::X, 4e-2),
                    "{name}"
                );

                // 起き上がる途中（追従が止まりうる角度）を経ても、直立に戻る。
                let p = settle(&mut lf, &sitting);
                assert!((p.orientation * Vec3::X).y.abs() < 1e-3, "{name}");
                assert!((p.position.y - 1.0).abs() < 1e-3, "{name}: {}", p.position);
            }
        }
    }

    #[test]
    fn turns_the_shortest_way_round() {
        let mut lf = LazyFollow::new(1.0);
        let start = lf.step(&head(0.0, 0.0, 0.0, 170f32.to_radians()), 0.011);
        // 170° → -170° は20°の差（不感帯内）で、逆回りの340°を取らない。
        let p = settle(&mut lf, &head(0.0, 0.0, 0.0, -170f32.to_radians()));
        assert!(p.position.abs_diff_eq(start.position, 1e-4), "{p:?}");
        // 170° → -130° は60°の差。180°を越える近い方を回り、正面（`-Z`）側を通らない。
        for _ in 0..500 {
            let p = lf.step(&head(0.0, 0.0, 0.0, -130f32.to_radians()), 0.011);
            assert!(p.position.z > 0.5, "{p:?}");
        }
    }
}
