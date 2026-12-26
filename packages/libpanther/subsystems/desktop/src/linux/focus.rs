//! キーボードフォーカスの調停。キーの送信先は内蔵コンポジターのウィンドウ（`compositor`）かホスト画面のどちらか
//! 一方で、この規則はここにのみ置く。
//!
//! - 内蔵コンポジターのウィンドウにフォーカスがある間は、OS キーボードの入力先（`Settings::foreground`）をそのウィンドウと
//!   報告し、キーと文字列をそのウィンドウへ送る（[`target`]、[`send`]）。
//! - ホスト画面へポインターを押したら、フォーカスを外してキーをホストへ戻す（[`host_pressed`]）。ポインターを送る
//!   共通処理（[`super::Pointer`]）が呼ぶため、キャプチャー方式（X11、wlroots、`portal`）は意識しない。

use std::io;

use os::keyboard::Output;

/// キーボードフォーカスのある内蔵コンポジターのウィンドウ。
pub(super) fn target() -> Option<u64> {
    compositor::focused()
}

/// フォーカスのあるウィンドウへ、キーか文字列を送る。
pub(super) fn send(output: Output) -> io::Result<()> {
    compositor::send_keys(output).map_err(|e| io::Error::other(e.to_string()))
}

/// ホスト画面が押されたため、内蔵コンポジターのウィンドウからフォーカスを外す。
pub(super) fn host_pressed() {
    compositor::blur();
}
