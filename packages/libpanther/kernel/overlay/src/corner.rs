//! 角をグラブして縦横の解像度を変更する（[`Overlay::set_corner_resize`]）。中心を固定し、手が動いた軸のみ両側へ対称に
//! 拡大・縮小する。1m あたりのピクセル数は維持するため、UI の表示領域（ビューポート）が広がる・狭まる。
//! グラブ中は解像度を変更せず（再描画させない）、コンテンツを半透明の黒い代替プレートへフェードで切り替えてプレートのみを
//! 伸縮させる。リリース時に解像度を変更し、新しいサイズの画像が届いたらコンテンツへフェードで戻す。

use super::*;

/// 角の線をパネル平面からどれだけ奥に配置するか（m）。同一平面だと Z ファイティングが起きる。
pub(crate) const LINE_SINK: f32 = 0.01;

/// 角とみなす範囲: パネル平面の角から内側へこの幅（px）と、その外側の影の余白。
// ponytail: 固定の幅。グラブしにくい・誤操作するならここで調整する。
const ZONE_PX: f32 = 64.0;
/// 代替プレートの画像のピクセル数（パネルのピクセル数に対する比率。無地のため粗くてよい）。
const STAND_IN_SCALE: f32 = 0.25;
/// リリース後、新しいサイズの画像を待つ上限（秒）。画像が届かなくても（非表示中など）、これを過ぎたらコンテンツへ戻す。
const STAND_IN_WAIT: f32 = 1.0;

/// 角のグラブで変更できる解像度の範囲と、縦横比を保持するか（[`Overlay::set_corner_resize`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResizeLimits {
    pub min: (u32, u32),
    pub max: (u32, u32),
    /// グラブ開始時の縦横比のままサイズを変更する。
    pub keep_aspect: bool,
}

impl ResizeLimits {
    /// 解像度の下限と上限（下限は 1px 以上、上限は下限以上）。
    fn bounds(&self) -> (Vec2, Vec2) {
        let lo = Vec2::new(self.min.0.max(1) as f32, self.min.1.max(1) as f32);
        (lo, Vec2::new(self.max.0 as f32, self.max.1 as f32).max(lo))
    }
}

/// 角をグラブしてサイズ変更中の状態。パネル自体はリリースまで変更しない。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Stretch {
    pub(crate) panel: PanelId,
    /// グラブした角（パネルローカルの x・y の向き。右上なら `(1, 1)`）。
    pub(crate) corner: Vec2,
    /// グラブ点から角までの距離（m）。レーザーの交点にこれを足すとサイズの半分になり、角がレーザーに追従する。
    grip: Vec2,
    /// 補間中のサイズ（m。影の余白を含むパネル全体。解像度への丸め前）。代替プレートと角の線はこのサイズで配置する。
    pub(crate) size: Vec2,
    /// グラブ開始時のサイズ（m。縦横比保持の基準比率）。
    start: Vec2,
    /// 下端を固定する（ダッシュボードにドッキング中のパネル）。縦は上角のみが動き、横は両側へ対称に広がる。
    /// それ以外のパネルは中心を固定する。
    anchored: bool,
    /// リリース時に適用する解像度（`size` を丸めて範囲内にクランプした値）。
    res: (u32, u32),
}

impl Stretch {
    /// `p` の角 `corner` を `aim` でグラブする。
    pub(crate) fn grab(panel: PanelId, p: &Panel, corner: Vec2, aim: &Pose) -> Option<Self> {
        let (local, _) = plane_point(p, aim)?;
        Some(Self {
            panel,
            corner,
            grip: p.size / 2.0 - local.truncate() * corner,
            size: p.size,
            start: p.size,
            res: p.resolution,
            anchored: p.parent.is_some_and(|q| q.slot.is_some()),
        })
    }

