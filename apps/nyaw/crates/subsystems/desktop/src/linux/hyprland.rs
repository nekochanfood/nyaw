//! Hyprland の IPC（`hyprctl`）。Wayland ではほかのアプリのウィンドウの位置が分からないので、コンポジタに聞く。
//! フォーカスは sway と同じく、プロセスのウィンドウを指定して移す。

use std::{
    path::Path,
    time::{Duration, SystemTime},
};

use serde_json::Value;

/// `hyprctl` の応答を待つ上限。応答しないコンポジタで、呼び出し側（貼り付けの送信を含む）が滞留しないようにする。
const WAIT: Duration = Duration::from_secs(5);

fn run(args: &[&str]) -> Option<String> {
    run_in(&signature()?, args)
}

fn run_in(signature: &str, args: &[&str]) -> Option<String> {
    super::run_timed_with(
        "hyprctl",
        args,
        &[("HYPRLAND_INSTANCE_SIGNATURE", signature)],
        WAIT,
    )
    .map(|out| String::from_utf8_lossy(&out).into_owned())
}

/// 実行中の Hyprland のインスタンス。環境変数があればそれを使い、無ければ
/// `$XDG_RUNTIME_DIR/hypr/` の中からソケットのある最新のものを探す。
fn signature() -> Option<String> {
    if let Some(signature) =
        std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").filter(|value| !value.is_empty())
    {
        return Some(signature.to_string_lossy().into_owned());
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

/// プロセス `pid` のウィンドウのうち最も大きいものの中央（出力の配置の論理座標）。
pub(super) fn window_center(pid: u32) -> Option<(i32, i32)> {
    let clients = serde_json::from_str::<Value>(&run(&["-j", "clients"])?).ok()?;
    center(&clients, pid)
}

/// プロセス `pid` が Hyprland のウィンドウを持つか。非稼働なら `Some(false)`、照会に失敗したときは `None`。
pub(super) fn window_presence(pid: u32) -> Option<bool> {
    let Some(signature) = signature() else {
        return Some(false);
    };
    let clients = serde_json::from_str::<Value>(&run_in(&signature, &["-j", "clients"])?).ok()?;
    clients.as_array()?;
    Some(center(&clients, pid).is_some())
}

/// ウィンドウの矩形 (x, y, 幅, 高さ)。
fn rect_of(window: &Value) -> Option<(i64, i64, i64, i64)> {
    let at = window["at"].as_array()?;
    let size = window["size"].as_array()?;
    Some((
        at.first()?.as_i64()?,
        at.get(1)?.as_i64()?,
        size.first()?.as_i64()?,
        size.get(1)?.as_i64()?,
    ))
}

fn mapped(window: &Value) -> bool {
    // 新しい IPC は、入力できない窓や透明な窓を除く visible も返す。
    window["mapped"] == true && window["hidden"] != true && window["visible"] != false
}

/// 0.57 以降は名前付きワークスペースに数値の ID が無いことがある。
fn same_workspace(window: &Value, output: &Value) -> bool {
    match (window["address"].as_str(), output["address"].as_str()) {
        (Some(window), Some(output)) => !window.is_empty() && window == output,
        _ => window["id"]
            .as_i64()
            .is_some_and(|id| id != 0 && output["id"] == id),
    }
}

fn visible(window: &Value, monitors: &[Value]) -> bool {
    mapped(window)
        && window["monitor"].as_i64().is_some_and(|id| {
            monitors.iter().any(|monitor| {
                id >= 0
                    && monitor["id"] == id
                    && (window["pinned"] == true
                        || ["activeWorkspace", "specialWorkspace"]
                            .iter()
                            .any(|&key| same_workspace(&window["workspace"], &monitor[key])))
            })
        })
}

fn center(clients: &Value, pid: u32) -> Option<(i32, i32)> {
    // フォーカスを移すときは、別のワークスペースのウィンドウも候補にする。
    clients
        .as_array()?
        .iter()
        .filter(|window| mapped(window))
        .filter(|window| window["pid"] == pid)
        .filter_map(|window| {
            rect_of(window).map(|(x, y, w, h)| (w * h, ((x + w / 2) as i32, (y + h / 2) as i32)))
        })
        .max_by_key(|(area, _)| *area)
        .map(|(_, center)| center)
}

/// プロセス `pid` の最も大きい可視のウィンドウの中央。中央が別の可視のウィンドウに
/// 覆われていれば、ドロップがそちらに届くため `None`。
pub(super) fn drop_point(pid: u32) -> Option<(i32, i32)> {
    let clients = serde_json::from_str::<Value>(&run(&["-j", "clients"])?).ok()?;
    let monitors = serde_json::from_str::<Value>(&run(&["-j", "monitors"])?).ok()?;
    drop_point_in(&clients, monitors.as_array()?, pid)
}

fn drop_point_in(clients: &Value, monitors: &[Value], pid: u32) -> Option<(i32, i32)> {
    let wins: Vec<_> = clients
        .as_array()?
        .iter()
        .filter(|window| visible(window, monitors))
        .collect();
    let target = wins
        .iter()
        .filter(|window| window["pid"] == pid)
        .filter_map(|window| rect_of(window).map(|rect| (window, rect, rect.2 * rect.3)))
        .max_by_key(|(_, _, area)| *area)?;
    let (x, y, w, h) = target.1;
    let center = (x + w / 2, y + h / 2);
    // 中心を含む別の可視ウィンドウがあるときは落とさない。重なり順は API からは分からず、
    // focusHistoryID はフォーカス履歴であって重なり順ではない (alterZOrder で履歴と無関係に変わる) ため、
    // 履歴から推測せず、重なりがあること自体で中止する。
    let covered = wins.iter().any(|window| {
        window["pid"] != pid
            && rect_of(window).is_some_and(|(wx, wy, ww, wh)| {
                center.0 >= wx && center.0 < wx + ww && center.1 >= wy && center.1 < wy + wh
            })
    });
    (!covered).then_some((center.0 as i32, center.1 as i32))
}

/// 今のキーボードフォーカスが `pid` のウィンドウにあるか。
pub(super) fn focused(pid: u32) -> bool {
    run(&["-j", "activewindow"])
        .and_then(|output| serde_json::from_str::<Value>(&output).ok())
        .is_some_and(|window| window["pid"] == pid)
}

/// プロセス `pid` のウィンドウにフォーカスを移す。
pub(super) fn focus(pid: u32) -> bool {
    let (lua, legacy) = focus_commands(pid);
    dispatched(run(&["dispatch", &lua]).as_deref())
        || dispatched(run(&["dispatch", &legacy]).as_deref())
}

/// プロセス `pid` のウィンドウが、今フォーカスを持っているか。
pub(super) fn focused(pid: u32) -> bool {
    run(&["-j", "activewindow"])
        .and_then(|out| serde_json::from_str::<Value>(&out).ok())
        .is_some_and(|window| window["pid"] == pid)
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
    fn the_largest_mapped_window_of_the_process_is_found() {
        let clients = serde_json::json!([
            {"pid": 7, "mapped": true, "at": [0, 0], "size": [10, 10]},
            {"pid": 7, "mapped": true, "at": [800, 100], "size": [400, 300]},
            {"pid": 7, "mapped": false, "at": [0, 0], "size": [2000, 2000]},
            {"pid": 7, "mapped": true, "hidden": true, "at": [0, 0], "size": [3000, 3000]},
            {"pid": 8, "mapped": true, "at": [0, 0], "size": [3000, 3000]},
        ]);
        assert_eq!(center(&clients, 7), Some((1000, 250)));
        assert_eq!(center(&clients, 9), None);
    }

    #[test]
    fn a_drop_point_covered_by_another_window_is_refused() {
        let monitors = serde_json::json!([
            {"id": 0, "activeWorkspace": {"id": 1, "address": "1"}, "specialWorkspace": {"address": "special:scratch"}},
            {"id": 1, "activeWorkspace": {"address": "name:other"}, "specialWorkspace": {"address": ""}},
        ]);
        let monitors = monitors.as_array().unwrap();
        let clients = |extra: serde_json::Value| {
            serde_json::json!([
                {"pid": 7, "mapped": true, "hidden": false, "monitor": 0, "workspace": {"id": 1, "address": "1"}, "floating": false, "focusHistoryID": 1, "at": [0, 0], "size": [800, 600]},
                extra,
            ])
        };
        // 別のプロセスの浮動ウィンドウが中央を覆うときは、そこへ落とさない。
        let covered = clients(serde_json::json!(
            {"pid": 8, "mapped": true, "hidden": false, "monitor": 0, "workspace": {"id": 1, "address": "1"}, "floating": true, "focusHistoryID": 2, "at": [300, 200], "size": [400, 400]}
        ));
        assert_eq!(drop_point_in(&covered, monitors, 7), None);
        let mut hidden = covered.clone();
        hidden[1]["hidden"] = true.into();
        assert_eq!(drop_point_in(&hidden, monitors, 7), Some((400, 300)));
        let mut not_visible = covered.clone();
        not_visible[1]["visible"] = false.into();
        assert_eq!(drop_point_in(&not_visible, monitors, 7), Some((400, 300)));
        let mut inactive = covered.clone();
        inactive[1]["workspace"] = serde_json::json!({"address": "name:other"});
        assert_eq!(drop_point_in(&inactive, monitors, 7), Some((400, 300)));
        // 同じワークスペースが、ウィンドウの出力で表示されているときだけ候補になる。
        inactive[1]["monitor"] = 1.into();
        assert_eq!(drop_point_in(&inactive, monitors, 7), None);
        inactive[1]["monitor"] = 0.into();
        inactive[1]["workspace"] = serde_json::json!({"address": "special:scratch"});
        assert_eq!(drop_point_in(&inactive, monitors, 7), None);
        // 覆わないウィンドウがあるときは、中心へ落とせる。
        let clear = clients(serde_json::json!(
            {"pid": 8, "mapped": true, "hidden": false, "monitor": 0, "workspace": {"id": 1, "address": "1"}, "floating": true, "focusHistoryID": 2, "at": [0, 0], "size": [100, 100]}
        ));
        assert_eq!(drop_point_in(&clear, monitors, 7), Some((400, 300)));
        // 浮動同士で重なるときは、フォーカス履歴によらず落とさない (重なり順は履歴から決められない)。
        let both_floating = |target_history: i64, other_history: i64| {
            serde_json::json!([
                {"pid": 7, "mapped": true, "hidden": false, "monitor": 0, "workspace": {"id": 1, "address": "1"}, "floating": true, "focusHistoryID": target_history, "at": [300, 200], "size": [400, 400]},
                {"pid": 8, "mapped": true, "hidden": false, "monitor": 0, "workspace": {"id": 1, "address": "1"}, "floating": true, "focusHistoryID": other_history, "at": [300, 200], "size": [400, 400]},
            ])
        };
        assert_eq!(drop_point_in(&both_floating(1, 0), monitors, 7), None);
        assert_eq!(drop_point_in(&both_floating(0, 1), monitors, 7), None);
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
