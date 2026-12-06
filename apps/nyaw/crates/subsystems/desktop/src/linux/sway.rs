//! sway の IPC（`swaymsg`）。Wayland ではほかのアプリのウィンドウの位置が分からないので、コンポジタに聞く。
// ponytail: sway だけ。Hyprland や KDE で要れば、同じ 2 つの関数をそのコンポジタの IPC で足す。

use std::process::Command;

use serde_json::Value;

fn run(args: &[&str]) -> Option<Vec<u8>> {
    std::env::var_os("SWAYSOCK")?;
    let output = Command::new("swaymsg").args(args).output().ok()?;
    output.status.success().then_some(output.stdout)
}

/// プロセス `pid` のウィンドウのうち最も大きいものの中央（出力の配置の論理座標）。
pub(super) fn window_center(pid: u32) -> Option<(i32, i32)> {
    let tree = serde_json::from_slice(&run(&["-r", "-t", "get_tree"])?).ok()?;
    center(&tree, pid)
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

/// プロセス `pid` のウィンドウにフォーカスを移す。
pub(super) fn focus(pid: u32) -> bool {
    run(&[&format!("[pid={pid}] focus")]).is_some()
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
}