    /// レーザーの交点から決まるサイズへ、経過 `dt` 秒分だけ近づける。
    /// 戻り値はレーザーの交点（トラッキング空間）とレーザー上の距離。
    pub(crate) fn follow(&mut self, p: &Panel, aim: &Pose, dt: f32) -> Option<(Vec3, f32)> {
        let (local, t) = plane_point(p, aim)?;
        let limits = p.corner_resize?;
        let density = density(p);
        // 範囲外へは目標値ごとクランプする（範囲外で手を動かしても戻りが遅れない）。
        let (lo_px, hi_px) = limits.bounds();
        let (lo, hi) = (lo_px / density, hi_px / density);
        let reach = local.truncate() * self.corner + self.grip;
        let goal = if self.anchored {
            // 下端からグラブした角までの高さ（上へ動かした分だけ伸びる）。
            Vec2::new(reach.x * 2.0, reach.y + self.start.y / 2.0)
        } else {
            reach * 2.0
        };
        let goal = if limits.keep_aspect {
            // グラブ開始時の縦横比を保ちつつ、交点から決まるサイズに最も近い値。
            let s = goal.dot(self.start) / self.start.length_squared();
            let (s_lo, s_hi) = (
                (lo / self.start).max_element(),
                (hi / self.start).min_element(),
            );
            self.start * s.clamp(s_lo, s_hi.max(s_lo))
        } else {
            goal.clamp(lo, hi)
        };
        self.size = if self.size.abs_diff_eq(goal, SNAP) {
            goal
        } else {
            self.size.lerp(goal, smoothing(dt))
        };
        let res = (self.size * density).round().clamp(lo_px, hi_px);
        self.res = (res.x as u32, res.y as u32);
        Some((aim.position + aim.forward() * t, t))
    }

    /// リリース時に、現在のサイズの解像度を `p` に反映する。変更があれば `true`。
    pub(crate) fn commit(&self, p: &mut Panel) -> bool {
        if self.res == p.resolution {
            return false;
        }
        p.size = Vec2::new(self.res.0 as f32, self.res.1 as f32) / density(p);
        p.resolution = self.res;
        true
    }
}

/// 1m あたりのピクセル数（縦横別）。
fn density(p: &Panel) -> Vec2 {
    Vec2::new(p.resolution.0 as f32, p.resolution.1 as f32) / p.size
}

/// パネルのピクセル `px` が角の近くなら、その角の向き（[`Stretch::corner`]）。角で大きさを変えられないパネルは `None`。
pub(crate) fn corner_at(p: &Panel, px: Vec2) -> Option<Vec2> {
    p.corner_resize?;
    let (w, h) = (p.resolution.0 as f32, p.resolution.1 as f32);
    let reach = face_margin(p) * h / p.size.y + ZONE_PX;
    let side = |v: f32, len: f32| {
        (v.min(len - v) <= reach).then_some(if v < len / 2.0 { -1.0 } else { 1.0 })
    };
    // ピクセルは下向き、ローカルは上向き。
    Some(Vec2::new(side(px.x, w)?, -side(px.y, h)?))
}

/// 手ごとの角の線（[`Pointer::Corner`]）の表示進行度。
#[derive(Debug)]
pub(crate) struct Line {
    /// 表示進行度（角を指している・グラブ中は1へ、外れると0へ）。
    shown: Transition,
    /// 最後に配置した角（パネルと角の向き）。外れてからフェードアウト完了まで同じ角に配置する。
    at: Option<(PanelId, Vec2)>,
}

impl Default for Line {
    fn default() -> Self {
        Self {
            shown: Transition::rest(0.0),
            at: None,
        }
    }
}

/// 角をグラブしている間、コンテンツの代わりに表示する半透明の黒い代替プレート。
#[derive(Debug)]
pub(crate) struct StandIn {
    surface: Surface,
    /// プレートの表示進行度（1でプレートのみ表示。コンテンツの不透明度は1から引いた値。[`Panel::stand_in`]）。
    shown: Transition,
    /// 最後に送信したプレート画像のピクセル数。
    sent: Option<(u32, u32)>,
    /// リリース後に解像度を変更した後、新しいサイズの画像を待機中（変更前の画像のピクセル数とリリース時刻）。
    pub(crate) waiting: Option<(Option<(u32, u32)>, Instant)>,
}

impl Overlay {
    /// 角のグラブによるリサイズを有効化する（`None` で無効化）。変更後の解像度は `limits` の範囲に収める。
    pub fn set_corner_resize(&mut self, id: PanelId, limits: Option<ResizeLimits>) {
        self.panels[id].corner_resize = limits;
    }

