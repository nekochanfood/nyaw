//! アプリが差し込む操作（[`Gesture`]）。基盤の操作（指す、掴む、大きさを変える）にないものを、アプリが自分のクレートで定義する。

use std::any::Any;

use super::*;

/// アプリが差し込む操作。[`Overlay::tick`] が毎 tick 呼ぶ。状態は、実装する型が持つ。
pub trait Gesture: Any + std::fmt::Debug {
    /// 手ごとの入力の処理の前。両手を使う操作をしている間は、毎 tick [`Overlay::hold_hands`] を呼ぶ。
    fn input(&mut self, overlay: &mut Overlay, frame: &Frame) {
        let _ = (overlay, frame);
    }

    /// 掴んでいるパネルの、この tick の置き場所を決める。`None` なら、パネルは手に付いて動く。
    fn drag(&mut self, overlay: &mut Overlay, drag: &Drag) -> Option<Steer> {
        let _ = (overlay, drag);
        None
    }

    /// `hand` で掴んでいた `panel` を離した tick の、パネルの位置が決まった後。
    fn released(
        &mut self,
        overlay: &mut Overlay,
        vr: &mut dyn VrBackend,
        hand: Hand,
        panel: PanelId,
    ) {
        let _ = (overlay, vr, hand, panel);
    }

    /// パネルを置いた後。操作の目印（[`Surface`] か [`Pointer::Mark`] のパネル）を置く。
    fn place(&mut self, overlay: &mut Overlay, vr: &mut dyn VrBackend, now: Instant) {
        let _ = (overlay, vr, now);
    }
}

/// 掴んで動かしている途中のパネル（[`Gesture::drag`]）。
#[derive(Debug, Clone, Copy)]
pub struct Drag {
    pub hand: Hand,
    pub panel: PanelId,
    /// 指したパネルそのものを掴んでいる（バーや子を掴んで、持ち主や親が動くのではない）。
    pub direct: bool,
    /// この tick に掴んだ。パネルはまだ動かず、[`Steer::pose`] も使わない。
    pub started: bool,
    /// 大きさを変えている。
    pub resizing: bool,
    /// 手が置きたい所。
    pub target: Pose,
    /// 前の tick からの経過秒。
    pub dt: f32,
}

/// 掴んでいるパネルの置き場所（[`Gesture::drag`]）。返している間、パネルは親を連れていかない。
#[derive(Debug, Clone, Copy)]
pub struct Steer {
    pub pose: Pose,
    /// はまっているものとして扱う（ナビゲーションバーを、はまっているときの大きさにする）。
    pub docked: bool,
    /// 掴んだ点を `pose` に合わせ直す（この後の手の動きを、ここから測る）。
    pub regrip: bool,
}

/// 操作の目印のパネル（[`Pointer::Mark`]）の見せ方。
#[derive(Debug, Clone, Copy)]
pub struct Mark {
    pub pose: Pose,
    /// 幅（m）。
    pub width: f32,
    pub opacity: f32,
}

/// 差し込まれた操作（差し込んだ順に呼ぶ）。
#[derive(Debug, Default)]
pub struct Gestures(Vec<Box<dyn Gesture>>);

impl Gestures {
    /// 操作 `G`。まだなければ差し込む。
    pub fn get<G: Gesture + Default>(&mut self) -> &mut G {
        let found = (self.0.iter()).position(|g| (&**g as &dyn Any).is::<G>());
        let i = found.unwrap_or_else(|| {
            self.0.push(Box::new(G::default()));
            self.0.len() - 1
        });
        (&mut *self.0[i] as &mut dyn Any)
            .downcast_mut()
            .expect("直前に型を確かめた")
    }
}

/// 空間の長方形の中に見えているものを写し取る依頼。操作が依頼を書き、カーネルが処理して状態を返す。
#[derive(Debug, Default)]
pub struct Snapshot {
    /// 写し取りを使う。偽にすると、途中の写し取りも捨てる。
    pub wanted: bool,
    /// まもなく写し取る。真の間、カーネルは写し取る絵の更新を始めておく。
    pub prepare: bool,
    /// 写し取る長方形。カーネルが受け取ると `None` に戻る。
    pub area: Option<Area>,
    /// このランタイムで写し取れるか（カーネルが書く）。
    pub available: bool,
    /// 写し取りの途中か（カーネルが書く）。この間は、次の依頼を受け付けない。
    pub busy: bool,
    /// 写し取った（カーネルが真にし、操作が偽に戻す）。
    pub taken: bool,
}

impl Overlay {
    /// 差し込まれた操作。
    pub fn gestures_mut(&mut self) -> &mut Gestures {
        &mut self.gestures
    }

