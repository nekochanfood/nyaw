//! 名前を解決して得たアドレスへ、つないでよいかの判断。インターネットの名前がこの PC や LAN のアドレスを指していたら
//! つながない。呼び出し側が許すのは名前なので、その名前の持ち主が解決先を変えるだけで、利用者が許していない PC の中や
//! LAN のサービスに届いてしまうためである（DNS リバインディング）。

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use ureq::Error;
use ureq::config::Config;
use ureq::http::Uri;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::NextTimeout;

/// LAN の中だけで使う名前の末尾。
const LOCAL_SUFFIXES: &[&str] = &[".local", ".lan", ".internal", ".home.arpa"];

/// アドレスが指す範囲。
#[derive(Debug, Clone, Copy, PartialEq)]
enum Scope {
    /// この PC。
    Loopback,
    /// LAN などの、インターネットに公開されないネットワーク。
    Private,
    Public,
}

fn scope_v4(ip: Ipv4Addr) -> Scope {
    let [a, b, ..] = ip.octets();
    // 0.0.0.0/8 へつなぐと、Linux ではこの PC に届く。
    if ip.is_loopback() || a == 0 {
        Scope::Loopback
    } else if ip.is_private()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_broadcast()
        // 100.64.0.0/10（通信事業者の NAT と、Tailscale などの VPN）。
        || (a == 100 && (64..128).contains(&b))
    {
        Scope::Private
    } else {
        // 198.18.0.0/15 は、プロキシのソフトがどの名前にも仮に割り当てるので、拒まない。
        Scope::Public
    }
}

/// IPv6 のアドレスに埋め込んだ IPv4 のアドレス（`::ffff:a.b.c.d` と、NAT64 の `64:ff9b::/96` と `64:ff9b:1::/96`
/// の末尾の 4 バイト）。
fn embedded_v4(ip: Ipv6Addr) -> Option<Ipv4Addr> {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return Some(v4);
    }
    match ip.segments() {
        [0x64, 0xff9b, 0 | 1, 0, 0, 0, high, low] => {
            Some(Ipv4Addr::from(u32::from(high) << 16 | u32::from(low)))
        }
        _ => None,
    }
}

fn scope(ip: IpAddr) -> Scope {
    let ip = match ip {
        IpAddr::V4(ip) => return scope_v4(ip),
        IpAddr::V6(ip) => ip,
    };
    if ip.is_loopback() || ip.is_unspecified() {
        return Scope::Loopback;
    }
    if let Some(v4) = embedded_v4(ip) {
        return scope_v4(v4);
    }
    // 64:ff9b:1::/48 は、組織の中で使う NAT64 の範囲で、/96 以外の長さでも IPv4 を埋め込める（どこへ変換するかを
    // 外から決められない）ので、LAN として扱う。
    if let [0x64, 0xff9b, 1, ..] = ip.segments() {
        return Scope::Private;
    }
    if ip.is_unique_local() || ip.is_unicast_link_local() || ip.is_multicast() {
        Scope::Private
    } else {
        Scope::Public
    }
}

/// URL に書いたホスト `host` を解決した `ip` へ、つないでよいか。IP アドレスと `localhost` は、書いた人がその先を
/// 選んでいるので、どこへでもつなぐ。LAN の中だけで使う名前は、この PC のほかへつなぐ。それ以外の名前は、
/// インターネットのアドレスにだけつなぐ。末尾にルートの `.` を付けた名前（`localhost.`）は、付けない名前と同じに扱う。
pub(crate) fn allowed(host: &str, ip: IpAddr) -> bool {
    allowed_with(host, ip, this_pc)
}

/// [`allowed`] の判断。`mine` は、アドレスがこの PC のものか（[`this_pc`]。テストでは差し替える）。
fn allowed_with(host: &str, ip: IpAddr, mine: impl Fn(IpAddr) -> bool) -> bool {
    let host = host.to_ascii_lowercase();
    let host = host.strip_suffix('.').unwrap_or(&host);
    let literal = host.trim_start_matches('[').trim_end_matches(']');
    if host == "localhost" || literal.parse::<IpAddr>().is_ok() {
        return true;
    }
    let local = !host.contains('.') || LOCAL_SUFFIXES.iter().any(|s| host.ends_with(s));
    match scope(ip) {
        Scope::Loopback => false,
        // 名前からは、LAN 側でもインターネット側でも、この PC のアドレスにはつながない。
        // 64:ff9b:1::/48 のうち /96 でない形は、どの IPv4 に変換するかが分からず、この PC か確かめられないので、
        // 名前からはつながない（IP アドレスで書けばつなぐ）。
        Scope::Private => local && !opaque_nat64(ip) && !mine(ip),
        Scope::Public => !mine(ip),
    }
}

