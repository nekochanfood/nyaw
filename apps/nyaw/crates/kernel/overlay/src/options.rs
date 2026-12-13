//! 全体設定: UI スケール・手ブレ抑制・レーザー長・カーソルサイズ・ゲーム入力遮断・暗転の濃さ・UI の明るさ。

use super::*;

impl Overlay {
    /// 手ブレ抑制の強さ（0 = 抑制なし 〜 [`POINTER_SMOOTHING_MAX`]）。
    pub fn set_pointer_smoothing(&mut self, smoothing: f32) {
        self.smoothing = Some(smoothing.clamp(0.0, POINTER_SMOOTHING_MAX));
    }

    /// 現在の手ブレ抑制の強さ（未設定なら既定値 [`POINTER_SMOOTHING`]）。
    pub fn pointer_smoothing(&self) -> f32 {
        self.smoothing.unwrap_or(POINTER_SMOOTHING)
    }

    /// 動きを止める（全体設定 `design.reduce_motion`）。全パネルのイン・アウトやグライド、暗転の幕のフェード、マグネットの
    /// 行き過ぎる動きとはまる所の見本のフェードをやめ、動いている途中のものは最終状態にする。パネルごとの [`Self::set_animated`] とは独立で、解除すると各パネルの `animated` に戻る。
    pub fn set_reduced_motion(&mut self, vr: &mut dyn VrBackend, on: bool) {
        // 長さを `animation` から受け取る動きも止める（フレームループのスレッドの値。どちらから設定しても同じ）。
        animation::set_reduced(on);
        if self.reduced_motion == on {
            return;
        }
        self.reduced_motion = on;
        for id in self.present.clone() {
            self.panels[id].still = on;
            if on {
                self.settle(vr, id);
            }
        }
    }

    /// UI スケール: 全パネルの VR 上のサイズに掛ける倍率（等倍 = 1。非数・0 以下は等倍）。解像度は不変のため
    /// レイアウトは変わらない。[`Self::add_panel`]・[`Self::fit_height`]・[`Self::set_grab_anchor`] に渡す長さは等倍設計で
    /// 記述し、この倍率が適用される（[`Panel::size`] は適用後の実寸）。変更時は既存パネルも中心を維持したまま
    /// 同率でサイズ変更され、親から見た子の位置も同率で離れる（グループは相似を維持）。詳細は AGENT.md の「UI スケール」。
    pub fn set_scale(&mut self, vr: &mut dyn VrBackend, scale: f32) {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let ratio = scale / self.scale();
        self.scale = Some(scale);
        if ratio == 1.0 {
            return;
        }
        for &id in &self.present {
            let p = &mut self.panels[id];
            p.size *= ratio;
            p.nav_bar_size *= ratio;
            p.offset.position *= ratio;
            if let Some(anchor) = &mut p.grab_anchor {
                // グラブ基準を持つパネルは、中心ではなく基準（ダッシュボードならスクリーンの立ち位置）を固定してサイズ変更する。
                let fixed = p.pose * *anchor;
                anchor.position *= ratio;
                if p.parent.is_none() && p.nav_bar_of.is_none() {
                    p.pose = fixed * anchor.inverse();
                }
            }
            match p.pointer {
                // レーザーの太さは生成時に固定。カーソル・ツールチップの幅は毎 tick `size` から算出。
                Some((_, Pointer::Laser)) => p.surface.set_height(vr, p.size.y),
                Some(_) => {}
                None => p.surface.set_width(vr, p.displayed_size().x),
            }
        }
        // グラブ中なら基準から見たパネル位置も同率で変更（リリース時のジャンプを防止）。
        for h in self.hands.values_mut() {
            if let Some((_, _, _, pivot, _)) = &mut h.dragging {
                pivot.position *= ratio;
            }
        }
    }

    /// 現在の UI スケール（未設定なら等倍）。
    pub fn scale(&self) -> f32 {
        self.scale.unwrap_or(1.0)
    }

    /// 暗転中（ダッシュボード表示中）にゲームへの入力を遮断するか。次の tick から有効。
    pub fn set_block_input(&mut self, block: bool) {
        self.pass_input = !block;
    }

    pub fn block_input(&self) -> bool {
        !self.pass_input
    }

    /// 暗転の濃さ（黒の不透明度）を設定する。0 で暗転せず、1 で真っ黒になる。範囲外の値は 0〜1 に収め、
    /// 非数は既定値 [`VEIL`] に戻す。暗転中に変更すると、次の tick から新しい濃さへフェードする。
    pub fn set_veil_opacity(&mut self, opacity: f32) {
        self.veil_opacity = Some(opacity.clamp(0.0, 1.0)).filter(|o| !o.is_nan());
    }

