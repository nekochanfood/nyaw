//! ドッキングしたパネルをグラブしてドッキング解除・近づけてドッキングする磁石と、スロットのプレビュー（[`Pointer::Mark`] のパネル）。
//! はめる場所に出入りできる画面（[`Overlay::can_dock`]）そのものを掴んだときだけ効く（バー・キーボードを掴めば
//! ダッシュボードごと動く）。

use std::collections::HashMap;
use std::time::{Duration, Instant};

use design::animation::{Curve, Motion, Transition};
use kernel::overlay::{Drag, Gesture, Mark, Overlay, Steer, approach};
use kernel::vr::Vec3;
use kernel::{Hand, PanelId, Pose, Vec2, VrBackend};

/// ドッキング中（吸着している）パネルを、スロットから手をこれだけ離すと抜ける（m）。それまでパネルはスロットから動かない。
const TEAR: f32 = 0.18;
/// 外れたパネルがスロットに引かれ始める距離と、吸着する距離（m）。吸着する距離は抜ける距離より短い（境目で行き来しない）。
// ponytail: 距離はどれも目分量。抜けにくい・吸着しすぎると感じたらここで合わせる。
const ATTRACT: f32 = 0.35;
const CATCH: f32 = 0.1;
/// 吸着する直前に、手の位置からスロットへ寄せる割合。
const PULL: f32 = 0.5;

/// プレビューの上に足す帯（「引っ張って外す」などの1行）の高さ（px）。帯のコンテンツは上の層の画面が描画する。
pub const DOCK_HINT_PX: u32 = 72;
/// プレビューの長い辺のピクセル数の上限（大きなミラーリングでもウィンドウを大きくしすぎない）。
const GHOST_MAX_PX: f32 = 1024.0;
/// プレビューを、スロットからどれだけ奥に置くか（m）。同じ面に置くと、ドッキングしたパネルと Z ファイティングする。
const GHOST_SINK: f32 = 0.01;
/// グラブしているパネルがスロットにこれより近づくとプレビューをフェードインし、これより遠ざかるとフェードアウトする（m）。
/// 濃さは距離で変えず、近いか遠いかの二択。境目で行き来しないよう、消える距離を少し遠くする。
const GHOST_SHOW: f32 = 0.45;
const GHOST_HIDE: f32 = 0.55;

/// プレビューに出す1行。離すとドッキングするか（[`DockHint::docks`]）で、上の層は枠の色も変える。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockHint {
    /// ドッキング中のパネルをグラブしている（引っ張って外す）。離してもドッキングしたまま。
    Pull,
    /// 外れたパネルが吸着している（離してくっつける）。離すとドッキングする。
    Release,
    /// 外れたパネルをグラブしている（近づけてくっつける）。離すと独立したまま。
    Attach,
}

impl DockHint {
    /// 今離すと、はまる（はまったままになる）。
    pub fn docks(self) -> bool {
        self != DockHint::Attach
    }
}

/// 抜けた・吸着したときのアニメーション。どちらも少し行き過ぎてから収まる。
const JUMP: Motion = Motion::Pop;

/// グラブしているドッキング可能なパネルと、スロットの間の磁石。
#[derive(Debug, Default)]
struct Magnet {
    /// スロットに付いている（ドッキングしていたパネルをグラブした・近づけて吸着した）。抜けるまで、スロットから動かない。
    stuck: bool,
    /// 抜けた・吸着したときのアニメーション（始めた姿勢、経過秒、再生時間とイージング）。終わるまで、目標位置へ向かう。
    jump: Option<(Pose, f32, Curve)>,
}

/// プレビューの表示具合。配置が分かるよう、出入りのフェードのほかは動かさない。
#[derive(Debug)]
struct Ghost {
    /// 表示具合（グラブしている間は1へ、離すと0へ）。
    shown: Transition,
    /// グラブしているパネルがスロットに近い（[`GHOST_SHOW`] / [`GHOST_HIDE`]）。近い間だけ出す。
    near: bool,
    /// 最後の配置と幅（離した後、フェードアウトするまでそこに留める）。
    at: Option<(Pose, f32)>,
}

impl Default for Ghost {
    fn default() -> Self {
        Self {
            shown: Transition::rest(0.0),
            near: false,
            at: None,
        }
    }
}

