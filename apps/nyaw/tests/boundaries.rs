//! nyaw のクレートの境界を検査する。ライセンス、クレート間の依存の方向、Panther と揃える GPUI の指定が対象。
//! Panther の中の境界は、`packages/libpanther/starter/tests/boundaries.rs` が検査する。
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

/// ワークスペースのルートから見た Panther の場所。
const PANTHER: &str = "../../packages/libpanther/";

#[test]
fn every_crate_is_mpl() {
    for package in metadata()["packages"].as_array().expect("packages") {
        let name = text(&package["name"]);
        assert_eq!(text(&package["license"]), "MPL-2.0", "{name}");
    }
}

/// クレートの層。上の層から下の層にだけ依存できる。Panther のクレートの層は、その配置で決まる。
fn layer(name: &str, panther: Option<&str>) -> Option<u8> {
    if let Some(dir) = panther {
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
        | "plugins" | "updater" | "virtual_keyboard" => 4,
        "testing" | "wrist" | "toast" | "dashboard" | "settings" | "setup" | "beam" => 5,
        "nyaw" | "app_shell" => 6,
        "scenarios" | "studio" | "features" => 7,
        _ => return None,
    })
}

/// `panther` は、`to` が Panther のクレートのとき、その中での場所。
fn allowed(from: &str, to: &str, panther: Option<&str>) -> bool {
    // 親のクレートだけが使う内部のクレート
    if matches!(to, "overlay" | "compositor" | "monado" | "openxr_scene") {
        return false;
    }
    let (Some(a), Some(b)) = (layer(from, None), layer(to, panther)) else {
        return false;
    };
    if a != b {
        return a > b;
    }
    match a {
        4 => matches!(
            (from, to),
            ("design", "requests")
                | ("gestures", "design")
                | ("guide", "design" | "i18n")
                | (
                    "ui",
                    "design"
                        | "gestures"
                        | "i18n"
                        | "panels"
                        | "preferences"
                        | "profiler"
                        | "virtual_keyboard"
                )
                | ("plugins", "design" | "i18n" | "preferences" | "ui")
                | ("updater", "preferences" | "ui")
                | (
                    "virtual_keyboard",
                    "design" | "i18n" | "panels" | "preferences"
                )
        ),
        5 => (from, to) == ("testing", "settings"),
        6 => (from, to) == ("nyaw", "app_shell"),
        7 => (from, to) == ("scenarios", "testkit"),
        _ => false,
    }
}

#[test]
fn dependencies_follow_layers() {
    let metadata = metadata();
    for package in metadata["packages"].as_array().expect("packages") {
        let name = text(&package["name"]);
        assert!(
            layer(name, None).is_some(),
            "{name}: クレートの層を定義する"
        );
        for dep in package["dependencies"].as_array().expect("dependencies") {
            let target = text(&dep["name"]);
            // 開発用の依存も検査する（下の層のテストが、上の層のビルドを待つことになるため）
            let Some(path) = dep["path"].as_str() else {
                continue;
            };
            let path = path.replace('\\', "/");
            let panther = path.split_once("/packages/libpanther/").map(|(_, dir)| dir);
            assert!(
                allowed(name, target, panther),
                "許可されない依存: {name} -> {target}"
            );
        }
    }
}

#[test]
fn rejects_reverse_and_unlisted_screen_dependencies() {
    assert!(allowed("dashboard", "ui", None));
    assert!(allowed("plugins", "ui", None));
    assert!(!allowed("ui", "plugins", None));
    assert!(!allowed("virtual_keyboard", "ui", None));
    assert!(!allowed("ui", "dashboard", None));
    assert!(!allowed("design", "preferences", None));
    assert!(allowed("testing", "settings", None));
    assert!(allowed("ui", "kernel", Some("kernel")));
    assert!(allowed("scenarios", "testkit", Some("testkit")));
    assert!(!allowed("wrist", "dashboard", None));
    assert!(!allowed("languages", "kernel", Some("kernel")));
    assert!(!allowed("ui", "overlay", Some("kernel/overlay")));
    assert!(!allowed("ui", "testkit", Some("testkit")));
    assert!(!allowed("new_crate", "kernel", Some("kernel")));
}

/// GPUI のバージョンと `[patch]` は、両方のワークスペースの `Cargo.toml` に書く必要がある（`[patch]` は、ビルドを始めた
/// ワークスペースのものだけが使われる）。ずれると、Panther を CI と違う GPUI でビルドすることになる。
#[test]
fn gpui_is_the_same_as_in_panther() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let gpui = |manifest: &Path| -> Vec<String> {
        let manifest = std::fs::read_to_string(manifest).expect("Cargo.toml is readable");
        manifest
            .lines()
            .filter(|l| l.starts_with("gpui"))
            .map(|l| l.replace(PANTHER, ""))
            .collect()
    };
    let ours = gpui(&root.join("Cargo.toml"));
    assert!(ours.iter().any(|l| l.starts_with("gpui = \"=")), "{ours:?}");
    assert!(ours.iter().any(|l| l.contains("vendor/")), "{ours:?}");
    assert_eq!(ours, gpui(&root.join(PANTHER).join("Cargo.toml")));
}
