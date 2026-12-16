//! 部品の時刻の取得元の検査。違反時にここで検出する。
// テストがソースファイルを読むため、ファイル操作の制限（clippy.toml）を外す。
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::{fs, path::Path};

/// design の部品と `requests` は、動きの時刻を `drive::now()` からのみ取得する（テストでは `drive::advance` で進める）。
#[test]
fn design_reads_the_clock_only_through_drive() {
    let design = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut found = Vec::new();
    for src in ["src", "../../../../packages/libpanther/requests/src"] {
        scan(&design.join(src), &mut found);
    }
    assert!(
        found.is_empty(),
        "Instant::now() ではなく design::drive::now() を使う: {found:?}"
    );

    fn scan(dir: &Path, found: &mut Vec<String>) {
        for e in fs::read_dir(dir).unwrap().flatten() {
            let path = e.path();
            if path.is_dir() {
                scan(&path, found);
            } else if path.extension().is_some_and(|x| x == "rs")
                && path.file_name() != Some("drive.rs".as_ref())
            {
                let s = fs::read_to_string(&path).unwrap();
                // テストモジュールより前（本体コード）のみを検査する。
                let body = s.split("#[cfg(test)]").next().unwrap();
                if body.contains("Instant::now()") {
                    found.push(path.display().to_string());
                }
            }
        }
    }
}
