// テストはパッケージを一時ディレクトリーに作る。
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use super::*;
use std::io::Write;
use zip::write::SimpleFileOptions;

/// `files`（zip 内のパスと内容）の zip を作る。
pub(crate) fn zip(files: &[(&str, &str)]) -> Vec<u8> {
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, contents) in files {
        out.start_file(*path, options).unwrap();
        out.write_all(contents.as_bytes()).unwrap();
    }
    out.finish().unwrap().into_inner()
}

/// インストールできるよう、空でない `init.luau`（空白だけの `init.luau` はコードが無いものとして扱う）。
const CODE: &str = "-- code";
const MANIFEST: &str = "id = \"com.example.pack\"\nname = \"Pack\"\nversion = \"1.0.0\"\napi = 1\n";

fn names(files: &[(String, Vec<u8>)]) -> Vec<&str> {
    files.iter().map(|(p, _)| p.as_str()).collect()
}

/// 最上位に置いても、ディレクトリー1つに包んでも読める。
#[test]
fn reads_a_package() {
    let files = unpack(&zip(&[("plugin.toml", MANIFEST), ("init.luau", CODE)])).unwrap();
    assert_eq!(names(&files), ["init.luau", "plugin.toml"]);
    let wrapped = zip(&[("pack/plugin.toml", MANIFEST), ("pack/locales/en.toml", "")]);
    assert_eq!(
        names(&unpack(&wrapped).unwrap()),
        ["locales/en.toml", "plugin.toml"]
    );
}

/// ディレクトリーの外を指すパスと、zip でないものは拒否する。
#[test]
fn rejects_bad_packages() {
    let err = unpack(&zip(&[("../evil.luau", ""), ("plugin.toml", MANIFEST)])).unwrap_err();
    assert!(err.contains("unsafe path"), "{err}");
    assert!(unpack(b"not a zip").is_err());
}