/// `ip` が組織の中で使う NAT64 の範囲（`64:ff9b:1::/48`）にあり、埋め込んだ IPv4 を取り出せない形（/96 以外）か。
fn opaque_nat64(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V6(v6) => {
            matches!(v6.segments(), [0x64, 0xff9b, 1, ..]) && embedded_v4(v6).is_none()
        }
        IpAddr::V4(_) => false,
    }
}

/// `ip` がこの PC のネットワークのアドレス（LAN 側やインターネット側のアドレス）か。LAN の中の名前でも、解決先が
/// この PC ならつながない（この PC で待ち受けるサービスに、LAN の名前から届いてしまうため）。アドレスの一覧を調べられないときは、
/// この PC とみなしてつながない。
fn this_pc(ip: IpAddr) -> bool {
    // IPv6 に埋め込んだ IPv4（NAT64 の形を含む）も、その IPv4 として比べる。
    let canonical = |ip: IpAddr| match ip {
        IpAddr::V6(v6) => embedded_v4(v6).map_or(ip, IpAddr::V4),
        IpAddr::V4(_) => ip,
    };
    let ip = canonical(ip);
    match if_addrs::get_if_addrs() {
        Ok(list) => list.iter().any(|i| canonical(i.ip()) == ip),
        Err(_) => true,
    }
}

/// つながない理由。
pub(crate) fn refused(host: &str) -> String {
    format!(
        "{host:?} resolves to this PC or the local network (use localhost or the IP address to connect there)"
    )
}

/// 名前を解決し、[`allowed`] のアドレスだけを返す。ureq はここで返したアドレスへつなぐので、確かめた後に解決先が
/// 変わっても、確かめていないアドレスへはつながない。
// shortcut: 環境変数の HTTP プロキシを使うときは、プロキシが名前を解決するので確かめられない。プロキシ越しでも防ぐなら、
// プロキシを使わない設定にする。
#[derive(Debug)]
pub(crate) struct Guard {
    /// 要求の URL のホスト（プロキシの名前を解決するときは確かめないため）。
    pub host: String,
}

impl Resolver for Guard {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, Error> {
        let found = DefaultResolver::default().resolve(uri, config, timeout)?;
        if !(uri.host()).is_some_and(|h| h.eq_ignore_ascii_case(&self.host)) {
            return Ok(found);
        }
        let mut kept = self.empty();
        for addr in found.iter().filter(|a| allowed(&self.host, a.ip())) {
            kept.push(*addr);
        }
        if kept.is_empty() {
            return Err(Error::Io(std::io::Error::other(refused(&self.host))));
        }
        Ok(kept)
    }
}

