// 最適化レベルをテストに渡す（src/render.rs の built_with_optimization）。
fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let level = std::env::var("OPT_LEVEL").unwrap_or_default();
    println!("cargo::rustc-env=PANTHER_OPT_LEVEL={level}");
}
