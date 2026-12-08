//! Hyprland の IPC（`hyprctl`）。

use std::{
    path::Path,
    time::{Duration, SystemTime},
};

use serde_json::Value;

use crate::{Rect, Window};

/// `hyprctl` の応答を待つ上限。応答しないコンポジタで、呼び出し側（貼り付けの送信を含む）が滞留しないようにする。
const WAIT: Duration = Duration::from_secs(5);

pub(super) fn available() -> bool {
    signature().is_some()
}

fn run(args: &[&str]) -> Option<String> {
    let signature = signature()?;
    super::run_timed(
        "hyprctl",
        args,
        &[("HYPRLAND_INSTANCE_SIGNATURE", &signature)],
        WAIT,
    )
    .map(|out| String::from_utf8_lossy(&out).into_owned())
}

/// 実行中の Hyprland のインスタンス。環境変数があればそれを使う。無ければ、Hyprland のセッションに限り、
/// `$XDG_RUNTIME_DIR/hypr/` の中からソケットのある最新のものを探す（ほかのデスクトップで、以前に動いた
/// Hyprland の残りを拾わないようにする）。
fn signature() -> Option<String> {
    if let Some(signature) =
        std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").filter(|value| !value.is_empty())
    {
        return Some(signature.to_string_lossy().into_owned());
    }
    if !super::desktop_is("Hyprland") {
        return None;
    }
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    newest(&Path::new(&runtime).join("hypr"))
}

fn newest(dir: &Path) -> Option<String> {
    let mut best: Option<(SystemTime, String)> = None;
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        if !entry.path().join(".socket.sock").exists() {
            continue;
        }
        let Ok(modified) = entry.metadata().and_then(|m| m.modified()) else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if best.as_ref().is_none_or(|(at, _)| modified > *at) {
            best = Some((modified, name));
        }
    }
    best.map(|(_, name)| name)
}

pub(super) fn windows() -> Option<Vec<Window>> {
    windows_in(&serde_json::from_str(&run(&["-j", "clients"])?).ok()?)
}

/// 見えているウィンドウを、フォーカスを持った新しい順（`focusHistoryID` の小さい順）に並べる。Hyprland は
/// 重なり順を返さないので、最近フォーカスを持ったものほど手前にあるとみなす。フォーカスを移すときに使うので、
/// 別のワークスペースのウィンドウも含める。
fn windows_in(clients: &Value) -> Option<Vec<Window>> {
    let mut windows: Vec<(i64, Window)> = clients
        .as_array()?
        .iter()
        .filter(|w| mapped(w))
        .filter_map(|w| {
            let pid = u32::try_from(w["pid"].as_u64()?).ok()?;
            let history = w["focusHistoryID"].as_i64().unwrap_or(i64::MAX);
            Some((
                history,
                Window {
                    pid,
                    rect: rect_of(w)?,
                    focused: history == 0,
                },
            ))
        })
        .collect();
    windows.sort_by_key(|(history, _)| *history);
    Some(windows.into_iter().map(|(_, w)| w).collect())
}

fn rect_of(window: &Value) -> Option<Rect> {
    let at = window["at"].as_array()?;
    let size = window["size"].as_array()?;
    let int = |v: &Value| v.as_i64().and_then(|v| i32::try_from(v).ok());
    Some(Rect {
        x: int(at.first()?)?,
        y: int(at.get(1)?)?,
        width: int(size.first()?)?,
        height: int(size.get(1)?)?,
    })
}

fn mapped(window: &Value) -> bool {
    // 新しい IPC は、入力できない窓や透明な窓を除く visible も返す。
    window["mapped"] == true && window["hidden"] != true && window["visible"] != false
}

/// プロセス `pid` のウィンドウにフォーカスを移す。
pub(super) fn focus(pid: u32) -> bool {
    let (lua, legacy) = focus_commands(pid);
    dispatched(run(&["dispatch", &lua]).as_deref())
        || dispatched(run(&["dispatch", &legacy]).as_deref())
}

/// フォーカスを移す要求。新しい版は Lua の形、古い版は dispatcher の名前の形で送る。
fn focus_commands(pid: u32) -> (String, String) {
    (
        format!(r#"hl.dsp.focus({{ window = "pid:{pid}" }})"#),
        format!("focuswindow pid:{pid}"),
    )
}

fn dispatched(output: Option<&str>) -> bool {
    output.is_some_and(|output| output.trim() == "ok")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn mapped_windows_are_ordered_by_the_focus_history() {
        let clients = serde_json::json!([
            {"pid": 7, "mapped": true, "at": [0, 0], "size": [10, 10], "focusHistoryID": 1},
            {"pid": 8, "mapped": true, "at": [800, 100], "size": [400, 300], "focusHistoryID": 0},
            {"pid": 7, "mapped": false, "at": [0, 0], "size": [2000, 2000], "focusHistoryID": 2},
            {"pid": 7, "mapped": true, "hidden": true, "at": [0, 0], "size": [3000, 3000]},
        ]);
        let windows = windows_in(&clients).unwrap();
        assert_eq!(windows.iter().map(|w| w.pid).collect::<Vec<_>>(), [8, 7]);
        assert!(windows[0].focused && !windows[1].focused);
        assert_eq!(
            windows[0].rect,
            Rect {
                x: 800,
                y: 100,
                width: 400,
                height: 300
            }
        );
    }

    #[test]
    fn focus_is_requested_by_pid_in_both_command_forms() {
        let (lua, legacy) = focus_commands(42);
        assert_eq!(lua, r#"hl.dsp.focus({ window = "pid:42" })"#);
        assert_eq!(legacy, "focuswindow pid:42");
        assert!(dispatched(Some("ok\n")));
        assert!(!dispatched(Some("Invalid dispatcher")));
        assert!(!dispatched(None));
    }

    #[test]
    fn the_newest_instance_with_a_socket_is_found() {
        let dir = std::env::temp_dir().join(format!("nyaw-hyprland-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let at = |seconds| std::time::UNIX_EPOCH + Duration::from_secs(seconds);
        let instance = |name: &str, seconds: u64, socket: bool| {
            let path = dir.join(name);
            std::fs::create_dir_all(&path).unwrap();
            if socket {
                std::fs::write(path.join(".socket.sock"), []).unwrap();
            }
            std::fs::File::options()
                .read(true)
                .open(&path)
                .unwrap()
                .set_modified(at(seconds))
                .unwrap();
        };
        instance("old", 100, true);
        instance("new", 200, true);
        instance("newer-without-socket", 300, false);
        assert_eq!(newest(&dir).as_deref(), Some("new"));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(newest(&dir), None);
    }
}
