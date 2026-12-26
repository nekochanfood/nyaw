//! `nyaw.ws`: 宣言した接続先への WebSocket。上限、Luau のインターフェース、接続・送信処理、イベント通知の受け渡しをここに置く。
//! 接続中のものは [`Plugins::sockets`] が保持し、プラグインを停止・リロードすると閉じる（[`Plugins::prune`]）。

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::Ordering;

use gpui::{App, BorrowAppContext};
use mlua::{Function, Lua, Table, Value};

use crate::vm::{NEXT_TIMER, Vm};
use crate::{Plugins, REFUSED_DELAY, SOCKET_EVENTS, SOCKET_POLL, deliver, may_connect};

/// 1つのプラグインが同時に開ける WebSocket 数と、1回の呼び出しで要求できる送信数。1つのメッセージは1 MiB まであり、
/// リクエストは Luau のメモリー上限外で保持するため、数で容量も抑える（`net` の送信キューと同じ16で、16 MiB まで）。
const MAX_SOCKETS: usize = 4;
const MAX_SOCKET_OPS: usize = 16;

/// プラグインが開いた WebSocket の知らせを受ける関数（`nyaw.ws.connect` の `handlers`）。
#[derive(Clone, Default)]
struct SocketHandlers {
    on_open: Option<Function>,
    on_message: Option<Function>,
    on_close: Option<Function>,
}

/// プラグインが要求した WebSocket への操作（呼び出し終了後にホストが実行する）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SocketOp {
    Send(u64, String),
    Close(u64),
}

#[derive(Default)]
pub(crate) struct State {
    /// 開いている WebSocket（ID → イベントを受ける関数）と、まだホストに渡していない接続要求（ID と URL）および操作。
    handlers: RefCell<HashMap<u64, SocketHandlers>>,
    opened: RefCell<Vec<(u64, String)>>,
    ops: RefCell<Vec<SocketOp>>,
}

impl State {
    /// まだホストに渡していない接続要求と操作を破棄する。
    pub(crate) fn drop_queued(&self) {
        self.ops.take();
        for (id, _) in self.opened.take() {
            self.handlers.borrow_mut().remove(&id);
        }
    }
}

/// WebSocket のつなぐ先を宣言したプラグインにだけ、`nyaw.ws` を入れる。
pub(crate) fn install(vm: &Vm, nyaw: &Table, permissions: &[String]) -> mlua::Result<()> {
    let origins = crate::manifest::origins(permissions, &["ws://", "wss://"]);
    if origins.is_empty() {
        return Ok(());
    }
    nyaw.set("ws", vm.ws(origins)?)
}

impl Vm {
    /// `nyaw.ws`: 宣言した接続先（`origins`）への WebSocket。接続要求と送信は呼び出し終了後にホストが行い、イベント
    /// （接続、受信、切断）が来たら `handlers` の関数を呼ぶ。
    fn ws(&self, origins: Vec<String>) -> mlua::Result<Table> {
        let lua = &self.lua;
        let ws = lua.create_table()?;
        let shared = self.shared.clone();
        let connect = move |_: &Lua, (url, handlers): (String, Option<Table>)| {
            let fail = |m: String| Err(mlua::Error::runtime(m));
            let allowed = crate::manifest::origin(&url, true).is_some_and(|o| origins.contains(&o));
            if !allowed {
                return fail(format!(
                    "{url:?} is not one of the origins in plugin.toml connect"
                ));
            }
            // 関数は `sockets` を借用する前に取り出す（`handlers` の `__index` が WebSocket 操作を呼んでも
            // 借用し続けない）。数の上限は取り出した後に確認する。
            let get = |name: &str| -> mlua::Result<Option<Function>> {
                match &handlers {
                    Some(t) => t.get(name),
                    None => Ok(None),
                }
            };
            let handlers = SocketHandlers {
                on_open: get("on_open")?,
                on_message: get("on_message")?,
                on_close: get("on_close")?,
            };
            let mut sockets = shared.ws.handlers.borrow_mut();
            if sockets.len() >= MAX_SOCKETS {
                return fail(format!("more than {MAX_SOCKETS} sockets are open"));
            }
            let id = NEXT_TIMER.fetch_add(1, Ordering::Relaxed);
            sockets.insert(id, handlers);
            drop(sockets);
            shared.ws.opened.borrow_mut().push((id, url));
            Ok(id)
        };
        ws.set("connect", lua.create_function(connect)?)?;
        let shared = self.shared.clone();
        let send = move |_: &Lua, (id, text): (u64, String)| {
            if text.len() > net::MAX_BODY {
                return Err(mlua::Error::runtime(format!(
                    "the message is larger than {} bytes",
                    net::MAX_BODY
                )));
            }
            // 閉じた WebSocket へは送らない（エラーにはしない。閉じた知らせが届く前に送ることがあるため）。
            if !shared.ws.handlers.borrow().contains_key(&id) {
                return Ok(());
            }
            // 上限は送信数のみにカウントする（閉じる要求は WebSocket ごとに1つで数が限られる）。
            let mut ops = shared.ws.ops.borrow_mut();
            let sends = ops
                .iter()
                .filter(|op| matches!(op, SocketOp::Send(..)))
                .count();
            if sends >= MAX_SOCKET_OPS {
                return Err(mlua::Error::runtime(format!(
                    "more than {MAX_SOCKET_OPS} sends in one call"
                )));
            }
            ops.push(SocketOp::Send(id, text));
            Ok(())
        };
        ws.set("send", lua.create_function(send)?)?;
        let shared = self.shared.clone();
        ws.set(
            "close",
            lua.create_function(move |_, id: u64| {
                // 同じ WebSocket を閉じる要求は1つにまとめる（送信数の上限にはカウントしない）。
                let open = shared.ws.handlers.borrow().contains_key(&id);
                let mut ops = shared.ws.ops.borrow_mut();
                if open && !ops.contains(&SocketOp::Close(id)) {
                    ops.push(SocketOp::Close(id));
                }
                Ok(())
            })?,
        )?;
        Ok(ws)
    }