    /// UI の明るさ: 全パネルの色に掛ける倍率（[`BRIGHTNESS_MIN`]〜1。1 でそのまま、非数は 1）。暗いゲームの中で UI が
    /// まぶしくないように下げる。ランタイムが明るさを乗算できればそこで掛け（[`vr::VrBackend::set_overlay_tint`]）、
    /// できなければ画素を暗くする。開いているパネルにもその場で掛かり、新しく開くパネルにも掛かる。
    pub fn set_brightness(&mut self, vr: &mut dyn VrBackend, brightness: f32) {
        let brightness = if brightness.is_finite() {
            brightness.clamp(BRIGHTNESS_MIN, 1.0)
        } else {
            1.0
        };
        self.brightness = Some(brightness);
        self.reshade(vr);
    }

    /// 現在の UI の明るさ（未設定なら 1）。
    pub fn brightness(&self) -> f32 {
        self.brightness.unwrap_or(1.0)
    }

    /// 画面の配信の絵（[`Self::submit_owned`]・[`Self::submit_external`] で届いた絵）にも明るさを掛けるか（既定は掛ける）。
    /// 掛けない場合、配信のパネルは配信の絵を出している間だけ元の明るさのまま（配信元を選ぶ画面など、UI を出している間は掛ける）。
    pub fn set_brightness_mirrors(&mut self, vr: &mut dyn VrBackend, on: bool) {
        self.brightness_spares_streams = !on;
        self.reshade(vr);
    }

    /// 画面の配信の絵にも明るさを掛けるか。
    pub fn brightness_mirrors(&self) -> bool {
        !self.brightness_spares_streams
    }

    /// 配信の絵を出している（`streamed`）パネルに掛ける明るさの倍率。
    pub(crate) fn shade(&self, streamed: bool) -> f32 {
        if streamed && self.brightness_spares_streams {
            1.0
        } else {
            self.brightness()
        }
    }

    /// 明るさの設定を開いているパネルに掛け直す。
    fn reshade(&mut self, vr: &mut dyn VrBackend) {
        for id in self.present.clone() {
            let shade = self.shade(self.panels[id].streamed);
            let p = &mut self.panels[id];
            if p.shade == shade {
                continue;
            }
            p.shade = shade;
            if !self.present_ghost(vr, id) {
                Self::present(vr, &mut self.panels[id], false);
            }
        }
    }

    /// 現在の暗転の濃さ（未設定なら既定値 [`VEIL`]）。
    pub fn veil_opacity(&self) -> f32 {
        self.veil_opacity.unwrap_or(VEIL)
    }

    /// 見ているとみなす角度（度。[`GAZE_ANGLE_DEG_MIN`] 〜 [`GAZE_ANGLE_DEG_MAX`]）。非数は既定値 [`GAZE_ANGLE_DEG`] に戻す。
    pub fn set_gaze_angle(&mut self, deg: f32) {
        self.gaze_deg =
            Some(deg.clamp(GAZE_ANGLE_DEG_MIN, GAZE_ANGLE_DEG_MAX)).filter(|d| !d.is_nan());
    }

    /// 現在の見ているとみなす角度（度。未設定なら既定値 [`GAZE_ANGLE_DEG`]）。
    pub fn gaze_angle(&self) -> f32 {
        self.gaze_deg.unwrap_or(GAZE_ANGLE_DEG)
    }

    /// 手ブレ抑制緩和角度（度。[`POINTER_RELEASE_DEG_MIN`] 〜 [`POINTER_RELEASE_DEG_MAX`]）。
    pub fn set_pointer_release(&mut self, deg: f32) {
        self.release_deg = Some(deg.clamp(POINTER_RELEASE_DEG_MIN, POINTER_RELEASE_DEG_MAX));
    }

    /// 現在の手ブレ抑制緩和角度（度。未設定なら既定値 [`POINTER_RELEASE_DEG`]）。
    pub fn pointer_release(&self) -> f32 {
        self.release_deg.unwrap_or(POINTER_RELEASE_DEG)
    }

    /// レーザーの可視長（m。[`LASER_LENGTH_MIN`] 〜 [`LASER_MAX`]）。
    pub fn set_laser_length(&mut self, length: f32) {
        self.laser_length = Some(length.clamp(LASER_LENGTH_MIN, LASER_MAX));
    }

    /// 現在のレーザー可視長（未設定なら既定値 [`LASER_LENGTH`]）。
    pub fn laser_length(&self) -> f32 {
        self.laser_length.unwrap_or(LASER_LENGTH)
    }

    /// カーソル（[`Pointer::Cursor`]）のサイズ倍率（等倍 = 1。非数・0 以下は等倍）。次の tick から有効。
    pub fn set_cursor_scale(&mut self, scale: f32) {
        self.cursor_scale = Some(scale).filter(|s| s.is_finite() && *s > 0.0);
    }

    /// 現在のカーソルサイズ倍率（未設定なら等倍）。
    pub fn cursor_scale(&self) -> f32 {
        self.cursor_scale.unwrap_or(1.0)
    }
}

#[cfg(test)]
mod tests;
