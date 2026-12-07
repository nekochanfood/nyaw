//! ホストのクリップボード（テキスト）。nyaw の中のコンポジタのクリップボードと結ぶ（`compositor.rs`）。
//! X11 と、data-control のある Wayland（KDE Plasma、wlroots 系）で使える。data-control の無い Wayland（GNOME など）
//! では、Xwayland の X11 のクリップボードを使う。

use std::sync::{Mutex, OnceLock};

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

pub(super) fn write(text: &str) -> bool {
    let Some(host) = host() else {
        return false;
    };
    match host.lock().unwrap().set_text(text) {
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
        assert!(!write("ignored"));
        assert_eq!(read(), "");
    }
}
