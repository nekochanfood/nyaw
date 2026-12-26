//! Hyprland の IPC（`hyprctl`）。

use std::{
    path::Path,
    time::{Duration, SystemTime},
};

use serde_json::Value;

use crate::{Rect, Window};

/// `hyprctl` の応答を待つ上限。応答しないコンポジターで、呼び出し側（貼り付けの送信を含む）が滞留しないようにする。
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
    let clients = serde_json::from_str(&run(&["-j", "clients"])?).ok()?;
    let monitors = serde_json::from_str(&run(&["-j", "monitors"])?).ok()?;
    windows_in(&clients, &visible_workspaces(&monitors))
}

/// 出力に映っているワークスペース（通常と special）の番号。
fn visible_workspaces(monitors: &Value) -> Vec<i64> {
    monitors
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|m| [&m["activeWorkspace"]["id"], &m["specialWorkspace"]["id"]])
        .filter_map(Value::as_i64)
        .filter(|id| *id != 0)
        .collect()
}

/// 映っているワークスペースの見えているウィンドウを、手前から順に並べる。Hyprland は重なり順を返さないので、
/// 全画面、浮動、タイルの層の順に置き、同じ層の中では最近フォーカスを持ったもの（`focusHistoryID` の小さい
/// もの）ほど手前とみなす。タイルのウィンドウは重ならない。フォーカスの履歴に無いもの（-1）は層の最後に置く。
fn windows_in(clients: &Value, visible: &[i64]) -> Option<Vec<Window>> {
    let mut windows: Vec<((u8, i64), Window)> = clients
        .as_array()?
        .iter()
        .filter(|w| mapped(w))
        .filter(|w| {
            w["workspace"]["id"]
                .as_i64()
                .is_some_and(|id| visible.contains(&id))
        })
        .filter_map(|w| {
            let pid = u32::try_from(w["pid"].as_u64()?).ok()?;
            let history = w["focusHistoryID"].as_i64();
            let fullscreen =
                w["fullscreen"].as_i64().is_some_and(|f| f != 0) || w["fullscreen"] == true;
            let layer = if fullscreen {
                0
            } else if w["floating"] == true {
                1
            } else {
                2
            };
            Some((
                (layer, history.filter(|h| *h >= 0).unwrap_or(i64::MAX)),
                Window {
                    pid,
                    rect: rect_of(w)?,
                    focused: history == Some(0),
                },
            ))
        })
        .collect();
    windows.sort_by_key(|(order, _)| *order);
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
    // 新しい IPC は、入力できないウィンドウや透明なウィンドウを除く `visible` も返す。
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
    fn visible_windows_are_ordered_by_layer_and_focus_history() {
        let on = |id: i64| serde_json::json!({"id": id});
        let clients = serde_json::json!([
            {"pid": 7, "mapped": true, "at": [0, 0], "size": [10, 10], "focusHistoryID": 1, "workspace": on(1)},
            {"pid": 8, "mapped": true, "at": [800, 100], "size": [400, 300], "focusHistoryID": 0, "workspace": on(1)},
            {"pid": 9, "mapped": true, "at": [0, 0], "size": [10, 10], "focusHistoryID": -1, "workspace": on(1)},
            // 浮動のウィンドウは、最近フォーカスを持ったタイルのウィンドウより手前にある。
            {"pid": 10, "mapped": true, "floating": true, "at": [0, 0], "size": [10, 10], "focusHistoryID": 3, "workspace": on(1)},
            // 映っていないワークスペース、マップされていないもの、隠れたものは除く。
            {"pid": 11, "mapped": true, "at": [0, 0], "size": [10, 10], "focusHistoryID": 2, "workspace": on(2)},
            {"pid": 7, "mapped": false, "at": [0, 0], "size": [2000, 2000], "focusHistoryID": 4, "workspace": on(1)},
            {"pid": 7, "mapped": true, "hidden": true, "at": [0, 0], "size": [3000, 3000], "workspace": on(1)},
        ]);
        let monitors = serde_json::json!([
            {"activeWorkspace": {"id": 1}, "specialWorkspace": {"id": 0}},
        ]);
        let visible = visible_workspaces(&monitors);
        assert_eq!(visible, [1]);
        let windows = windows_in(&clients, &visible).unwrap();
        assert_eq!(
            windows.iter().map(|w| w.pid).collect::<Vec<_>>(),
            [10, 8, 7, 9]
        );
        assert!(windows[1].focused && !windows[0].focused && !windows[3].focused);
        assert_eq!(
            windows[1].rect,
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
        let dir = std::env::temp_dir().join(format!("test-hyprland-test-{}", std::process::id()));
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
