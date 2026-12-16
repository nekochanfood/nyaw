//! 見た目を決める値（[`Style`]）。オーバーレイ層は値を持たず、アプリから受け取る（[`Overlay::set_style`]）。

use super::*;

/// パネルの動きと寸法。既定は、どの動きも同じ、特徴のない見た目。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub panel: PanelMetrics,
    /// 現れる、明るくなる。
    pub enter: Curve,
    /// 消える、暗くなる。
    pub exit: Curve,
    /// 元の状態へ戻る（開いた子を閉じた後の親の明るさなど）。
    pub restore: Curve,
    /// 位置や縮尺が変わる。
    pub shift: Curve,
    /// 置き場所と大きさが同時に変わる（ナビバーが別の置き場所へ移るとき）。
    pub morph: Curve,
    /// 使っていないナビバーが薄れる。
    pub fade: Curve,
    /// ドックへの着脱。
    pub dock: Curve,
    /// ポータルで消える側と現れる側。
    pub portal_out: Curve,
    pub portal_in: Curve,
    /// 子が開いている間の親の暗さ（黒との混合率）。
    pub dim: f32,
    /// 角を掴んで大きさを変えている間、中身の代わりに出す黒い板の不透明度。
    pub stand_in: f32,
}

impl Default for Style {
    fn default() -> Self {
        let curve = Curve::default();
        Self {
            panel: PanelMetrics::default(),
            enter: curve,
            exit: curve,
            restore: curve,
            shift: curve,
            morph: curve,
            fade: curve,
            dock: curve,
            portal_out: curve,
            portal_in: curve,
            dim: 0.5,
            stand_in: 0.5,
        }
    }
}

impl Overlay {
    /// 見た目を決める値を反映する。開いているパネルの寸法もその場で変わる。途中の動きは、始めたときの値のまま終わる。
    pub fn set_style(&mut self, style: Style) {
        if self.style == style {
            return;
        }
        self.style = style;
        for p in &mut self.panels {
            p.margin = style.panel.margin;
        }
    }
}
