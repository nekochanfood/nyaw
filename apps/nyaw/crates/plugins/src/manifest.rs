//! プラグインの宣言（`plugin.toml`）の読み込みと検査。書式は AGENT.md の「プラグインの宣言」。
//! ビルドスクリプト（`build.rs`）も読み込むので、このクレートのほかのモジュールは使わない。

use std::fmt;

use serde::Deserialize;

/// nyaw が対応するプラグイン API のバージョン。
pub const API: u32 = 1;
/// 同梱プラグイン用に予約した ID の名前空間。ユーザーのプラグインには使わせない。
pub const RESERVED: &str = "net.chanfoo.nyaw";
/// 予約された名前空間のうち、同梱しないサンプルとテスト用プラグインが使うもの（`apps/nyaw/plugins/examples` と
/// テスト用プラグイン。同梱するのは再生中の画面のみ）。
pub const SAMPLES: &[&str] = &["net.chanfoo.nyaw.example.", "net.chanfoo.nyaw.test."];
/// つなぐ先の権限の頭（`connect:<オリジン>`。[`Manifest::connect`] から作る）。
pub const CONNECT: &str = "connect:";
/// OSCQuery のサーバーを LAN に開く権限と、見つけた OSC の受け口へ送る権限の頭（`oscquery:<サービス名>`）。どちらも
/// [`Manifest::oscquery`] から作る。
pub const OSCQUERY: &str = "oscquery";
pub const OSC_SEND: &str = "oscquery:";
/// 再生中のメディアの読み取りと操作の権限（`nyaw.media`）。
pub const MEDIA: &str = "media";
/// 両手の枠で囲んだ画面の画像を受け取る権限（`nyaw.frame`）。
pub const CAPTURE: &str = "capture";
/// 宣言できる権限（AGENT.md の「権限」）。
pub const PERMISSIONS: &[&str] = &[MEDIA, CAPTURE];
/// ID の長さの上限（バイト）。
const MAX_ID: usize = 128;
/// プラグイン名の長さ上限（バイト。一覧やテーマの選択肢に添えるたびに複製するため上限を設ける）。
const MAX_NAME: usize = 256;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// 逆ドメインの ID（`com.example.clock` など）。
    pub id: String,
    pub name: String,
    pub version: String,
    /// 対応する API のバージョン（[`API`]）。
    pub api: u32,
    /// 使う権限。宣言していない権限の API は呼べない。読み込むと、[`Self::connect`] の各ホストも `connect:<オリジン>`
    /// の権限として加える（許可と確認の画面は、ほかの権限と同じに扱う）。
    #[serde(default)]
    pub permissions: Vec<String>,
    /// つなぐ先（`https://api.example.com`、`ws://localhost:4455` など。オリジンだけを書く）。ここに書いた先にだけ
    /// つなげる。
    #[serde(default)]
    pub connect: Vec<String>,
    /// OSCQuery を使う（書くと、このプラグインの OSCQuery のサーバーを LAN に開く）。
    #[serde(default)]
    pub oscquery: Option<OscQuery>,
}

/// `[oscquery]`。
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OscQuery {
    /// 送信を許可する OSC 受信口の mDNS サービス名（`VRChat-Client-*` のように末尾にのみ `*` を書ける）。
    #[serde(default)]
    pub send: Vec<String>,
}

/// サービス名 `name` が、送信先の宣言 `pattern`（末尾の `*` は前方一致）に合うか。
pub fn service_matches(pattern: &str, name: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => name.starts_with(prefix),
        None => name == pattern,
    }
}

/// 送信先の宣言として正しいか（1〜63バイト、制御文字なし、`*` は末尾のみ）。
fn valid_service(pattern: &str) -> bool {
    let body = pattern.strip_suffix('*').unwrap_or(pattern);
    !pattern.is_empty()
        && pattern.len() <= 63
        && !body.contains('*')
        && !pattern.chars().any(char::is_control)
}

/// つなぐ先として書ける通信の種類。
const SCHEMES: &[&str] = &["http", "https", "ws", "wss"];
/// 1つのプラグインが書ける接続先の数。
const MAX_CONNECT: usize = 32;

