//! ホストのクリップボード（テキスト）。内蔵コンポジターのクリップボードと結ぶ（`compositor.rs`）。
//! X11 と、data-control のある Wayland（KDE Plasma、wlroots 系）で使える。data-control の無い Wayland（GNOME など）
//! では、Xwayland の X11 クリップボードを使う。

use std::sync::{
    Mutex, MutexGuard, TryLockError,
    atomic::{AtomicU64, Ordering},
};
use std::time::{Duration, Instant};

/// ホストのクリップボードの接続。静的な値は終了時に破棄されないため、終了前に [`release`] で解放する。
enum Host {
    /// まだ開いていない（最初に使うときに開く）。
    Unopened,
    Open(arboard::Clipboard),
    /// 使えないか、解放済み。開き直さない。
    Unavailable,
}

static HOST: Mutex<Host> = Mutex::new(Host::Unopened);

/// 解放時に、使用中の処理が終わるのを待つ上限。読み取りは、応答しないアプリを待ち続けることがある。
const RELEASE_TIMEOUT: Duration = Duration::from_millis(500);

fn lock() -> MutexGuard<'static, Host> {
    HOST.lock().unwrap_or_else(|e| e.into_inner())
}

/// ホストのクリップボードで `f` を行う。使えなければ `None`。
fn with_host<T>(f: impl FnOnce(&mut arboard::Clipboard) -> T) -> Option<T> {
    let mut host = lock();
    if matches!(*host, Host::Unopened) {
        *host = open();
    }
    match &mut *host {
        Host::Open(clipboard) => Some(f(clipboard)),
        _ => None,
    }
}

fn open() -> Host {
    // 表示サーバーが無ければ試さない（X11 への接続を待つ間、コンポジターの起動が遅れる）。
    if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return Host::Unavailable;
    }
    match arboard::Clipboard::new() {
        Ok(clipboard) => Host::Open(clipboard),
        Err(error) => {
            logger::info!(
                "the host clipboard is unavailable",
                error = error.to_string()
            );
            Host::Unavailable
        }
    }
}

/// ホストのクリップボードを解放する（プロセス終了前に呼ぶ）。X11 では、終了後も貼り付けられるよう、`arboard` が
/// クリップボードの管理者へ内容を渡す。その後の読み書きは何もしない。
pub fn release() {
    let end = Instant::now() + RELEASE_TIMEOUT;
    loop {
        match HOST.try_lock() {
            Ok(mut host) => *host = Host::Unavailable,
            Err(TryLockError::Poisoned(e)) => *e.into_inner() = Host::Unavailable,
            Err(TryLockError::WouldBlock) if Instant::now() < end => {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            }
            Err(TryLockError::WouldBlock) => {
                logger::warn!("the host clipboard is busy and was not released");
            }
        }
        return;
    }
}

/// ホストのクリップボードを使えるか（表示サーバーが無ければ使えない）。
pub(super) fn available() -> bool {
    with_host(|_| ()).is_some()
}

/// ホストのクリップボードのテキスト。テキストが無ければ空にする。
pub(super) fn read() -> String {
    with_host(|h| h.get_text().ok())
        .flatten()
        .unwrap_or_default()
}

pub(super) fn write_if_current(text: &str, selection: &AtomicU64, generation: u64) -> bool {
    with_host(|host| {
        // 古いコピーが、新しいコピーの書き込みの後にロックを取ることがある。
        if selection.load(Ordering::Acquire) != generation {
            return false;
        }
        match host.set_text(text) {
            Ok(()) => true,
            Err(error) => {
                logger::warn!("cannot set the host clipboard", error = error.to_string());
                false
            }
        }
    })
    .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 表示サーバーが無い環境（CI など）では、ホストのクリップボードを使わず、読み書きで失敗も停止もしない。
    /// 表示サーバーがある環境では、ユーザーのクリップボードに触れないよう、検証しない。
    #[test]
    fn without_a_display_server_the_host_clipboard_is_absent_and_harmless() {
        if std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some() {
            return;
        }
        assert!(!available());
        assert_eq!(read(), "");
        assert!(!write_if_current("ignored", &AtomicU64::new(0), 0));
        assert_eq!(read(), "");
    }

    /// xvfb-run -a env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET PANTHER_TEST_CLIPBOARD_XVFB=1 cargo test -p compositor --lib
    /// -- --ignored a_delayed_copy_does_not_replace_the_newer_host_selection
    #[test]
    #[ignore = "writes to an isolated Xvfb clipboard"]
    fn a_delayed_copy_does_not_replace_the_newer_host_selection() {
        assert!(std::env::var_os("PANTHER_TEST_CLIPBOARD_XVFB").is_some());
        // Wayland が残っていると Xvfb ではなく実デスクトップのクリップボードを上書きする。
        assert!(
            std::env::var_os("WAYLAND_DISPLAY").is_none()
                && std::env::var_os("WAYLAND_SOCKET").is_none(),
            "refusing to run against a real Wayland clipboard; unset \
             WAYLAND_DISPLAY/WAYLAND_SOCKET and run under Xvfb"
        );
        let selection = AtomicU64::new(1);
        assert!(available(), "Xvfb provides a clipboard");
        let mut newer = lock();
        std::thread::scope(|scope| {
            let (started, starting) = std::sync::mpsc::channel();
            let current = &selection;
            let old = scope.spawn(move || {
                started.send(()).unwrap();
                write_if_current("older", current, 1)
            });
            starting.recv().unwrap();
            selection.store(2, Ordering::Release);
            let Host::Open(clipboard) = &mut *newer else {
                panic!("the clipboard is open");
            };
            clipboard.set_text("newer").unwrap();
            drop(newer);
            assert!(!old.join().unwrap(), "the delayed copy must be discarded");
        });
        assert_eq!(read(), "newer");
        assert!(write_if_current("current", &selection, 2));
        assert_eq!(read(), "current");
        // 解放した後は、書かず、開き直さない。
        release();
        assert!(!available());
        assert!(!write_if_current("late", &selection, 2));
    }
}
