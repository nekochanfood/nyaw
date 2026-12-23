//! 文字を OS のクリップボードへ写す（QR コードリーダーの「コピー」）。貼り付けのための一時的な借用（`paste.rs`）とは
//! 別で、写した中身は戻さない。

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::Error;

/// 写したクリップボード。Linux（X11）では、持ち主がいる間だけほかのアプリが中身を読めるので、終わるまで持ち続ける。
/// 静的な値は終了時に捨てられないため、終わる前に [`release_clipboard`] で捨てる（arboard がクリップボードの管理者へ
/// 中身を渡す）。
static HELD: Mutex<Option<arboard::Clipboard>> = Mutex::new(None);

/// 頼まれたコピーの数。待っている間に後から頼まれたコピーがあれば、前のものは書かない（最後に頼んだ中身を残す）。
static LATEST: AtomicU64 = AtomicU64::new(0);
/// 終える前に手放した（[`release_clipboard`]）。その後に届いたコピーは写さない（持ち直さない）。
static RELEASED: AtomicBool = AtomicBool::new(false);

/// 文字 `text` をクリップボードへ写す頼み。頼んだ順は呼んだ時点で決まり、返した関数を（別のスレッドで）呼ぶと写す。
/// 写せたかどうかを返す。貼り付けの終わりを待つ間に後から頼まれたコピーがあれば、写さずにエラーを返す（最後に頼んだ
/// 中身を残す）。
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

/// 持ち続けたクリップボードを捨てる（プロセスを終える前に呼ぶ。X11 では、終えた後も貼り付けられるよう、クリップボードの
/// 管理者へ中身を渡す）。
/// 待っているコピーは写さない（終えた後に持ち直さない）。写している途中のコピーは、写し終えてから手放す。
pub fn release_clipboard() {
    RELEASED.store(true, Ordering::SeqCst);
    drop(HELD.lock().unwrap_or_else(|e| e.into_inner()).take());
    // 内蔵コンポジタも別に持っている（アプリのコピーをホストへ写したもの）。
    #[cfg(target_os = "linux")]
    compositor::release_host_clipboard();
}
