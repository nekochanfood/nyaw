//! nyaw のクレートの境界を検査する。ライセンス、クレート間の依存の方向、libpanther と揃える GPUI の指定が対象。
//! libpanther の中の境界は、`packages/libpanther/starter/tests/boundaries.rs` が検査する。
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

/// ワークスペースのルートから見た libpanther の場所。
const LIBPANTHER: &str = "../../packages/libpanther/";

#[test]
fn every_crate_is_mpl() {
    for package in metadata()["packages"].as_array().expect("packages") {
        let name = text(&package["name"]);
        assert_eq!(text(&package["license"]), "MPL-2.0", "{name}");
    }
}

/// クレートの層。上の層から下の層にだけ依存できる。libpanther のクレートの層は、その置き場所で決まる。
fn layer(name: &str, libpanther: Option<&str>) -> Option<u8> {
    if let Some(dir) = libpanther {
        return Some(match dir.split('/').next()? {
            "foundation" => 0,
            "subsystems" => 1,
            "kernel" => 3,
            "panels" | "requests" | "profiler" => 4,
            "testkit" => 7,
            _ => return None,
        });
    }
    Some(match name {
        "languages" | "lottie" => 0,
        "ui" | "design" | "gestures" | "i18n" | "guide" | "identity" | "preferences"
        | "plugins" => 4,
        "testing" | "wrist" | "toast" | "dashboard" | "settings" | "setup" | "beam" | "updater" => {
            5
        }
        "nyaw" | "app_shell" => 6,
        "scenarios" | "studio" => 7,
        _ => return None,
    })
}

/// `libpanther` は、`to` が libpanther のクレートのとき、その中での場所。
fn allowed(from: &str, to: &str, libpanther: Option<&str>) -> bool {
    // 親のクレートだけが使う内部のクレート
    if matches!(to, "overlay" | "compositor" | "monado" | "openxr_scene") {
        return false;
    }
    let (Some(a), Some(b)) = (layer(from, None), layer(to, libpanther)) else {
        return false;
    };
    if a != b {
        return a > b;
    }
    match a {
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
fn runtime_dependencies_follow_layers() {
    let metadata = metadata();
    for package in metadata["packages"].as_array().expect("packages") {
        let name = text(&package["name"]);
        assert!(
            layer(name, None).is_some(),
            "{name}: クレートの層を定義する"
        );
        for dep in package["dependencies"].as_array().expect("dependencies") {
            let target = text(&dep["name"]);
            let Some(path) = dep["path"].as_str().filter(|_| dep["kind"].is_null()) else {
                continue;
            };
            let path = path.replace('\\', "/");
            let libpanther = path.split_once("/packages/libpanther/").map(|(_, dir)| dir);
            assert!(
                allowed(name, target, libpanther),
                "許可されない依存: {name} -> {target}"
            );
        }
    }
}

#[test]
fn rejects_reverse_and_unlisted_screen_dependencies() {
    assert!(allowed("dashboard", "ui", None));
    assert!(allowed("testing", "settings", None));
    assert!(allowed("ui", "kernel", Some("kernel")));
    assert!(allowed("scenarios", "testkit", Some("testkit")));
    assert!(!allowed("wrist", "dashboard", None));
    assert!(!allowed("languages", "kernel", Some("kernel")));
    assert!(!allowed("ui", "overlay", Some("kernel/overlay")));
    assert!(!allowed("ui", "testkit", Some("testkit")));
    assert!(!allowed("new_crate", "kernel", Some("kernel")));
}

/// GPUI の版と `[patch]` は、両方のワークスペースの Cargo.toml に書く必要がある（`[patch]` は、ビルドを始めた
/// ワークスペースのものだけが使われる）。ずれると、libpanther を CI と違う GPUI でビルドすることになる。
#[test]
fn gpui_is_the_same_as_in_libpanther() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let gpui = |manifest: &Path| -> Vec<String> {
        let manifest = std::fs::read_to_string(manifest).expect("Cargo.toml is readable");
        manifest
            .lines()
            .filter(|l| l.starts_with("gpui"))
            .map(|l| l.replace(LIBPANTHER, ""))
            .collect()
    };
    let ours = gpui(&root.join("Cargo.toml"));
    assert!(ours.iter().any(|l| l.contains("rev = ")), "{ours:?}");
    assert!(ours.iter().any(|l| l.contains("vendor/")), "{ours:?}");
    assert_eq!(ours, gpui(&root.join(LIBPANTHER).join("Cargo.toml")));
}
