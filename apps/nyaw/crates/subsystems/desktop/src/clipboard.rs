//! 文字を OS のクリップボードへ写す（QR コードリーダーの「コピー」）。貼り付けのための一時的な借用（`paste.rs`）とは
//! 別で、写した中身は戻さない。

use std::sync::Mutex;

use crate::Error;

/// 写したクリップボード。Linux（X11）では、持ち主がいる間だけほかのアプリが中身を読めるので、プロセスが終わるまで
/// 持ち続ける（終わるときは arboard がクリップボードの管理者へ渡す）。
static HELD: Mutex<Option<arboard::Clipboard>> = Mutex::new(None);

/// 文字 `text` をクリップボードへ写す。写せたかどうかを返す。
pub fn copy_text(text: &str) -> Result<(), Error> {
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    let clipboard = match held.as_mut() {
        Some(clipboard) => clipboard,
        None => held.insert(arboard::Clipboard::new().map_err(|e| Error(e.to_string()))?),
    };
    clipboard.set_text(text).map_err(|e| Error(e.to_string()))
}
