//! 文字を OS のクリップボードへ写す（QR コードリーダーの「コピー」）。貼り付けのための一時的な借用（`paste.rs`）とは
//! 別で、写した中身は戻さない。

use crate::Error;

/// 文字 `text` をクリップボードへ写す。Linux では、ほかのアプリがクリップボードを取るまで中身を渡し続ける必要が
/// あるため、別のスレッドで持ち続ける（X11 も Wayland も同じ）。
pub fn copy_text(text: &str) -> Result<(), Error> {
    #[cfg(target_os = "linux")]
    {
        use arboard::SetExtLinux;
        let text = text.to_string();
        // 開けるかどうかだけを先に確かめ、失敗を呼び出し側へ返す。
        let clipboard = arboard::Clipboard::new().map_err(|e| Error(e.to_string()))?;
        std::thread::Builder::new()
            .name("clipboard".into())
            .spawn(move || {
                let mut clipboard = clipboard;
                if let Err(e) = clipboard.set().wait().text(text) {
                    logger::warn!("cannot hold the clipboard", error = e);
                }
            })
            .map_err(|e| Error(e.to_string()))?;
        Ok(())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let mut clipboard = arboard::Clipboard::new().map_err(|e| Error(e.to_string()))?;
        clipboard.set_text(text).map_err(|e| Error(e.to_string()))
    }
}
