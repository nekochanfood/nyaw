//! 押下の扱いについての要求。部品は入力を受けている間に書き込むだけで、フレームループが配送の直後に取り出す。

use gpui::App;

/// 1回の入力配送中にコンポーネントが書き込んだ要求（GPUI のグローバル）。
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Press {
    /// ポインターが、タッチ操作でも長押しを待たずに押下する要素の上にある（移動の配送で書き込まれる）。
    pub immediate: bool,
    /// つまみをつかんだ。離すまでその手のレーザーを隠す。
    pub grabbed: bool,
}

impl gpui::Global for Press {}

/// ポインターの移動を受けた要素が、長押しを待たずに押下することを通知する。
pub fn immediate(cx: &mut App) {
    cx.default_global::<Press>().immediate = true;
}

/// つまみをつかんだことを通知する。
pub fn grabbed(cx: &mut App) {
    cx.default_global::<Press>().grabbed = true;
}

/// 配送中の入力が、タッチの長押しを待ってからマウスの押下になった手のものである（GPUI のグローバル）。フレームループが
/// 配送の前後で書き換える。部品は、自分でもう一度長押しを待たないために読む。
#[derive(Default)]
pub struct Held(pub bool);

impl gpui::Global for Held {}

/// 配送中の入力が、タッチの長押しを待ち終えた手のものか（マウス入力と、配送外では `false`）。
pub fn held(cx: &App) -> bool {
    cx.try_global::<Held>().is_some_and(|h| h.0)
}

/// 書き込まれた要求を取り出して空にする。
pub fn take(cx: &mut App) -> Press {
    std::mem::take(cx.default_global::<Press>())
}
