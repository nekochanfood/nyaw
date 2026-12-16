//! 手とダッシュボードの間のポータル。手へ持つときと手からはめるときに、元の所で下へ抜けながら消え、新しい所へ一瞬で移って
//! 下から現れる。いる所から手元まで一直線に動くところは見せない。

use std::collections::HashMap;
use std::time::{Duration, Instant};

use design::animation::Motion;
use kernel::overlay::{Gesture, Overlay, View};
use kernel::vr::Vec3;
use kernel::{PanelId, Pose, VrBackend};

/// 消える・現れるときに下へずれる大きさ（パネルの高さに対する割合）。
// ponytail: 目分量。
const SLIDE: f32 = 0.15;

/// 移っている途中のパネル。
#[derive(Debug)]
struct Portal {
    /// 始めた時の姿勢（消える側はここで見せる）。
    from: Pose,
    /// 消える側の間の表示倍率（元の大きさのまま見せる）。
    zoom: f32,
    /// 消える側のずれの大きさ（m）。
    slide: f32,
    elapsed: f32,
    last: Instant,
}

/// 手とダッシュボードの切り替えを、ポータルで見せる。
#[derive(Debug, Default)]
pub struct HandPortal(HashMap<PanelId, Portal>);

impl Gesture for HandPortal {
    /// `panel` とその子のポータルを始める。大きさを移す動きと位置の移動は、これが引き取る。見えていないパネルは、
    /// その場で切り替える。
    fn jumped(&mut self, overlay: &mut Overlay, panel: PanelId) -> bool {
        let p = overlay.panel(panel);
        if p.shows_motion() {
            let portal = Portal {
                from: p.shown_pose(),
                zoom: p.zoom(),
                slide: p.displayed_size().y * SLIDE,
                elapsed: 0.0,
                last: Instant::now(),
            };
            overlay.stop_moving(panel);
            self.0.insert(panel, portal);
        }
        for child in overlay.children(panel) {
            self.jumped(overlay, child);
        }
        self.0.contains_key(&panel)
    }

    /// 消える側は元の姿勢で下へ抜けながら（不透明度は in-out）、現れる側は実際の姿勢で下から上がりながら（行き過ぎてから
    /// 収まる）。掴まれたり隠れたりしたら、その場で終える。
    fn view(&mut self, overlay: &mut Overlay, vr: &mut dyn VrBackend, now: Instant) {
        let (out, enter, fade) = (
            Motion::PortalOut.curve(),
            Motion::PortalIn.curve(),
            Motion::Move.curve(),
        );
        // 消える側の長さを 1 とした進行度（現れる側は 1〜2）。
        let progress = |elapsed: f32| out.progress(Duration::from_secs_f32(elapsed));
        self.0.retain(|&id, g| {
            let before = progress(g.elapsed);
            g.elapsed += now.saturating_duration_since(g.last).as_secs_f32();
            g.last = now;
            let t = progress(g.elapsed);
            let p = overlay.panel(id);
            let stopped = overlay.grabbed(id) || p.closed || p.hidden;
            let down = |pose: Pose, by: f32| pose.orientation * Vec3::NEG_Y * by;
            let view = if t < 1.0 {
                View {
                    pose: Some(g.from),
                    shift: down(g.from, out.ease(t) * g.slide),
                    zoom: g.zoom,
                    opacity: 1.0 - fade.ease(t),
                    bar: 0.0,
                }
            } else {
                let u = t - 1.0;
                View {
                    pose: None,
                    shift: down(p.pose, (1.0 - enter.ease(u)) * p.size.y * SLIDE),
                    zoom: 1.0,
                    opacity: fade.ease(u),
                    bar: fade.ease(u),
                }
            };
            // ダッシュボードの上に現れ始める瞬間に、装着音を鳴らさせる（手から装着したときは、クリックでは鳴らさない）。
            let in_slot = p.parent.is_some_and(|q| q.slot.is_some());
            if before < 1.0 && t >= 1.0 && in_slot && !stopped {
                overlay.snap_dock(id, true);
            }
            let going = t < 2.0 && !stopped;
            overlay.set_view(vr, id, going.then_some(view));
            going
        });
    }
}

#[cfg(test)]
mod tests;
