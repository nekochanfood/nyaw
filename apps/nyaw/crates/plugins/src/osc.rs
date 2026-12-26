//! `nyaw.osc`: OSCQuery。上限、Luau のインターフェース、送信処理、サーバー起動と受信の受け渡しをここに置く。
//! 起動中のサーバーは [`Plugins::osc_servers`] が保持し、プラグインを停止・リロードすると停止する（[`Plugins::prune`]）。

use std::cell::RefCell;
use std::collections::HashMap;

use gpui::{App, BorrowAppContext, Global};
use kernel::subsystems::os;
use mlua::{Function, Lua, Table, Value};

use crate::vm::Vm;
use crate::{Plugins, SOCKET_EVENTS, SOCKET_POLL, deliver, may_connect};

/// 1回の呼び出しで送信できる OSC メッセージ数（1つ8 KiB までなので512 KiB まで）と、受信アドレス数。
const MAX_OSC: usize = 64;
const MAX_LISTEN: usize = 64;

#[derive(Default)]
pub(crate) struct State {
    /// まだホストに渡していないメッセージ（送信先のサービス名と、生成したメッセージ）。
    queued: RefCell<Vec<(String, Vec<u8>)>>,
    /// 受け取るアドレス（アドレス → 受け取ったら呼ぶ関数）。
    listeners: RefCell<HashMap<String, Function>>,
}

/// `[oscquery]` を書いたプラグインにだけ、`nyaw.osc` を入れる。
pub(crate) fn install(vm: &Vm, nyaw: &Table, permissions: &[String]) -> mlua::Result<()> {
    if !permissions.iter().any(|p| p == crate::manifest::OSCQUERY) {
        return Ok(());
    }
    let patterns: Vec<String> = (permissions.iter())
        .filter_map(|p| p.strip_prefix(crate::manifest::OSC_SEND))
        .map(str::to_string)
        .collect();
    nyaw.set("osc", vm.osc(patterns)?)
}

impl Vm {
    /// `nyaw.osc`: OSCQuery。`listen` で受け取るアドレスを登録し（読み込みの間だけ）、`send` で mDNS で見つけた
    /// 受け口のうち、宣言したサービス名（`patterns`）に合うものへ送る。送るのは、呼び終えてからホストが行う。
    fn osc(&self, patterns: Vec<String>) -> mlua::Result<Table> {
        let lua = &self.lua;
        let osc = lua.create_table()?;
        let shared = self.shared.clone();
        let listen = move |_: &Lua, (address, f): (String, Function)| {
            if !shared.loading.get() {
                return Err(mlua::Error::runtime(
                    "OSC addresses can only be registered while init.luau runs",
                ));
            }
            // OSC アドレスのパターンに使う文字は書けない（受信アドレスそのものを書く）。
            // 空の区切り（`//` や末尾の `/`）も書けない（HTTP ツリーに載せるパスと、受信時に比較するアドレスを統一する）。
            let valid = address.len() > 1
                && address.len() <= 256
                && address.starts_with('/')
                && !address.ends_with('/')
                && !address.contains("//")
                && !address
                    .chars()
                    .any(|c| c.is_control() || " #*,?[]{}".contains(c));
            if !valid {
                return Err(mlua::Error::runtime(format!(
                    "{address:?} is not an OSC address (it starts with / and has no pattern characters)"
                )));
            }
            let mut listeners = shared.osc.listeners.borrow_mut();
            if listeners.len() >= MAX_LISTEN && !listeners.contains_key(&address) {
                return Err(mlua::Error::runtime(format!(
                    "more than {MAX_LISTEN} OSC addresses"
                )));
            }
            listeners.insert(address, f);
            Ok(())
        };
        osc.set("listen", lua.create_function(listen)?)?;
        let allowed = patterns.clone();
        osc.set(
            "services",
            lua.create_function(move |_, ()| {
                Ok(net::oscquery::services()
                    .into_iter()
                    .filter(|name| {
                        (allowed.iter()).any(|p| crate::manifest::service_matches(p, name))
                    })
                    .collect::<Vec<String>>())
            })?,
        )?;
        let shared = self.shared.clone();
        let send = move |_: &Lua,
                         (service, address, args): (
            mlua::LuaString,
            mlua::LuaString,
            Option<Table>,
        )| {
            let fail = |m: String| Err(mlua::Error::runtime(m));
            // 名前とアドレスも長さを確認してからコピーする（サービス名は mDNS の上限の63バイトまで）。
            if service.as_bytes().len() > 63 || address.as_bytes().len() > net::osc::MAX_PACKET {
                return fail("the service name or the address is too long".into());
            }
            let (service, address) = (service.to_str()?.to_string(), address.to_str()?.to_string());
            if !(patterns.iter()).any(|p| crate::manifest::service_matches(p, &service)) {
                return fail(format!(
                    "{service:?} is not one of the services in plugin.toml oscquery.send"
                ));
            }
            // 引数を Rust の値にコピーする前に、メッセージサイズ（アドレス、型タグ、引数、パディングを含む）をカウントし、上限を
            // 超えたら中止する（同じ大きな文字列を何度も並べても、上限分しかコピーしない）。
            let pad = |n: usize| (n / 4 + 1) * 4;
            // 型タグは `,` と引数ごとの1文字を、まとめて4バイト境界までパディングする。
            let mut payload = 0;
            let mut list = Vec::new();
            for value in args.iter().flat_map(|t| t.sequence_values::<Value>()) {
                let value = value?;
                payload += match &value {
                    Value::String(s) => pad(s.as_bytes().len()),
                    Value::Boolean(_) => 0,
                    _ => 4,
                };
                let size = pad(address.len()) + pad(1 + list.len() + 1) + payload;
                if size > net::osc::MAX_PACKET {
                    return fail(format!(
                        "the message is larger than {} bytes",
                        net::osc::MAX_PACKET
                    ));
                }
                list.push(match value {
                    Value::Number(x) => net::osc::Arg::Float(x as f32),
                    Value::Integer(n) => net::osc::Arg::Float(n as f32),
                    Value::Boolean(b) => net::osc::Arg::Bool(b),
                    Value::String(s) => net::osc::Arg::Str(s.to_str()?.to_string()),
                    // `{ int = n }` は32ビット整数（数値はすべて浮動小数点数で送信するため）。
                    Value::Table(t) => {
                        let n: f64 = t.get("int")?;
                        if n.fract() != 0.0 || n < i32::MIN as f64 || n > i32::MAX as f64 {
                            return fail(format!("{n} is not a 32-bit integer"));
                        }
                        net::osc::Arg::Int(n as i32)
                    }
                    other => {
                        return fail(format!("an OSC argument cannot be {}", other.type_name()));
                    }
                });
            }
            let packet = net::osc::encode(&address, &list).map_err(mlua::Error::runtime)?;
            let mut queued = shared.osc.queued.borrow_mut();
            if queued.len() >= MAX_OSC {
                return fail(format!("more than {MAX_OSC} OSC messages in one call"));
            }
            queued.push((service, packet));
            Ok(())
        };
        osc.set("send", lua.create_function(send)?)?;
        Ok(osc)
    }

