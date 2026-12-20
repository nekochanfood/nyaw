//! キルスイッチ: プラグインの機能を、プロセス全体で凍結する。設定や画面の状態ではなくプロセスに 1 つの印で、一度入れると
//! 終わるまで戻せない（戻す関数を置かない）。プラグインのファイルを読む、VM を作る、Luau を実行する、許可を与える、
//! 通信する処理が、それぞれ自分でこの印を確かめる。新しい入口を足して呼び出し側で確かめ忘れても、コードは動かない。

use std::sync::atomic::{AtomicBool, Ordering};

static FROZEN: AtomicBool = AtomicBool::new(false);

/// プラグインの機能を凍結する。読み込む前に凍結すれば何も読み込まず、動いているプラグインがあれば、次に Luau の割り込みが
/// 入ったところで実行を打ち切り、その後は呼ばない。
pub fn freeze() {
    FROZEN.store(true, Ordering::SeqCst);
}

/// 凍結しているか。
pub fn frozen() -> bool {
    FROZEN.load(Ordering::SeqCst)
}

/// 凍結していれば失敗にする。
pub(crate) fn check() -> Result<(), String> {
    if frozen() {
        return Err("plugins are frozen in this process".into());
    }
    Ok(())
}
