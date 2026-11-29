use std::collections::HashSet;

use gpui::WindowId;

/// 入力を配送しているポインタ（0 = 左手、1 = 右手。配送の外では `None`）と、手を指定して配送したことがあるウィンドウ
/// （GPUI のグローバル）。フレームループが入力の配送の前後で書き換え、[`crate::cue`] と [`crate::tooltip`] が依頼した手を
/// 区別するために読む。
#[derive(Default)]
pub struct InputSource(pub Option<u8>, pub HashSet<WindowId>);

impl gpui::Global for InputSource {}
