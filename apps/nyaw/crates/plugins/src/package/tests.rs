// テストはパッケージを一時ディレクトリに作る。
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use super::*;
use std::io::Write;
use zip::write::SimpleFileOptions;

/// `files`（zip の中のパスと中身）の zip を作る。
pub(crate) fn zip(files: &[(&str, &str)]) -> Vec<u8> {
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, contents) in files {
        out.start_file(*path, options).unwrap();
        out.write_all(contents.as_bytes()).unwrap();
    }
    out.finish().unwrap().into_inner()
}

const MANIFEST: &str = "id = \"com.example.pack\"\nname = \"Pack\"\nversion = \"1.0.0\"\napi = 1\n";

fn names(files: &[(String, Vec<u8>)]) -> Vec<&str> {
    files.iter().map(|(p, _)| p.as_str()).collect()
}

/// 一番上に置いても、フォルダー 1 つに包んでも読める。
#[test]
fn reads_a_package() {
    let files = unpack(&zip(&[("plugin.toml", MANIFEST), ("init.luau", "")])).unwrap();
    assert_eq!(names(&files), ["init.luau", "plugin.toml"]);
    let wrapped = zip(&[("pack/plugin.toml", MANIFEST), ("pack/locales/en.toml", "")]);
    assert_eq!(
        names(&unpack(&wrapped).unwrap()),
        ["locales/en.toml", "plugin.toml"]
    );
}

/// フォルダーの外を指すパスと、zip でないものは拒む。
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
    let to = install(&from, &root).unwrap();
    assert_eq!(to, root.join("com.example.pack.nyawplugin"));
    assert!(to.exists());
    std::fs::write(&from, zip(&[("init.luau", "")])).unwrap();
    assert_eq!(install(&from, &root).unwrap_err(), "plugin.toml is missing");
    let reserved = MANIFEST.replace("com.example.pack", "net.chanfoo.nyaw.fake");
    std::fs::write(&from, zip(&[("plugin.toml", &reserved)])).unwrap();
    assert!(install(&from, &root).unwrap_err().contains("reserved"));
    let _ = std::fs::remove_dir_all(&dir);
}
