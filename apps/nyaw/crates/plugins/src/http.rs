//! `nyaw.http`: 宣言した接続先への HTTP(S) リクエスト。上限、Luau のインターフェース、送信処理、応答の受け渡しをここに置く。

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::Ordering;

use gpui::{App, Global};
use mlua::{Function, Lua, Table, Value};

use crate::vm::{NEXT_TIMER, Vm};
use crate::{Plugins, REFUSED_DELAY, deliver, may_connect};

/// 1つのプラグインが同時に送れる HTTP リクエスト数と、ヘッダー数および長さの上限（バイト）。
const MAX_REQUESTS: usize = 4;
const MAX_HEADERS: usize = 32;
const MAX_HEADER: usize = 4096;

#[derive(Default)]
pub(crate) struct State {
    /// 応答待ちのリクエスト（ID → 応答で呼ぶ関数）と、まだホストに渡していないリクエスト。
    waiting: RefCell<HashMap<u64, Function>>,
    queued: RefCell<Vec<(u64, net::Request)>>,
}

impl State {
    /// まだホストに渡していないリクエストを破棄する。
    pub(crate) fn drop_queued(&self) {
        for (id, _) in self.queued.take() {
            self.waiting.borrow_mut().remove(&id);
        }
    }
}

/// HTTP(S) の接続先を宣言したプラグインにだけ、`nyaw.http` を入れる。
pub(crate) fn install(vm: &Vm, nyaw: &Table, permissions: &[String]) -> mlua::Result<()> {
    let origins = crate::manifest::origins(permissions, &["http://", "https://"]);
    if origins.is_empty() {
        return Ok(());
    }
    nyaw.set("http", vm.http(origins)?)
}

impl Vm {
    /// `nyaw.http`: 宣言した接続先（`origins`。オリジン）への HTTP(S) リクエスト。呼び出し終了後にホストが別
    /// スレッドで送信し、応答（または失敗）が届いたら渡された関数を呼ぶ。
    fn http(&self, origins: Vec<String>) -> mlua::Result<Table> {
        let lua = &self.lua;
        let http = lua.create_table()?;
        let shared = self.shared.clone();
        let request = move |_: &Lua, (spec, f): (Table, Function)| {
            let fail = |m: String| Err(mlua::Error::runtime(m));
            let url: String = spec.get("url")?;
            let allowed = crate::manifest::origin(&url, true).is_some_and(|o| origins.contains(&o));
            if !allowed {
                return fail(format!(
                    "{url:?} is not one of the origins in plugin.toml connect"
                ));
            }
            let method: Option<String> = spec.get("method")?;
            let method = method.unwrap_or_else(|| "GET".into()).to_ascii_uppercase();
            if !["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD"].contains(&method.as_str()) {
                return fail(format!("unsupported method {method:?}"));
            }
            let mut headers = Vec::new();
            if let Some(table) = spec.get::<Option<Table>>("headers")? {
                for pair in table.pairs::<String, String>() {
                    let (name, value) = pair?;
                    // `Host` を変更すると、許可したオリジンのサーバーに別サイトへのリクエストとして扱わせられる。
                    if name.eq_ignore_ascii_case("host") {
                        return fail("the Host header cannot be set".into());
                    }
                    if name.len() + value.len() > MAX_HEADER || headers.len() >= MAX_HEADERS {
                        return fail(format!(
                            "at most {MAX_HEADERS} headers of {MAX_HEADER} bytes each"
                        ));
                    }
                    headers.push((name, value));
                }
            }
            let body: Option<mlua::LuaString> = spec.get("body")?;
            let body = body.map(|b| b.as_bytes().to_vec()).unwrap_or_default();
            if body.len() > net::MAX_BODY {
                return fail(format!("the body is larger than {} bytes", net::MAX_BODY));
            }
            if shared.http.waiting.borrow().len() >= MAX_REQUESTS {
                return fail(format!("more than {MAX_REQUESTS} requests are pending"));
            }
            let id = NEXT_TIMER.fetch_add(1, Ordering::Relaxed);
            shared.http.waiting.borrow_mut().insert(id, f);
            let request = net::Request {
                method,
                url,
                headers,
                body,
            };
            shared.http.queued.borrow_mut().push((id, request));
            Ok(id)
        };
        http.set("request", lua.create_function(request)?)?;
        Ok(http)
    }

