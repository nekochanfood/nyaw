//! 動きの責務の境界テスト。違反時にここで検出する。
//! - `animation` は GPUI にも design にも依存しない（下位層の overlay からも利用可能にするため）。
//! - イージング式は `animation` にのみ記述する。各部品は `Motion::ease` / `Transition` / `Animation` を使用する。
// テストがソースファイルを読むため、ファイル操作の制限（clippy.toml）を外す。
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

mod motion_rules;

use std::{fs, path::Path};

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

#[test]
fn animation_depends_on_neither_gpui_nor_design() {
    let manifest = fs::read_to_string(Path::new(ROOT).join("Cargo.toml")).unwrap();
    let manifest: String = manifest
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .collect();
    for banned in ["gpui", "design"] {
        assert!(
            !manifest.contains(banned),
            "animation は {banned} に依存してはならない"
        );
    }
}

#[test]
fn easing_math_lives_only_in_animation() {
    let found = motion_rules::handwritten_easing(&workspace());
    assert!(
        found.is_empty(),
        "手書きのイージング（`powi(3)`）は animation::Motion::ease に集約する: {found:?}"
    );
}

#[test]
fn motion_goes_through_the_reduced_setting() {
    let found = motion_rules::bypassed_reduced_setting(&workspace());
    assert!(
        found.is_empty(),
        "動きを止める設定を迂回している（animation::progress などを使う）: {found:#?}"
    );
}

#[test]
fn nested_crates_are_searched() {
    let found = motion_rules::sources(&workspace());
    assert!(found.iter().any(|p| p.ends_with("vr/src")), "{found:?}");
}

fn workspace() -> std::path::PathBuf {
    Path::new(ROOT).join("../..")
}
