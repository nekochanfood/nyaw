//! アプリの識別情報。保存先の名前、ランタイムへの登録、更新の取得元などは、この値から作成する。
//! このクレート群を使うアプリは、起動の最初に [`set_app`] で一度だけ指定する。

use std::sync::OnceLock;

/// アプリの識別情報。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppInfo {
    /// ランタイムの画面、エミュレーターの題名、通知の送信元などに表示する名前。制御文字は使えない。
    pub name: &'static str,
    /// 保存先のディレクトリ、実行ファイル名、アセット名の接頭辞、オーバーレイのキー、アクションセット名に使う識別子。
    /// 英小文字、数字、ハイフン、アンダースコアに限る。
    pub id: &'static str,
    /// ランタイムに登録する一意なキー（逆ドメイン形式。SteamVR のアプリキー）。
    pub key: &'static str,
    /// HTTP の User-Agent に使うバージョン。
    pub version: &'static str,
    /// 更新を取得する GitHub のリポジトリの URL（Cargo.toml の `repository` の形式）。`None` では、配布物の
    /// 更新情報がなければ更新を確認しない。
    pub repository: Option<&'static str>,
}

impl AppInfo {
    /// [`set_app`] で指定していない場合の値。テストはこの値で動作する。
    pub const UNNAMED: Self = Self {
        name: "app",
        id: "app",
        key: "app.unnamed",
        version: "0.0.0",
        repository: None,
    };

    /// 設定の保存先のディレクトリ名。開発版（debug ビルド）は、開発版で変更した設定や登録用のファイルがインストールした
    /// リリース版のものと競合しないよう、`-dev` を付けて分離する。
    pub fn config_name(&self) -> String {
        if cfg!(debug_assertions) {
            format!("{}-dev", self.id)
        } else {
            self.id.to_owned()
        }
    }

    /// HTTP の User-Agent（`<識別子>/<バージョン>`）。
    pub fn user_agent(&self) -> String {
        format!("{}/{}", self.id, self.version)
    }

    fn is_valid(&self) -> bool {
        let id = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_".contains(c);
        let key = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
        !self.id.is_empty()
            && self.id.chars().all(id)
            && !self.key.is_empty()
            && self.key.chars().all(key)
            && !self.name.is_empty()
            && !self.name.chars().any(char::is_control)
    }
}

static APP: OnceLock<AppInfo> = OnceLock::new();

/// アプリの識別情報を指定する。ロガーや設定の読み込みを含め、このクレート群のほかの関数より先に呼び出す。
///
/// # Panics
///
/// 値が書式に合わない場合と、別の値を指定した後か [`app`] で参照した後に呼び出した場合。後者は、一部の処理が
/// 指定前の値を使用していることになるためである。
pub fn set_app(info: AppInfo) {
    assert!(info.is_valid(), "invalid app identity: {info:?}");
    let stored = *APP.get_or_init(|| info);
    assert_eq!(
        stored, info,
        "the app identity was already set, or was read before set_app"
    );
}

/// アプリの識別情報。指定していなければ [`AppInfo::UNNAMED`] とし、以降は変更できない。
pub fn app() -> AppInfo {
    *APP.get_or_init(|| AppInfo::UNNAMED)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_accepts_only_safe_characters() {
        let ok = AppInfo::UNNAMED;
        assert!(ok.is_valid());
        for id in ["", "My App", "a/b", "..", "App"] {
            assert!(!AppInfo { id, ..ok }.is_valid(), "{id:?}");
        }
        for key in ["", "a b", "a\"b"] {
            assert!(!AppInfo { key, ..ok }.is_valid(), "{key:?}");
        }
        assert!(!AppInfo { name: "a\nb", ..ok }.is_valid());
        assert!(
            AppInfo {
                name: "ねこ \"VR\"",
                ..ok
            }
            .is_valid()
        );
    }

    #[test]
    fn user_agent_names_the_app_and_version() {
        assert_eq!(AppInfo::UNNAMED.user_agent(), "app/0.0.0");
    }
}
