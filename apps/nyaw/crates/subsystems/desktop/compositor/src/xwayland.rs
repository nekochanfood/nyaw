//! X11 のアプリ向けの xwayland-satellite。

use super::*;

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
        .spawn();
    match spawned {
        Ok(mut child) => {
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
            let _ = thread::Builder::new()
                .name("xwayland-reaper".into())
                .spawn(move || child.wait());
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
