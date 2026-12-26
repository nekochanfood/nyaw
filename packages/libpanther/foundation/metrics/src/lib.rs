//! パネルの寸法の型。配置を計算するオーバーレイ層と、描画するアプリが、同じ値を使うために共有する。値はアプリが決める。

/// アプリが描くパネルの寸法（px）。既定は、余白も角丸もないパネル。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelMetrics {
    /// パネル面をウィンドウの端から離す幅。この余白に、アプリがパネルの影を描く。
    pub margin: f32,
    /// パネル面の角丸の半径。
    pub radius: f32,
    /// パネル面から、パネルを囲む枠の外側までの幅。
    pub frame_pad: f32,
    /// 角を囲む線（パネルの角をグラブして大きさを変える際のマーカー）のウィンドウの一辺。オーバーレイ層はウィンドウの中心をパネル面の角に置き、
    /// ウィンドウ 1px がパネル 1px になる大きさにする。Windows のオフスクリーンウィンドウには最小サイズがあるため、240より小さくしない。
    pub corner_handle: u32,
}

impl Default for PanelMetrics {
    fn default() -> Self {
        Self {
            margin: 0.0,
            radius: 0.0,
            frame_pad: 0.0,
            corner_handle: 240,
        }
    }
}