    /// `nyaw.osc.listen` で登録した、受け取るアドレス。
    pub fn osc_addresses(&self) -> Vec<String> {
        let mut list: Vec<String> = self.shared.osc.listeners.borrow().keys().cloned().collect();
        list.sort();
        list
    }

    /// 受け取った OSC のメッセージを渡して呼ぶ関数と引数（引数の配列。整数も数になる）。登録していなければ `None`。
    pub fn osc_message(
        &self,
        address: &str,
        args: Vec<net::osc::Arg>,
    ) -> mlua::Result<Option<(Function, Value)>> {
        let Some(f) = self.shared.osc.listeners.borrow().get(address).cloned() else {
            return Ok(None);
        };
        let t = self.lua.create_table()?;
        for (i, arg) in args.into_iter().enumerate() {
            let v = match arg {
                net::osc::Arg::Int(n) => Value::Number(n.into()),
                net::osc::Arg::Float(x) => Value::Number(x.into()),
                net::osc::Arg::Long(n) => Value::Number(n as f64),
                net::osc::Arg::Double(x) => Value::Number(x),
                net::osc::Arg::Bool(b) => Value::Boolean(b),
                net::osc::Arg::Str(s) => Value::String(self.lua.create_string(&s)?),
            };
            t.raw_set(i + 1, v)?;
        }
        Ok(Some((f, Value::Table(t))))
    }

    /// 前回から要求された OSC メッセージ（送信先のサービス名と、生成したメッセージ。ホストが別スレッドで送信する）。
    pub fn take_osc(&self) -> Vec<(String, Vec<u8>)> {
        std::mem::take(&mut *self.shared.osc.queued.borrow_mut())
    }
}

/// 同時に送信している OSC バッチの数（プラグインごと。リロードをまたいでカウントする）。
#[derive(Default)]
struct OscInFlight(HashMap<String, usize>);
impl Global for OscInFlight {}

/// 1つのプラグインが同時に送信できる OSC バッチの数。超過分は破棄する（UDP のため到達しない前提）。
const MAX_OSC_IN_FLIGHT: usize = 4;

