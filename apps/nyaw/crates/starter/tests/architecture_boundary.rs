//! 本番のクレート間の依存方向を検査する。開発用依存は license_boundary で別に検査する。
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use serde_json::Value;
use std::{collections::BTreeSet, process::Command};

fn layer(name: &str) -> Option<u8> {
    Some(match name {
        "animation" | "appinfo" | "languages" | "logger" | "lottie" | "metrics" | "pixels" => 0,
        "subsystems" | "os" | "vr" | "openxr_scene" | "monado" | "input" | "rendering"
        | "audio" | "keyboard" | "desktop" | "compositor" | "media" | "notifications"
        | "update" | "diagnostics" | "apps" | "wm" | "net" => 1,
        "overlay" => 2,
        "kernel" => 3,
        "panels" | "ui" | "requests" | "design" | "profiler" | "i18n" | "guide" | "identity"
        | "preferences" | "plugins" => 4,
        "testing" | "wrist" | "toast" | "dashboard" | "settings" | "setup" | "beam" | "updater" => {
            5
        }
        "nyaw" | "starter" | "app_shell" => 6,
        "testkit" | "scenarios" | "studio" => 7,
        _ => return None,
    })
}

fn allowed(from: &str, to: &str) -> bool {
    let (Some(a), Some(b)) = (layer(from), layer(to)) else {
        return false;
    };
    match to {
        "overlay" => return from == "kernel",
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
                    | "update"
                    | "diagnostics"
                    | "apps"
                    | "wm"
                    | "net"
            ) | ("diagnostics", "os" | "vr" | "input" | "update" | "audio")
                | ("vr", "os" | "openxr_scene" | "monado")
                | ("monado", "openxr_scene")
                | ("input" | "rendering", "vr")
                | ("apps", "os")
                | ("desktop", "wm")
                | ("desktop", "os" | "keyboard" | "compositor" | "apps")
                | ("compositor" | "keyboard" | "update" | "net", "os")
                | ("media" | "notifications", "desktop" | "os" | "apps")
        ),
        4 => true,
        5 => matches!(
            (from, to),
            ("testing", "settings") | ("dashboard" | "settings", "updater")
        ),
        6 => (from, to) == ("nyaw", "app_shell"),
        7 => (from, to) == ("scenarios", "testkit"),
        _ => false,
    }
}

#[test]
fn workspace_runtime_dependencies_follow_layers() {
    let output = Command::new(env!("CARGO"))
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("cannot run cargo metadata");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: Value = serde_json::from_slice(&output.stdout).unwrap();
    let packages = metadata["packages"].as_array().unwrap();
    let names: BTreeSet<_> = packages
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    for package in packages {
        let name = package["name"].as_str().unwrap();
        assert!(layer(name).is_some(), "{name}: クレートの層を定義する");
        for dep in package["dependencies"].as_array().unwrap() {
            let target = dep["name"].as_str().unwrap();
            if dep["kind"].is_null() && dep["path"].is_string() && names.contains(target) {
                assert!(
                    allowed(name, target),
                    "許可されない依存: {name} -> {target}"
                );
            }
        }
    }
}

#[test]
fn rejects_reverse_and_unlisted_screen_dependencies() {
    assert!(allowed("dashboard", "ui"));
    assert!(!allowed("kernel", "ui"));
    assert!(!allowed("wrist", "dashboard"));
    assert!(!allowed("ui", "overlay"));
    assert!(!allowed("kernel", "compositor"));
    assert!(allowed("testing", "settings"));
    assert!(allowed("diagnostics", "vr"));
    assert!(allowed("diagnostics", "update"));
    assert!(!allowed("vr", "diagnostics"));
    assert!(!allowed("new_crate", "kernel"));
}