/// `addrs` のうち、[`allowed`] のもの。1 つも無ければ理由を返す。
pub(crate) fn filter(host: &str, mut addrs: Vec<SocketAddr>) -> Result<Vec<SocketAddr>, String> {
    let resolved = !addrs.is_empty();
    addrs.retain(|a| allowed(host, a.ip()));
    if resolved && addrs.is_empty() {
        return Err(refused(host));
    }
    Ok(addrs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_reach_only_the_network_they_belong_to() {
        // この PC のアドレスかは、テストを動かす PC に左右されないよう、どれもほかの PC のものとして判断する。
        let check = |host: &str, ip: &str| allowed_with(host, ip.parse().unwrap(), |_| false);
        for ip in [
            "127.0.0.1",
            "127.8.8.8",
            "0.0.0.0",
            "10.0.0.1",
            "172.16.0.1",
            "192.168.1.5",
            "169.254.169.254",
            "100.64.0.1",
            "::1",
            "::",
            "::ffff:127.0.0.1",
            "64:ff9b::7f00:1",
            "64:ff9b:1::c0a8:105",
            "64:ff9b::c0a8:105",
            "64:ff9b:1:c0a8:105::",
            "fd00::1",
            "fe80::1",
        ] {
            assert!(!check("example.com", ip), "{ip}");
            // 数字だけの書き方は IP アドレスとして読まず、名前として扱う。
            assert!(!check("127.1", ip), "{ip}");
        }
        for ip in ["93.184.215.14", "198.18.0.5", "2606:2800:21f::1"] {
            assert!(check("example.com", ip), "{ip}");
        }
        // この PC や LAN を名指ししたもの。
        assert!(check("localhost", "127.0.0.1") && check("LOCALHOST", "::1"));
        assert!(check("127.0.0.1", "127.0.0.1") && check("[::1]", "::1"));
        assert!(check("192.168.1.5", "192.168.1.5"));
        for host in ["obs-pc", "obs-pc.local", "obs.home.arpa"] {
            assert!(check(host, "192.168.1.5"), "{host}");
            assert!(!check(host, "127.0.0.1"), "{host}");
        }
        // 末尾にルートの `.` を付けた名前も、付けない名前と同じに扱う。
        assert!(check("localhost.", "127.0.0.1"));
        assert!(check("obs-pc.local.", "192.168.1.5") && !check("obs-pc.local.", "127.0.0.1"));
        assert!(!check("example.com.", "127.0.0.1") && check("example.com.", "93.184.215.14"));
        // 組織の中の NAT64 は、/96 の形なら埋め込んだ IPv4 で判断し、それ以外の形は名前からはつながない。
        assert!(check("obs-pc.local", "64:ff9b:1::c0a8:105"));
        assert!(!check("obs-pc.local", "64:ff9b:1:c0a8:1:500::"));
        assert!(check("[64:ff9b:1:c0a8:1:500::]", "64:ff9b:1:c0a8:1:500::"));
        // 末尾が似ているだけの名前と、数字だけの名前。
        assert!(!check("notlocal.example", "192.168.1.5"));
        assert!(!check("2130706433", "127.0.0.1"));
    }

    /// LAN の中の名前でも、この PC の LAN 側のアドレスにはつながない（そのアドレスが無い環境では確かめない）。
    #[test]
    fn lan_names_do_not_reach_this_pc() {
        let mine = (if_addrs::get_if_addrs().unwrap_or_default().into_iter())
            .map(|i| i.ip())
            .find(|ip| scope(*ip) == Scope::Private);
        if let Some(ip) = mine {
            assert!(this_pc(ip));
            assert!(!allowed("obs-pc.local", ip), "{ip}");
        }
        // 文書用のアドレスは、どの PC にも割り当てられていない。
        assert!(!this_pc("192.0.2.1".parse().unwrap()));
        // この PC に割り当てたインターネット側のアドレスにも、名前からはつながない（IP アドレスと localhost は除く）。
        for ip in ["192.168.1.5", "93.184.215.14", "2606:2800:21f::1"] {
            let ip: IpAddr = ip.parse().unwrap();
            let own = |other: IpAddr| other == ip;
            for host in ["obs-pc.local", "obs-pc", "example.com"] {
                assert!(!allowed_with(host, ip, own), "{host} {ip}");
            }
            assert!(allowed_with(&ip.to_string(), ip, own), "{ip}");
            assert!(allowed_with("obs-pc.local", ip, |_| false), "{ip}");
        }
        // NAT64 の形で埋め込んだこの PC の IPv4 も、この PC のアドレスとして扱う。
        if let Some(IpAddr::V4(v4)) = mine {
            let [a, b, c, d] = v4.octets();
            let nat64 = Ipv6Addr::new(
                0x64,
                0xff9b,
                0,
                0,
                0,
                0,
                u16::from_be_bytes([a, b]),
                u16::from_be_bytes([c, d]),
            );
            assert!(this_pc(IpAddr::V6(nat64)), "{nat64}");
        }
    }

    #[test]
    fn refused_addresses_are_dropped() {
        let addrs = |list: &[&str]| -> Vec<SocketAddr> {
            list.iter().map(|a| a.parse().unwrap()).collect()
        };
        let public = addrs(&["93.184.215.14:80"]);
        let mixed = addrs(&["127.0.0.1:80", "93.184.215.14:80"]);
        assert_eq!(filter("example.com", mixed), Ok(public));
        assert!(filter("example.com", addrs(&["127.0.0.1:80"])).is_err());
        assert_eq!(filter("example.com", Vec::new()), Ok(Vec::new()));
    }
}