/// プラグイン `key` が要求した OSC メッセージを別スレッドで mDNS 発見先の受信口へ送信する（呼び出し1回分を1つの
/// バッチにする）。許可が無いか、送信中のバッチが多すぎる場合は破棄する。送信失敗はプラグインには通知しない。
pub(crate) fn dispatch(key: &str, cx: &mut App) {
    let found = cx.try_global::<Plugins>().and_then(|plugins| {
        let plugin = plugins.list.iter().find(|p| p.key() == key)?;
        let messages = plugin.vm.as_ref()?.take_osc();
        // 送るのはこのプラグインのサーバーが動作している間のみ（リロード、停止、許可の取り消しで落とすと、別スレッドに
        // 渡した後でも送信直前に中止する）。
        let (generation, server) = plugins.osc_servers.get(key)?;
        let alive = (*generation == plugin.generation && may_connect(plugin, plugins))
            .then(|| server.alive())?;
        Some((messages, alive))
    });
    let Some((messages, alive)) = found else {
        return;
    };
    if messages.is_empty() {
        return;
    }
    let busy = cx
        .default_global::<OscInFlight>()
        .0
        .entry(key.to_string())
        .or_default();
    if *busy >= MAX_OSC_IN_FLIGHT {
        logger::warn!(
            "dropped OSC messages (too many in flight)",
            plugin = key,
            count = messages.len()
        );
        return;
    }
    *busy += 1;
    let owner = key.to_string();
    let sent = cx.background_executor().spawn(async move {
        let mut by_service: Vec<(String, Vec<Vec<u8>>)> = Vec::new();
        for (service, packet) in messages {
            match by_service.iter_mut().find(|(s, _)| *s == service) {
                Some((_, packets)) => packets.push(packet),
                None => by_service.push((service, vec![packet])),
            }
        }
        for (service, packets) in by_service {
            if !alive() {
                return;
            }
            if let Err(e) = net::oscquery::send(&service, &packets) {
                logger::warn!("cannot send OSC messages", service = service, error = e);
            }
        }
    });
    cx.spawn(async move |cx| {
        sent.await;
        cx.update(|cx| {
            if let Some(n) = cx.default_global::<OscInFlight>().0.get_mut(&owner) {
                *n = n.saturating_sub(1);
            }
        })
    })
    .detach();
}

/// 読み込んだプラグイン `key` が `[oscquery]` を記載し許可されていれば、OSCQuery サーバーを開く（受信
/// アドレスは `nyaw.osc.listen` で登録したもの）。受信したメッセージは WebSocket のイベントと同様にメインスレッドで
/// [`SOCKET_POLL`] ごとに取得し、起動したときの読み込みのまま動作していれば登録した関数を呼ぶ。
pub(crate) fn serve(key: &str, cx: &mut App) {
    let found = cx.try_global::<Plugins>().and_then(|plugins| {
        let plugin = plugins.list.iter().find(|p| p.key() == key)?;
        let manifest = plugin.manifest.as_ref()?;
        manifest.oscquery.as_ref()?;
        let addresses = plugin.vm.as_ref()?.osc_addresses();
        let allowed = may_connect(plugin, plugins);
        Some((
            format!("{} {}", os::app().name, manifest.name),
            addresses,
            plugin.generation,
            allowed,
        ))
    });
    let Some((name, addresses, generation, true)) = found else {
        return;
    };
    let (server, rx) = match net::oscquery::serve(&name, addresses) {
        Ok((server, rx)) => {
            if !server.announced() && !cfg!(test) {
                logger::warn!(
                    "the OSCQuery server is open but not announced over mDNS",
                    plugin = key
                );
            }
            (server, rx)
        }
        Err(e) => {
            logger::warn!("cannot open the OSCQuery server", plugin = key, error = e);
            return;
        }
    };
    cx.update_global::<Plugins, _>(|plugins, _| {
        plugins
            .osc_servers
            .insert(key.to_string(), (generation, server));
    });
    let owner = key.to_string();
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(SOCKET_POLL).await;
            for _ in 0..SOCKET_EVENTS {
                let (address, args) = match rx.try_recv() {
                    Ok(message) => message,
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
                };
                cx.update(|cx| {
                    // 受信後にサーバーを落としていれば（リロード、停止、許可の取り消し）、渡さない。
                    let open = (cx.try_global::<Plugins>())
                        .and_then(|plugins| plugins.osc_servers.get(&owner))
                        .is_some_and(|(g, _)| *g == generation);
                    if open {
                        deliver(&owner, generation, |vm| vm.osc_message(&address, args), cx)
                    }
                });
            }
        }
    })
    .detach();
}
