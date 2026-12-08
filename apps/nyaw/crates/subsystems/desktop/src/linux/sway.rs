//! sway の IPC（`swaymsg`）。Wayland ではほかのアプリのウィンドウの位置が分からないので、コンポジタに聞く。
//! Hyprland は [`super::hyprland`] を使う。

use std::time::Duration;

use serde_json::Value;

/// `swaymsg` の応答を待つ上限。応答しないコンポジタで、呼び出し側のスレッドが滞留しないようにする。
const WAIT: Duration = Duration::from_secs(5);

fn available() -> bool {
    std::env::var_os("SWAYSOCK").is_some_and(|sock| !sock.is_empty())
}

fn run(args: &[&str]) -> Option<Vec<u8>> {
    if !available() {
        return None;
    }
    super::run_timed("swaymsg", args, WAIT)
}

/// プロセス `pid` のウィンドウのうち最も大きいものの中央（出力の配置の論理座標）。
pub(super) fn window_center(pid: u32) -> Option<(i32, i32)> {
    let tree = serde_json::from_slice(&run(&["-r", "-t", "get_tree"])?).ok()?;
    center(&tree, pid)
}

/// プロセス `pid` が sway のウィンドウを持つか。非稼働なら `Some(false)`、照会に失敗したときは `None`。
pub(super) fn window_presence(pid: u32) -> Option<bool> {
    Some(window_pids()?.contains(&pid))
}

pub(super) fn window_pids() -> Option<Vec<u32>> {
    if !available() {
        return Some(Vec::new());
    }
    let tree = serde_json::from_slice::<Value>(&run(&["-r", "-t", "get_tree"])?).ok()?;
    tree.get("nodes")?.as_array()?;
    Some(windows(&tree).into_iter().map(|(pid, ..)| pid).collect())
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

/// 木の中の可視のウィンドウ1件 (pid, 矩形, 浮動かどうか, 木の中の順序)。
/// 浮動のウィンドウは通常のウィンドウより上にある。
type FoundWindow = (u32, (i64, i64, i64, i64), bool, i64);

fn windows(tree: &Value) -> Vec<FoundWindow> {
    fn visit(node: &Value, floating: bool, seq: &mut i64, out: &mut Vec<FoundWindow>) {
        if node["visible"] != false
            && let Some(pid) = node["pid"].as_u64()
        {
            let at = |key: &str| node["rect"][key].as_i64().unwrap_or(0);
            *seq += 1;
            out.push((
                pid as u32,
                (at("x"), at("y"), at("width"), at("height")),
                floating,
                *seq,
            ));
        }
        for child in node["nodes"].as_array().into_iter().flatten() {
            visit(child, floating, seq, out);
        }
        for child in node["floating_nodes"].as_array().into_iter().flatten() {
            visit(child, true, seq, out);
        }
    }
    let mut out = Vec::new();
    visit(tree, false, &mut 0, &mut out);
    out
}

fn center(tree: &Value, pid: u32) -> Option<(i32, i32)> {
    windows(tree)
        .into_iter()
        .filter(|(owner, _, _, _)| *owner == pid)
        .max_by_key(|(_, (_, _, w, h), _, _)| w * h)
        .map(|(_, (x, y, w, h), _, _)| ((x + w / 2) as i32, (y + h / 2) as i32))
}

/// プロセス `pid` の最も大きい可視のウィンドウの中央。中央が別の可視のウィンドウに
/// 覆われていれば、ドロップがそちらに届くため `None`。
pub(super) fn drop_point(pid: u32) -> Option<(i32, i32)> {
    let tree = serde_json::from_slice(&run(&["-r", "-t", "get_tree"])?).ok()?;
    drop_point_in(&tree, pid)
}

fn drop_point_in(tree: &Value, pid: u32) -> Option<(i32, i32)> {
    let wins = windows(tree);
    let target = wins
        .iter()
        .filter(|(owner, _, _, _)| *owner == pid)
        .max_by_key(|(_, (_, _, w, h), _, _)| w * h)?;
    let (x, y, w, h) = target.1;
    let center = (x + w / 2, y + h / 2);
    let top = wins
        .iter()
        .filter(|(_, (x, y, w, h), _, _)| {
            center.0 >= *x && center.0 < x + w && center.1 >= *y && center.1 < y + h
        })
        .max_by_key(|(_, _, floating, seq)| (*floating, *seq))?;
    (top.0 == pid).then_some((center.0 as i32, center.1 as i32))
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

    #[test]
    fn hidden_windows_do_not_choose_or_obstruct_a_drop_point() {
        let tree = serde_json::json!({
            "nodes": [
                {"pid": 7, "visible": true, "rect": {"x": -800, "y": 100, "width": 400, "height": 200}},
                {"pid": 7, "visible": false, "rect": {"x": 0, "y": 0, "width": 1920, "height": 1080}},
            ],
            "floating_nodes": [
                {"pid": 8, "visible": false, "rect": {"x": -650, "y": 150, "width": 200, "height": 100}},
            ]
        });
        assert_eq!(drop_point_in(&tree, 7), Some((-600, 200)));
        assert_eq!(drop_point_in(&tree, 8), None);
    }

    #[test]
    fn a_drop_point_covered_by_another_window_is_refused() {
        let tree = |floating: serde_json::Value| {
            serde_json::json!({"nodes": [{
                "nodes": [{"pid": 7, "visible": true, "rect": {"x": 0, "y": 0, "width": 800, "height": 600}}],
                "floating_nodes": [floating],
            }]})
        };
        // 別のプロセスの浮動ウィンドウが中央を覆うときは、そこへ落とさない。
        let covered = tree(serde_json::json!(
            {"pid": 8, "visible": true, "rect": {"x": 300, "y": 200, "width": 400, "height": 400}}
        ));
        assert_eq!(drop_point_in(&covered, 7), None);
        // 覆わない浮動ウィンドウがあるときは、中心へ落とせる。
        let clear = tree(serde_json::json!(
            {"pid": 8, "visible": true, "rect": {"x": 0, "y": 0, "width": 100, "height": 100}}
        ));
        assert_eq!(drop_point_in(&clear, 7), Some((400, 300)));
        // 対象自身が浮動で一番上にあるときも落とせる。
        let own = serde_json::json!({"nodes": [{
            "nodes": [{"pid": 8, "visible": true, "rect": {"x": 0, "y": 0, "width": 800, "height": 600}}],
            "floating_nodes": [{"pid": 7, "visible": true, "rect": {"x": 300, "y": 200, "width": 400, "height": 400}}],
        }]});
        assert_eq!(drop_point_in(&own, 7), Some((500, 400)));
    }
}
