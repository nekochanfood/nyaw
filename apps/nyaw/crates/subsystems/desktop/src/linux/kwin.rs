//! KWin（KDE Plasma の Wayland）のウィンドウのフォーカス。Wayland ではほかのアプリのウィンドウを動かせないので、
//! コンポジタに頼む。KWin の D-Bus（`org.kde.KWin` の `/Scripting`）でスクリプトを実行し、プロセスのウィンドウを前面にする。
// ponytail: KWin だけ。Hyprland や GNOME で要れば、同じ関数をそのコンポジタの手段で足す。

use std::process::Command;

/// 読み込むスクリプトの名前。
const NAME: &str = "nyaw-focus";

/// KWin の Wayland のセッションか。
pub(super) fn available() -> bool {
    let kde = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.split(':').any(|d| d == "KDE"));
    kde && std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
}

/// プロセス `pid` の通常のウィンドウを前面にして、フォーカスを移すよう KWin に頼む。頼めたかを返す（移ったかは、
/// 呼び出し側が確かめる）。
pub(super) fn focus(pid: u32) -> bool {
    if !available() {
        return false;
    }
    let path = std::env::temp_dir().join(format!("nyaw-kwin-focus-{}.js", std::process::id()));
    if std::fs::write(&path, script(pid)).is_err() {
        return false;
    }
    let ok = run(&path);
    let _ = std::fs::remove_file(&path);
    ok
}

fn script(pid: u32) -> String {
    format!(
        "for (const w of workspace.windowList()) {{\n\
         \tif (w.pid === {pid} && w.normalWindow) {{ workspace.activeWindow = w; break; }}\n\
         }}\n"
    )
}

fn run(path: &std::path::Path) -> bool {
    let busctl = |args: &[&str]| {
        let output = Command::new("busctl")
            .arg("--user")
            .args(["call", "org.kde.KWin"])
            .args(args)
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    };
    // 前回の異常終了で残ったものを外してから読み込む。
    let _ = busctl(&[
        "/Scripting",
        "org.kde.kwin.Scripting",
        "unloadScript",
        "s",
        NAME,
    ]);
    let Some(id) = busctl(&[
        "/Scripting",
        "org.kde.kwin.Scripting",
        "loadScript",
        "ss",
        &path.to_string_lossy(),
        NAME,
    ])
    .and_then(|reply| loaded_id(&reply)) else {
        return false;
    };
    let started = busctl(&[
        &format!("/Scripting/Script{id}"),
        "org.kde.kwin.Script",
        "run",
    ])
    .is_some();
    let _ = busctl(&[
        "/Scripting",
        "org.kde.kwin.Scripting",
        "unloadScript",
        "s",
        NAME,
    ]);
    started
}

/// `busctl call` の `loadScript` の応答（`i 0`）の番号。読み込めなかった場合は負の値が返る。
fn loaded_id(reply: &str) -> Option<u32> {
    reply.trim().strip_prefix("i ")?.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_activates_only_the_normal_windows_of_the_process() {
        let s = script(42);
        assert!(s.contains("w.pid === 42"));
        assert!(s.contains("w.normalWindow"));
    }

    #[test]
    fn the_script_id_is_read_from_the_reply() {
        assert_eq!(loaded_id("i 3\n"), Some(3));
        assert_eq!(loaded_id("i -1\n"), None);
        assert_eq!(loaded_id("garbage"), None);
    }
}
