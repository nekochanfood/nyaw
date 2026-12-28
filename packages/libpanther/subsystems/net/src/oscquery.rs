//! OSCQuery: プラグインごとのサーバー（OSC を受け取る UDP と、受け取るアドレスの一覧を返す HTTP。どちらも mDNS で
//! LAN に通知する）と、mDNS で見つけた OSC の受け口（`_osc._udp`）への送信。

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use serde_json::{Map, Value, json};

use crate::osc::{Arg, decode};

const OSC_TYPE: &str = "_osc._udp.local.";
const HTTP_TYPE: &str = "_oscjson._tcp.local.";
/// 受け取ったメッセージのうち、まだ渡していないものの数の上限（あふれた分は捨てる。UDP なので届かないこともある前提）。
/// 1つのメッセージは `8 KiB`、引数64個までなので、待つ量は `1 MiB` に収まる。
const RECEIVED: usize = 64;
/// 止めるフラグを見る間隔。
const POLL: Duration = Duration::from_millis(100);
/// HTTP の要求の大きさの上限と、読み書きの時間の上限。
const MAX_REQUEST: usize = 8 * 1024;
const HTTP_TIMEOUT: Duration = Duration::from_secs(2);
/// mDNS のサービス名の長さの上限（バイト）。
const MAX_NAME: usize = 63;

/// 受け取ったメッセージ（アドレスと引数）。
pub type Message = (String, Vec<Arg>);

/// mDNS（プロセスで1つ）と、見つけた OSC の受け口（サービス名 → アドレス）。
struct Mdns {
    daemon: ServiceDaemon,
    found: Arc<Mutex<HashMap<String, SocketAddr>>>,
}

/// プロセスで1つの mDNS。始められなければ、次に呼んだときに始め直す（一時的な失敗から戻れるように）。
fn mdns() -> Result<&'static Mdns, String> {
    static MDNS: OnceLock<Mdns> = OnceLock::new();
    static STARTING: Mutex<()> = Mutex::new(());
    if let Some(m) = MDNS.get() {
        return Ok(m);
    }
    let _starting = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(m) = MDNS.get() {
        return Ok(m);
    }
    let started = (|| {
        let daemon = ServiceDaemon::new().map_err(|e| e.to_string())?;
        let found = Arc::new(Mutex::new(HashMap::new()));
        let events = daemon.browse(OSC_TYPE).map_err(|e| e.to_string())?;
        let map = found.clone();
        std::thread::spawn(move || {
            while let Ok(event) = events.recv() {
                let mut map = map.lock().unwrap_or_else(|e| e.into_inner());
                match event {
                    ServiceEvent::ServiceResolved(s) => {
                        // IPv4 を先に使う（OSC の受け口は IPv4 だけで待つものが多いため）。
                        let ip = (s.get_addresses_v4().into_iter().next())
                            .map(std::net::IpAddr::V4)
                            .or_else(|| s.addresses.iter().next().map(|a| a.to_ip_addr()));
                        if let Some(ip) = ip {
                            map.insert(instance(&s.fullname), SocketAddr::new(ip, s.port));
                        }
                    }
                    ServiceEvent::ServiceRemoved(_, fullname) => {
                        map.remove(&instance(&fullname));
                    }
                    _ => {}
                }
            }
        });
        Ok::<_, String>(Mdns { daemon, found })
    })()?;
    Ok(MDNS.get_or_init(|| started))
}

/// `<名前>._osc._udp.local.` の、読める名前（名前の中の `.` は `\.` と書かれているので、区切りの `.` だけを外す）。
fn instance(fullname: &str) -> String {
    let name = fullname
        .strip_suffix(OSC_TYPE)
        .and_then(|n| n.strip_suffix('.'))
        .unwrap_or(fullname);
    mdns_sd::instance_name_unescaped(name)
}

/// テスト用に、待ち受けを 127.0.0.1 だけにし、mDNS で通知しない（LAN に開かず、実機へも届かない）。
static LOOPBACK_ONLY: AtomicBool = AtomicBool::new(false);

/// 以後に開くサーバーを、127.0.0.1 だけで待ち受け、mDNS で通知しないものにする。mDNS で探すことも、見つけた
/// 受け口へ送ることもしない（テスト用）。
#[doc(hidden)]
pub fn loopback_only() {
    LOOPBACK_ONLY.store(true, Ordering::Relaxed);
}

/// mDNS で見つけた OSC の受け口のサービス名（名前の順）。見つけ始めるのは、初めてこの関数か [`serve`] か [`send`] を
/// 呼んだときから。
pub fn services() -> Vec<String> {
    // テスト（loopback_only）では、LAN の mDNS を探さない。
    if LOOPBACK_ONLY.load(Ordering::Relaxed) {
        return Vec::new();
    }
    let Ok(mdns) = mdns() else {
        return Vec::new();
    };
    let mut names: Vec<String> = (mdns.found.lock().unwrap_or_else(|e| e.into_inner()))
        .keys()
        .cloned()
        .collect();
    names.sort();
    names
}