    /// 角をグラブしている `id` の代替プレート中心の、パネル中心からのオフセット（m。パネルローカル座標。トランジション縮小前）。
    /// 下端固定のパネル（[`Stretch::anchored`]）は、伸ばした高さの半分だけ上方向へオフセットする。
    pub(crate) fn stretch_shift(&self, id: PanelId) -> Vec2 {
        self.hands
            .values()
            .find_map(|h| h.stretch.filter(|s| s.panel == id && s.anchored))
            .map_or(Vec2::ZERO, |s| {
                Vec2::new(0.0, (s.size.y - self.panels[id].size.y) / 2.0)
            })
    }

    /// いずれかの手が `id` の角をグラブしてリサイズ中なら、そのサイズ（代替プレートのサイズ。[`Stretch::size`]）。
    /// ナビゲーションバーと角の線はパネルサイズの代わりにこれに追従する。
    pub(crate) fn stretched(&self, id: PanelId) -> Option<Vec2> {
        self.hands
            .values()
            .find_map(|h| h.stretch.filter(|s| s.panel == id))
            .map(|s| s.size)
    }

    /// `hand` で角をグラブしてリサイズ中か（角の線の色変更に使用）。
    pub fn corner_held(&self, hand: Hand) -> bool {
        self.hands.get(&hand).is_some_and(|h| h.stretch.is_some())
    }

    /// 角をグラブ中のパネルのコンテンツを代替プレートへフェードで切り替え、プレートをグラブサイズに配置する。
    /// リリース後は、新しいサイズの画像が届いたら（[`Overlay::submit`]）コンテンツへ戻し、消えきったプレートを破棄する。
    pub(crate) fn place_stand_ins(&mut self, vr: &mut dyn VrBackend, now: Instant) {
        let held: Vec<Stretch> = self.hands.values().filter_map(|h| h.stretch).collect();
        for s in &held {
            if self.stand_ins.contains_key(&s.panel) {
                continue;
            }
            let p = &self.panels[s.panel];
            let key = format!("{}.stand-in.{}", os::app().id, s.panel);
            match Surface::new(vr, &key, p.size.x, p.pose) {
                Ok(surface) => {
                    let stand_in = StandIn {
                        surface,
                        shown: Transition::rest(0.0),
                        sent: None,
                        waiting: None,
                    };
                    self.stand_ins.insert(s.panel, stand_in);
                }
                Err(e) => logger::warn!("代わりの板を作れない", error = ?e),
            }
        }
        let shifts: Vec<(PanelId, Vec2)> = self
            .stand_ins
            .keys()
            .map(|&id| (id, self.stretch_shift(id)))
            .collect();
        let panels = &mut self.panels;
        self.stand_ins.retain(|&id, si| {
            let shift = shifts
                .iter()
                .find(|(p, _)| *p == id)
                .map_or(Vec2::ZERO, |(_, s)| *s);
            let p = &mut panels[id];
            let stretch = held.iter().find(|s| s.panel == id);
            if stretch.is_some() {
                si.waiting = None;
            }
            if si.waiting.is_some_and(|(before, at)| {
                p.surface.texture_size() != before
                    || now.saturating_duration_since(at).as_secs_f32() >= STAND_IN_WAIT
            }) {
                si.waiting = None;
            }
            let on = !p.closed && (stretch.is_some() || si.waiting.is_some());
            // コンテンツがフェードアウトしてプレートが現れる・コンテンツが戻る。
            let (to, motion) = if on {
                (1.0, self.style.exit)
            } else {
                (0.0, self.style.enter)
            };
            si.shown.go(to, motion, now, p.animates());
            let shown = si.shown.at(now).0;
            if shown != p.stand_in {
                p.stand_in = shown;
                Self::present(vr, p, false);
            }
            if shown == 0.0 && to == 0.0 {
                si.surface.release(vr);
                return false;
            }
            // 影の余白を除いたパネル平面のサイズ。
            let size = stretch.map_or(p.size, |s| s.size);
            let face = size - Vec2::splat(2.0 * face_margin(p));
            let px = (face * density(p) * STAND_IN_SCALE).round().max(Vec2::ONE);
            let px = (px.x as u32, px.y as u32);
            // コンテンツの直上。このパネルに重ねる前面レイヤー（ナビゲーションバーなど）より下（[`Self::place_layers`]）。
            let sort = p.surface.sort() + 1;
            if si.surface.sort() != sort {
                si.surface.set_sort(vr, sort);
            }
            let upload = si.sent != Some(px);
            if upload {
                let rgba = rounded_rect(
                    px,
                    self.style.panel.radius * STAND_IN_SCALE,
                    self.style.stand_in,
                );
                si.surface.store(px.0, px.1, &rgba);
                si.sent = Some(px);
            }
            si.surface.show(vr, true, Some(face.x), face.x);
            si.surface
                .present(vr, shown * p.opacity, 1.0 - p.shade, upload);
            // コンテンツと同一平面だと深度ソートを行うランタイムでフリッカーするため少し手前に配置する。
            let lift = Pose::new(shift.extend(LIFT_STEP / 2.0), Quat::IDENTITY);
            si.surface.place(vr, p.pose * lift, None);
            true
        });
    }