    /// 写し取りの依頼と状態。
    pub fn snapshot_mut(&mut self) -> &mut Snapshot {
        &mut self.snapshot
    }

    /// この tick の間、両手の操作を止める（レーザーを出さず、パネルを指すことも掴むこともしない）。指していたパネルからは離れる。
    pub fn hold_hands(&mut self) {
        self.hands_held = true;
        for (&hand, st) in &mut self.hands {
            if let Some(panel) = st.hover.take() {
                self.left.push(UiEvent {
                    panel,
                    hand,
                    event: PointerEvent::Leave,
                });
            }
        }
    }

    /// `hand` でパネルを操作していない（掴む、角で大きさを変える、トリガーで押す、のどれもしていない）。
    pub fn hand_free(&self, hand: Hand) -> bool {
        (self.hands.get(&hand))
            .is_none_or(|st| st.dragging.is_none() && st.stretch.is_none() && !st.select)
    }

    /// `hand` で掴んで動かしているパネル。
    pub fn held_by(&self, hand: Hand) -> Option<PanelId> {
        self.hands.get(&hand)?.dragging.map(|d| d.0)
    }

    /// 前の tick に `hand` を握っていた。
    pub fn was_gripping(&self, hand: Hand) -> bool {
        self.hands.get(&hand).is_some_and(|st| st.grab_held)
    }

    /// 開いている、操作の目印のパネル（[`Pointer::Mark`]）と、その手。
    pub fn marks(&self) -> Vec<(PanelId, Hand)> {
        (self.present.iter())
            .filter(|&&id| !self.panels[id].closed)
            .filter_map(|&id| match self.panels[id].pointer? {
                (hand, Pointer::Mark) => Some((id, hand)),
                _ => None,
            })
            .collect()
    }

    /// 目印 `id` の絵の大きさ（ピクセル）を決める。合う絵が届いたかは [`Self::mark_drawn`] で分かる。
    pub fn set_mark_resolution(&mut self, id: PanelId, resolution: (u32, u32)) {
        self.panels[id].resolution = resolution;
    }

    /// 目印 `id` に、今の縦横比で描いた絵が届いている（前の大きさの絵を伸ばして見せないために確かめる）。
    pub fn mark_drawn(&self, id: PanelId) -> bool {
        let p = &self.panels[id];
        let ratio = |(w, h): (u32, u32)| w as f32 / h as f32;
        (p.surface.texture_size()).is_some_and(|s| (ratio(s) - ratio(p.resolution)).abs() < 0.01)
    }

    /// 目印 `id` を見せる（`None` なら隠す）。
    pub fn show_mark(&mut self, vr: &mut dyn VrBackend, id: PanelId, mark: Option<Mark>) {
        let p = &mut self.panels[id];
        let Some(mark) = mark else {
            p.opacity = 0.0;
            p.surface.show(vr, false, None, p.size.x);
            return;
        };
        p.pose = mark.pose;
        p.surface.show(vr, true, Some(mark.width), mark.width);
        if p.opacity != mark.opacity {
            p.opacity = mark.opacity;
            Self::present(vr, p, false);
        }
    }

    /// 掴んでいるパネルの置き場所を操作に決めさせる。最初に決めた操作に従う。
    pub(crate) fn steer(&mut self, drag: Drag) -> Option<Steer> {
        let mut steer = None;
        self.each_gesture(|g, overlay| {
            if steer.is_none() {
                steer = g.drag(overlay, &drag);
            }
        });
        self.hands.entry(drag.hand).or_default().steer = steer;
        steer
    }

    /// 操作が置き場所を決めているパネル（親を連れていかない）。
    pub(crate) fn steered(&self) -> Vec<PanelId> {
        self.hands
            .values()
            .filter(|h| h.steer.is_some())
            .filter_map(|h| h.dragging.map(|d| d.0))
            .collect()
    }

    /// 操作が `id` を、はまっているものとして扱っている（[`Steer::docked`]）。
    pub(crate) fn steered_to_dock(&self, id: PanelId) -> bool {
        self.hands
            .values()
            .any(|h| h.dragging.is_some_and(|d| d.0 == id) && h.steer.is_some_and(|s| s.docked))
    }

    pub(crate) fn each_gesture(&mut self, mut f: impl FnMut(&mut dyn Gesture, &mut Self)) {
        let mut gestures = std::mem::take(&mut self.gestures);
        for g in &mut gestures.0 {
            f(&mut **g, self);
        }
        self.gestures = gestures;
    }
}

#[cfg(test)]
mod tests;
