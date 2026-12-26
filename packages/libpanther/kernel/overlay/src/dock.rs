//! ドッキングスロットの登録、ドッキング / ドッキング解除、状態変更の記録。グラブによるドッキング操作は、アプリが [`Gesture`] で差し込む。

use super::*;

impl Overlay {
    /// `owner` の上端を、画面をはめる場所にする（`tilt` だけ起こして立てる。[`Parent::slot`]）。`None` でやめる。
    pub fn set_dock_slot(&mut self, owner: PanelId, tilt: Option<f32>) {
        self.dock_slot = match tilt {
            Some(tilt) => Some((owner, tilt)),
            None => self.dock_slot.filter(|&(o, _)| o != owner),
        };
    }

    /// はめる場所に出入りできる画面にする（[`Self::can_dock`]）。
    pub fn set_dockable(&mut self, id: PanelId, dockable: bool) {
        self.panels[id].dockable = dockable;
    }

    /// はめる場所の持ち主。閉じているか隠れていれば `None`。
    pub fn dock_owner(&self) -> Option<PanelId> {
        self.open_slot().map(|(owner, _)| owner)
    }

    fn open_slot(&self) -> Option<(PanelId, f32)> {
        self.dock_slot
            .filter(|&(o, _)| !self.panels[o].closed && !self.panels[o].hidden)
    }

    /// `id` が `owner` の上端に、見えたままはまっている。
    fn fills(&self, id: PanelId, owner: PanelId) -> bool {
        let p = &self.panels[id];
        !p.closed && !p.hidden && in_slot(p, owner)
    }

    /// `id` がはめる場所にはまっている。
    pub fn in_dock(&self, id: PanelId) -> bool {
        self.dock_owner()
            .is_some_and(|owner| in_slot(&self.panels[id], owner))
    }

    /// `id` がはめる場所に出入りできる: はめられる画面で、はまっているか、独立していて場所が空いている。
    pub fn can_dock(&self, id: PanelId) -> bool {
        let p = &self.panels[id];
        self.dock_owner().is_some_and(|owner| {
            owner != id
                && p.dockable
                && !p.hidden
                && (in_slot(p, owner) || p.parent.is_none() && self.slot_free(owner, id))
        })
    }

    /// `owner` の上端に、`id` のほかにはまっている画面が無い。
    fn slot_free(&self, owner: PanelId, id: PanelId) -> bool {
        !(self.present.iter()).any(|&c| c != id && self.fills(c, owner))
    }

    /// `id` をはめたときの姿勢。
    pub fn dock_pose(&self, id: PanelId) -> Option<Pose> {
        let (owner, tilt) = self.open_slot()?;
        let offset = slot_offset_in(&self.panels, &self.present, self.scale(), id, owner, tilt);
        Some(self.panels[owner].pose * offset)
    }

    /// 独立した画面 `id` をはめる場所にはめ、記録に入れる（[`Self::take_dock_changes`]）。場所が無いか、ほかの画面が
    /// はまっていれば何もしない。
    pub fn dock(&mut self, vr: &mut dyn VrBackend, id: PanelId) {
        let Some((panel, tilt)) = self.open_slot() else {
            return;
        };
        if self.panels[id].parent.is_some() || !self.slot_free(panel, id) {
            return;
        }
        let parent = Parent {
            panel,
            carry: true,
            docked: true,
            slot: Some(tilt),
            ..Default::default()
        };
        self.reparent(vr, id, Some(parent), false);
        self.dock_changes.push((id, true));
    }

    /// はまっている画面 `id` をその場で親から外し、記録に入れる（[`Self::take_dock_changes`]）。はまっていなければ何もしない。
    pub fn undock(&mut self, id: PanelId) {
        if self.in_dock(id) {
            self.panels[id].parent = None;
            self.dock_changes.push((id, false));
        }
    }

    /// パネル `id` がドッキングスロットに付いた（`docked` が `true`）か離れた演出を通知する（[`Self::take_dock_snaps`]）。
    pub fn snap_dock(&mut self, id: PanelId, docked: bool) {
        self.dock_snaps.push((id, docked));
    }

    /// [`Self::undock`] で解除した（`false`）・[`Self::dock`] でドッキングした（`true`）パネル。取り出すと空になる（上位層が
    /// ドッキング中のパネル記録を同期する）。
    pub fn take_dock_changes(&mut self) -> Vec<(PanelId, bool)> {
        std::mem::take(&mut self.dock_changes)
    }

    /// ドッキング音を鳴らすパネル。取り出すと空になる。ジェスチャーが通知したもの（[`Self::snap_dock`]）のほか、表示中の独立した
    /// パネルまたは手に持ったパネルをドッキングした（[`Self::set_parent`]）ときに `true` で追加される。
    pub fn take_dock_snaps(&mut self) -> Vec<(PanelId, bool)> {
        std::mem::take(&mut self.dock_snaps)
    }
}

/// `p` が `owner` の上端にはまっている。
fn in_slot(p: &Panel, owner: PanelId) -> bool {
    p.parent
        .is_some_and(|q| q.panel == owner && q.slot.is_some())
}

#[cfg(test)]
mod tests;
