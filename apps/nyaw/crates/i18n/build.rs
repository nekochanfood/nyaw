//! 言語ごとの定義表（locales/<言語>/ の app.toml、testing.toml、language-names.toml）を、言語の一覧（locales/languages.json）の順にバイナリへ埋め込む。
// ビルド時にファイルを読み書きするため、OS の機能の制限（clippy.toml）を外す（アプリには含まれない）。
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::{env, fmt::Write, fs, path::Path};

fn main() {
    // env! ではビルドスクリプトのコンパイル時のパスが焼き込まれ、target を共有する別の worktree の残存パスを参照してしまう
    let locales = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../../../locales");
    let list = locales.join("languages.json");
    println!("cargo:rerun-if-changed={}", list.display());
    let root: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&list).expect("languages.json")).unwrap();
    let mut out = String::from("static SOURCES: &[&[&str]] = &[\n");
    for language in root["languages"].as_array().expect("languages がない") {
        let code = language["code"].as_str().expect("code がない");
        out += "    &[\n";
        for name in ["app.toml", "testing.toml", "language-names.toml"] {
            let file = locales.join(code).join(name);
            println!("cargo:rerun-if-changed={}", file.display());
            let file =
                fs::canonicalize(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
            writeln!(
                out,
                "        include_str!({:?}),",
                file.display().to_string()
            )
            .unwrap();
        }
        out += "    ],\n";
    }
    out += "];\n";
    fs::write(
        Path::new(&env::var("OUT_DIR").unwrap()).join("sources.rs"),
        out,
    )
    .unwrap();
}
