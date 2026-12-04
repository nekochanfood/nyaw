//! X11 のアプリ向けの xwayland-satellite。

use std::os::unix::process::CommandExt;

use super::*;

/// xwayland-satellite が動いている間だけ真。
pub(super) static XWAYLAND_RUNNING: AtomicBool = AtomicBool::new(false);
/// nyaw が終了するために xwayland-satellite を止めている（終了を異常として記録しない）。
pub(super) static STOPPING: AtomicBool = AtomicBool::new(false);

/// X11 のアプリ向けに、xwayland-satellite をコンポジタのクライアントとして始める。Xwayland は、最初の X11 の
/// アプリが接続したときに xwayland-satellite が始める。導入されていなければ、X11 のアプリは使えない。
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
        // nyaw の端末の Ctrl+C で、アプリより先に終了しないようにする。
        .process_group(0)
        .spawn();
    match spawned {
        Ok(mut child) => {
            process::SATELLITE.store(child.id(), Ordering::Relaxed);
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
            let name = display.clone();
            let reaper = thread::Builder::new()
                .name("xwayland-reaper".into())
                .spawn(move || {
                    let status = child.wait();
                    // 終了した X のディスプレイを、以後に起動するアプリへ渡さない。
                    XWAYLAND_RUNNING.store(false, Ordering::Release);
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
                XWAYLAND_RUNNING.store(false, Ordering::Release);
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