    /// 角を指している手・角をグラブしている手のパネルに、その角を囲む線（[`Pointer::Corner`]）をフェード表示する。
    pub(crate) fn place_corners(&mut self, vr: &mut dyn VrBackend, now: Instant) {
        for &id in &self.present {
            let Some((hand, Pointer::Corner)) =
                self.panels[id].pointer.filter(|_| !self.panels[id].closed)
            else {
                continue;
            };
            let h = self.hands.entry(hand).or_default();
            let target = h.stretch.map(|s| (s.panel, s.corner)).or(h.corner);
            if target.is_some() {
                h.line.at = target;
            }
            let (to, motion) = if target.is_some() {
                (1.0, self.style.enter)
            } else {
                (0.0, self.style.exit)
            };
            h.line.shown.go(to, motion, now, !animation::reduced());
            let alpha = h.line.shown.at(now).0;
            let at = h
                .line
                .at
                .filter(|&(t, _)| (alpha > 0.0 || to > 0.0) && !self.panels[t].closed);
            let placed = at.map(|(target, corner)| {
                let t = &self.panels[target];
                // 表示トランジションの縮小率。グラブ中は代替プレートのサイズに合わせる。
                let k = t.displayed_size().x / t.size.x;
                let size = self.stretched(target).unwrap_or(t.size) * k;
                let shift = self.stretch_shift(target) * k;
                // 線のウィンドウ中心をパネル平面の角（角丸適用前の角）に合わせ、ウィンドウ 1px をパネル 1px にする。
                // ナビゲーションバーと重なっても手前に出ないよう、操作マーカーと同じ帯で少し奥に配置する（描画順もパネルの下）。
                let face = size / 2.0 - Vec2::splat(face_margin(t) * k);
                let roll = corner.y.atan2(corner.x) + std::f32::consts::FRAC_PI_4;
                let pose = t.pose
                    * Pose::new(
                        (face * corner + shift).extend(-LINE_SINK),
                        Quat::from_rotation_z(roll),
                    );
                let width =
                    self.style.panel.corner_handle as f32 * t.size.x / t.resolution.0 as f32 * k;
                (pose, width)
            });
            let p = &mut self.panels[id];
            p.follow = None;
            if let Some((pose, _)) = placed {
                p.pose = pose;
            }
            p.surface
                .show(vr, placed.is_some(), placed.map(|(_, w)| w), p.size.x);
            // 線のウィンドウの不透明度は表示進行度にする（ウィンドウ画像が届くたびにも同じ値で送信する。[`Overlay::submit`]）。
            if placed.is_some() && p.opacity != alpha {
                p.opacity = alpha;
                Self::present(vr, p, false);
            }
        }
    }
}

/// 幅・高さ `px` の角丸矩形（半径 `r`）を不透明度 `alpha` の黒で塗った、事前乗算アルファの RGBA。角の縁は覆う割合で滑らかにする。
fn rounded_rect((w, h): (u32, u32), r: f32, alpha: f32) -> Vec<u8> {
    let r = r.min(w.min(h) as f32 / 2.0);
    let (fw, fh) = (w as f32, h as f32);
    let mut out = vec![0; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            // ピクセル中心から近い角の丸み中心までの距離（角丸の外でなければ0）。
            let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
            let dx = (r - cx).max(cx - (fw - r)).max(0.0);
            let dy = (r - cy).max(cy - (fh - r)).max(0.0);
            let cover = (r + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
            out[((y * w + x) * 4 + 3) as usize] = (alpha * cover * 255.0).round() as u8;
        }
    }
    out
}

#[cfg(test)]
mod tests;
