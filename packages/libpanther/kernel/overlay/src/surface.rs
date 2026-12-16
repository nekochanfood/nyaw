//! 親の面に吸い付く子（[`Parent::surface`]）を掴んで動かすときの位置。ドックの磁石（`magnet.rs`）とは別の仕組みで、
//! 面の上を滑るように動かし、音や行き過ぎる動きは付けない。

use super::*;

/// 親の面に吸い付く子（[`Parent::surface`]）を、面より手前に浮かせる距離と、面に吸い付く距離・手前へ引いて離れる距離（m）。
pub const SURFACE_LIFT: f32 = 0.015;
const SURFACE_CATCH: f32 = 0.08;
const SURFACE_TEAR: f32 = 0.12;

/// 掴んでいる子を親の面に吸い付ける。手 `hand` が `target` に置こうとしている（レーザー沿いの距離 `len`）とき、面に
/// 沿わせるなら置く姿勢を返す。`state` は吸い付いた時点の手の奥行きと距離。面の上の位置は手と `target` を結ぶ線が面と
/// 交わる所で、手を横に振っても面から離れない。手（またはスティック）で手前へ引くか、中心が親の外へ出ると離れる。
/// 吸い付きも離れも音や行き過ぎる動きを付けない。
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
    // 手が面の裏にあるか、面から遠ざかる向きなら吸い付かない。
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
