//! OSC（Open Sound Control）のメッセージを作り、読み、UDP で送る。

use std::net::{SocketAddr, UdpSocket};

/// 1 つのメッセージの大きさの上限（バイト。IPv4 の UDP で、分けずに送れる大きさに収める）。
pub const MAX_PACKET: usize = 8 * 1024;
/// 受け取る 1 つのメッセージの引数の数の上限。
pub const MAX_ARGS: usize = 64;

/// OSC の引数。
#[derive(Debug, Clone, PartialEq)]
pub enum Arg {
    Int(i32),
    Float(f32),
    Str(String),
    Bool(bool),
    /// 64 ビットの整数（`h`。受け取るときだけ）。
    Long(i64),
    /// 64 ビットの浮動小数点数（`d`。受け取るときだけ）。
    Double(f64),
}

/// アドレス（`/` で始まる）と引数から、OSC 1.0 のメッセージを作る。
pub fn encode(address: &str, args: &[Arg]) -> Result<Vec<u8>, String> {
    if !address.starts_with('/') || address.contains('\0') {
        return Err(format!(
            "{address:?} is not an OSC address (it starts with /)"
        ));
    }
    let mut out = Vec::new();
    string(&mut out, address);
    let tags: String = std::iter::once(',')
        .chain(args.iter().map(|a| match a {
            Arg::Int(_) => 'i',
            Arg::Float(_) => 'f',
            Arg::Str(_) => 's',
            Arg::Bool(true) => 'T',
            Arg::Bool(false) => 'F',
            Arg::Long(_) => 'h',
            Arg::Double(_) => 'd',
        }))
        .collect();
    string(&mut out, &tags);
    for arg in args {
        // 上限を超えたら、それ以上は伸ばさない。
        if out.len() > MAX_PACKET {
            break;
        }
        match arg {
            Arg::Int(n) => out.extend(n.to_be_bytes()),
            Arg::Float(x) => out.extend(x.to_be_bytes()),
            Arg::Str(s) if s.contains('\0') => return Err("a string has a NUL".into()),
            Arg::Str(s) => string(&mut out, s),
            Arg::Bool(_) => {}
            Arg::Long(n) => out.extend(n.to_be_bytes()),
            Arg::Double(x) => out.extend(x.to_be_bytes()),
        }
    }
    if out.len() > MAX_PACKET {
        return Err(format!("the message is larger than {MAX_PACKET} bytes"));
    }
    Ok(out)
}

/// OSC の文字列: NUL で終え、4 バイトの境目まで NUL で埋める。
fn string(out: &mut Vec<u8>, s: &str) {
    out.extend(s.as_bytes());
    out.extend(std::iter::repeat_n(0, 4 - s.len() % 4));
}

