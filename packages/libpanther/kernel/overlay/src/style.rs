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
    /// 位置とサイズが同時に変わる（ナビゲーションバーが別の位置へ移るとき）。
    pub morph: Curve,
    /// 非操作時のナビゲーションバーのフェード。
    pub fade: Curve,
    /// ドッキング / ドッキング解除。
    pub dock: Curve,
    /// 子パネルが開いている間の親パネルの暗さ（黒との混合率）。
    pub dim: f32,
    /// 角をグラブしてサイズ変更している間、コンテンツの代わりに表示する黒い代替プレートの不透明度。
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