    /// 前回から要求された WebSocket 接続要求（ID と URL）と操作（ホストが実行する）。
    pub fn take_sockets(&self) -> (Vec<(u64, String)>, Vec<SocketOp>) {
        (
            std::mem::take(&mut *self.shared.ws.opened.borrow_mut()),
            std::mem::take(&mut *self.shared.ws.ops.borrow_mut()),
        )
    }

    /// WebSocket `id` の知らせを渡して呼ぶ関数と引数（つながったら引数なし、受け取ったら文、閉じたら理由）。閉じたら
    /// 忘れる。その知らせを受ける関数が無いか、もう開いていなければ `None`。
    pub fn socket_event(
        &self,
        id: u64,
        event: net::websocket::Event,
    ) -> mlua::Result<Option<(Function, Value)>> {
        use net::websocket::Event;
        let handlers = match &event {
            Event::Closed(_) => self.shared.ws.handlers.borrow_mut().remove(&id),
            _ => self.shared.ws.handlers.borrow().get(&id).cloned(),
        };
        let Some(h) = handlers else {
            return Ok(None);
        };
        Ok(match event {
            Event::Open => h.on_open.map(|f| (f, Value::Nil)),
            Event::Message(text) => match h.on_message {
                Some(f) => Some((f, Value::String(self.lua.create_string(&text)?))),
                None => None,
            },
            Event::Closed(reason) => match h.on_close {
                Some(f) => Some((f, Value::String(self.lua.create_string(&reason)?))),
                None => None,
            },
        })
    }
}

/// プラグイン `key` が要求した WebSocket を開き、送信と切断の要求を渡す。イベント（接続、受信、切断）は、接続元の
/// 読み込みのまま動作していればコールバックで渡す。許可が無ければ開かず、切断イベントを（少し待ってから）渡す。
pub(crate) fn dispatch(key: &str, cx: &mut App) {
    let found = cx.try_global::<Plugins>().and_then(|plugins| {
        let plugin = plugins.list.iter().find(|p| p.key() == key)?;
        let (opened, ops) = plugin.vm.as_ref()?.take_sockets();
        Some((opened, ops, plugin.generation, may_connect(plugin, plugins)))
    });
    let Some((opened, ops, generation, allowed)) = found else {
        return;
    };
    for (id, url) in opened {
        let rx = if allowed {
            let (socket, rx) = net::websocket::connect(url);
            cx.update_global::<Plugins, _>(|plugins, _| {
                plugins
                    .sockets
                    .insert(id, (key.to_string(), generation, socket));
            });
            rx
        } else {
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            let reason = "the plugin is no longer enabled".to_string();
            let _ = tx.send(net::websocket::Event::Closed(reason));
            rx
        };
        // イベントは接続スレッドから起こさず、メインスレッドで [`SOCKET_POLL`] ごとに取得する（GPUI のタスクを
        // 別スレッドから起こさない）。1回に渡すのは [`SOCKET_EVENTS`] 件までにし、入力や描画へ戻る。拒否したものは
        // 少し待ってから切断イベントを渡す。
        let owner = key.to_string();
        cx.spawn(async move |cx| {
            if !allowed {
                cx.background_executor().timer(REFUSED_DELAY).await;
            }
            loop {
                cx.background_executor().timer(SOCKET_POLL).await;
                for _ in 0..SOCKET_EVENTS {
                    let event = match rx.try_recv() {
                        Ok(event) => event,
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
                    };
                    let closed = matches!(event, net::websocket::Event::Closed(_));
                    cx.update(|cx| {
                        if closed && cx.has_global::<Plugins>() {
                            cx.global_mut::<Plugins>().sockets.remove(&id);
                        }
                        deliver(&owner, generation, |vm| vm.socket_event(id, event), cx)
                    });
                    if closed {
                        return;
                    }
                }
            }
        })
        .detach();
    }
    cx.update_global::<Plugins, _>(|plugins, _| {
        for op in ops {
            match op {
                // 許可が無ければ送信しない（切断要求は受け付ける）。
                SocketOp::Send(id, text) if allowed => {
                    if let Some((_, _, socket)) = plugins.sockets.get(&id) {
                        socket.send(text);
                    }
                }
                SocketOp::Send(..) => {}
                SocketOp::Close(id) => {
                    if let Some((_, _, socket)) = plugins.sockets.get(&id) {
                        socket.close();
                    }
                }
            }
        }
    });
}
