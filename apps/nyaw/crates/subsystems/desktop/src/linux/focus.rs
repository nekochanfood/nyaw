//! キーボードのフォーカスの調停。キーの宛先は、nyaw の中のウィンドウ（`compositor`）かホストの画面のどちらか
//! 一方で、この規則はここにだけ置く。
//!
//! - nyaw の中のウィンドウにフォーカスがある間は、OS キーボードの入力先（`Settings::foreground`）をそのウィンドウと
//!   報告し、キーと文字列をそのウィンドウへ送る（[`target`]、[`send`]）。
//! - ホストの画面へポインタを押したら、フォーカスを外してキーをホストへ戻す（[`host_pressed`]）。ポインタを送る
//!   共通の処理（[`super::Pointer`]）が呼ぶので、取り込みの方式（X11、wlroots、portal）は意識しない。

use std::io;

use os::keyboard::Output;

/// キーボードのフォーカスがある、nyaw の中のウィンドウ。
pub(super) fn target() -> Option<u64> {
    compositor::focused()
}

/// フォーカスのあるウィンドウへ、キーか文字列を送る。
pub(super) fn send(output: Output) -> io::Result<()> {
    compositor::send_keys(output).map_err(|e| io::Error::other(e.to_string()))
}

/// ホストの画面を押した。nyaw の中のウィンドウからフォーカスを外す。
pub(super) fn host_pressed() {
    compositor::blur();
}