/// mDNS で見つけたサービス `service` へ、作った OSC のメッセージを送る。
pub fn send(service: &str, packets: &[Vec<u8>]) -> Result<(), String> {
    if LOOPBACK_ONLY.load(Ordering::Relaxed) {
        return Err("the OSC service is not found (loopback only)".into());
    }
    let mdns = mdns()?;
    let addr = (mdns.found.lock().unwrap_or_else(|e| e.into_inner()))
        .get(service)
        .copied()
        .ok_or_else(|| format!("the OSC service {service:?} is not found"))?;
    crate::osc::send(addr, packets)
}

/// 動いている OSCQuery のサーバー。落とすと、mDNS の知らせを取り下げて止まる。
pub struct Server {
    stop: Arc<AtomicBool>,
    fullnames: Vec<String>,
    name: String,
    osc_port: u16,
}

impl Server {
    /// サーバーが動いているかを返す関数（落とすと `false` になる。別のスレッドで、送る直前に確認するため）。
    pub fn alive(&self) -> impl Fn() -> bool + Send + 'static {
        let stop = self.stop.clone();
        move || !stop.load(Ordering::Relaxed)
    }

    /// mDNS で通知しているサービス名。
    pub fn name(&self) -> &str {
        &self.name
    }

    /// mDNS で LAN に、OSC の受け口と HTTP の両方を通知できたか（`false` なら、見つけてもらえないことがあり、ポートを
    /// 直接指定したときだけ届く）。
    pub fn announced(&self) -> bool {
        self.fullnames.len() == 2
    }

    /// OSC を受け取る UDP のポート。
    pub fn osc_port(&self) -> u16 {
        self.osc_port
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // 通知していなければ（loopback など）、mDNS に触れない。
        if !self.fullnames.is_empty()
            && let Ok(mdns) = mdns()
        {
            for fullname in &self.fullnames {
                let _ = mdns.daemon.unregister(fullname);
            }
        }
    }
}

/// OSCQuery のサーバーを開く。`addresses` は受け取るアドレス（HTTP の一覧に載せる）。サービス名は `name` に OSC の
/// ポートを付けたもの。受け取ったメッセージ（`addresses` にあるものだけ）は返す受け口に入れる（[`RECEIVED`] まで）。
/// mDNS が使えなければ、通知せずに開く（ポートを直接指定すれば届く）。
pub fn serve(name: &str, addresses: Vec<String>) -> Result<(Server, Receiver<Message>), String> {
    serve_on(name, addresses, !LOOPBACK_ONLY.load(Ordering::Relaxed))
}

/// [`serve`] の本体。`lan` が偽なら、127.0.0.1 だけで待ち受け、mDNS で知らせない。
fn serve_on(
    name: &str,
    addresses: Vec<String>,
    lan: bool,
) -> Result<(Server, Receiver<Message>), String> {
    let local = !lan;
    let any = if local { "127.0.0.1:0" } else { "0.0.0.0:0" };
    let udp = UdpSocket::bind(any).map_err(|e| e.to_string())?;
    let osc_port = udp.local_addr().map_err(|e| e.to_string())?.port();
    let http = TcpListener::bind(any).map_err(|e| e.to_string())?;
    let http_port = http.local_addr().map_err(|e| e.to_string())?.port();
    udp.set_read_timeout(Some(POLL))
        .map_err(|e| e.to_string())?;
    http.set_nonblocking(true).map_err(|e| e.to_string())?;
    let suffix = format!("-{osc_port}");
    let mut base: String = name.chars().filter(|c| !c.is_control()).collect();
    while base.len() + suffix.len() > MAX_NAME {
        base.pop();
    }
    let name = format!("{base}{suffix}");
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = sync_channel(RECEIVED);
    let tree = Arc::new(tree(&addresses));
    let flag = stop.clone();
    std::thread::spawn(move || receive(&udp, &addresses, &tx, &flag));
    let flag = stop.clone();
    let (info_name, info_tree) = (name.clone(), tree.clone());
    std::thread::spawn(move || answer(&http, &info_name, osc_port, &info_tree, &flag));
    let mut server = Server {
        stop,
        fullnames: Vec::new(),
        name,
        osc_port,
    };
    // mDNS で通知する。通知できなくても、ポートを直接指定すれば届くので、開いたままにする（通知した分は、落とす
    // ときに取り下げる）。
    // loopback のときは、mDNS を始めもしない。
    if !local && let Ok(mdns) = mdns() {
        let id: String = (os::app().id.chars())
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let host = format!("{id}-{osc_port}.local.");
        for (ty, port) in [(OSC_TYPE, osc_port), (HTTP_TYPE, http_port)] {
            let info = ServiceInfo::new(
                ty,
                &server.name,
                &host,
                "",
                port,
                None::<HashMap<String, String>>,
            );
            let Ok(info) = info else {
                continue;
            };
            let info = info.enable_addr_auto();
            let fullname = info.get_fullname().to_string();
            if mdns.daemon.register(info).is_ok() {
                server.fullnames.push(fullname);
            }
        }
    }
    Ok((server, rx))
}

