//! 設定の「ライセンス」画面に表示する依存一覧を生成する。`cargo metadata` により nyaw バイナリの通常・ビルド依存のみを
//! 走査し（dev 依存と、ワークスペースと Panther のクレートは除外）、`(名前, バージョン, ライセンス, URL)` の定数テーブルを出力する。
// ビルド時にファイルを読み書きし、外部コマンドを実行するため、OS の機能の制限（clippy.toml）を外す（アプリには含まれない）。
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::{
    collections::{BTreeSet, HashMap},
    env, fs,
    path::Path,
    process::Command,
};

use serde_json::Value;

/// Panther のクレートか。改変版の GPUI（`vendor/`）は外部の依存として一覧に載せる。
fn is_panther(package: &Value) -> bool {
    let manifest = package["manifest_path"].as_str().unwrap();
    let manifest = manifest.replace('\\', "/");
    manifest
        .split_once("/packages/libpanther/")
        .is_some_and(|(_, path)| !path.starts_with("vendor/"))
}

fn main() {
    println!("cargo:rerun-if-changed=../../../Cargo.lock");
    println!("cargo:rerun-if-changed=../../../Cargo.toml");
    let out = Command::new(env::var("CARGO").unwrap())
        .args(["metadata", "--format-version", "1", "--locked", "--offline"])
        .args(["--filter-platform", &env::var("TARGET").unwrap()])
        .current_dir("../../..")
        .output()
        .expect("cargo metadata");
    assert!(
        out.status.success(),
        "cargo metadata: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let meta: Value = serde_json::from_slice(&out.stdout).unwrap();
    let members: BTreeSet<&str> = meta["workspace_members"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let packages: HashMap<&str, &Value> = meta["packages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["id"].as_str().unwrap(), p))
        .collect();
    let nodes: HashMap<&str, &Value> = meta["resolve"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| (n["id"].as_str().unwrap(), n))
        .collect();

    // nyaw を起点に dev 以外の依存を再帰的に走査する。
    let root = meta["resolve"]["root"].as_str().expect("root package");
    let (mut seen, mut todo) = (BTreeSet::from([root]), vec![root]);
    while let Some(id) = todo.pop() {
        for dep in nodes[id]["deps"].as_array().unwrap() {
            let used = dep["dep_kinds"]
                .as_array()
                .unwrap()
                .iter()
                .any(|k| k["kind"].as_str() != Some("dev"));
            let pkg = dep["pkg"].as_str().unwrap();
            if used && seen.insert(pkg) {
                todo.push(pkg);
            }
        }
    }

    let rows: BTreeSet<(String, String, String, String)> = seen
        .into_iter()
        .filter(|id| !members.contains(id) && !is_panther(packages[id]))
        .map(|id| {
            let p = packages[id];
            let s = |k: &str| p[k].as_str().unwrap_or_default().to_string();
            let (name, version) = (s("name"), s("version"));
            let url = [s("repository"), s("homepage")]
                .into_iter()
                .find(|u| !u.is_empty())
                .unwrap_or_else(|| format!("https://crates.io/crates/{name}/{version}"));
            (name, version, s("license"), url)
        })
        .collect();
    // 依存のクレートではないが、アプリに含めるデータ（言語の名前とキーボードの配列の名前の訳。`locales/` の
    // language-names.mjs と keyboard-names.mjs が作る）。
    let mut rows = rows;
    rows.insert((
        "Unicode CLDR".into(),
        "49.0.0".into(),
        "Unicode-3.0".into(),
        "https://cldr.unicode.org/".into(),
    ));
    rows.insert((
        "xkeyboard-config".into(),
        "2.48".into(),
        "MIT".into(),
        "https://gitlab.freedesktop.org/xkeyboard-config/xkeyboard-config".into(),
    ));

    let mut code = String::from("pub const LICENSES: &[(&str, &str, &str, &str)] = &[\n");
    for row in rows {
        code += &format!("    {row:?},\n");
    }
    code += "];\n";
    let path = Path::new(&env::var("OUT_DIR").unwrap()).join("licenses.rs");
    fs::write(path, code).unwrap();
}
