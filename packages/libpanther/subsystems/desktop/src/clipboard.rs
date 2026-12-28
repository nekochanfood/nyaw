//! 文字を OS のクリップボードへコピーする（QR コードリーダーの「コピー」）。貼り付けのための一時的な借用（`paste.rs`）とは
//! 別で、コピーした内容は戻さない。

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::Error;

/// コピーしたクリップボード。Linux（X11）では所有者が存在する間だけほかのアプリが内容を読めるため、終了まで保持する。
/// 静的な値は終了時にドロップされないため、終了前に [`release_clipboard`] で破棄する（`arboard` がクリップボードマネージャーへ
/// 内容を引き渡す）。
static HELD: Mutex<Option<arboard::Clipboard>> = Mutex::new(None);

/// 要求されたコピーの通し番号。待機中に後続のコピー要求があれば前のものは書き込まず、最後の要求内容を残す。
static LATEST: AtomicU64 = AtomicU64::new(0);
/// 終了前に解放済みか（[`release_clipboard`]）。解放後に到達したコピーは書き込まない（再保持しない）。
static RELEASED: AtomicBool = AtomicBool::new(false);

/// 文字 `text` をクリップボードへコピーする要求を作成する。要求順は呼び出し時点で確定し、返したクロージャーを（別スレッドで）
/// 呼ぶと書き込む。貼り付け完了待ちの間に後続のコピー要求があれば、書き込まずにエラーを返す（最後の要求内容を残す）。
pub fn copy_text(text: String) -> impl FnOnce() -> Result<(), Error> + Send + 'static {
    let me = LATEST.fetch_add(1, Ordering::SeqCst) + 1;
    move || write(me, &text)
}

fn write(me: u64, text: &str) -> Result<(), Error> {
    // 貼り付け（ゲームなどへの文字の転送）がクリップボードを借りている間は書き換えない。借用と復元が終わるのを待つ。
    #[cfg(windows)]
    let _paste = crate::windows::hold_paste();
    #[cfg(target_os = "linux")]
    let _paste = crate::linux::hold_paste();
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    if RELEASED.load(Ordering::SeqCst) {
        return Err(Error("the app is quitting".into()));
    }
    if LATEST.load(Ordering::SeqCst) != me {
        return Err(Error("a newer copy replaced this one".into()));
    }
    let clipboard = match held.as_mut() {
        Some(clipboard) => clipboard,
        None => held.insert(arboard::Clipboard::new().map_err(|e| Error(e.to_string()))?),
    };
    clipboard.set_text(text).map_err(|e| Error(e.to_string()))
}

/// 保持し続けたクリップボードを破棄する（プロセス終了前に呼ぶ。X11 では終了後も貼り付けられるよう、クリップボードマネージャーへ
/// 内容を引き渡す）。
/// 待機中のコピーは書き込まない（終了後に再保持しない）。書き込み中のコピーは完了してから解放する。
pub fn release_clipboard() {
    RELEASED.store(true, Ordering::SeqCst);
    drop(HELD.lock().unwrap_or_else(|e| e.into_inner()).take());
    // 内蔵コンポジターも別に保持している（アプリのコピーをホストへコピーしたもの）。
    #[cfg(target_os = "linux")]
    compositor::release_host_clipboard();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 後の要求があるか、解放した後なら、クリップボードに触れずに断る（最後に要求した内容を残し、終了後に再保持しない）。
    #[test]
    fn outdated_and_late_copies_do_not_touch_the_clipboard() {
        let (old, new) = (copy_text("old".into()), copy_text("new".into()));
        assert!(old().unwrap_err().0.contains("newer copy"));
        release_clipboard();
        assert!(new().unwrap_err().0.contains("quitting"));
        assert!(HELD.lock().unwrap().is_none());
    }
}
