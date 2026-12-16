//! ホストのクリップボード（テキスト）。nyaw の中のコンポジタのクリップボードと結ぶ（`compositor.rs`）。
//! X11 と、data-control のある Wayland（KDE Plasma、wlroots 系）で使える。data-control の無い Wayland（GNOME など）
//! では、Xwayland の X11 のクリップボードを使う。

use std::sync::{
    Mutex, OnceLock,
    atomic::{AtomicU64, Ordering},
};

static HOST: OnceLock<Option<Mutex<arboard::Clipboard>>> = OnceLock::new();

fn host() -> Option<&'static Mutex<arboard::Clipboard>> {
    HOST.get_or_init(|| {
        // 表示サーバーが無ければ試さない（X11 への接続を待つ間、コンポジタの開始が遅れる）。
        if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
            return None;
        }
        host_clipboard()
    })
    .as_ref()
}

fn host_clipboard() -> Option<Mutex<arboard::Clipboard>> {
    match arboard::Clipboard::new() {
        Ok(clipboard) => Some(Mutex::new(clipboard)),
        Err(error) => {
            logger::info!(
                "the host clipboard is unavailable",
                error = error.to_string()
            );
            None
        }
    }
}

/// ホストのクリップボードを使えるか（表示サーバーが無ければ使えない）。
pub(super) fn available() -> bool {
    host().is_some()
}

/// ホストのクリップボードのテキスト。テキストが無ければ空にする。
pub(super) fn read() -> String {
    host()
        .and_then(|h| h.lock().unwrap().get_text().ok())
        .unwrap_or_default()
}

pub(super) fn write_if_current(text: &str, selection: &AtomicU64, generation: u64) -> bool {
    let Some(host) = host() else {
        return false;
    };
    let mut host = host.lock().unwrap();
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
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 表示サーバーが無い環境（CI など）では、ホストのクリップボードを使わず、読み書きで失敗も停止もしない。
    /// 表示サーバーがある環境では、利用者のクリップボードに触れないよう、確かめない。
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
        let host = host().expect("Xvfb provides a clipboard");
        let mut newer = host.lock().unwrap();
        std::thread::scope(|scope| {
            let (started, starting) = std::sync::mpsc::channel();
            let current = &selection;
            let old = scope.spawn(move || {
                started.send(()).unwrap();
                write_if_current("older", current, 1)
            });
            starting.recv().unwrap();
            selection.store(2, Ordering::Release);
            newer.set_text("newer").unwrap();
            drop(newer);
            assert!(!old.join().unwrap(), "the delayed copy must be discarded");
        });
        assert_eq!(read(), "newer");
        assert!(write_if_current("current", &selection, 2));
        assert_eq!(read(), "current");
    }
}