/// 権限 `permissions` のつなぐ先（オリジン）のうち、`schemes`（`https://` など）のもの。
pub(crate) fn origins(permissions: &[String], schemes: &[&str]) -> Vec<String> {
    (permissions.iter())
        .filter_map(|p| p.strip_prefix(CONNECT))
        .filter(|o| schemes.iter().any(|s| o.starts_with(s)))
        .map(str::to_string)
        .collect()
}

/// URL または接続先のオリジン（`<種類>://<ホスト>:<ポート>`。ホストは小文字、ポート省略時は種類の既定値）。種類が
/// [`SCHEMES`] に無いか、ホストかポートが読めなければ `None`。`path_ok` が `false` なら、オリジンの後に `/` 以外が続くものも
/// `None`（接続先の宣言はオリジンのみを書く）。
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
    OscSend(String),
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
                "connect: {c:?} is not an origin like https://example.com or ws://localhost:4455 (at most {MAX_CONNECT})"
            ),
            Error::OscSend(p) => write!(
                f,
                "oscquery.send: {p:?} is not a service name of 1 to 63 bytes with * only at the end (at most {MAX_CONNECT})"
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
        let sample = SAMPLES.iter().any(|prefix| m.id.starts_with(prefix));
        let reserved = !sample && (m.id == RESERVED || m.id.starts_with(&format!("{RESERVED}.")));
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
        if let Some(osc) = &m.oscquery {
            if let Some(bad) = (osc.send.iter()).find(|p| !valid_service(p)) {
                return Err(Error::OscSend(bad.clone()));
            }
            if osc.send.len() > MAX_CONNECT {
                return Err(Error::OscSend(osc.send[MAX_CONNECT].clone()));
            }
            let mut permissions = vec![OSCQUERY.to_string()];
            for p in &osc.send {
                let p = format!("{OSC_SEND}{p}");
                if !permissions.contains(&p) {
                    permissions.push(p);
                }
            }
            m.permissions.extend(permissions);
        }
        Ok(m)
    }
}

/// 逆ドメインの ID か: ドットで区切った3つ以上の部分で、各部分は英小文字・数字・ハイフン（先頭と末尾を除く）。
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
                "connect = [\"https://API.example.com\", \"ws://localhost:4455/\", \"https://api.example.com:443\"]",
            ),
            false,
        )
        .unwrap();
        assert_eq!(
            m.connect,
            ["https://api.example.com:443", "ws://localhost:4455"]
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
            "osc://127.0.0.1:9000",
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
        // 例とテスト用のプラグインの名前空間は、同梱しなくても使える（その名前空間そのものは使えない）。
        for id in [
            "net.chanfoo.nyaw.example.counter",
            "net.chanfoo.nyaw.test.ui-text",
        ] {
            assert!(Manifest::parse(&manifest(id, ""), false).is_ok(), "{id}");
        }
        for id in ["net.chanfoo.nyaw.example", "net.chanfoo.nyaw.examples.x"] {
            assert_eq!(
                Manifest::parse(&manifest(id, ""), false),
                Err(Error::Reserved(id.into())),
                "{id}"
            );
        }
        let text = manifest("net.chanfoo.nyawx.clock", "");
        assert!(
            Manifest::parse(&text, false).is_ok(),
            "接頭辞が同じでも部分が違えば使える"
        );
    }

    /// `[oscquery]` はサーバーを開く権限と、送信先ごとの権限になる。送信先の名前は末尾の `*` だけを許す。
    #[test]
    fn oscquery_becomes_permissions() {
        let parse = |rest: &str| Manifest::parse(&manifest("a.b.c", rest), false);
        let m = parse("[oscquery]\nsend = [\"VRChat-Client-*\", \"VRChat-Client-*\"]").unwrap();
        assert_eq!(m.permissions, ["oscquery", "oscquery:VRChat-Client-*"]);
        assert_eq!(parse("[oscquery]").unwrap().permissions, ["oscquery"]);
        assert!(parse("").unwrap().permissions.is_empty());
        for bad in ["", "a*b", "*x*", &"a".repeat(64)] {
            let text = format!("[oscquery]\nsend = [\"{bad}\"]");
            assert_eq!(
                parse(&text).unwrap_err(),
                Error::OscSend(bad.to_string()),
                "{bad}"
            );
        }
        assert!(service_matches("VRChat-Client-*", "VRChat-Client-AB12"));
        assert!(!service_matches("VRChat-Client-*", "nyaw-x"));
        assert!(service_matches("exact", "exact") && !service_matches("exact", "exact2"));
    }
}
