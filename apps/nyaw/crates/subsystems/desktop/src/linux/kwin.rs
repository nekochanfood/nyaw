//! KWin（KDE Plasma の Wayland）のウィンドウのフォーカス。Wayland ではほかのアプリのウィンドウを動かせないので、
//! コンポジタに頼む。KWin の D-Bus（`org.kde.KWin` の `/Scripting`）でスクリプトを実行し、プロセスのウィンドウを前面にする。
// ponytail: KWin だけ。Hyprland や GNOME で要れば、同じ関数をそのコンポジタの手段で足す。

use std::{
    io::Write as _,
    sync::{
        Mutex,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

/// `busctl` の応答を待つ上限。
const WAIT: Duration = Duration::from_secs(5);

/// 一時ファイルとスクリプトの名前に付ける連番。呼び出しごとに別名にする（パスと KWin 側の名前を共有しない）。
static NEXT: AtomicU32 = AtomicU32::new(0);

/// 前回登録したスクリプト名。解除できなかったものがあれば、次回に先に解除する（登録名は呼び出しごとに変えるため）。
static LAST: Mutex<Option<String>> = Mutex::new(None);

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
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    // 実行時ディレクトリ（利用者専用）を優先し、排他作成でシンボリックリンクをたどらないようにする。
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let path = dir.join(format!("nyaw-kwin-focus-{}-{n}.js", std::process::id()));
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .and_then(|mut file| file.write_all(script(pid).as_bytes()));
    if written.is_err() {
        return false;
    }
    // 前回の解除が届かなかったスクリプトがあれば、先に解除する。
    if let Some(previous) = LAST.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = unload(&previous);
    }
    let name = format!("nyaw-focus-{}-{n}", std::process::id());
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(name.clone());
    let ok = run(&path, &name);
    let _ = std::fs::remove_file(&path);
    ok
}

fn script(pid: u32) -> String {
    format!(
        "let best = null;\n\
         for (const w of workspace.windowList()) {{\n\
         \tif (w.pid === {pid} && w.normalWindow && (!best || w.width * w.height > best.width * best.height)) best = w;\n\
         }}\n\
         if (best) workspace.activeWindow = best;\n"
    )
}

fn busctl(args: &[&str]) -> Option<String> {
    let mut call: Vec<&str> = vec!["--user", "call", "org.kde.KWin"];
    call.extend(args);
    super::run_timed("busctl", &call, WAIT).map(|out| String::from_utf8_lossy(&out).into_owned())
}

/// 登録したスクリプトを解除する。届いたかを返す。
fn unload(name: &str) -> bool {
    busctl(&[
        "/Scripting",
        "org.kde.kwin.Scripting",
        "unloadScript",
        "s",
        name,
    ])
    .is_some()
}

/// `LAST` が `name` なら消す（解除できたときの後始末）。
fn forget(name: &str) {
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.as_deref() == Some(name) {
        last.take();
    }
}

fn run(path: &std::path::Path, name: &str) -> bool {
    let Some(id) = busctl(&[
        "/Scripting",
        "org.kde.kwin.Scripting",
        "loadScript",
        "ss",
        &path.to_string_lossy(),
        name,
    ])
    .and_then(|reply| loaded_id(&reply)) else {
        // 読み込めたが応答が届かなかった場合に備え、名前で解除を試みる。
        if unload(name) {
            forget(name);
        }
        return false;
    };
    let started = busctl(&[
        &format!("/Scripting/Script{id}"),
        "org.kde.kwin.Script",
        "run",
    ])
    .is_some();
    if unload(name) {
        forget(name);
    }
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
        // 複数の窓から最大のものを選ぶ（ほかの経路の窓の選び方に合わせる）。
        assert!(s.contains("best"));
    }

    #[test]
    fn the_script_id_is_read_from_the_reply() {
        assert_eq!(loaded_id("i 3\n"), Some(3));
        assert_eq!(loaded_id("i -1\n"), None);
        assert_eq!(loaded_id("garbage"), None);
    }
}
