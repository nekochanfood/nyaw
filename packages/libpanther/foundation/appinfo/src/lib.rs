//! アプリの識別情報。保存先の名前、ランタイムへの登録、更新の取得元などは、この値から作成する。
//!
//! 値を保持する側（[`os`] の `set_app` など）はプロセスに 1 つだけであり、アプリは起動の最初に一度だけ指定する。
//! このクレートは値の定義だけを持ち、依存を持たない。上位層のアプリ固有クレートが下位層の型のために
//! 上位層へ依存せずに済むよう、基盤層に置く。

/// アプリの識別情報。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppInfo {
    /// ランタイムの画面、エミュレーターの題名、通知の送信元などに表示する名前。制御文字は使えない。
    pub name: &'static str,
    /// 保存先のディレクトリ、実行ファイル名、アセット名の接頭辞、オーバーレイのキー、アクションセット名に使う識別子。
    /// 英小文字、数字、ハイフン、アンダースコアの 64 文字まで。アプリごとに異なる値にする。
    pub id: &'static str,
    /// ランタイムに登録する一意なキー（逆ドメイン形式。SteamVR のアプリキー）。
    pub key: &'static str,
    /// D-Bus で名乗る名前の接頭辞（逆ドメイン形式。`io.github.<所有者>.<アプリ>`）。GNOME Shell の拡張の名前もここから作る。
    /// 128 文字まで。アプリごとに異なる値にする。
    pub bus: &'static str,
    /// HTTP の User-Agent に使うバージョン。
    pub version: &'static str,
    /// 更新を取得する GitHub のリポジトリの URL（Cargo.toml の `repository` の形式）。`None` では、配布物の
    /// 更新情報がなければ更新を確認しない。
    pub repository: Option<&'static str>,
}

impl AppInfo {
    /// 指定しなかった場合の値。テストはこの値で動作する。
    pub const UNNAMED: Self = Self {
        name: "app",
        id: "app",
        key: "app.unnamed",
        bus: "app.Unnamed",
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

    /// アプリが読む環境変数 `name` の名前（識別子を大文字にした接頭辞を付ける。`app` の `CAPTURE` は `APP_CAPTURE`）。
    pub fn env_name(&self, name: &str) -> String {
        format!("{}_{name}", self.id.to_ascii_uppercase().replace('-', "_"))
    }

    /// 保存先やランタイム登録に使える形か（空でないことと、使える文字だけであること）。
    pub fn is_valid(&self) -> bool {
        let id = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_".contains(c);
        let key = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
        // D-Bus のインターフェース名の要素。
        let element = |e: &str| {
            e.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                && e.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        };
        !self.id.is_empty()
            && self.id.chars().all(id)
            && !self.key.is_empty()
            && self.key.chars().all(key)
            && self.bus.contains('.')
            && self.bus.split('.').all(element)
            // この値から作るファイル名と D-Bus の名前を、どちらも上限の 255 文字に収める。
            && self.id.len() <= 64
            && self.bus.len() <= 128
            && !self.name.is_empty()
            && !self.name.chars().any(char::is_control)
    }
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
        for bus in ["", "app", "a..b", ".a.b", "a.1b", "a.b-c", "a.b'"] {
            assert!(!AppInfo { bus, ..ok }.is_valid(), "{bus:?}");
        }
        for (id, bus, valid) in [(64, 128, true), (65, 128, false), (64, 129, false)] {
            let (id, bus) = ("a".repeat(id).leak(), "b".repeat(bus - 2).leak());
            let bus = format!("a.{bus}").leak();
            assert_eq!(AppInfo { id, bus, ..ok }.is_valid(), valid);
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

    #[test]
    fn environment_variables_are_prefixed_with_the_app() {
        let app = AppInfo {
            id: "my-app",
            ..AppInfo::UNNAMED
        };
        assert_eq!(app.env_name("CAPTURE"), "MY_APP_CAPTURE");
    }

    #[test]
    fn config_name_separates_debug_builds() {
        let expected = if cfg!(debug_assertions) {
            "app-dev"
        } else {
            "app"
        };
        assert_eq!(AppInfo::UNNAMED.config_name(), expected);
    }
}
