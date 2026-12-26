//! 親パネルの面に吸着する子パネル（[`Parent::surface`]）をグラブして動かすときの位置計算。
//! ドッキング（`dock.rs`）とは別の仕組みで、面上を滑るように動かし、効果音やオーバーシュートは付けない。

use super::*;

/// 親パネルの面に吸着する子パネル（[`Parent::surface`]）を面より手前に浮かせる距離、吸着距離、手前へ引いて分離する距離（m）。
pub const SURFACE_LIFT: f32 = 0.015;
const SURFACE_CATCH: f32 = 0.08;
const SURFACE_TEAR: f32 = 0.12;

/// グラブ中の子パネルを親パネルの面に吸着させる。手 `hand` が `target` に配置しようとしている（レーザー沿いの距離 `len`）とき、
/// 面に沿わせるなら配置姿勢を返す。`state` は吸着時点の手の奥行きと距離。面上の位置は手と `target` を結ぶ線が面と
/// 交わる位置で、手を横に振っても面から離れない。手（またはスティック）で手前へ引くか、中心が親パネルの外へ出ると分離する。
/// 吸着も分離も効果音やオーバーシュートは付けない。
pub(crate) fn on_surface(
    parent: &Panel,
    hand: Vec3,
    target: Vec3,
    len: f32,
    state: &mut Option<(f32, f32)>,
) -> Option<Pose> {
    let to_parent = parent.pose.inverse();
    let (from, to) = (
        to_parent.transform_point(hand),
        to_parent.transform_point(target),
    );
    // 手が面の裏側にあるか、面から遠ざかる向きなら吸着しない。
    if from.z <= SURFACE_LIFT || from.z <= to.z {
        *state = None;
        return None;
    }
    let hit = from.lerp(to, (from.z - SURFACE_LIFT) / (from.z - to.z));
    let half = parent.size / 2.0;
    let within = |p: Vec3| p.x.abs() <= half.x && p.y.abs() <= half.y;
    let stays = match *state {
        Some((depth, at)) => within(hit) && from.z - depth + at - len <= SURFACE_TEAR,
        None => within(to) && (to.z - SURFACE_LIFT).abs() < SURFACE_CATCH,
    };
    if !stays {
        *state = None;
        return None;
    }
    Some(parent.pose * Pose::new(Vec3::new(hit.x, hit.y, SURFACE_LIFT), Quat::IDENTITY))
}
