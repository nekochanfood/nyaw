//! `MIT OR Apache-2.0` のクレートが `GPL-3.0-or-later` のクレートに依存しないことを、ワークスペース全体で検査する。
//! 依存すると、そのクレートを利用するアプリにも GPL の条件が及ぶ。
// cargo metadata を実行するため、プロセスの起動の制限（clippy.toml）を外す。
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;

use serde_json::Value;

const PERMISSIVE: &str = "MIT OR Apache-2.0";
const COPYLEFT: &str = "GPL-3.0-or-later";

struct Package {
    license: String,
    /// ワークスペースのクレートへの依存（名前と、開発用の依存かどうか）。
    deps: Vec<(String, bool)>,
}

type Workspace = BTreeMap<String, Package>;

/// ワークスペースのクレートと、その間の依存。
fn workspace() -> Workspace {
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
    let json: Value = serde_json::from_slice(&out.stdout).expect("metadata is JSON");
    let packages = json["packages"].as_array().expect("packages");
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let names: BTreeSet<_> = packages.iter().map(|p| text(&p["name"])).collect();
    packages
        .iter()
        .map(|p| {
            let deps = p["dependencies"].as_array().expect("dependencies");
            let deps = deps
                .iter()
                .filter(|d| d["path"].is_string() && names.contains(&text(&d["name"])))
                .map(|d| (text(&d["name"]), d["kind"] == "dev"))
                .collect();
            let package = Package {
                license: text(&p["license"]),
                deps,
            };
            (text(&p["name"]), package)
        })
        .collect()
}

/// `PERMISSIVE` のクレートから、そうでないクレートに届く依存の経路。開発用の依存は、検査するクレート自身のものだけを
/// たどる（依存先の開発用の依存は、利用する側ではビルドされない）。
fn violations(ws: &Workspace) -> Vec<Vec<String>> {
    let mut found = Vec::new();
    for (start, package) in ws.iter().filter(|(_, p)| p.license == PERMISSIVE) {
        let mut seen = BTreeSet::new();
        let mut queue: Vec<Vec<String>> = package
            .deps
            .iter()
            .map(|(name, _)| vec![start.clone(), name.clone()])
            .collect();
        while let Some(path) = queue.pop() {
            let name = path.last().expect("non-empty").clone();
            if !seen.insert(name.clone()) {
                continue;
            }
            let dep = &ws[&name];
            if dep.license != PERMISSIVE {
                found.push(path);
                continue;
            }
            for (next, _) in dep.deps.iter().filter(|(_, dev)| !dev) {
                let mut path = path.clone();
                path.push(next.clone());
                queue.push(path);
            }
        }
    }
    found
}

#[test]
fn permissive_crates_do_not_depend_on_copyleft_crates() {
    let ws = workspace();
    let found = violations(&ws);
    assert!(found.is_empty(), "{PERMISSIVE} の依存の経路: {found:?}");
}

#[test]
fn every_crate_declares_one_of_the_two_licenses() {
    for (name, package) in workspace() {
        assert!(
            [PERMISSIVE, COPYLEFT].contains(&package.license.as_str()),
            "{name}: {:?}",
            package.license
        );
    }
}

/// VR アプリを作るためのクレートは、利用する側に条件が及ばないライセンスにする。
#[test]
fn the_crates_for_building_apps_stay_permissive() {
    let ws = workspace();
    for name in [
        "kernel", "overlay", "panels", "requests", "testkit", "starter",
    ] {
        assert_eq!(ws[name].license, PERMISSIVE, "{name}");
    }
}

#[test]
fn violations_are_found_through_any_chain_but_not_through_dev_dependencies_of_dependencies() {
    let package = |license: &str, deps: &[(&str, bool)]| Package {
        license: license.into(),
        deps: deps.iter().map(|&(name, dev)| (name.into(), dev)).collect(),
    };
    let ws: Workspace = [
        ("app", package(PERMISSIVE, &[("lib", false)])),
        ("lib", package(PERMISSIVE, &[("screen", true)])),
        ("screen", package(COPYLEFT, &[])),
        ("deep", package(PERMISSIVE, &[("middle", false)])),
        ("middle", package(PERMISSIVE, &[("screen", false)])),
    ]
    .into_iter()
    .map(|(name, p)| (name.to_owned(), p))
    .collect();
    let chains = |from: &str| -> Vec<Vec<String>> {
        let found = violations(&ws).into_iter();
        found.filter(|path| path[0] == from).collect()
    };
    assert!(chains("app").is_empty(), "依存先の開発用の依存はたどらない");
    assert_eq!(chains("lib"), [["lib", "screen"]], "自身の開発用の依存");
    assert_eq!(chains("deep"), [["deep", "middle", "screen"]]);
}