/// 手ごとの状態。
#[derive(Debug, Default)]
struct HandState {
    magnet: Option<Magnet>,
    ghost: Ghost,
}

/// `edge0` で0、`edge1` で1になる滑らかな段（`edge0 > edge1` でもよい）。
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Magnet {
    /// 手が置きたい所 `target` と、はまる所 `slot` から、この tick の画面の姿勢（今は `cur`）。
    /// はまる所に付いている間ははまる所から動かず、抜けると手へ飛び出す。外れている間は近づくほどはまる所へ引き寄せ、
    /// 吸着するとスロットへ飛び込む。どちらも少し行き過ぎてから収まる。抜けた・吸着したら `Some(stuck)`。
    /// `jump` はそのときの動き。`None` なら動きを付けずに、その場で `want` へ移る。
    fn follow(
        &mut self,
        cur: Pose,
        slot: Pose,
        target: Pose,
        dt: f32,
        jump: Option<Curve>,
    ) -> (Pose, Option<bool>) {
        let x = target.position.distance(slot.position);
        let flipped = match self.stuck {
            true if x > TEAR => Some(false),
            false if x < CATCH => Some(true),
            _ => None,
        };
        if let Some(stuck) = flipped {
            self.stuck = stuck;
            self.jump = jump.map(|curve| (cur, 0.0, curve));
        }
        let want = if self.stuck {
            slot
        } else {
            let k = PULL * smoothstep(ATTRACT, CATCH, x);
            Pose::new(
                target.position.lerp(slot.position, k),
                target.orientation.slerp(slot.orientation, k),
            )
        };
        let pose = match &mut self.jump {
            Some((from, t, curve)) => {
                *t += dt;
                let p = curve.progress(Duration::from_secs_f32(*t));
                if p >= 1.0 {
                    self.jump = None;
                    want
                } else {
                    let e = curve.ease(p);
                    Pose::new(
                        from.position.lerp(want.position, e),
                        from.orientation.slerp(want.orientation, e.clamp(0.0, 1.0)),
                    )
                }
            }
            None if self.stuck || jump.is_none() => want,
            None => approach(cur, want, dt),
        };
        (pose, flipped)
    }
}

/// 画面をはめる場所（[`Overlay::set_dock_slot`]）に、掴んで着脱する磁石。
#[derive(Debug, Default)]
pub struct DockMagnet {
    hands: HashMap<Hand, HandState>,
    hints: Vec<(PanelId, DockHint)>,
}

impl DockMagnet {
    /// プレビューのパネルと、それに出す1行。ドッキング可能なパネルをグラブしていない手のプレビューは含まない。
    pub fn hints(&self) -> &[(PanelId, DockHint)] {
        &self.hints
    }

    /// `hand` で掴んでいる画面に出す一行（その手ではめられる画面を掴んでいなければ `None`）。
    fn hint(&self, overlay: &Overlay, hand: Hand) -> Option<DockHint> {
        let id = overlay.held_by(hand)?;
        let m = self.hands.get(&hand)?.magnet.as_ref()?;
        Some(match (m.stuck, overlay.in_dock(id)) {
            (_, true) => DockHint::Pull,
            (true, false) => DockHint::Release,
            (false, false) => DockHint::Attach,
        })
    }

    /// プレビュー `ghost` を、グラブしているパネル `held` のスロットの少し奥に、背景より少し大きく置く（上に1行の帯を足す）。
    fn frame_slot(h: &mut Ghost, overlay: &mut Overlay, ghost: PanelId, held: PanelId) {
        let Some(slot) = overlay.dock_pose(held) else {
            return;
        };
        let target = overlay.panel(held);
        // プレビューは離した後の大きさ。手に持ったまま運んでいるパネルは、ドッキングすると等倍の空間の大きさになる。
        let size = target.size / target.space();
        let face = target.face_size() / target.space();
        let density = (target.resolution.0 as f32 / size.x).min(GHOST_MAX_PX / face.max_element());
        let rect = face + Vec2::splat(2.0 * design::PANEL.frame_pad / density);
        let res = (
            (rect.x * density).round().max(1.0) as u32,
            (rect.y * density).round().max(1.0) as u32 + DOCK_HINT_PX,
        );
        // プレビューの帯の分だけ上に伸ばし（枠の部分がスロットに重なる）、少し奥へ下げる。
        let up = Vec3::Y * (DOCK_HINT_PX as f32 / density / 2.0);
        let at = slot.transform_point(up - Vec3::Z * GHOST_SINK);
        h.at = Some((Pose::new(at, slot.orientation), rect.x));
        let d = target.pose.position.distance(slot.position);
        h.near = d < if h.near { GHOST_HIDE } else { GHOST_SHOW };
        overlay.set_mark_resolution(ghost, res);
    }
}

