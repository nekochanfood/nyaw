//! 言語の一覧は locales/languages.json（唯一の情報源）から生成する。
// ビルド時にファイルを読み書きするため、OS の機能の制限（clippy.toml）を外す（アプリには含まれない）。
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::{env, fmt::Write, fs, path::Path};

fn main() {
    // env! ではビルドスクリプトのコンパイル時のパスが焼き込まれ、target を共有する別の worktree の残存パスを参照してしまう
    let source = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap())
        .join("../../../../../locales/languages.json");
    println!("cargo:rerun-if-changed={}", source.display());
    let root: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&source).expect("languages.json")).unwrap();
    let languages = root["languages"].as_array().expect("languages がない");
    let origin = root["source"].as_str().expect("source がない");
    let mut out = String::new();
    let mut consts = String::new();
    let mut source_index = None;
    writeln!(
        out,
        "const ENTRIES: [(&str, &str); {}] = [",
        languages.len()
    )
    .unwrap();
    for (i, language) in languages.iter().enumerate() {
        let code = language["code"].as_str().expect("code がない");
        let name = language["name"].as_str().expect("name がない");
        writeln!(out, "    ({code:?}, {name:?}),").unwrap();
        let ident = code.replace('-', "_").to_uppercase();
        writeln!(consts, "    pub const {ident}: Language = Language({i});").unwrap();
        if code == origin {
            source_index = Some(i);
        }
    }
    out += "];\n";
    let source_index = source_index.expect("source が languages にない");
    write!(
        out,
        "impl Language {{\n{consts}    /// 翻訳の元になる言語。\n    pub const SOURCE: Language = Language({source_index});\n}}\n"
    )
    .unwrap();
    fs::write(
        Path::new(&env::var("OUT_DIR").unwrap()).join("languages.rs"),
        out,
    )
    .unwrap();
}
