//! 画面に出す今の日時。見本（ウェブサイトの絵を書き出すテスト）は、時計を止めて同じ絵を書き出す。

use std::sync::OnceLock;

use chrono::{DateTime, Local};

static FIXED: OnceLock<DateTime<Local>> = OnceLock::new();

/// 今の日時。[`fix`] で止めたあとは、その日時を返し続ける。
pub fn now() -> DateTime<Local> {
    FIXED.get().copied().unwrap_or_else(Local::now)
}

/// 時計を `at` で止める（見本用。止められるのは 1 回だけ）。
pub fn fix(at: DateTime<Local>) {
    let _ = FIXED.set(at);
}
