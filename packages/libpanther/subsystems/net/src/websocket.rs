//! WebSocket（ws と wss）。つないだ先との読み書きは、つなぐたびに作るスレッドで行う。

use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, TrySendError, sync_channel};
use std::time::{Duration, Instant};

use tungstenite::protocol::WebSocketConfig;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket as Socket};

use crate::MAX_BODY;

/// 名前の解決からハンドシェイクの終わりまでの時間の上限。
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// 受け取りを待つ間隔（この間隔で、送る文と閉じる頼みを見る）。
const POLL: Duration = Duration::from_millis(50);
/// まだ送っていない文と、まだ渡していない知らせの数の上限（接続ごと）。1 つの文は [`MAX_BODY`] まであるので、数で
/// 量も抑える（受け取る側 8、送る側 16 で、接続ごとに 24 MiB まで）。送る側があふれたら閉じる。受け取る側は、
/// 渡し先が取りに来るまで、つないだ先からの読み取りを止める。
const RECEIVED: usize = 8;
const SENDING: usize = 16;

/// ハンドシェイクの状態（見張りと分け合う）: 途中、終わった、打ち切った。
const SHAKING: u8 = 0;
const SHAKEN: u8 = 1;
const CUT: u8 = 2;

/// 同時に行う名前の解決の数（プロセス全体）。解決は止められないので、待つのをやめた後も終わるまで数え、これを
/// 超えたら新しくつながない。
const MAX_LOOKUPS: usize = 8;
static LOOKUPS: AtomicUsize = AtomicUsize::new(0);

/// つないだ先からの知らせ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// つながった。
    Open,
    /// 文字のメッセージを受け取った（[`MAX_BODY`] まで）。
    Message(String),
    /// 閉じた（理由。こちらから閉じたか、相手が正しく閉じたなら空）。これより後の知らせは無い。
    Closed(String),
}

enum Outgoing {
    Text(String),
    Close,
}

/// つないでいる WebSocket。落とすと、送っていない文を捨てて、すぐに閉じる。
pub struct WebSocket {
    out: SyncSender<Outgoing>,
    /// 止める印（落としたとき、送る文があふれたとき）。送る文より先に見る。
    stop: Arc<AtomicBool>,
}

impl WebSocket {
    /// 文字のメッセージを送る（閉じた後は何もしない）。まだ送っていない文が多すぎれば、閉じる。
    pub fn send(&self, text: String) {
        if let Err(TrySendError::Full(_)) = self.out.try_send(Outgoing::Text(text)) {
            self.stop.store(true, Ordering::Relaxed);
        }
    }

    /// 閉じる（閉じ終えると [`Event::Closed`] を知らせる）。
    pub fn close(&self) {
        if self.out.try_send(Outgoing::Close).is_err() {
            self.stop.store(true, Ordering::Relaxed);
        }
    }
}