/// `addr` へ、作ったメッセージを送る。
pub fn send(addr: SocketAddr, packets: &[Vec<u8>]) -> Result<(), String> {
    let any = if addr.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    };
    let socket = UdpSocket::bind(any).map_err(|e| e.to_string())?;
    for packet in packets {
        socket.send_to(packet, addr).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// 受け取ったパケット（メッセージかバンドル）から、メッセージ（アドレスと引数）を取り出す。読めないものと、扱わない
/// 種類の引数を持つものは飛ばす。バンドルの時刻は見ず、すぐ渡す。
pub fn decode(packet: &[u8]) -> Vec<(String, Vec<Arg>)> {
    let mut out = Vec::new();
    unpack(packet, 0, &mut out);
    out
}

fn unpack(packet: &[u8], depth: usize, out: &mut Vec<(String, Vec<Arg>)>) {
    if let Some(mut rest) = packet.strip_prefix(b"#bundle\0") {
        if depth >= 8 || rest.len() < 8 {
            return;
        }
        rest = &rest[8..];
        while rest.len() >= 4 {
            let size = u32::from_be_bytes([rest[0], rest[1], rest[2], rest[3]]) as usize;
            let Some(element) = rest.get(4..4 + size) else {
                return;
            };
            unpack(element, depth + 1, out);
            rest = &rest[4 + size..];
        }
        return;
    }
    // 受け取るときも、1 つのメッセージは送るときと同じ上限まで。
    if packet.len() > MAX_PACKET {
        return;
    }
    if let Some(message) = message(packet) {
        out.push(message);
    }
}

fn message(packet: &[u8]) -> Option<(String, Vec<Arg>)> {
    let (address, mut rest) = read_string(packet)?;
    if !address.starts_with('/') {
        return None;
    }
    let tags = match read_string(rest) {
        Some((tags, after)) if tags.starts_with(',') => {
            rest = after;
            tags
        }
        // 種類の並びが無い古い形は、引数なしとして読む。
        _ => ",".to_string(),
    };
    // 受け取るときは、引数を 64 個までにする（真偽値は 1 バイトで書けるので、大きさの上限だけでは数を抑えられない）。
    if tags.len() > 1 + MAX_ARGS {
        return None;
    }
    let mut args = Vec::new();
    for tag in tags[1..].chars() {
        let take = |rest: &mut &[u8], n: usize| -> Option<Vec<u8>> {
            let bytes = rest.get(..n)?.to_vec();
            *rest = &rest[n..];
            Some(bytes)
        };
        args.push(match tag {
            'i' => Arg::Int(i32::from_be_bytes(take(&mut rest, 4)?.try_into().ok()?)),
            'f' => Arg::Float(f32::from_be_bytes(take(&mut rest, 4)?.try_into().ok()?)),
            'h' => Arg::Long(i64::from_be_bytes(take(&mut rest, 8)?.try_into().ok()?)),
            'd' => Arg::Double(f64::from_be_bytes(take(&mut rest, 8)?.try_into().ok()?)),
            's' => {
                let (s, after) = read_string(rest)?;
                rest = after;
                Arg::Str(s)
            }
            'T' => Arg::Bool(true),
            'F' => Arg::Bool(false),
            _ => return None,
        });
    }
    Some((address, args))
}

/// OSC の文字列（NUL で終わり、4 バイトの境目まで埋めたもの）と、その後ろ。
fn read_string(bytes: &[u8]) -> Option<(String, &[u8])> {
    let end = bytes.iter().position(|&b| b == 0)?;
    let s = std::str::from_utf8(&bytes[..end]).ok()?.to_string();
    let next = (end / 4 + 1) * 4;
    Some((s, bytes.get(next..)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_and_sends() {
        let packet = encode(
            "/avatar/parameters/x",
            &[
                Arg::Int(1),
                Arg::Float(0.5),
                Arg::Str("ab".into()),
                Arg::Bool(true),
            ],
        )
        .unwrap();
        let mut want = b"/avatar/parameters/x\0\0\0\0,ifsT\0\0\0".to_vec();
        want.extend(1i32.to_be_bytes());
        want.extend(0.5f32.to_be_bytes());
        want.extend(b"ab\0\0");
        assert_eq!(packet, want);
        assert!(encode("no-slash", &[]).is_err());
        assert!(encode("/x", &[Arg::Str("a".repeat(MAX_PACKET))]).is_err());

        assert_eq!(
            decode(&packet),
            vec![(
                "/avatar/parameters/x".to_string(),
                vec![
                    Arg::Int(1),
                    Arg::Float(0.5),
                    Arg::Str("ab".into()),
                    Arg::Bool(true)
                ]
            )]
        );
        // バンドルの中のメッセージも読む。読めないものは飛ばす。
        let mut bundle = b"#bundle\0\0\0\0\0\0\0\0\x01".to_vec();
        bundle.extend((packet.len() as u32).to_be_bytes());
        bundle.extend(&packet);
        bundle.extend(3u32.to_be_bytes());
        bundle.extend(b"bad");
        assert_eq!(decode(&bundle).len(), 1);
        assert!(decode(b"/x\0\0,q\0\0").is_empty());
        let mut large = b"/x\0\0,s\0\0".to_vec();
        large.extend(vec![b'a'; MAX_PACKET]);
        large.extend(b"\0\0\0\0");
        assert!(decode(&large).is_empty());
        let many = encode("/x", &vec![Arg::Bool(true); MAX_ARGS + 1]).unwrap();
        assert!(decode(&many).is_empty());

        let receiver = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = receiver.local_addr().unwrap();
        send(addr, std::slice::from_ref(&packet)).unwrap();
        let mut buf = [0u8; 256];
        let n = receiver.recv(&mut buf).unwrap();
        assert_eq!(&buf[..n], &packet[..]);
    }
}
