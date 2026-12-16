//! 動きの責務の検査を、nyaw のクレートに対して行う。検査の本体は libpanther の `animation` と共有する。
// テストがソースファイルを読むため、ファイル操作の制限（clippy.toml）を外す。
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

#[path = "../../../packages/libpanther/foundation/animation/tests/motion_rules/mod.rs"]
mod motion_rules;

use std::path::{Path, PathBuf};

fn crates() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("crates")
}

#[test]
fn easing_math_lives_only_in_animation() {
    let found = motion_rules::handwritten_easing(&crates());
    assert!(
        found.is_empty(),
        "手書きのイージング（`powi(3)`）は animation::Motion::ease に集約する: {found:?}"
    );
}

#[test]
fn motion_goes_through_the_reduced_setting() {
    let found = motion_rules::bypassed_reduced_setting(&crates());
    assert!(
        found.is_empty(),
        "動きを止める設定を迂回している（animation::progress / design::drive::animated を使う）: {found:#?}"
    );
}

#[test]
fn nested_crates_are_searched() {
    let found = motion_rules::sources(&crates());
    assert!(
        found.iter().any(|p| p.ends_with("screens/wrist/src")),
        "{found:?}"
    );
}