impl Drop for WebSocket {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// `url`（`ws://` か `wss://`）につなぐ。つなぐことも読み書きも別のスレッドで行い、知らせは返す受け口に入れる
/// （[`RECEIVED`] まで。取りに来るまで、つないだ先からの読み取りを止める）。最後に必ず [`Event::Closed`] を入れる。
pub fn connect(url: String) -> (WebSocket, Receiver<Event>) {
    let (out, outgoing) = sync_channel(SENDING);
    let (events, received) = sync_channel(RECEIVED);
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    std::thread::spawn(move || {
        let deliver = |event: Event| deliver(&events, &flag, event);
        let reason = run(&url, &outgoing, flag.clone(), &deliver)
            .err()
            .unwrap_or_default();
        // 閉じた知らせは、止めたあとでも、受け口があるかぎり入れる。
        let mut event = Event::Closed(reason);
        loop {
            match events.try_send(event) {
                Ok(()) | Err(TrySendError::Disconnected(_)) => break,
                Err(TrySendError::Full(e)) => {
                    event = e;
                    std::thread::sleep(POLL);
                }
            }
        }
    });
    (WebSocket { out, stop }, received)
}

/// 知らせを受け口に入れる。いっぱいなら、空くか止められるまで待つ。止められたら `false`。
fn deliver(events: &SyncSender<Event>, stop: &AtomicBool, mut event: Event) -> bool {
    loop {
        if stop.load(Ordering::Relaxed) {
            return false;
        }
        match events.try_send(event) {
            Ok(()) => return true,
            Err(TrySendError::Disconnected(_)) => return false,
            Err(TrySendError::Full(e)) => {
                event = e;
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

fn run(
    url: &str,
    outgoing: &Receiver<Outgoing>,
    stop: Arc<AtomicBool>,
    deliver: &impl Fn(Event) -> bool,
) -> Result<(), String> {
    let mut socket = open(url, stop.clone())?;
    let stop = &*stop;
    if !deliver(Event::Open) {
        return Ok(());
    }
    loop {
        // 止める印は、送る文より先に見る（止めたら、送っていない文は捨てる）。
        if stop.load(Ordering::Relaxed) {
            let _ = socket.close(None);
            let _ = socket.flush();
            return Ok(());
        }
        loop {
            match outgoing.try_recv() {
                Ok(Outgoing::Text(text)) => {
                    if text.len() > MAX_BODY {
                        return Err(format!("a message is larger than {MAX_BODY} bytes"));
                    }
                    socket
                        .send(Message::text(text))
                        .map_err(|e| e.to_string())?;
                }
                Ok(Outgoing::Close) | Err(TryRecvError::Disconnected) => {
                    socket.close(None).map_err(|e| e.to_string())?;
                    return finish(&mut socket);
                }
                Err(TryRecvError::Empty) => break,
            }
            if stop.load(Ordering::Relaxed) {
                break;
            }
        }
        match socket.read() {
            Ok(Message::Text(text)) => {
                if !deliver(Event::Message(text.to_string())) {
                    continue;
                }
            }
            // 相手が閉じた。こちらの閉じる返事を送り終えてから閉じる。正しく閉じたのでなければ、相手の理由を渡す
            // （obs-websocket は、認証に失敗すると 4009 と理由を送る）。
            Ok(Message::Close(frame)) => {
                let finished = finish(&mut socket);
                // 受け取った理由は、閉じる手順の後の失敗より先に渡す。
                return match frame {
                    Some(f)
                        if f.code != tungstenite::protocol::frame::coding::CloseCode::Normal =>
                    {
                        let code = u16::from(f.code);
                        Err(if f.reason.is_empty() {
                            format!("closed ({code})")
                        } else {
                            format!("{} ({code})", f.reason)
                        })
                    }
                    _ => finished,
                };
            }
            // ping には tungstenite が pong を返す。バイナリは扱わない。
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(tungstenite::Error::ConnectionClosed) => return Ok(()),
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// 閉じる手順を終える（閉じる返事を送り、相手が閉じるのを待つ。[`CONNECT_TIMEOUT`] まで）。
fn finish(socket: &mut Socket<MaybeTlsStream<TcpStream>>) -> Result<(), String> {
    let deadline = Instant::now() + CONNECT_TIMEOUT;
    while Instant::now() < deadline {
        match socket.read() {
            Ok(_) => {}
            Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
                return Ok(());
            }
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(())
}

/// 名前を解決し、TCP でつなぎ、ハンドシェイクする（全体で [`CONNECT_TIMEOUT`] まで）。つないだ後は、受け取りを
/// [`POLL`] ごとに待つ。
fn open(url: &str, stop: Arc<AtomicBool>) -> Result<Socket<MaybeTlsStream<TcpStream>>, String> {
    let deadline = Instant::now() + CONNECT_TIMEOUT;
    let left = || {
        deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| "timed out while connecting".to_string())
    };
    let uri: tungstenite::http::Uri = url
        .parse()
        .map_err(|e: tungstenite::http::uri::InvalidUri| e.to_string())?;
    let scheme = uri.scheme_str().unwrap_or_default().to_ascii_lowercase();
    let secure = match scheme.as_str() {
        "ws" => false,
        "wss" => true,
        _ => return Err(format!("not a websocket url: {url}")),
    };
    let host = uri.host().ok_or("the url has no host")?;
    if secure && host.starts_with('[') {
        return Err("wss to an IPv6 address is not supported (use a host name)".into());
    }
    let host = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_string();
    let port = uri.port_u16().unwrap_or(if secure { 443 } else { 80 });
    // 名前の解決は止められないので、別のスレッドで行い、残りの時間だけ待つ。
    // 解決が終わるまで同時の数に数える。
    if LOOKUPS.fetch_add(1, Ordering::Relaxed) >= MAX_LOOKUPS {
        LOOKUPS.fetch_sub(1, Ordering::Relaxed);
        return Err("too many host name lookups are in progress".into());
    }
    let (tx, rx) = sync_channel(1);
    let name = host.clone();
    std::thread::spawn(move || {
        let _ = tx.send((name.as_str(), port).to_socket_addrs().map(Vec::from_iter));
        LOOKUPS.fetch_sub(1, Ordering::Relaxed);
    });
    let addrs: Vec<SocketAddr> = rx
        .recv_timeout(left()?)
        .map_err(|_| "timed out while resolving the host".to_string())?
        .map_err(|e| e.to_string())?;
    let mut last = "cannot resolve the host".to_string();
    let mut stream = None;
    for addr in addrs {
        if stop.load(Ordering::Relaxed) {
            return Err("stopped".into());
        }
        match TcpStream::connect_timeout(&addr, left()?) {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(e) => last = e.to_string(),
        }
    }
    let stream = stream.ok_or(last)?;
    stream
        .set_read_timeout(Some(left()?))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(left()?))
        .map_err(|e| e.to_string())?;
    // ハンドシェイクは読み取りを何度も待つので、読み取りごとの時間の上限では全体を抑えられない。見張りのスレッドが、
    // 期限を過ぎるか止められたら、つないだ TCP を閉じてハンドシェイクを終わらせる。
    // ハンドシェイクの終わりと打ち切りは、共有の状態を 1 回だけ書き換えて決める（先に決めた側だけが効く。終わった後に
    // 見張りが閉じることはない）。
    let state = Arc::new(AtomicU8::new(SHAKING));
    let watch = stream.try_clone().map_err(|e| e.to_string())?;
    let (shared, stopped) = (state.clone(), stop.clone());
    std::thread::spawn(move || {
        while shared.load(Ordering::Acquire) == SHAKING {
            if Instant::now() >= deadline || stopped.load(Ordering::Relaxed) {
                let cut =
                    shared.compare_exchange(SHAKING, CUT, Ordering::AcqRel, Ordering::Acquire);
                if cut.is_ok() {
                    let _ = watch.shutdown(std::net::Shutdown::Both);
                }
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    });
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_BODY))
        .max_frame_size(Some(MAX_BODY));
    // ハンドシェイクには、種類を小文字にした URL を使う（つないだ先と、確かめた種類をそろえる）。
    let normalized = format!(
        "{scheme}{}",
        &url[url.find("://").ok_or("not a websocket url")?..]
    );
    let shaken = tungstenite::client_tls_with_config(normalized, stream, Some(config), None);
    let finished = state.compare_exchange(SHAKING, SHAKEN, Ordering::AcqRel, Ordering::Acquire);
    // 見張りが先に打ち切っていたら、ハンドシェイクが終わっていても使わない（閉じられている）。
    let shaken = match finished {
        Ok(_) => shaken,
        Err(_) => {
            return Err(if stop.load(Ordering::Relaxed) {
                "stopped".into()
            } else {
                "timed out while connecting".into()
            });
        }
    };
    let (socket, _) = shaken.map_err(|e| {
        if stop.load(Ordering::Relaxed) {
            "stopped".to_string()
        } else if Instant::now() >= deadline {
            "timed out while connecting".to_string()
        } else {
            e.to_string()
        }
    })?;
    let tcp = match socket.get_ref() {
        MaybeTlsStream::Plain(s) => s,
        MaybeTlsStream::Rustls(s) => s.get_ref(),
        _ => return Err("unsupported stream".into()),
    };
    tcp.set_read_timeout(Some(POLL))
        .map_err(|e| e.to_string())?;
    tcp.set_write_timeout(Some(CONNECT_TIMEOUT))
        .map_err(|e| e.to_string())?;
    Ok(socket)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// ループバックの WebSocket のサーバー: 受け取った文に `echo: ` を付けて返し、`bye` を受け取ったら閉じる。
    fn echo_server() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            loop {
                match socket.read() {
                    Ok(Message::Text(t)) if t.as_str() == "bye" => {
                        let _ = socket.close(None);
                        let _ = socket.flush();
                    }
                    Ok(Message::Text(t)) => {
                        socket.send(Message::text(format!("echo: {t}"))).unwrap()
                    }
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        });
        url
    }

    fn next(rx: &Receiver<Event>) -> Event {
        rx.recv_timeout(Duration::from_secs(15)).unwrap()
    }

    /// ハンドシェイクの返事をいつまでも終えない相手でも、全体の期限（10 秒）で打ち切る。
    #[test]
    fn a_stalled_handshake_times_out() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            use std::io::Write;
            let (mut stream, _) = listener.accept().unwrap();
            // 正しい返事の始まりを送り、ヘッダーを少しずつ送り続けて、終えない。
            let mut request = [0u8; 1024];
            let _ = std::io::Read::read(&mut stream, &mut request);
            let _ = stream.write_all(b"HTTP/1.1 101 Switching Protocols\r\nX-Slow: ");
            for _ in 0..40 {
                if stream.write_all(b"a").is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        });
        let begin = Instant::now();
        let (_socket, rx) = connect(url);
        let closed = rx.recv_timeout(Duration::from_secs(20)).unwrap();
        assert!(
            matches!(closed, Event::Closed(ref r) if !r.is_empty()),
            "{closed:?}"
        );
        assert!(
            begin.elapsed() < Duration::from_secs(12),
            "{:?}",
            begin.elapsed()
        );
    }

    /// 相手が正しく閉じたのでなければ、相手の理由を渡す（obs-websocket の認証の失敗など）。
    #[test]
    fn a_close_with_a_reason_is_reported() {
        use tungstenite::protocol::CloseFrame;
        use tungstenite::protocol::frame::coding::CloseCode;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            let frame = CloseFrame {
                code: CloseCode::from(4009),
                reason: "Authentication failed.".into(),
            };
            let _ = socket.close(Some(frame));
            while socket.read().is_ok() {}
        });
        let (_socket, rx) = connect(url);
        assert_eq!(next(&rx), Event::Open);
        assert_eq!(
            next(&rx),
            Event::Closed("Authentication failed. (4009)".into())
        );
    }

    #[test]
    fn sends_receives_and_closes() {
        // 種類の大文字と小文字は区別しない。
        let url = echo_server().replacen("ws://", "WS://", 1);
        let (socket, rx) = connect(url);
        assert_eq!(next(&rx), Event::Open);
        socket.send("hi".into());
        assert_eq!(next(&rx), Event::Message("echo: hi".into()));
        socket.send("bye".into());
        assert_eq!(next(&rx), Event::Closed(String::new()));
    }

    #[test]
    fn dropping_closes_and_failures_are_reported() {
        let (socket, rx) = connect(echo_server());
        assert_eq!(next(&rx), Event::Open);
        drop(socket);
        assert_eq!(next(&rx), Event::Closed(String::new()));
        // 誰も待っていないポートには、つなげない（理由を渡す）。
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let (_socket, rx) = connect(format!("ws://127.0.0.1:{port}"));
        let closed = next(&rx);
        assert!(
            matches!(closed, Event::Closed(ref r) if !r.is_empty()),
            "{closed:?}"
        );
        // wss の IPv6 のアドレスは、TLS のサーバー名にできないので断る。
        let (_socket, rx) = connect("wss://[::1]:9/".into());
        assert!(matches!(next(&rx), Event::Closed(ref r) if r.contains("IPv6")));
    }
}
