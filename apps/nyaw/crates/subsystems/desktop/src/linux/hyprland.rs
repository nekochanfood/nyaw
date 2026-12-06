//! Hyprland の IPC（`hyprctl`）。Wayland ではほかのアプリのウィンドウの位置が分からないので、コンポジタに聞く。
//! フォーカスは sway と同じく、プロセスのウィンドウを指定して移す。

use std::{path::Path, process::Command, time::SystemTime};

use serde_json::Value;

fn run(args: &[&str]) -> Option<String> {
    let output = Command::new("hyprctl")
        .env("HYPRLAND_INSTANCE_SIGNATURE", signature()?)
        .args(args)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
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

fn center(clients: &Value, pid: u32) -> Option<(i32, i32)> {
    fn at(window: &Value) -> Option<(i64, (i64, i64))> {
        let at = window["at"].as_array()?;
        let size = window["size"].as_array()?;
        let (x, y) = (at.first()?.as_i64()?, at.get(1)?.as_i64()?);
        let (width, height) = (size.first()?.as_i64()?, size.get(1)?.as_i64()?);
        Some((width * height, (x + width / 2, y + height / 2)))
    }
    clients
        .as_array()?
        .iter()
        .filter(|window| window["pid"] == pid && window["mapped"] != false)
        .filter_map(at)
        .max_by_key(|(area, _)| *area)
        .map(|(_, center)| (center.0 as i32, center.1 as i32))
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
