//! WebSocket（ws と wss）。つないだ先との読み書きは、つなぐたびに作るスレッドで行う。

use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::Duration;

use tungstenite::protocol::WebSocketConfig;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket as Socket};

use crate::MAX_BODY;

/// つなぐまで（TCP とハンドシェイク）の時間の上限。
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// 受け取りを待つ間隔（この間隔で、送る文と閉じる頼みを見る）。
const POLL: Duration = Duration::from_millis(50);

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

/// つないでいる WebSocket。落とすと閉じる。
pub struct WebSocket {
    out: Sender<Outgoing>,
}

impl WebSocket {
    /// 文字のメッセージを送る（閉じた後は何もしない）。
    pub fn send(&self, text: String) {
        let _ = self.out.send(Outgoing::Text(text));
    }

    /// 閉じる（閉じ終えると [`Event::Closed`] を知らせる）。
    pub fn close(&self) {
        let _ = self.out.send(Outgoing::Close);
    }
}

/// `url`（`ws://` か `wss://`）につなぐ。つなぐことも読み書きも別のスレッドで行い、知らせは `on_event` に渡す
/// （そのスレッドから呼ぶ）。最後に必ず [`Event::Closed`] を渡す。
pub fn connect(url: String, mut on_event: impl FnMut(Event) + Send + 'static) -> WebSocket {
    let (out, outgoing) = channel();
    std::thread::spawn(move || {
        let reason = run(&url, &outgoing, &mut on_event)
            .err()
            .unwrap_or_default();
        on_event(Event::Closed(reason));
    });
    WebSocket { out }
}

fn run(
    url: &str,
    outgoing: &Receiver<Outgoing>,
    on_event: &mut impl FnMut(Event),
) -> Result<(), String> {
    let mut socket = open(url)?;
    on_event(Event::Open);
    loop {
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
                // 閉じる頼みか、[`WebSocket`] を落とした。
                Ok(Outgoing::Close) | Err(TryRecvError::Disconnected) => {
                    let _ = socket.close(None);
                    let _ = socket.flush();
                    return Ok(());
                }
                Err(TryRecvError::Empty) => break,
            }
        }
        match socket.read() {
            Ok(Message::Text(text)) => on_event(Event::Message(text.to_string())),
            Ok(Message::Close(_)) => return Ok(()),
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

/// TCP でつなぎ、ハンドシェイクする（[`CONNECT_TIMEOUT`] まで）。つないだ後は、受け取りを [`POLL`] ごとに待つ。
fn open(url: &str) -> Result<Socket<MaybeTlsStream<TcpStream>>, String> {
    let uri: tungstenite::http::Uri = url
        .parse()
        .map_err(|e: tungstenite::http::uri::InvalidUri| e.to_string())?;
    let host = uri
        .host()
        .ok_or("the url has no host")?
        .trim_start_matches('[')
        .trim_end_matches(']');
    let secure = uri.scheme_str() == Some("wss");
    let port = uri.port_u16().unwrap_or(if secure { 443 } else { 80 });
    let addr = (host, port)
        .to_socket_addrs()
        .map_err(|e| e.to_string())?
        .next()
        .ok_or("cannot resolve the host")?;
    let stream = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(CONNECT_TIMEOUT))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(CONNECT_TIMEOUT))
        .map_err(|e| e.to_string())?;
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_BODY))
        .max_frame_size(Some(MAX_BODY));
    let (socket, _) = tungstenite::client_tls_with_config(url, stream, Some(config), None)
        .map_err(|e| e.to_string())?;
    let tcp = match socket.get_ref() {
        MaybeTlsStream::Plain(s) => s,
        MaybeTlsStream::Rustls(s) => s.get_ref(),
        _ => return Err("unsupported stream".into()),
    };
    tcp.set_read_timeout(Some(POLL))
        .map_err(|e| e.to_string())?;
    Ok(socket)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::mpsc::RecvTimeoutError;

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

    #[test]
    fn sends_receives_and_closes() {
        let url = echo_server();
        let (tx, rx) = channel();
        let socket = connect(url, move |e| {
            let _ = tx.send(e);
        });
        let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(next(), Event::Open);
        socket.send("hi".into());
        assert_eq!(next(), Event::Message("echo: hi".into()));
        socket.send("bye".into());
        assert_eq!(next(), Event::Closed(String::new()));
        assert!(matches!(
            rx.recv_timeout(Duration::from_millis(200)),
            Err(RecvTimeoutError::Disconnected | RecvTimeoutError::Timeout)
        ));
    }

    #[test]
    fn dropping_closes_and_failures_are_reported() {
        let url = echo_server();
        let (tx, rx) = channel();
        let socket = connect(url, move |e| {
            let _ = tx.send(e);
        });
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Open
        );
        drop(socket);
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Closed(String::new())
        );
        // 誰も待っていないポートには、つなげない（理由を渡す）。
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let (tx, rx) = channel();
        let _socket = connect(format!("ws://127.0.0.1:{port}"), move |e| {
            let _ = tx.send(e);
        });
        let closed = rx.recv_timeout(Duration::from_secs(15)).unwrap();
        assert!(
            matches!(closed, Event::Closed(ref r) if !r.is_empty()),
            "{closed:?}"
        );
    }
}