/// OSC を受け取り、知っているアドレスのメッセージを `tx` に入れる（止めるか、受け口が無くなるまで）。
fn receive(udp: &UdpSocket, known: &[String], tx: &SyncSender<Message>, stop: &AtomicBool) {
    let mut buf = vec![0u8; 65536];
    while !stop.load(Ordering::Relaxed) {
        let Ok(n) = udp.recv(&mut buf) else {
            continue;
        };
        for message in decode(&buf[..n]) {
            if !known.contains(&message.0) {
                continue;
            }
            match tx.try_send(message) {
                Ok(()) | Err(TrySendError::Full(_)) => {}
                Err(TrySendError::Disconnected(_)) => return,
            }
        }
    }
}

/// OSCQuery の HTTP に答える（止めるまで）。1つずつ、短い時間の上限で答える。
fn answer(http: &TcpListener, name: &str, osc_port: u16, tree: &Value, stop: &AtomicBool) {
    while !stop.load(Ordering::Relaxed) {
        match http.accept() {
            Ok((stream, _)) => {
                let _ = respond(stream, name, osc_port, tree, stop);
            }
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

/// 1つの接続に答える。読み書きの全体を [`HTTP_TIMEOUT`] までにし、停止要求も読むたびに見る。
fn respond(
    mut stream: TcpStream,
    name: &str,
    osc_port: u16,
    tree: &Value,
    stop: &AtomicBool,
) -> std::io::Result<()> {
    let deadline = std::time::Instant::now() + HTTP_TIMEOUT;
    let left = || {
        deadline
            .checked_duration_since(std::time::Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::TimedOut))
    };
    stream.set_nonblocking(false)?;
    let mut request = Vec::new();
    let mut buf = [0u8; 1024];
    while !request.windows(4).any(|w| w == b"\r\n\r\n") {
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        stream.set_read_timeout(Some(left()?.min(POLL)))?;
        let n = match stream.read(&mut buf) {
            Ok(n) => n,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            Err(e) => return Err(e),
        };
        if n == 0 || request.len() + n > MAX_REQUEST {
            break;
        }
        request.extend_from_slice(&buf[..n]);
    }
    let line = String::from_utf8_lossy(&request);
    let target = line.split_whitespace().nth(1).unwrap_or("/").to_string();
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let body = if query == "HOST_INFO" {
        // 答える IP は、要求が届いた IP にする（LAN のどこから聞かれても、届く IP を返す）。
        let ip = stream
            .local_addr()
            .map(|a| a.ip().to_string())
            .unwrap_or_default();
        Some(json!({
            "NAME": name,
            "EXTENSIONS": { "ACCESS": true, "VALUE": false, "RANGE": false, "DESCRIPTION": false },
            "OSC_IP": ip,
            "OSC_PORT": osc_port,
            "OSC_TRANSPORT": "UDP",
        }))
    } else {
        node(tree, path).cloned()
    };
    stream.set_write_timeout(Some(left()?))?;
    let (status, body) = match body {
        Some(v) => ("200 OK", v.to_string()),
        None => ("404 Not Found", String::new()),
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    stream.flush()
}

/// 受け取るアドレスの木（OSCQuery の JSON。葉は書くだけの `ACCESS` 2）。
fn tree(addresses: &[String]) -> Value {
    let mut root = json!({ "FULL_PATH": "/", "ACCESS": 0, "CONTENTS": {} });
    for address in addresses {
        let mut node = &mut root;
        let mut path = String::new();
        for part in address.split('/').filter(|p| !p.is_empty()) {
            path.push('/');
            path.push_str(part);
            let contents = node
                .as_object_mut()
                .expect("a node is an object")
                .entry("CONTENTS")
                .or_insert_with(|| Value::Object(Map::new()));
            node = contents
                .as_object_mut()
                .expect("CONTENTS is an object")
                .entry(part)
                .or_insert_with(|| json!({ "FULL_PATH": path, "ACCESS": 0 }));
        }
        node["ACCESS"] = json!(2);
    }
    root
}

/// 木の中の `path` の節（無ければ `None`）。
fn node<'a>(tree: &'a Value, path: &str) -> Option<&'a Value> {
    let mut node = tree;
    for part in path.split('/').filter(|p| !p.is_empty()) {
        node = node.get("CONTENTS")?.get(part)?;
    }
    Some(node)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get(port: u16, target: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(s, "GET {target} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    }

    #[test]
    fn tree_lists_addresses() {
        let t = tree(&["/avatar/parameters/a".into(), "/avatar/change".into()]);
        assert_eq!(node(&t, "/avatar/parameters/a").unwrap()["ACCESS"], 2);
        assert_eq!(node(&t, "/avatar").unwrap()["FULL_PATH"], "/avatar");
        assert!(node(&t, "/nothing").is_none());
    }

    /// サーバーを開き、HTTP で一覧と HOST_INFO を返し、知っているアドレスの OSC だけを受け取る。mDNS は LAN の
    /// 様子で変わるので、ここでは確認しない。
    #[test]
    fn serves_http_and_receives_osc() {
        let (server, rx) = serve_on("libpanther-test", vec!["/a/b".into()], false).unwrap();
        let osc_port = server.osc_port();
        assert!(server.name().ends_with(&format!("-{osc_port}")));
        let packet = crate::osc::encode("/a/b", &[Arg::Int(7)]).unwrap();
        let other = crate::osc::encode("/x", &[]).unwrap();
        let addr: SocketAddr = format!("127.0.0.1:{osc_port}").parse().unwrap();
        crate::osc::send(addr, &[other, packet]).unwrap();
        let got = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(got, ("/a/b".to_string(), vec![Arg::Int(7)]));
        assert!(rx.try_recv().is_err());
        drop(server);
    }

    #[test]
    fn http_answers() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let t = tree(&["/a/b".into()]);
        std::thread::spawn(move || {
            for _ in 0..3 {
                let (s, _) = listener.accept().unwrap();
                respond(s, "svc", 9001, &t, &AtomicBool::new(false)).unwrap();
            }
        });
        let info = get(port, "/?HOST_INFO");
        assert!(info.starts_with("HTTP/1.1 200"), "{info}");
        assert!(
            info.contains("\"OSC_PORT\":9001") && info.contains("\"OSC_IP\":\"127.0.0.1\""),
            "{info}"
        );
        assert!(get(port, "/a/b").contains("\"FULL_PATH\":\"/a/b\""));
        assert!(get(port, "/zzz").starts_with("HTTP/1.1 404"));
    }

    /// 要求が分かれて遅れて届いても、揃うまで待って答える。停止していれば、答えずに切る。
    #[test]
    fn slow_requests_are_answered_unless_stopped() {
        let ask = |stopped: bool| {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let server = std::thread::spawn(move || {
                let (s, _) = listener.accept().unwrap();
                let t = tree(&["/a/b".into()]);
                respond(s, "svc", 9001, &t, &AtomicBool::new(stopped)).unwrap();
            });
            let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
            let mut out = String::new();
            if !stopped {
                s.write_all(b"GET /a/b HT").unwrap();
                std::thread::sleep(POLL * 2);
                s.write_all(b"TP/1.1\r\n\r\n").unwrap();
            }
            s.read_to_string(&mut out).unwrap();
            server.join().unwrap();
            out
        };
        assert!(ask(false).contains("\"FULL_PATH\":\"/a/b\""));
        assert_eq!(ask(true), "");
    }

    /// 見つけたサービスの名前から種類を除き、mDNS のエスケープを戻す。
    #[test]
    fn instance_names_lose_the_type_and_the_escapes() {
        assert_eq!(
            instance(&format!("VRChat-Client.{OSC_TYPE}")),
            "VRChat-Client"
        );
        assert_eq!(instance(&format!(r"My\.App.{OSC_TYPE}")), "My.App");
        assert_eq!(instance("other"), "other");
    }

    /// 実際の mDNS で、開いたサーバーを見つけ、見つけた名前へ送れる（ネットワークの様子に左右されるので、手で走らせる）。
    #[test]
    #[ignore = "uses the real network (mDNS)"]
    fn mdns_finds_and_sends_to_own_server() {
        let (server, rx) = serve("test-mdns-test", vec!["/ping".into()]).unwrap();
        let name = server.name().to_string();
        let start = std::time::Instant::now();
        while !services().contains(&name) {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "{:?}",
                services()
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        let packet = crate::osc::encode("/ping", &[Arg::Str("hi".into())]).unwrap();
        send(&name, &[packet]).unwrap();
        let got = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(got, ("/ping".to_string(), vec![Arg::Str("hi".into())]));
        drop(server);
        let start = std::time::Instant::now();
        while services().contains(&name) {
            assert!(start.elapsed() < Duration::from_secs(10), "still listed");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}
