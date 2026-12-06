//! sway の IPC（`swaymsg`）。Wayland ではほかのアプリのウィンドウの位置が分からないので、コンポジタに聞く。
// ponytail: sway だけ。Hyprland や KDE で要れば、同じ 2 つの関数をそのコンポジタの手段で足す。

use std::time::Duration;

use serde_json::Value;

/// `swaymsg` の応答を待つ上限。応答しないコンポジタで、呼び出し側のスレッドが滞留しないようにする。
const WAIT: Duration = Duration::from_secs(5);

fn run(args: &[&str]) -> Option<Vec<u8>> {
    std::env::var_os("SWAYSOCK")?;
    super::run_timed("swaymsg", args, WAIT)
}

/// プロセス `pid` のウィンドウのうち最も大きいものの中央（出力の配置の論理座標）。
pub(super) fn window_center(pid: u32) -> Option<(i32, i32)> {
    let tree = serde_json::from_slice(&run(&["-r", "-t", "get_tree"])?).ok()?;
    center(&tree, pid)
}

/// プロセス `pid` のウィンドウが、今フォーカスを持っているか。
pub(super) fn focused(pid: u32) -> bool {
    let Some(tree) =
        run(&["-r", "-t", "get_tree"]).and_then(|out| serde_json::from_slice(&out).ok())
    else {
        return false;
    };
    fn visit(node: &Value, pid: u32) -> bool {
        if node["pid"] == pid && node["focused"] == true {
            return true;
        }
        ["nodes", "floating_nodes"]
            .into_iter()
            .flat_map(|key| node[key].as_array().into_iter().flatten())
            .any(|child| visit(child, pid))
    }
    visit(&tree, pid)
}

fn center(tree: &Value, pid: u32) -> Option<(i32, i32)> {
    fn visit(node: &Value, pid: u32, best: &mut Option<(i64, (i32, i32))>) {
        if node["pid"] == pid && node["visible"] != false {
            let at = |key: &str| node["rect"][key].as_i64().unwrap_or(0);
            let (x, y, w, h) = (at("x"), at("y"), at("width"), at("height"));
            if w * h > best.map_or(0, |(area, _)| area) {
                *best = Some((w * h, ((x + w / 2) as i32, (y + h / 2) as i32)));
            }
        }
        for key in ["nodes", "floating_nodes"] {
            for child in node[key].as_array().into_iter().flatten() {
                visit(child, pid, best);
            }
        }
    }
    let mut best = None;
    visit(tree, pid, &mut best);
    best.map(|(_, center)| center)
}

/// プロセス `pid` のウィンドウにフォーカスを移す。`swaymsg` は失敗しても終了コード 0 のことがあるため、
/// 応答 JSON の `success` も見る（読めなければ、終了コードでの判定に戻す）。
pub(super) fn focus(pid: u32) -> bool {
    let Some(out) = run(&[&format!("[pid={pid}] focus")]) else {
        return false;
    };
    focus_ok(&out)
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
    fn the_largest_visible_window_of_the_process_is_found() {
        let tree = serde_json::json!({"nodes": [{
            "nodes": [{"pid": 7, "visible": true, "rect": {"x": 0, "y": 0, "width": 10, "height": 10}}],
            "floating_nodes": [{"pid": 7, "visible": true, "rect": {"x": 800, "y": 100, "width": 400, "height": 300}}],
        }]});
        assert_eq!(center(&tree, 7), Some((1000, 250)));
        assert_eq!(center(&tree, 8), None);
    }

    #[test]
    fn a_failed_focus_reply_is_not_a_success() {
        assert!(focus_ok(br#"[{"success":true}]"#));
        assert!(!focus_ok(br#"[{"success":false,"error":"nope"}]"#));
        // 読めない形のときは、終了コードでの判定に戻す。
        assert!(focus_ok(b"garbage"));
    }
}
