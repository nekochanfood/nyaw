//! X11 のアプリ向けの xwayland-satellite。

use std::os::unix::process::CommandExt;

use super::*;

/// `xwayland-satellite` が動いている間だけ `true`。
pub(super) static XWAYLAND_RUNNING: AtomicBool = AtomicBool::new(false);
/// このプロセスが終了するために xwayland-satellite を止めている（終了を異常として記録しない）。
pub(super) static STOPPING: AtomicBool = AtomicBool::new(false);
/// satellite の登録と稼働フラグの更新を同一の同期域で行う（旧 reaper が新しい satellite の表示を消さないため）。
static SATELLITE_LOCK: Mutex<()> = Mutex::new(());

/// 新しい satellite の pid を登録し、置き換えた旧 pid を返す。
pub(super) fn register_satellite(pid: u32) -> u32 {
    let _guard = SATELLITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    process::SATELLITE.swap(pid, Ordering::Relaxed)
}

/// satellite の終了を記録する。まだ現在の satellite のときだけ稼働を下ろし、退避済みの一覧からも外す。
pub(super) fn satellite_exited(pid: u32) {
    {
        let _guard = SATELLITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if process::SATELLITE.load(Ordering::Relaxed) == pid {
            process::SATELLITE.store(0, Ordering::Relaxed);
            XWAYLAND_RUNNING.store(false, Ordering::Release);
        }
    }
    process::forget_satellite(pid);
}

