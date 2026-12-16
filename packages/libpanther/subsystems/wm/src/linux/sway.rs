//! sway の IPC（`swaymsg`）。

use std::time::Duration;

use serde_json::Value;

use crate::{Rect, Window};

/// `swaymsg` の応答を待つ上限。応答しないコンポジタで、呼び出し側のスレッドが滞留しないようにする。
const WAIT: Duration = Duration::from_secs(5);

pub(super) fn available() -> bool {
    std::env::var_os("SWAYSOCK").is_some_and(|sock| !sock.is_empty())
}

fn run(args: &[&str]) -> Option<Vec<u8>> {
    super::run_timed("swaymsg", args, &[], WAIT)
}

pub(super) fn windows() -> Option<Vec<Window>> {
    let tree = serde_json::from_slice::<Value>(&run(&["-r", "-t", "get_tree"])?).ok()?;
    tree.get("nodes")?.as_array()?;
    Some(windows_in(&tree))
}

/// 木の中の見えているウィンドウを、手前から順に並べる。浮動のウィンドウは通常のウィンドウより手前にあり、
/// 同じ層の中では木の後ろのものほど手前にある。
fn windows_in(tree: &Value) -> Vec<Window> {
    fn visit(node: &Value, floating: bool, out: &mut Vec<(bool, Window)>) {
        if node["visible"] != false
            && let Some(pid) = node["pid"].as_u64().and_then(|pid| u32::try_from(pid).ok())
        {
            let at = |key: &str| {
                node["rect"][key]
                    .as_i64()
                    .and_then(|v| i32::try_from(v).ok())
                    .unwrap_or(0)
            };
            out.push((
                floating,
                Window {
                    pid,
                    rect: Rect {
                        x: at("x"),
                        y: at("y"),
                        width: at("width"),
                        height: at("height"),
                    },
                    focused: node["focused"] == true,
                },
            ));
        }
        for child in node["nodes"].as_array().into_iter().flatten() {
            visit(child, floating, out);
        }
        for child in node["floating_nodes"].as_array().into_iter().flatten() {
            visit(child, true, out);
        }
    }
    let mut found = Vec::new();
    visit(tree, false, &mut found);
    let (floating, tiled): (Vec<_>, Vec<_>) = found.into_iter().partition(|(f, _)| *f);
    floating
        .into_iter()
        .rev()
        .chain(tiled.into_iter().rev())
        .map(|(_, w)| w)
        .collect()
}

/// プロセス `pid` のウィンドウにフォーカスを移す。`swaymsg` は失敗しても終了コード 0 のことがあるため、
/// 応答 JSON の `success` も見る（読めなければ、終了コードでの判定に戻す）。
pub(super) fn focus(pid: u32) -> bool {
    run(&[&format!("[pid={pid}] focus")]).is_some_and(|out| focus_ok(&out))
}

/// `swaymsg` の応答が成功を表すか。読めない形のときは、終了コードでの判定に戻す（成功として扱う）。
fn focus_ok(out: &[u8]) -> bool {
    match serde_json::from_slice::<Value>(out) {
        Ok(value) => value
            .as_array()
            .and_then(|items| items.first())
            .and_then(|item| item["success"].as_bool())
            .unwrap_or(true),
        Err(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floating_windows_come_first_and_hidden_ones_are_left_out() {
        let tree = serde_json::json!({"nodes": [{
            "nodes": [
                {"pid": 7, "visible": true, "focused": true, "rect": {"x": 0, "y": 0, "width": 10, "height": 10}},
                {"pid": 9, "visible": false, "rect": {"x": 0, "y": 0, "width": 1920, "height": 1080}},
            ],
            "floating_nodes": [{"pid": 8, "visible": true, "rect": {"x": 800, "y": 100, "width": 400, "height": 300}}],
        }]});
        let windows = windows_in(&tree);
        let pids: Vec<_> = windows.iter().map(|w| w.pid).collect();
        assert_eq!(pids, [8, 7]);
        assert!(windows[1].focused && !windows[0].focused);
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
    fn a_failed_focus_reply_is_not_a_success() {
        assert!(focus_ok(br#"[{"success":true}]"#));
        assert!(!focus_ok(br#"[{"success":false,"error":"nope"}]"#));
        // 読めない形のときは、終了コードでの判定に戻す。
        assert!(focus_ok(b"garbage"));
    }
}
