//! プラグインの宣言（`plugin.toml`）の読み込みと検査。書式は AGENT.md の「プラグインの宣言」。

use std::fmt;

use serde::Deserialize;

/// nyaw が対応するプラグインの API の版。
pub const API: u32 = 1;
/// 同梱プラグインのために予約した ID の名前空間。利用者のプラグインには使わせない。
pub const RESERVED: &str = "net.chanfoo.nyaw";
/// つなぐ先の権限の頭（`connect:<オリジン>`。[`Manifest::connect`] から作る）。
pub const CONNECT: &str = "connect:";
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
    /// 使う権限。宣言していない権限の API は呼べない。読み込むと、[`Self::connect`] の各ホストも `connect:<オリジン>`
    /// の権限として加える（許可と確認の画面は、ほかの権限と同じに扱う）。
    #[serde(default)]
    pub permissions: Vec<String>,
    /// つなぐ先（`https://api.example.com`、`ws://localhost:4455`、`osc://127.0.0.1:9000` など。オリジンだけを
    /// 書く）。ここに書いた先にだけつなげる。
    #[serde(default)]
    pub connect: Vec<String>,
}

/// つなぐ先として書ける通信の種類。
const SCHEMES: &[&str] = &["http", "https", "ws", "wss", "osc"];
/// 1 つのプラグインが書けるつなぐ先の数。
const MAX_CONNECT: usize = 32;

/// URL かつなぐ先の、オリジン（`<種類>://<ホスト>:<ポート>`。ホストは小文字、ポートは省けば種類の既定）。種類が
/// [`SCHEMES`] に無いか、ホストかポートが読めなければ `None`。`path_ok` が偽なら、オリジンの後に `/` 以外が続くものも
/// `None`（つなぐ先の宣言はオリジンだけを書く）。
pub fn origin(url: &str, path_ok: bool) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if !SCHEMES.contains(&scheme.as_str()) {
        return None;
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    if !path_ok && !(tail.is_empty() || tail == "/") {
        return None;
    }
    if authority.contains('@') {
        return None;
    }
    // IPv6 は `[...]` の中にも `:` があるので、`]` までをホストとし、その後の `:` だけをポートとして読む。
    let (host, port) = match authority.strip_prefix('[') {
        Some(rest) => {
            let (inner, after) = rest.split_once(']')?;
            let port = match after {
                "" => None,
                p => Some(p.strip_prefix(':')?),
            };
            (format!("[{inner}]"), port)
        }
        None => match authority.rsplit_once(':') {
            Some((host, port)) => (host.to_string(), Some(port)),
            None => (authority.to_string(), None),
        },
    };
    let port = match port {
        Some(p) => Some(p.parse::<u16>().ok().filter(|&p| p != 0)?),
        None => None,
    };
    let host = host.to_ascii_lowercase();
    let valid = !host.is_empty()
        && host.len() <= 253
        && (host.bytes()).all(|b| b.is_ascii_alphanumeric() || b"-.[]:".contains(&b));
    if !valid {
        return None;
    }
    let port = port.or(match scheme.as_str() {
        "http" | "ws" => Some(80),
        "https" | "wss" => Some(443),
        _ => None,
    })?;
    Some(format!("{scheme}://{host}:{port}"))
}

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    Parse(String),
    Id(String),
    Reserved(String),
    Api(u32),
    Permission(String),
    Connect(String),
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
            Error::Connect(c) => write!(
                f,
                "connect: {c:?} is not an origin like https://example.com or osc://127.0.0.1:9000 (at most {MAX_CONNECT})"
            ),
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
        let mut m = m;
        if m.connect.len() > MAX_CONNECT {
            return Err(Error::Connect(m.connect[MAX_CONNECT].clone()));
        }
        let mut origins = Vec::new();
        for c in &m.connect {
            let o = origin(c, false).ok_or_else(|| Error::Connect(c.clone()))?;
            if !origins.contains(&o) {
                origins.push(o);
            }
        }
        m.permissions
            .extend(origins.iter().map(|o| format!("{CONNECT}{o}")));
        m.connect = origins;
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

    /// つなぐ先はオリジンに直し（小文字、既定のポート）、`connect:<オリジン>` の権限として加える。
    #[test]
    fn connect_targets_become_permissions() {
        let m = Manifest::parse(
            &manifest(
                "a.b.c",
                "connect = [\"https://API.example.com\", \"ws://localhost:4455\", \"osc://127.0.0.1:9000/\", \"https://api.example.com:443\"]",
            ),
            false,
        )
        .unwrap();
        assert_eq!(
            m.connect,
            [
                "https://api.example.com:443",
                "ws://localhost:4455",
                "osc://127.0.0.1:9000"
            ]
        );
        assert!(
            m.permissions
                .contains(&"connect:ws://localhost:4455".to_string())
        );
        let err = |c: &str| {
            Manifest::parse(&manifest("a.b.c", &format!("connect = [\"{c}\"]")), false).unwrap_err()
        };
        for bad in [
            "ftp://example.com",
            "https://example.com/path",
            "osc://127.0.0.1",
            "https://user@example.com",
            "https://",
            "https://example.com:0",
            "example.com",
        ] {
            assert_eq!(err(bad), Error::Connect(bad.into()), "{bad}");
        }
        assert_eq!(
            origin("https://example.com/a?b", true).as_deref(),
            Some("https://example.com:443")
        );
        assert_eq!(
            origin("http://[::1]:8080/", true).as_deref(),
            Some("http://[::1]:8080")
        );
        // IPv6 でもポートを省けば既定のポート。
        assert_eq!(
            origin("http://[::1]", false).as_deref(),
            Some("http://[::1]:80")
        );
        assert_eq!(
            origin("http://[::1]/a", true),
            origin("http://[::1]:80", false)
        );
        assert_eq!(origin("http://[::1]x", false), None);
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