    /// 前回から要求された HTTP リクエスト（ホストが別スレッドで送信する）。
    pub fn take_requests(&self) -> Vec<(u64, net::Request)> {
        std::mem::take(&mut *self.shared.http.queued.borrow_mut())
    }

    /// リクエスト `id` の結果を渡して呼ぶ関数と引数（`{ status, headers, body }` か `{ error }`）。待機中でなければ `None`。
    pub fn response(
        &self,
        id: u64,
        result: Result<net::Response, String>,
    ) -> mlua::Result<Option<(Function, Value)>> {
        let Some(f) = self.shared.http.waiting.borrow_mut().remove(&id) else {
            return Ok(None);
        };
        let t = self.lua.create_table()?;
        match result {
            Ok(r) => {
                t.set("status", r.status)?;
                let headers = self.lua.create_table()?;
                for (name, value) in r.headers {
                    headers.set(name, value)?;
                }
                t.set("headers", headers)?;
                t.set("body", self.lua.create_string(&r.body)?)?;
            }
            Err(e) => t.set("error", e)?,
        }
        Ok(Some((f, Value::Table(t))))
    }
}

/// プラグインごとの送信中・応答待ちの HTTP リクエスト数（リロードをまたいでカウントする）。
#[derive(Default)]
struct InFlight(HashMap<String, usize>);

impl Global for InFlight {}

/// プラグイン `key` が要求した HTTP リクエストを別スレッドで送信する。応答（または失敗）が届いたら、要求元の読み込みが
/// そのまま動いていれば渡された関数を呼ぶ（リロードや停止をした場合は呼ばない）。
pub(crate) fn dispatch(key: &str, cx: &mut App) {
    let found = cx.try_global::<Plugins>().and_then(|plugins| {
        let plugin = plugins.list.iter().find(|p| p.key() == key)?;
        let requests = plugin.vm.as_ref()?.take_requests();
        // 送信直前に現在の許可を確認する（他の nyaw が許可を取り消し、リロード前の VM が要求したものは送らない）。
        let allowed = may_connect(plugin, plugins);
        Some((requests, plugin.generation, allowed))
    });
    let Some((requests, generation, allowed)) = found else {
        return;
    };
    for (id, request) in requests {
        // 同時送信数はリロードをまたいでプラグインごとにカウントする（古い読み込みの通信も完了まで含める）。
        let busy = cx
            .default_global::<InFlight>()
            .0
            .get(key)
            .copied()
            .unwrap_or(0);
        let refused = if !allowed {
            Some("the plugin is no longer enabled".to_string())
        } else if busy >= MAX_REQUESTS {
            Some(format!("more than {} requests are pending", MAX_REQUESTS))
        } else {
            None
        };
        if let Some(reason) = refused {
            // 拒否した失敗もこの呼び出しの中では渡さない（コールバックが即座に再要求すると、同じ呼び出しの中で送信処理に
            // 戻り続けるため）。少し待ってから、他の応答と同様に要求元の読み込みが動作中であれば渡す。
            let owner = key.to_string();
            cx.spawn(async move |cx| {
                cx.background_executor().timer(REFUSED_DELAY).await;
                cx.update(|cx| deliver(&owner, generation, |vm| vm.response(id, Err(reason)), cx))
            })
            .detach();
            continue;
        }
        *cx.default_global::<InFlight>()
            .0
            .entry(key.to_string())
            .or_default() += 1;
        let sent = cx
            .background_executor()
            .spawn(async move { net::http(&request) });
        let owner = key.to_string();
        cx.spawn(async move |cx| {
            let result = sent.await;
            cx.update(|cx| {
                if let Some(n) = cx.default_global::<InFlight>().0.get_mut(&owner) {
                    *n = n.saturating_sub(1);
                }
                deliver(&owner, generation, |vm| vm.response(id, result), cx);
            })
        })
        .detach();
    }
}