/// インストールは、宣言を検査してから `<ID>.nyawplugin` の名前で写す（同じプラグインは置き換える）。
#[test]
fn installs_under_the_id() {
    let dir = std::env::temp_dir().join(format!("nyaw-package-install-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let from = dir.join("Downloaded (1).NYAWPLUGIN");
    std::fs::write(&from, zip(&[("plugin.toml", MANIFEST)])).unwrap();
    let root = dir.join("plugins");
    // コードもテーマも無いパッケージは何もしないので、インストールしない。
    let empty = install(&from, &root).unwrap_err();
    assert_eq!(
        empty,
        "the package has no init.luau, themes, fonts or key sounds"
    );
    std::fs::write(
        &from,
        zip(&[("plugin.toml", MANIFEST), ("init.luau", " \n")]),
    )
    .unwrap();
    assert!(
        install(&from, &root).is_err(),
        "空白だけの init.luau もコードが無い"
    );
    // 実行できないバイトコードの版はインストールしない。
    std::fs::write(
        &from,
        zip(&[("plugin.toml", MANIFEST), ("init.luau", "\u{6}\u{3}code")]),
    )
    .unwrap();
    assert_eq!(
        install(&from, &root).unwrap_err(),
        "init.luau must be Luau source, not bytecode"
    );
    // `init.luau` が無くても、テーマだけのパッケージはインストールできる（下で同じ ID の版に置き換える）。
    let theme_only = [
        ("plugin.toml", MANIFEST),
        ("themes/a.toml", "name = \"A\"\nmode = \"dark\""),
    ];
    std::fs::write(&from, zip(&theme_only)).unwrap();
    let installed = install(&from, &root).unwrap();
    let before = std::fs::read(&installed).unwrap();
    // 読めない文言を持つ版も、置き換える前に拒む。
    let bad_locale = [
        ("plugin.toml", MANIFEST),
        ("init.luau", CODE),
        ("locales/en.toml", "= x"),
    ];
    std::fs::write(&from, zip(&bad_locale)).unwrap();
    assert!(
        install(&from, &root)
            .unwrap_err()
            .starts_with("locales/en.toml: ")
    );
    assert_eq!(std::fs::read(&installed).unwrap(), before);
    // 読み込めないテーマを持つ版は、置き換える前に拒む。
    let bad_theme = [
        ("plugin.toml", MANIFEST),
        ("init.luau", CODE),
        ("themes/a.toml", ""),
    ];
    std::fs::write(&from, zip(&bad_theme)).unwrap();
    assert!(
        install(&from, &root)
            .unwrap_err()
            .contains("name is required")
    );
    assert_eq!(
        std::fs::read(&installed).unwrap(),
        before,
        "動いている版を置き換えない"
    );
    std::fs::write(
        &from,
        zip(&[("plugin.toml", MANIFEST), ("init.luau", CODE)]),
    )
    .unwrap();
    let to = install(&from, &root).unwrap();
    assert_eq!(to, root.join("com.example.pack.nyawplugin"));
    assert!(to.exists());
    std::fs::write(&from, zip(&[("init.luau", CODE)])).unwrap();
    assert_eq!(install(&from, &root).unwrap_err(), "plugin.toml is missing");
    // 別の名前で置いた同じ ID のパッケージは、その名前のまま置き換える。インストール先のものを開いても、切り詰めない。
    let renamed = root.join("old name.nyawplugin");
    std::fs::rename(&to, &renamed).unwrap();
    std::fs::write(
        &from,
        zip(&[("plugin.toml", MANIFEST), ("init.luau", CODE)]),
    )
    .unwrap();
    assert_eq!(install(&from, &root).unwrap(), renamed);
    assert_eq!(
        names(&read(&renamed).unwrap()),
        ["init.luau", "plugin.toml"]
    );
    assert_eq!(install(&renamed, &root).unwrap(), renamed);
    assert_eq!(
        names(&read(&renamed).unwrap()),
        ["init.luau", "plugin.toml"]
    );
    // ID の名前を別の ID のパッケージが使っていたら、上書きしない。
    let other = MANIFEST.replace("com.example.pack", "com.example.other");
    std::fs::write(
        &renamed,
        zip(&[("plugin.toml", &other), ("init.luau", CODE)]),
    )
    .unwrap();
    std::fs::rename(&renamed, &to).unwrap();
    assert!(
        install(&from, &root)
            .unwrap_err()
            .contains("another plugin uses the name")
    );
    assert_eq!(
        manifest(&read(&to).unwrap()).unwrap().id,
        "com.example.other"
    );
    // 同じ ID のディレクトリーがあれば、置き換えずに失敗にする。
    std::fs::remove_file(&to).unwrap();
    std::fs::create_dir_all(root.join("pack")).unwrap();
    std::fs::write(root.join("pack/plugin.toml"), MANIFEST).unwrap();
    assert!(
        install(&from, &root)
            .unwrap_err()
            .contains("remove it first")
    );
    let reserved = MANIFEST.replace("com.example.pack", "net.chanfoo.nyaw.fake");
    std::fs::write(
        &from,
        zip(&[("plugin.toml", &reserved), ("init.luau", CODE)]),
    )
    .unwrap();
    assert!(install(&from, &root).unwrap_err().contains("reserved"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 現行の検査を通らない宣言（空の名前など）を持つ古いバージョンも、同じ ID の更新として置き換える（宣言は ID のみを見て探す）。
#[test]
fn an_old_package_with_a_now_invalid_manifest_is_still_updated() {
    let dir = std::env::temp_dir().join(format!("nyaw-package-old-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let root = dir.join("plugins");
    std::fs::create_dir_all(&root).unwrap();
    let old = MANIFEST.replace("name = \"Pack\"", "name = \"\"");
    assert_ne!(old, MANIFEST, "the manifest has a name to empty");
    let renamed = root.join("old-name.nyawplugin");
    std::fs::write(&renamed, zip(&[("plugin.toml", &old), ("init.luau", CODE)])).unwrap();
    let from = dir.join("update.nyawplugin");
    std::fs::write(
        &from,
        zip(&[("plugin.toml", MANIFEST), ("init.luau", CODE)]),
    )
    .unwrap();
    assert_eq!(
        install(&from, &root).unwrap(),
        renamed,
        "同じ ID の古い版を置き換える"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
