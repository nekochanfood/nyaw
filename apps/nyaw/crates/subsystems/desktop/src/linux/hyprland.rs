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
    Some(window_pids()?.contains(&pid))
}

pub(super) fn window_pids() -> Option<Vec<u32>> {
    let Some(signature) = signature() else {
        return Some(Vec::new());
    };
    let clients = serde_json::from_str::<Value>(&run_in(&signature, &["-j", "clients"])?).ok()?;
    Some(
        clients
            .as_array()?
            .iter()
            .filter(|w| mapped(w) && rect_of(w).is_some())
            .filter_map(|w| u32::try_from(w["pid"].as_u64()?).ok())
            .collect(),
    )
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
