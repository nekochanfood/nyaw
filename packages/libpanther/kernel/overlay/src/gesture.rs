//! アプリが差し込む操作（[`Gesture`]）。基盤の操作（指す、掴む、大きさを変える）にないものを、アプリが自分のクレートで定義する。

use std::any::Any;

use super::*;

/// アプリが差し込む操作。[`Overlay::tick`] が毎 tick 呼ぶ。状態は、実装する型が持つ。
pub trait Gesture: Any + std::fmt::Debug {
    /// 手ごとの入力の処理の前。両手を使う操作をしている間は、毎 tick [`Overlay::hold_hands`] を呼ぶ。
    fn input(&mut self, overlay: &mut Overlay, frame: &Frame);

    /// パネルを置いた後。操作の目印（[`Surface`]）を置く。
    fn place(&mut self, overlay: &mut Overlay, vr: &mut dyn VrBackend, now: Instant) {
        let _ = (overlay, vr, now);
    }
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

    /// 前の tick に `hand` を握っていた。
    pub fn was_gripping(&self, hand: Hand) -> bool {
        self.hands.get(&hand).is_some_and(|st| st.grab_held)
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
