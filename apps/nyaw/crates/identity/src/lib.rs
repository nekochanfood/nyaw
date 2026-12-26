//! nyaw の識別情報。起動の最初に `os::set_app` へ渡す。
//!
//! 値を変えると、ユーザーの設定の保存先、SteamVR のアプリの登録とバインド、更新の対象が引き継がれない。

use appinfo::AppInfo;

/// nyaw の識別情報。
pub const NYAW: AppInfo = AppInfo {
    name: "nyaw",
    id: "nyaw",
    key: "nekochanfood.nyaw",
    bus: "io.github.nekochanfood.Nyaw",
    version: env!("CARGO_PKG_VERSION"),
    repository: Some(env!("CARGO_PKG_REPOSITORY")),
};

#[cfg(test)]
mod tests {
    use super::*;

    /// 公開済みの版が使用している値。リリースのアセット名（`installer/`）とリリースノートの注釈もこの識別子を使う。
    #[test]
    fn the_identity_matches_released_builds() {
        assert_eq!((NYAW.name, NYAW.id), ("nyaw", "nyaw"));
        assert_eq!(NYAW.key, "nekochanfood.nyaw");
        assert_eq!(NYAW.bus, "io.github.nekochanfood.Nyaw");
        assert_eq!(NYAW.env_name("CAPTURE"), "NYAW_CAPTURE");
        assert_eq!(
            NYAW.repository,
            Some("https://github.com/nekochanfood/nyaw")
        );
        // 書式の確認（合わなければパニックする）。
        assert!(NYAW.is_valid(), "{NYAW:?}");
    }
}
