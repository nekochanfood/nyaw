//! 言語ごとの定義表（locales/<言語>/ の app.toml と testing.toml）と、あれば名前の表（language-names.toml と
//! keyboard-names.toml）を、言語の一覧（locales/languages.json）の順にバイナリへ埋め込む。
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
        for name in ["app.toml", "testing.toml"] {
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
    // 名前の表は、言語によって無いことがある（無い名前は翻訳の元の言語の名前にする）。
    out += "static NAMES: &[&[(&str, &str)]] = &[\n";
    for language in root["languages"].as_array().unwrap() {
        let code = language["code"].as_str().unwrap();
        out += "    &[\n";
        // 無い表のファイルを監視すると、Cargo は毎回変わったとみなして再生成する。言語のディレクトリーごと監視すれば、
        // 表を後から足したときにも気づける。
        println!("cargo:rerun-if-changed={}", locales.join(code).display());
        for (table, name) in [
            ("language", "language-names.toml"),
            ("keyboard", "keyboard-names.toml"),
        ] {
            let file = locales.join(code).join(name);
            if let Ok(file) = fs::canonicalize(&file) {
                writeln!(
                    out,
                    "        ({table:?}, include_str!({:?})),",
                    file.display().to_string()
                )
                .unwrap();
            }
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
