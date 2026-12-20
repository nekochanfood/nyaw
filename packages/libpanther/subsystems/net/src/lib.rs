//! Layer 1 Subsystems: プラグインの通信（HTTP(S)、WebSocket、OSCQuery）。上位層（`plugins`）は通信の API を直接使わず、ここの関数を呼ぶ。
//! どの名前へつないでよいかの判断は呼び出し側が行い、ここは渡された 1 回の通信を、決まった上限の中で行う。名前を解決した
//! アドレスへつないでよいかは、ここで確かめる（`address`）。

use std::time::Duration;

mod address;
pub mod osc;
pub mod oscquery;
pub mod websocket;

/// 送る本文と受け取る本文の大きさの上限（バイト）。
pub const MAX_BODY: usize = 1 << 20;
/// 1 回の通信の時間の上限。
pub const TIMEOUT: Duration = Duration::from_secs(15);

/// HTTP の要求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// `GET`、`POST` など。
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// HTTP の応答（4xx と 5xx も応答として返す）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// `request` を送り、応答を待つ（呼んだスレッドを止めるので、メインスレッドでは呼ばない）。リダイレクトはたどらない
/// （呼び出し側が許したホストの外へ出ないため）。インターネットの名前がこの PC や LAN のアドレスを指していたら失敗に
/// する。本文が [`MAX_BODY`] を超えるか、[`TIMEOUT`] を過ぎたら失敗にする。
pub fn http(request: &Request) -> Result<Response, String> {
    if request.body.len() > MAX_BODY {
        return Err(format!("the request body is larger than {MAX_BODY} bytes"));
    }
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .max_redirects(0)
        .http_status_as_error(false)
        .user_agent(os::app().user_agent())
        .build();
    let mut builder = ureq::http::Request::builder()
        .method(request.method.as_str())
        .uri(request.url.as_str());
    for (name, value) in &request.headers {
        builder = builder.header(name.as_str(), value.as_str());
    }
    let built = builder
        .body(request.body.clone())
        .map_err(|e| e.to_string())?;
    let host = built.uri().host().ok_or("the url has no host")?.to_string();
    let connector = ureq::unversioned::transport::DefaultConnector::default();
    let agent = ureq::Agent::with_parts(config, connector, address::Guard { host });
    let mut response = agent.run(built).map_err(|e| e.to_string())?;
    let status = response.status().as_u16();
    let headers = (response.headers().iter())
        .filter_map(|(name, value)| Some((name.to_string(), value.to_str().ok()?.to_string())))
        .collect();
    let body = (response.body_mut().with_config())
        .limit(MAX_BODY as u64)
        .read_to_vec()
        .map_err(|e| e.to_string())?;
    Ok(Response {
        status,
        headers,
        body,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// 1 回だけ `reply` を返す、ループバックの HTTP サーバー。受け取った要求の先頭を返す。
    fn serve(reply: &'static str) -> (String, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap();
            stream.write_all(reply.as_bytes()).unwrap();
            String::from_utf8_lossy(&buf[..n]).into_owned()
        });
        (url, handle)
    }

    fn get(url: String) -> Request {
        Request {
            method: "GET".into(),
            url,
            headers: vec![("X-Test".into(), "1".into())],
            body: Vec::new(),
        }
    }

    #[test]
    fn sends_a_request_and_reads_the_response() {
        let (url, server) =
            serve("HTTP/1.1 200 OK\r\nContent-Length: 5\r\nX-Reply: yes\r\n\r\nhello");
        let response = http(&get(format!("{url}/path"))).unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(response.body, b"hello");
        assert!(
            response
                .headers
                .iter()
                .any(|(n, v)| n == "x-reply" && v == "yes")
        );
        let seen = server.join().unwrap();
        assert!(seen.starts_with("GET /path HTTP/1.1"), "{seen}");
        assert!(seen.to_ascii_lowercase().contains("x-test: 1"));
    }

    /// 4xx も応答として返し、リダイレクトはたどらない。
    #[test]
    fn errors_are_responses_and_redirects_are_not_followed() {
        let (url, _server) = serve("HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
        assert_eq!(http(&get(url)).unwrap().status, 404);
        let (url, _server) = serve(
            "HTTP/1.1 302 Found\r\nLocation: http://example.com/\r\nContent-Length: 0\r\n\r\n",
        );
        assert_eq!(http(&get(url)).unwrap().status, 302);
    }

    #[test]
    fn large_bodies_are_refused() {
        let mut request = get("http://127.0.0.1:9/".into());
        request.body = vec![0; MAX_BODY + 1];
        assert!(http(&request).unwrap_err().contains("larger"));
    }
}
