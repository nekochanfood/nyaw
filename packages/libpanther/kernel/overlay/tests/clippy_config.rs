//! clippy は最も近い `clippy.toml` だけを使う。複製がないと、`kernel` の OS の機能を許可する設定を引き継ぐ。

#[test]
fn os_restrictions_match_the_workspace_root() {
    assert_eq!(
        include_str!("../clippy.toml"),
        include_str!("../../../../../clippy.toml"),
        "ルートの clippy.toml を複製し直す"
    );
}