/// X11 アプリ向けに、`xwayland-satellite` をコンポジターのクライアントとして起動する。Xwayland は、最初の X11
/// アプリが接続したときに `xwayland-satellite` が起動する。導入されていなければ、X11 アプリは使えない。
pub(super) fn start_xwayland(socket: &str) -> Option<String> {
    let free = |n: &u32| {
        !std::path::Path::new(&format!("/tmp/.X11-unix/X{n}")).exists()
            && !std::path::Path::new(&format!("/tmp/.X{n}-lock")).exists()
    };
    let display = format!(":{}", (10..100).find(free)?);
    let spawned = std::process::Command::new("xwayland-satellite")
        .arg(&display)
        .env("WAYLAND_DISPLAY", socket)
        .env_remove("DISPLAY")
        .stdin(std::process::Stdio::null())
        // 起動元の端末の Ctrl+C で、アプリより先に終了しないようにする。
        .process_group(0)
        .spawn();
    match spawned {
        Ok(mut child) => {
            let old_satellite = register_satellite(child.id());
            if old_satellite != 0 && old_satellite != child.id() {
                process::retire_satellite(old_satellite);
            }
            // X のソケットができるまで待つ（できる前に起動した X11 のアプリは接続に失敗する）。
            let path = format!("/tmp/.X11-unix/X{}", &display[1..]);
            let deadline = Instant::now() + Duration::from_secs(5);
            while !std::path::Path::new(&path).exists() {
                if Instant::now() > deadline || child.try_wait().ok().flatten().is_some() {
                    logger::warn!("xwayland-satellite did not start");
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                thread::sleep(Duration::from_millis(10));
            }
            XWAYLAND_RUNNING.store(true, Ordering::Release);
            let pid = child.id();
            let name = display.clone();
            let reaper = thread::Builder::new()
                .name("xwayland-reaper".into())
                .spawn(move || {
                    let status = child.wait();
                    // 終了した X のディスプレイを、以後に起動するアプリへ渡さない。
                    // ただし、再起動後の新しい satellite の稼働表示は消さない。
                    satellite_exited(pid);
                    if STOPPING.load(Ordering::Acquire) {
                        logger::info!("stopped xwayland-satellite", display = name);
                    } else {
                        logger::warn!(
                            "xwayland-satellite exited",
                            display = name,
                            status = format!("{status:?}")
                        );
                    }
                });
            if reaper.is_err() {
                satellite_exited(pid);
            }
            Some(display)
        }
        Err(error) => {
            logger::info!(
                "X11 apps are unavailable without xwayland-satellite",
                error = error.to_string()
            );
            None
        }
    }
}

/// X11 の親（`WM_TRANSIENT_FOR`）を持つウィンドウの、ダイアログかどうかの判定に使う属性。
struct Transient {
    title: String,
    /// `_NET_WM_WINDOW_TYPE_NORMAL` を指定し、モーダルではない。
    independent: bool,
}

/// タイトルが `title` の親のあるウィンドウが、ダイアログではなく独立したウィンドウか。同じタイトルにダイアログが
/// 混じる場合は、ダイアログとみなす。
fn independent(windows: &[Transient], title: &str) -> bool {
    let mut same = windows.iter().filter(|w| w.title == title).peekable();
    same.peek().is_some() && same.all(|w| w.independent)
}

/// `xwayland-satellite` を通したウィンドウは、`xdg-shell` では親の有無しか分からないため、X ディスプレイの属性で確認する。
pub(super) fn is_independent(display: &str, title: &str) -> bool {
    transients(display).is_some_and(|windows| independent(&windows, title))
}

fn transients(display: &str) -> Option<Vec<Transient>> {
    use x11rb::{
        connection::Connection as _,
        protocol::xproto::{AtomEnum, ConnectionExt as _, MapState},
    };
    let (conn, screen) = x11rb::connect(Some(display)).ok()?;
    let root = conn.setup().roots.get(screen)?.root;
    let atom = |name: &str| {
        Some(
            conn.intern_atom(false, name.as_bytes())
                .ok()?
                .reply()
                .ok()?
                .atom,
        )
    };
    let (net_name, kind, normal, state, modal) = (
        atom("_NET_WM_NAME")?,
        atom("_NET_WM_WINDOW_TYPE")?,
        atom("_NET_WM_WINDOW_TYPE_NORMAL")?,
        atom("_NET_WM_STATE")?,
        atom("_NET_WM_STATE_MODAL")?,
    );
    let mut found = Vec::new();
    for window in conn.query_tree(root).ok()?.reply().ok()?.children {
        // 途中で消えたウィンドウは飛ばす。
        let property = |name: u32| {
            conn.get_property(false, window, name, AtomEnum::ANY, 0, 1024)
                .ok()?
                .reply()
                .ok()
        };
        let atoms = |name: u32| -> Vec<u32> {
            property(name)
                .and_then(|p| Some(p.value32()?.collect()))
                .unwrap_or_default()
        };
        let viewable = conn
            .get_window_attributes(window)
            .ok()
            .and_then(|c| c.reply().ok())
            .is_some_and(|a| a.map_state == MapState::VIEWABLE);
        if !viewable || atoms(AtomEnum::WM_TRANSIENT_FOR.into()).is_empty() {
            continue;
        }
        let title = [net_name, AtomEnum::WM_NAME.into()]
            .into_iter()
            .filter_map(property)
            .find(|p| !p.value.is_empty())
            .map(|p| String::from_utf8_lossy(&p.value).into_owned())
            .unwrap_or_default();
        found.push(Transient {
            title,
            independent: atoms(kind).first() == Some(&normal) && !atoms(state).contains(&modal),
        });
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 通常の種類の親のあるウィンドウ（Unity の切り離したウィンドウ）だけを独立させる。同じタイトルにダイアログが
    /// あるときと、該当するウィンドウが無いときは、ダイアログのままにする。
    #[test]
    fn only_normal_transient_windows_are_independent() {
        let window = |title: &str, independent| Transient {
            title: title.into(),
            independent,
        };
        let windows = [
            window("", true),
            window("", true),
            window("Inspector", true),
            window("Open", false),
            window("Save", true),
            window("Save", false),
        ];
        assert!(independent(&windows, ""));
        assert!(independent(&windows, "Inspector"));
        assert!(!independent(&windows, "Open"));
        assert!(!independent(&windows, "Save"));
        assert!(!independent(&windows, "missing"));
    }
}
