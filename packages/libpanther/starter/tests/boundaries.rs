//! Panther のクレートの境界を検査する。ライセンスは MIT OR Apache-2.0 に揃え、依存はこのワークスペースの中に閉じる。
//! アプリのクレートに依存すると、Panther を使うほかのアプリにも、そのライセンスの条件が及ぶ。
// cargo metadata を実行し、Cargo.toml を読むため、OS の機能の制限（clippy.toml）を外す。
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::path::Path;
use std::process::Command;

use serde_json::Value;

fn metadata() -> Value {
    let out = Command::new(env!("CARGO"))
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("cannot run cargo metadata");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("metadata is JSON")
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

#[test]
fn every_crate_is_permissive_and_depends_only_on_this_workspace() {
    let metadata = metadata();
    let root = Path::new(text(&metadata["workspace_root"]));
    for package in metadata["packages"].as_array().expect("packages") {
        let name = text(&package["name"]);
        assert_eq!(text(&package["license"]), "MIT OR Apache-2.0", "{name}");
        // 開発用の依存も含めて検査する
        for dep in package["dependencies"].as_array().expect("dependencies") {
            if let Some(path) = dep["path"].as_str() {
                assert!(
                    Path::new(path).starts_with(root),
                    "{name}: Panther の外に依存している: {path}"
                );
            }
        }
    }
}

/// ほかのアプリが使っても困らないよう、コードに nyaw の名前を書かない。リポジトリの場所（URL と `apps/nyaw`）は除く。
/// 文書（Markdown）は、nyaw にある実装やテストを案内するため、対象にしない。
#[test]
fn the_code_does_not_name_nyaw() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let out = Command::new("git")
        .args(["grep", "-inI", "nyaw", "--", ".", ":!*.md", ":!*.lock"])
        .arg(":!starter/tests/boundaries.rs")
        .current_dir(root)
        .output()
        .expect("cannot run git grep");
    // 1 は「見つからない」。それより大きければ失敗
    assert!(out.status.code().is_some_and(|c| c <= 1), "{out:?}");
    let named: Vec<_> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|line| {
            let rest = line.replace("github.com/nekochanfood/nyaw", "");
            rest.replace("apps/nyaw", "")
                .to_lowercase()
                .contains("nyaw")
        })
        .map(str::to_owned)
        .collect();
    assert!(named.is_empty(), "{}", named.join("\n"));
}

/// クレートの層。上の層から下の層にだけ依存できる。
fn layer(name: &str) -> Option<u8> {
    Some(match name {
        "animation" | "appinfo" | "logger" | "metrics" | "pixels" => 0,
        "subsystems" | "os" | "vr" | "openxr_scene" | "monado" | "input" | "rendering"
        | "audio" | "keyboard" | "desktop" | "compositor" | "media" | "notifications"
        | "update" | "diagnostics" | "apps" | "wm" | "net" | "ime" => 1,
        "overlay" => 2,
        "kernel" => 3,
        "panels" | "requests" | "profiler" => 4,
        "starter" => 6,
        "testkit" => 7,
        _ => return None,
    })
}

fn allowed(from: &str, to: &str) -> bool {
    let (Some(a), Some(b)) = (layer(from), layer(to)) else {
        return false;
    };
    match to {
        "overlay" | "subsystems" => return from == "kernel",
        "compositor" => return from == "desktop",
        "monado" => return from == "vr",
        "openxr_scene" => return matches!(from, "vr" | "monado"),
        _ => {}
    }
    if a != b {
        return a > b;
    }
    match a {
        1 => matches!(
            (from, to),
            (
                "subsystems",
                "os" | "vr"
                    | "input"
                    | "rendering"
                    | "audio"
                    | "keyboard"
                    | "desktop"
                    | "media"
                    | "notifications"
                    | "apps"
                    | "wm"
                    | "ime"
            ) | ("diagnostics", "vr" | "input" | "update" | "audio")
                | ("vr", "os" | "openxr_scene" | "monado")
                | ("monado", "openxr_scene")
                | ("input" | "rendering", "vr")
                | ("apps", "os")
                | ("desktop", "wm")
                | ("desktop", "os" | "keyboard" | "compositor" | "apps")
                | (
                    "compositor" | "keyboard" | "update" | "net" | "wm" | "ime",
                    "os"
                )
                | ("media" | "notifications", "os" | "apps")
        ),
        4 => matches!((from, to), ("panels", "profiler" | "requests")),
        _ => false,
    }
}

#[test]
fn dependencies_follow_layers() {
    let metadata = metadata();
    for package in metadata["packages"].as_array().expect("packages") {
        let name = text(&package["name"]);
        assert!(layer(name).is_some(), "{name}: クレートの層を定義する");
        for dep in package["dependencies"].as_array().expect("dependencies") {
            let target = text(&dep["name"]);
            // 開発用の依存も検査する。最小のアプリは、テストで自分を操作するためにだけ testkit を使う
            let tests_itself = dep["kind"] == "dev" && (name, target) == ("starter", "testkit");
            if dep["path"].is_string() && !tests_itself {
                assert!(
                    allowed(name, target),
                    "許可されない依存: {name} -> {target}"
                );
            }
        }
    }
}

#[test]
fn rejects_reverse_and_internal_dependencies() {
    assert!(allowed("diagnostics", "vr"));
    assert!(allowed("diagnostics", "update"));
    assert!(!allowed("vr", "diagnostics"));
    assert!(!allowed("kernel", "panels"));
    assert!(!allowed("kernel", "compositor"));
    assert!(!allowed("panels", "overlay"));
    assert!(!allowed("requests", "panels"));
    assert!(!allowed("subsystems", "net"));
    assert!(!allowed("overlay", "subsystems"));
    assert!(!allowed("new_crate", "kernel"));
}
