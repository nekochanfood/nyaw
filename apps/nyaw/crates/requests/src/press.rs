//! 押下の扱いについての要求。部品は入力を受けている間に書き込むだけで、フレームループが配送の直後に取り出す。

use gpui::App;

/// 1 回の入力の配送中に部品が書き込んだ要求（GPUI のグローバル）。
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Press {
    /// ポインタが、タッチ操作でも長押しを待たずに押下する要素の上にある（移動の配送で書き込まれる）。
    pub immediate: bool,
    /// つまみをつかんだ。離すまでその手のポインタを隠す。
    pub grabbed: bool,
}

impl gpui::Global for Press {}

/// ポインタの移動を受けた要素が、自分は長押しを待たずに押下すると知らせる。
pub fn immediate(cx: &mut App) {
    cx.default_global::<Press>().immediate = true;
}

/// つまみをつかんだことを知らせる。
pub fn grabbed(cx: &mut App) {
    cx.default_global::<Press>().grabbed = true;
}

/// 書き込まれた要求を取り出して空にする。
pub fn take(cx: &mut App) -> Press {
    std::mem::take(cx.default_global::<Press>())
}