impl Gesture for DockMagnet {
    fn drag(&mut self, overlay: &mut Overlay, drag: &Drag) -> Option<Steer> {
        let h = self.hands.entry(drag.hand).or_default();
        // スロットはグラブした後に出入りする（グラブしたままダッシュボードを開閉する）ので、消えたら磁石を外し、磁石が無い間は
        // 毎 tick 再生成する。
        if drag.started || overlay.dock_owner().is_none() {
            h.magnet = None;
        }
        if drag.direct && h.magnet.is_none() && overlay.can_dock(drag.panel) {
            h.magnet = Some(Magnet {
                stuck: overlay.in_dock(drag.panel),
                jump: None,
            });
        }
        let (m, slot) = h.magnet.as_mut().zip(overlay.dock_pose(drag.panel))?;
        if drag.started {
            return Some(Steer {
                pose: drag.target,
                docked: m.stuck,
                regrip: false,
            });
        }
        // はまる所に付いている画面は、大きさを変えている間は手が離れても抜かない。
        // 掴んだ点も毎 tick 画面の今の位置に合わせ直すので、抜けるまでの距離は大きさを変え終えた時点から測る
        // （トリガーを離した直後には抜けない）。
        let hold = drag.resizing && m.stuck;
        let (pose, flipped) = m.follow(
            overlay.panel(drag.panel).pose,
            slot,
            if hold { slot } else { drag.target },
            drag.dt,
            (!overlay.reduced_motion()).then(|| JUMP.curve()),
        );
        if let Some(stuck) = flipped {
            overlay.snap_dock(drag.panel, stuck);
            // 抜けたら、その場で親から外す（手に付いて動き続ける）。吸着しただけなら、離すまで親は変わらない。
            if !stuck {
                overlay.undock(drag.panel);
            }
        }
        Some(Steer {
            pose,
            docked: m.stuck,
            regrip: hold,
        })
    }

    /// スロットに吸着したまま離したパネルをドッキングする（ドッキング済みなら何もしない）。吸着した所に収まる。
    fn released(
        &mut self,
        overlay: &mut Overlay,
        vr: &mut dyn VrBackend,
        hand: Hand,
        panel: PanelId,
    ) {
        let magnet = self.hands.entry(hand).or_default().magnet.take();
        if magnet.is_some_and(|m| m.stuck) {
            overlay.dock(vr, panel);
        }
    }

    /// プレビューを置く。配置が分かるよう動かさない: パネルがスロットに近づくとフェードインし、離れるとフェードアウトする。
    /// プレビューの大きさが変わったときは、新しい大きさで描画した画像が届いてからフェードインする。
    fn place(&mut self, overlay: &mut Overlay, vr: &mut dyn VrBackend, now: Instant) {
        self.hints.clear();
        for (id, hand) in overlay.marks() {
            let hint = self.hint(overlay, hand);
            self.hints.extend(hint.map(|hint| (id, hint)));
            let ghost = &mut self.hands.entry(hand).or_default().ghost;
            let held = overlay.held_by(hand).filter(|&t| {
                let t = overlay.panel(t);
                hint.is_some() && overlay.dock_owner().is_some() && !t.closed && !t.hidden
            });
            if let Some(held) = held {
                Self::frame_slot(ghost, overlay, id, held);
            }
            let (to, motion) = if held.is_some() && ghost.near && overlay.mark_drawn(id) {
                (1.0, Motion::Enter)
            } else {
                (0.0, Motion::Exit)
            };
            (ghost.shown).go(to, motion, now, !overlay.reduced_motion());
            let opacity = ghost.shown.at(now).0;
            let mark = ghost.at.filter(|_| opacity > 0.0);
            let mark = mark.map(|(pose, width)| Mark {
                pose,
                width,
                opacity,
            });
            overlay.show_mark(vr, id, mark);
        }
    }
}

#[cfg(test)]
mod tests;
