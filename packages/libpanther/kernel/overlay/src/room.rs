//! 出したパネルのために場所を空ける: ぶつかる独立したパネルを奥へ押す（[`Overlay::make_room`]）。

use super::*;

/// 丸めの誤差（m）。ちょうど間隔だけ離れたものを、ぶつかっているとみなさない。
const SLACK: f32 = 1e-4;

/// あるパネルから見た、面を囲む箱（最小と最大の角。+Z が手前）。
type Bounds = (Vec3, Vec3);

/// 奥行き `depth`（手前が正）の `q` を、`taken` のどれにもぶつからないように奥へ押す量。ぶつかるのは、縦横の範囲が
/// 重なり、奥行きの間が `gap` に満たないもの。押した先で別のものにぶつかれば、そのさらに奥まで押す。
fn push_back(q: Bounds, taken: &[Bounds], gap: f32) -> f32 {
    let mut back = 0.0;
    while let Some(hit) = taken.iter().find(|t| {
        q.0.x < t.1.x
            && t.0.x < q.1.x
            && q.0.y < t.1.y
            && t.0.y < q.1.y
            && q.1.z - back > t.0.z - gap + SLACK
            && q.0.z - back < t.1.z + gap - SLACK
    }) {
        back = q.1.z - (hit.0.z - gap);
    }
    back
}

impl Overlay {
    /// 動きが終わったときの `id` の姿勢（移っている途中なら行き先。子なら親の行き先に付いた姿勢）。
    pub(crate) fn rest_pose(&self, id: PanelId) -> Pose {
        let p = &self.panels[id];
        match p.parent {
            Some(q) => {
                let offset = match q.slot {
                    Some(tilt) => self.slot_offset(id, q.panel, tilt),
                    None => p.offset,
                };
                self.rest_pose(q.panel) * offset
            }
            None => (self.glides.get(&id)).and_then(|g| g.to).unwrap_or(p.pose),
        }
    }

    /// `id` とぶつかる独立したパネルを、`id` の面の奥へ滑らかに押す（[`Style::shift`]）。`gap`（m。等倍設計値で UI
    /// スケールが適用される）は、ぶつかるとみなす奥行きの間であり、押した後に空ける間でもある。押したパネルが別の
    /// パネルにぶつかれば、それも順に押す。
    ///
    /// 退避させるのは、呼び出しに追従する（[`Self::set_follow_summon`]）表示中のパネルのみ。ユーザーが配置して残したもの、
    /// ロック済みのもの、グラブ中のもの、アタッチ済みのものは動かさない。
    pub fn make_room(&mut self, id: PanelId, gap: f32) {
        if self.panels.get(id).is_none_or(|p| p.closed) {
            return;
        }
        let gap = gap * self.scale();
        let at = self.rest_pose(id);
        let to_local = at.inverse();
        let bounds = |q: PanelId| {
            let p = &self.panels[q];
            let pose = to_local * self.rest_pose(q);
            let half = p.size / 2.0 - Vec2::splat(face_margin(p));
            let corners = [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)]
                .map(|(x, y)| pose.transform_point(Vec3::new(x * half.x, y * half.y, 0.0)));
            let min = corners.into_iter().reduce(Vec3::min).expect("4 corners");
            let max = corners.into_iter().reduce(Vec3::max).expect("4 corners");
            (min, max)
        };
        let base = root(&self.panels, id);
        let mut others: Vec<(PanelId, Bounds)> = (self.present.iter().copied())
            .filter(|&q| q != id && q != base && self.yields(q))
            .map(|q| (q, bounds(q)))
            .collect();
        // 手前のものから順に押す（並びの前後を保つ）。
        others.sort_by(|a, b| b.1.1.z.total_cmp(&a.1.1.z));
        let mut taken = vec![bounds(id)];
        let mut pushes = Vec::new();
        for (q, face) in others {
            let back = push_back(face, &taken, gap);
            if back > 0.0 {
                let by = Vec3::Z * back;
                taken.push((face.0 - by, face.1 - by));
                pushes.push((q, back));
            }
        }
        for (q, back) in pushes {
            let mut pose = self.rest_pose(q);
            pose.position -= at.orientation * Vec3::Z * back;
            self.glide_to(q, Some(pose), self.style.shift);
        }
    }

    /// 場所を空けるために動かしてよいパネルか（[`Self::make_room`]）。
    fn yields(&self, id: PanelId) -> bool {
        let p = &self.panels[id];
        p.follows_summon
            && !p.closed
            && !p.hidden
            && !p.locked
            && p.parent.is_none()
            && p.attached.is_none()
            && p.lazy_follow.is_none()
            && !self.grabbed(id)
    }
}

#[cfg(test)]
mod tests;
