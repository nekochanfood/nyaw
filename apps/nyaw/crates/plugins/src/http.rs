//! `nyaw.http`: 宣言したつなぐ先への HTTP(S) の要求。上限、Luau の口、送る処理、応答を渡すところまでをここに置く。

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::Ordering;

use gpui::{App, Global};
use mlua::{Function, Lua, Table, Value};

use crate::vm::{NEXT_TIMER, Vm};
use crate::{Plugins, REFUSED_DELAY, deliver, may_connect};

/// 1 つのプラグインが同時に送れる HTTP の要求の数と、要求のヘッダーの数と長さ（バイト）。
const MAX_REQUESTS: usize = 4;
const MAX_HEADERS: usize = 32;
const MAX_HEADER: usize = 4096;

#[derive(Default)]
pub(crate) struct State {
    /// 応答を待っている要求（ID → 応答で呼ぶ関数）と、まだホストに渡していない要求。
    waiting: RefCell<HashMap<u64, Function>>,
    queued: RefCell<Vec<(u64, net::Request)>>,
}

impl State {
    /// まだホストに渡していない要求を捨てる。
    pub(crate) fn drop_queued(&self) {
        for (id, _) in self.queued.take() {
            self.waiting.borrow_mut().remove(&id);
        }
    }
}

/// HTTP(S) のつなぐ先を宣言したプラグインにだけ、`nyaw.http` を入れる。
pub(crate) fn install(vm: &Vm, nyaw: &Table, permissions: &[String]) -> mlua::Result<()> {
    let origins = crate::manifest::origins(permissions, &["http://", "https://"]);
    if origins.is_empty() {
        return Ok(());
    }
    nyaw.set("http", vm.http(origins)?)
}

impl Vm {
    /// `nyaw.http`: 宣言したつなぐ先（`origins`。オリジン）への HTTP(S) の要求。要求は呼び終えてからホストが別の
    /// スレッドで送り、応答（か失敗）が来たら、渡された関数を呼ぶ。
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
                    // Host を変えると、許したオリジンのサーバーに、別のサイトへの要求として扱わせられる。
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

    /// 前回から頼まれた HTTP の要求（ホストが別のスレッドで送る）。
    pub fn take_requests(&self) -> Vec<(u64, net::Request)> {
        std::mem::take(&mut *self.shared.http.queued.borrow_mut())
    }

    /// 要求 `id` の結果を渡して呼ぶ関数と引数（`{ status, headers, body }` か `{ error }`）。もう待っていなければ `None`。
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

/// プラグインごとの、送っていて応答を待っている HTTP の要求の数（読み直しをまたいで数える）。
#[derive(Default)]
struct InFlight(HashMap<String, usize>);

impl Global for InFlight {}

/// プラグイン `key` が頼んだ HTTP の要求を、別のスレッドで送る。応答（か失敗）が来たら、頼んだ読み込みのまま動いていれば、
/// 渡された関数を呼ぶ（読み直したり止めたりしたら呼ばない）。
pub(crate) fn dispatch(key: &str, cx: &mut App) {
    let found = cx.try_global::<Plugins>().and_then(|plugins| {
        let plugin = plugins.list.iter().find(|p| p.key() == key)?;
        let requests = plugin.vm.as_ref()?.take_requests();
        // 送る直前に、今の許可を確かめる（ほかの nyaw が許可を取り消し、読み直す前の VM が頼んだ要求は送らない）。
        let allowed = may_connect(plugin, plugins);
        Some((requests, plugin.generation, allowed))
    });
    let Some((requests, generation, allowed)) = found else {
        return;
    };
    for (id, request) in requests {
        // 同時に送れる数は、読み直しをまたいでプラグインごとに数える（古い読み込みの通信も、終わるまで数に入れる）。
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
            // 断った失敗も、この呼び出しの中では渡さない（渡した関数がすぐ頼み直すと、同じ呼び出しの中で送る処理に
            // 戻り続けるため）。少し待ってから、ほかの応答と同じく、頼んだ読み込みのまま動いているときに渡す。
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
