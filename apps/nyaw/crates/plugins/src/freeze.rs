//! キルスイッチ: プラグインの機能をプロセス全体で凍結する。設定や画面の状態ではなくプロセスに1つのフラグで、一度入れると
//! 終了まで戻せない（戻す関数は用意しない）。プラグインのファイル読み込み、VM の生成、Luau の実行、許可の付与、
//! 通信処理がそれぞれ自分でこのフラグを確認する。新しい入口を追加して呼び出し側で確認を忘れても、コードは動かない。

use std::sync::atomic::{AtomicBool, Ordering};

static FROZEN: AtomicBool = AtomicBool::new(false);

/// プラグインの機能を凍結する。読み込む前に凍結すれば何も読み込まず、動いているプラグインがあれば、別スレッドの計算も含めて、
/// 割り込みを入れて実行を打ち切り、その後は呼ばない。
pub fn freeze() {
    FROZEN.store(true, Ordering::SeqCst);
    crate::limit::arm_all();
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
