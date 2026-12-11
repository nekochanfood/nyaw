//! プラグインの宣言（`plugin.toml`）の読み込みと検査。書式は AGENT.md の「プラグインの宣言」。

use std::fmt;

use serde::Deserialize;

/// nyaw が対応するプラグインの API の版。
pub const API: u32 = 1;
/// 同梱プラグインのために予約した ID の名前空間。利用者のプラグインには使わせない。
pub const RESERVED: &str = "net.chanfoo.nyaw";
/// 宣言できる権限（AGENT.md の「権限」）。
pub const PERMISSIONS: &[&str] = &[crate::media::PERMISSION];
/// ID の長さの上限（バイト）。
const MAX_ID: usize = 128;
/// プラグインの名前の長さ（バイト。一覧や、テーマの選択肢に添えるたびに複製するので、上限を設ける）。
const MAX_NAME: usize = 256;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// 逆ドメインの ID（`com.example.clock` など）。
    pub id: String,
    pub name: String,
    pub version: String,
    /// 対応する API の版（[`API`]）。
    pub api: u32,
    /// 使う権限。宣言していない権限の API は呼べない。
    #[serde(default)]
    pub permissions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    Parse(String),
    Id(String),
    Reserved(String),
    Api(u32),
    Permission(String),
    Name,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Parse(e) => write!(f, "plugin.toml: {e}"),
            Error::Id(id) => write!(f, "invalid plugin id: {id:?}"),
            Error::Reserved(id) => write!(f, "plugin id {id:?} is reserved for bundled plugins"),
            Error::Api(v) => write!(f, "plugin api {v} is not supported (nyaw supports {API})"),
            Error::Permission(p) => write!(f, "unknown permission: {p:?}"),
            Error::Name => write!(f, "plugin name must be 1 to {MAX_NAME} bytes"),
        }
    }
}

impl Manifest {
    /// `plugin.toml` を読み、検査する。`bundled` は nyaw に同梱するプラグインか（予約した名前空間を使える）。
    pub fn parse(text: &str, bundled: bool) -> Result<Self, Error> {
        let m: Manifest = toml::from_str(text).map_err(|e| Error::Parse(e.message().into()))?;
        if !valid_id(&m.id) {
            return Err(Error::Id(m.id));
        }
        let reserved = m.id == RESERVED || m.id.starts_with(&format!("{RESERVED}."));
        if reserved && !bundled {
            return Err(Error::Reserved(m.id));
        }
        if m.name.is_empty() || m.name.len() > MAX_NAME {
            return Err(Error::Name);
        }
        if m.api != API {
            return Err(Error::Api(m.api));
        }
        if let Some(p) = (m.permissions.iter()).find(|p| !PERMISSIONS.contains(&p.as_str())) {
            return Err(Error::Permission(p.clone()));
        }
        Ok(m)
    }
}

/// 逆ドメインの ID か: ドットで区切った 3 つ以上の部分で、各部分は英小文字・数字・ハイフン（先頭と末尾を除く）。
pub fn valid_id(id: &str) -> bool {
    let part = |s: &str| {
        !s.is_empty()
            && !s.starts_with('-')
            && !s.ends_with('-')
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    id.len() <= MAX_ID && id.split('.').count() >= 3 && id.split('.').all(part)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(id: &str, rest: &str) -> String {
        format!("id = \"{id}\"\nname = \"Clock\"\nversion = \"1.0.0\"\napi = 1\n{rest}")
    }

    #[test]
    fn ids_are_reverse_domains() {
        for id in [
            "com.example.clock",
            "io.github.user.my-plugin",
            "com.1password.x",
        ] {
            assert!(valid_id(id), "{id}");
        }
        for id in [
            "example.clock",
            "Com.example.clock",
            "com..clock",
            "com.example.-clock",
            "com.example.clock-",
            "com.example.clock_x",
            "com.example.時計",
        ] {
            assert!(!valid_id(id), "{id}");
        }
        assert!(!valid_id(&format!("com.example.{}", "a".repeat(MAX_ID))));
    }

    #[test]
    fn reads_and_checks_the_manifest() {
        let m = Manifest::parse(&manifest("com.example.clock", ""), false).unwrap();
        assert_eq!((m.id.as_str(), m.api), ("com.example.clock", 1));
        let err = |text: &str| Manifest::parse(text, false).unwrap_err();
        assert_eq!(err(&manifest("clock", "")), Error::Id("clock".into()));
        assert!(matches!(err("id = 1"), Error::Parse(_)));
        assert!(matches!(
            err(&manifest("a.b.c", "extra = 1")),
            Error::Parse(_)
        ));
        let api = manifest("a.b.c", "").replace("api = 1", "api = 2");
        assert_eq!(err(&api), Error::Api(2));
        let long = manifest("a.b.c", "").replace("Clock", &"x".repeat(MAX_NAME + 1));
        assert_eq!(err(&long), Error::Name);
        assert_eq!(
            err(&manifest("a.b.c", "").replace("Clock", "")),
            Error::Name
        );
        let permission = manifest("a.b.c", "permissions = [\"net\"]");
        assert_eq!(err(&permission), Error::Permission("net".into()));
    }

    /// 予約した名前空間は同梱プラグインだけが使える。
    #[test]
    fn the_reserved_namespace_is_for_bundled_plugins() {
        for id in ["net.chanfoo.nyaw", "net.chanfoo.nyaw.now-playing"] {
            let text = manifest(id, "");
            assert_eq!(
                Manifest::parse(&text, false),
                Err(Error::Reserved(id.into()))
            );
            assert!(Manifest::parse(&text, true).is_ok());
        }
        let text = manifest("net.chanfoo.nyawx.clock", "");
        assert!(
            Manifest::parse(&text, false).is_ok(),
            "接頭辞が同じでも部分が違えば使える"
        );
    }
}
