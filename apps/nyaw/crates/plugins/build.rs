//! 同梱するプラグイン（`BUNDLED`）を、バイナリーへ埋め込む。何を同梱するかは環境変数 `NYAW_BUNDLED_PLUGINS`（絶対パスを `;` で
//! 区切る）で決め、無いか空なら何も同梱しない。環境変数は、`cargo nyaw` の `--bundle-plugins` が設定する。
// ビルド時にファイルを読み書きするため、OS の機能の制限（clippy.toml）を外す（アプリには含まれない）。
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::{env, fmt::Write, fs, path::Path, path::PathBuf};

#[path = "src/bundle.rs"]
mod bundle;
#[allow(dead_code)]
#[path = "src/manifest.rs"]
mod manifest;

const VAR: &str = "NYAW_BUNDLED_PLUGINS";

fn main() {
    println!("cargo:rerun-if-env-changed={VAR}");
    for source in ["build.rs", "src/bundle.rs", "src/manifest.rs"] {
        println!("cargo:rerun-if-changed={source}");
    }
    let paths: Vec<PathBuf> = match env::var(VAR) {
        Ok(list) => {
            let paths = list.split(';').map(str::trim);
            paths.filter(|p| !p.is_empty()).map(PathBuf::from).collect()
        }
        // 検査やテストのビルドも止まってしまうので、エラーにはしない。
        Err(env::VarError::NotPresent) => {
            println!(
                "cargo:warning=no plugins are bundled (extra watch faces and themes are missing); \
                 to bundle them: cargo nyaw run --bundle-plugins=\"plugins/bundled\""
            );
            Vec::new()
        }
        Err(e) => panic!("{VAR}: {e}"),
    };
    for path in &paths {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    let found = bundle::collect(&paths).unwrap_or_else(|e| panic!("cannot bundle a plugin: {e}"));
    let mut out = String::from("const BUNDLED: &[(&str, Files)] = &[\n");
    for plugin in &found {
        writeln!(out, "    ({:?}, &[", plugin.id).unwrap();
        for (name, file) in &plugin.files {
            let file = fs::canonicalize(file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
            let file = file.to_str().expect("the path is UTF-8");
            writeln!(out, "        ({name:?}, include_bytes!({file:?})),").unwrap();
        }
        out += "    ]),\n";
    }
    out += "];\n";
    let to = Path::new(&env::var("OUT_DIR").unwrap()).join("bundled.rs");
    fs::write(to, out).unwrap();
}
