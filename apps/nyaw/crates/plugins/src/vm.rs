//! Luau の VM（1 つのプラグインに 1 つ）と、プラグインに渡す API（`nyaw`）。API の型は `apps/nyaw/plugins/nyaw.d.luau`。
//! 呼び出しはメインスレッドで行い、1 回の時間とメモリーに上限を設ける（AGENT.md の「実行モデル」）。

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kernel::subsystems::net;
use mlua::{FromLuaMulti, Function, IntoLuaMulti, Lua, LuaSerdeExt, Table, Value, VmState};

/// 呼び出し 1 回（描画、ハンドラ、タイマー）の時間の上限。超えたら打ち切ってエラーにする。
/// 時間は実時間で測るので、OS がメインスレッドを止めた分も含む。止まった分で正しいプラグインを止めないよう、
/// 無限ループと見なせる長さにする。
pub const CALL_BUDGET: Duration = Duration::from_millis(50);
/// 呼び出し 1 回がこれより長ければ、フレームを落としうるので記録に残す。
pub const SLOW_CALL: Duration = Duration::from_millis(4);
/// 読み込み（`init.luau` の実行）の時間の上限。
pub const LOAD_BUDGET: Duration = Duration::from_millis(200);
/// VM が使えるメモリーの上限（バイト）。
pub const MEMORY_LIMIT: usize = 32 << 20;
/// 繰り返すタイマーの最短の間隔。
const MIN_INTERVAL: f64 = 0.01;
/// 1 回の呼び出しで `print` できる行の数と、1 行の長さ（バイト）。
const MAX_PRINTS: u32 = 100;
const MAX_PRINT: usize = 1024;
/// 1 つのプラグインが同時に動かせるタイマーの数（ホストがタイマーごとにタスクで待つため）。
const MAX_TIMERS: usize = 256;
/// 1 回の呼び出しで頼める `nyaw.media` の操作の数。
const MEDIA_CALLS: usize = 8;
/// 1 つのプラグインが同時に送れる HTTP の要求の数と、要求のヘッダーの数と長さ（バイト）。
pub(crate) const MAX_REQUESTS: usize = 4;
const MAX_HEADERS: usize = 32;
const MAX_HEADER: usize = 4096;
/// 1 つのプラグインが同時に開ける WebSocket の数と、1 回の呼び出しで頼める送信の数。1 つの文は 1 MiB まであり、
/// 頼みは Luau のメモリーの上限の外で持つので、数で量も抑える（`net` の送る側の待ち行列と同じ 16 で、16 MiB まで）。
pub(crate) const MAX_SOCKETS: usize = 4;
/// `nyaw.storage` の大きさの上限（キーと値を合わせたバイト）。
pub(crate) const MAX_STORAGE: usize = 64 * 1024;
/// 1 回の呼び出しで送れる OSC のメッセージの数（1 つ 8 KiB までなので、512 KiB まで）と、受け取るアドレスの数。
const MAX_OSC: usize = 64;
const MAX_LISTEN: usize = 64;
const MAX_SOCKET_OPS: usize = 16;

/// プラグインが開いた WebSocket の知らせを受ける関数（`nyaw.ws.connect` の `handlers`）。
#[derive(Clone, Default)]
struct SocketHandlers {
    on_open: Option<Function>,
    on_message: Option<Function>,
    on_close: Option<Function>,
}

/// プラグインが頼んだ WebSocket への操作（呼び終えてからホストが行う）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SocketOp {
    Send(u64, String),
    Close(u64),
}
/// 1 つのプラグインが登録できる文字盤の数と、文字盤の ID の長さ（バイト）。
const MAX_FACES: usize = 16;
const MAX_FACE_ID: usize = 64;
/// 文字盤の名前の長さ（バイト。選ぶ画面に出すたびに複製するので、上限を設ける）。
const MAX_FACE_NAME: usize = 256;

/// `nyaw.ui` の部品を作る関数。部品はただのテーブルで、ホストが検査して描く（`tree.rs`）。
const UI: &str = include_str!("ui.luau");

/// タイマーの ID。読み直したプラグインのタイマーと混ざらないよう、全プラグインで通しの番号にする。
static NEXT_TIMER: AtomicU64 = AtomicU64::new(1);

/// プラグインが登録したページ。
#[derive(Clone)]
pub struct Page {
    pub title: String,
    /// ランチャーとバーのボタンのアイコン（[`crate::ICONS`] の名前）。
    pub icon: Option<String>,
    pub render: Function,
}

/// プラグインが登録した文字盤（`nyaw.watch.face`）。
#[derive(Clone)]
pub struct Face {
    /// プラグインの中での ID（英小文字、数字、ハイフン）。
    pub id: String,
    /// 選ぶ画面に出す名前。
    pub name: String,
    pub render: Function,
}

/// 文字盤を描く時刻と、AOD から通常の表示へどこまで移ったか（`render` に渡す）。
#[derive(Debug, Clone, PartialEq)]
pub struct FaceTime {
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    /// 今の言語での日付。
    pub date: String,
    /// 0 が AOD、1 が通常の表示。
    pub awake: f32,
    /// 時針、分針、秒針の向き（12 時から時計回りの周の割合。時針は分で、分針は秒で進む）。
    pub turns: [f32; 3],
}

/// 動き始めたタイマー（ホストが待ち、時間が来たら [`Vm::timer`] で呼ぶ）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Timer {
    pub id: u64,
    pub after: Duration,
    pub repeat: bool,
}

#[derive(Default)]
struct Shared {
    lang: Cell<&'static str>,
    /// 言語のコード → キー → 文言（`locales/<言語>.toml`）。
    texts: HashMap<String, HashMap<String, String>>,
    page: RefCell<Option<Page>>,
    faces: RefCell<Vec<Face>>,
    /// 応答を待っている HTTP の要求（ID → 応答で呼ぶ関数）と、まだホストに渡していない要求。
    requests: RefCell<HashMap<u64, Function>>,
    sent: RefCell<Vec<(u64, net::Request)>>,
    /// 開いている WebSocket（ID → 知らせを受ける関数）と、まだホストに渡していない、開く頼み（ID と URL）と操作。
    sockets: RefCell<HashMap<u64, SocketHandlers>>,
    opened: RefCell<Vec<(u64, String)>>,
    socket_ops: RefCell<Vec<SocketOp>>,
    /// まだホストに渡していない OSC のメッセージ（送り先のサービス名と、作ったメッセージ）と、受け取るアドレス
    /// （アドレス → 受け取ったら呼ぶ関数）。
    osc: RefCell<Vec<(String, Vec<u8>)>>,
    listeners: RefCell<HashMap<String, Function>>,
    /// `nyaw.qr.on_scan` で登録した、読んだら呼ぶ関数。
    scan: RefCell<Option<Function>>,
    /// `nyaw.storage` の値（キー → 値）と、前回から変えたか（ホストが書き出す）。
    storage: RefCell<BTreeMap<String, String>>,
    storage_changed: Cell<bool>,
    /// `nyaw.bar.visible` の値（`None` は固定に従う）と、前回から変えたか。
    bar: Cell<Option<bool>>,
    bar_changed: Cell<bool>,
    /// 描画（ページと文字盤の `render`）を呼んでいる間。
    rendering: Cell<bool>,
    /// `init.luau` を実行している間（文字盤はこの間だけ登録できる）。
    loading: Cell<bool>,
    timers: RefCell<HashMap<u64, (Function, bool)>>,
    started: RefCell<Vec<Timer>>,
    /// この呼び出しで `print` した行の数。
    printed: Cell<u32>,
    /// 呼んだ時点の再生中のメディアと、頼まれた操作（`nyaw.media`）。
    media: RefCell<Option<crate::media::Snapshot>>,
    calls: RefCell<Vec<crate::media::Call>>,
}

pub struct Vm {
    plugin: String,
    lua: Lua,
    deadline: Rc<Cell<Option<Instant>>>,
    shared: Rc<Shared>,
}

impl Vm {
    /// `init.luau` を実行してプラグインを動かす。`plugin` はログに載せる ID、`files` はプラグインのフォルダーの中身、
    /// `lang` は今の言語のコード、`permissions` は宣言した権限（その権限の API だけを入れる）。
    pub fn start(
        plugin: &str,
        files: &[(String, Vec<u8>)],
        lang: &'static str,
        permissions: &[String],
        storage: BTreeMap<String, String>,
    ) -> Result<Self, String> {
        let file = |name: &str| files.iter().find(|(p, _)| p == name).map(|(_, b)| b);
        // コードの無いプラグイン（テーマだけのものなど）は、`init.luau` を置かなくてよい（何も実行しない）。
        let code: &[u8] = file("init.luau").map_or(&[], |b| b.as_slice());
        // コードが無ければ文言は使わないので、キーを展開した表は作らない（ファイルの形は検査する）。
        let texts = if code.is_empty() {
            locales(files)?;
            HashMap::new()
        } else {
            texts(files)?
        };
        let shared = Rc::new(Shared {
            lang: Cell::new(lang),
            texts,
            storage: RefCell::new(storage),
            ..Default::default()
        });
        let deadline = Rc::new(Cell::new(None));
        let lua = Lua::new();
        let vm = Self {
            plugin: plugin.to_string(),
            lua,
            deadline,
            shared,
        };
        vm.prepare(plugin, permissions).map_err(|e| e.to_string())?;
        vm.shared.loading.set(true);
        let loaded = vm.with_budget(LOAD_BUDGET, || {
            vm.lua.load(code).set_name("@init.luau").exec()
        });
        vm.shared.loading.set(false);
        loaded.map_err(|e| e.to_string())?;
        Ok(vm)
    }

    /// 上限を設け、API を入れてから、グローバルを読み取り専用にする。
    fn prepare(&self, plugin: &str, permissions: &[String]) -> mlua::Result<()> {
        let lua = &self.lua;
        lua.set_memory_limit(MEMORY_LIMIT)?;
        let deadline = self.deadline.clone();
        lua.set_interrupt(move |_| match deadline.get() {
            Some(d) if Instant::now() > d => Err(mlua::Error::runtime("time limit exceeded")),
            _ => Ok(VmState::Continue),
        });
        let globals = lua.globals();
        let tostring: Function = globals.get("tostring")?;
        let id = plugin.to_string();
        let shared = self.shared.clone();
        // ログはメインスレッドで書くので、1 回の呼び出しで出せる行と 1 行の長さに上限を設ける。
        let print = lua.create_function(move |_, args: mlua::Variadic<Value>| {
            let printed = shared.printed.get();
            if printed >= MAX_PRINTS {
                return Ok(());
            }
            shared.printed.set(printed + 1);
            let mut line = Vec::new();
            for (i, v) in args.into_iter().enumerate() {
                if i > 0 {
                    line.push(b'\t');
                }
                let text = tostring.call::<mlua::LuaString>(v)?;
                let room = MAX_PRINT.saturating_sub(line.len());
                line.extend_from_slice(&text.as_bytes()[..text.as_bytes().len().min(room)]);
                if line.len() >= MAX_PRINT {
                    break;
                }
            }
            let text = String::from_utf8_lossy(&line);
            logger::info!("plugin output", plugin = id, text = text);
            if printed + 1 == MAX_PRINTS {
                logger::info!("plugin output suppressed until the next call", plugin = id);
            }
            Ok(())
        })?;
        globals.set("print", print)?;
        // mlua の既定の require はファイルシステムを読むので外す。
        // ponytail: 複数ファイルのプラグインは未対応。プラグインのファイルだけを読む require を足せばよい。
        globals.set("require", Value::Nil)?;
        globals.set("nyaw", self.api(permissions)?)?;
        lua.sandbox(true)
    }

    fn api(&self, permissions: &[String]) -> mlua::Result<Table> {
        let lua = &self.lua;
        let nyaw = lua.create_table()?;
        let shared = self.shared.clone();
        nyaw.set(
            "page",
            lua.create_function(move |_, spec: Table| {
                let title: String = spec.get("title")?;
                let icon: Option<String> = spec.get("icon")?;
                if let Some(name) = &icon {
                    crate::tree::icon(name).map_err(mlua::Error::runtime)?;
                }
                let render: Function = spec.get("render")?;
                *shared.page.borrow_mut() = Some(Page {
                    title,
                    icon,
                    render,
                });
                Ok(())
            })?,
        )?;
        let shared = self.shared.clone();
        nyaw.set(
            "t",
            lua.create_function(move |_, key: String| Ok(shared.text(&key)))?,
        )?;
        nyaw.set("json", json(lua)?)?;
        nyaw.set("hash", hash(lua)?)?;
        nyaw.set("base64", base64(lua)?)?;
        nyaw.set("watch", self.watch()?)?;
        nyaw.set("timer", self.timers()?)?;
        nyaw.set("storage", self.storage()?)?;
        let shared = self.shared.clone();
        let bar = lua.create_table()?;
        bar.set(
            "visible",
            lua.create_function(move |_, visible: Option<bool>| {
                if shared.rendering.get() {
                    return Err(mlua::Error::runtime(
                        "nyaw.bar.visible cannot be called while rendering",
                    ));
                }
                if shared.bar.replace(visible) != visible {
                    shared.bar_changed.set(true);
                }
                Ok(())
            })?,
        )?;
        nyaw.set("bar", bar)?;
        nyaw.set("ui", lua.load(UI).set_name("@ui.luau").eval::<Table>()?)?;
        if permissions.iter().any(|p| p == crate::media::PERMISSION) {
            nyaw.set("media", self.media()?)?;
        }
        // HTTP(S) のつなぐ先を宣言したプラグインにだけ、`nyaw.http` を入れる。
        let web: Vec<String> = (permissions.iter())
            .filter_map(|p| p.strip_prefix(crate::manifest::CONNECT))
            .filter(|o| o.starts_with("http://") || o.starts_with("https://"))
            .map(str::to_string)
            .collect();
        if !web.is_empty() {
            nyaw.set("http", self.http(web)?)?;
        }
        // WebSocket のつなぐ先を宣言したプラグインにだけ、`nyaw.ws` を入れる。
        let sockets: Vec<String> = (permissions.iter())
            .filter_map(|p| p.strip_prefix(crate::manifest::CONNECT))
            .filter(|o| o.starts_with("ws://") || o.starts_with("wss://"))
            .map(str::to_string)
            .collect();
        if !sockets.is_empty() {
            nyaw.set("ws", self.ws(sockets)?)?;
        }
        // `[oscquery]` を書いたプラグインにだけ、`nyaw.osc` を入れる。
        if permissions.iter().any(|p| p == crate::manifest::OSCQUERY) {
            let patterns: Vec<String> = (permissions.iter())
                .filter_map(|p| p.strip_prefix(crate::manifest::OSC_SEND))
                .map(str::to_string)
                .collect();
            nyaw.set("osc", self.osc(patterns)?)?;
        }
        if permissions.iter().any(|p| p == crate::qr::PERMISSION) {
            nyaw.set("qr", self.qr()?)?;
        }
        // sandbox は標準ライブラリとグローバルだけを読み取り専用にするので、API の表は自分で閉じる。
        for pair in nyaw.pairs::<String, Value>() {
            if let (_, Value::Table(t)) = pair? {
                t.set_readonly(true);
            }
        }
        nyaw.set_readonly(true);
        Ok(nyaw)
    }

    /// `nyaw.watch`: 文字盤の登録。
    fn watch(&self) -> mlua::Result<Table> {
        let lua = &self.lua;
        let watch = lua.create_table()?;
        let shared = self.shared.clone();
        watch.set(
            "face",
            lua.create_function(move |_, spec: Table| {
                // 読み込みの後に増えると、選ぶ画面と腕時計が知らないままになるので、読み込みの間だけ受け付ける。
                if !shared.loading.get() {
                    return Err(mlua::Error::runtime(
                        "watch faces can only be registered while init.luau runs",
                    ));
                }
                let id: String = spec.get("id")?;
                let name: String = spec.get("name")?;
                let render: Function = spec.get("render")?;
                if !valid_face_id(&id) {
                    return Err(mlua::Error::runtime(format!(
                        "watch face id {id:?} must be 1 to {MAX_FACE_ID} lowercase letters, digits or hyphens"
                    )));
                }
                if name.is_empty() || name.len() > MAX_FACE_NAME {
                    return Err(mlua::Error::runtime(format!(
                        "watch face name must be 1 to {MAX_FACE_NAME} bytes"
                    )));
                }
                let mut faces = shared.faces.borrow_mut();
                if faces.iter().any(|f| f.id == id) {
                    return Err(mlua::Error::runtime(format!("watch face {id:?} is already registered")));
                }
                if faces.len() >= MAX_FACES {
                    return Err(mlua::Error::runtime(format!("too many watch faces (at most {MAX_FACES})")));
                }
                faces.push(Face { id, name, render });
                Ok(())
            })?,
        )?;
        Ok(watch)
    }

    fn timers(&self) -> mlua::Result<Table> {
        let lua = &self.lua;
        let timer = lua.create_table()?;
        for (name, repeat) in [("after", false), ("every", true)] {
            let shared = self.shared.clone();
            let start = move |_: &Lua, (seconds, f): (f64, Function)| {
                if !seconds.is_finite() || seconds < 0.0 {
                    return Err(mlua::Error::runtime("seconds must be a finite number >= 0"));
                }
                let seconds = if repeat {
                    seconds.max(MIN_INTERVAL)
                } else {
                    seconds
                };
                let after = Duration::try_from_secs_f64(seconds)
                    .map_err(|_| mlua::Error::runtime("seconds is too large"))?;
                if shared.timers.borrow().len() >= MAX_TIMERS {
                    return Err(mlua::Error::runtime(format!(
                        "more than {MAX_TIMERS} timers are running"
                    )));
                }
                let id = NEXT_TIMER.fetch_add(1, Ordering::Relaxed);
                shared.timers.borrow_mut().insert(id, (f, repeat));
                shared
                    .started
                    .borrow_mut()
                    .push(Timer { id, after, repeat });
                Ok(id)
            };
            timer.set(name, lua.create_function(start)?)?;
        }
        let shared = self.shared.clone();
        timer.set(
            "cancel",
            lua.create_function(move |_, id: u64| {
                shared.timers.borrow_mut().remove(&id);
                // まだホストに渡していなければ、渡す分からも除く（待つタスクを作らない）。
                shared.started.borrow_mut().retain(|t| t.id != id);
                Ok(())
            })?,
        )?;
        Ok(timer)
    }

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
            if shared.requests.borrow().len() >= MAX_REQUESTS {
                return fail(format!("more than {MAX_REQUESTS} requests are pending"));
            }
            let id = NEXT_TIMER.fetch_add(1, Ordering::Relaxed);
            shared.requests.borrow_mut().insert(id, f);
            let request = net::Request {
                method,
                url,
                headers,
                body,
            };
            shared.sent.borrow_mut().push((id, request));
            Ok(id)
        };
        http.set("request", lua.create_function(request)?)?;
        Ok(http)
    }

    /// 前回から頼まれた HTTP の要求（ホストが別のスレッドで送る）。
    pub fn take_requests(&self) -> Vec<(u64, net::Request)> {
        std::mem::take(&mut *self.shared.sent.borrow_mut())
    }

    /// まだ送っていない要求と、まだ開いていない WebSocket と、その操作を捨てる（描画の中で頼まれたもの。描くたびに
    /// 送らないため）。
    pub fn drop_requests(&self) {
        let dropped = self.take_requests();
        let mut waiting = self.shared.requests.borrow_mut();
        for (id, _) in dropped {
            waiting.remove(&id);
        }
        self.take_osc();
        let (opened, _) = self.take_sockets();
        let mut sockets = self.shared.sockets.borrow_mut();
        for (id, _) in opened {
            sockets.remove(&id);
        }
    }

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
            // OSC のアドレスの、パターンに使う文字は書けない（受け取るアドレスそのものを書く）。
            // 空の区切り（`//` や末尾の `/`）も書けない（HTTP の木に載せる道と、受け取って比べるアドレスをそろえる）。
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
            let mut listeners = shared.listeners.borrow_mut();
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
            // 名前とアドレスも、長さを確かめてから写す（サービス名は mDNS の上限の 63 バイトまで）。
            if service.as_bytes().len() > 63 || address.as_bytes().len() > net::osc::MAX_PACKET {
                return fail("the service name or the address is too long".into());
            }
            let (service, address) = (service.to_str()?.to_string(), address.to_str()?.to_string());
            if !(patterns.iter()).any(|p| crate::manifest::service_matches(p, &service)) {
                return fail(format!(
                    "{service:?} is not one of the services in plugin.toml oscquery.send"
                ));
            }
            // 引数を Rust の値に写す前に、メッセージの大きさ（アドレス、種類の並び、引数。埋める分も含む）を数え、上限を
            // 超えたらやめる（同じ大きな文字列を何度も並べても、上限の分しか写さない）。
            let pad = |n: usize| (n / 4 + 1) * 4;
            // 種類の並びは `,` と引数ごとの 1 文字を、まとめて 4 バイトの境目まで埋める。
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
                    // `{ int = n }` は 32 ビットの整数（数はすべて浮動小数点数で送るため）。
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
            let mut queued = shared.osc.borrow_mut();
            if queued.len() >= MAX_OSC {
                return fail(format!("more than {MAX_OSC} OSC messages in one call"));
            }
            queued.push((service, packet));
            Ok(())
        };
        osc.set("send", lua.create_function(send)?)?;
        Ok(osc)
    }

    /// `nyaw.qr`: 両手のグリップの枠の中の QR コードを読む。`on_scan` は読み込みの間だけ登録できる。
    fn qr(&self) -> mlua::Result<Table> {
        let lua = &self.lua;
        let qr = lua.create_table()?;
        let shared = self.shared.clone();
        qr.set(
            "on_scan",
            lua.create_function(move |_, f: Function| {
                if !shared.loading.get() {
                    return Err(mlua::Error::runtime(
                        "nyaw.qr.on_scan can only be called while init.luau runs",
                    ));
                }
                *shared.scan.borrow_mut() = Some(f);
                Ok(())
            })?,
        )?;
        qr.set(
            "available",
            lua.create_function(|_, ()| Ok(crate::qr::available()))?,
        )?;
        Ok(qr)
    }

    /// `nyaw.qr.on_scan` で登録したか。
    pub fn scans(&self) -> bool {
        self.shared.scan.borrow().is_some()
    }

    /// 読んだ結果（文字か、読めなかった理由）を渡して呼ぶ関数と引数。登録していなければ `None`。
    pub fn scanned(
        &self,
        result: &Result<String, String>,
    ) -> mlua::Result<Option<(Function, Value)>> {
        let Some(f) = self.shared.scan.borrow().clone() else {
            return Ok(None);
        };
        let t = self.lua.create_table()?;
        match result {
            Ok(text) => t.set("text", self.lua.create_string(text)?)?,
            Err(e) => t.set("error", self.lua.create_string(e)?)?,
        }
        Ok(Some((f, Value::Table(t))))
    }

    /// `nyaw.osc.listen` で登録した、受け取るアドレス。
    pub fn osc_addresses(&self) -> Vec<String> {
        let mut list: Vec<String> = self.shared.listeners.borrow().keys().cloned().collect();
        list.sort();
        list
    }

    /// 受け取った OSC のメッセージを渡して呼ぶ関数と引数（引数の配列。整数も数になる）。登録していなければ `None`。
    pub fn osc_message(
        &self,
        address: &str,
        args: Vec<net::osc::Arg>,
    ) -> mlua::Result<Option<(Function, Value)>> {
        let Some(f) = self.shared.listeners.borrow().get(address).cloned() else {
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

    /// 前回から頼まれた OSC のメッセージ（送り先のサービス名と、作ったメッセージ。ホストが別のスレッドで送る）。
    pub fn take_osc(&self) -> Vec<(String, Vec<u8>)> {
        std::mem::take(&mut *self.shared.osc.borrow_mut())
    }

    /// `nyaw.ws`: 宣言したつなぐ先（`origins`）への WebSocket。開く頼みと送信は、呼び終えてからホストが行い、知らせ
    /// （つながった、受け取った、閉じた）が来たら、`handlers` の関数を呼ぶ。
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
            // 関数は、`sockets` を借りる前に取り出す（`handlers` の `__index` が WebSocket の操作を呼んでも、
            // 借りたままにしない）。数の上限は、取り出した後に確かめる。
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
            let mut sockets = shared.sockets.borrow_mut();
            if sockets.len() >= MAX_SOCKETS {
                return fail(format!("more than {MAX_SOCKETS} sockets are open"));
            }
            let id = NEXT_TIMER.fetch_add(1, Ordering::Relaxed);
            sockets.insert(id, handlers);
            drop(sockets);
            shared.opened.borrow_mut().push((id, url));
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
            if !shared.sockets.borrow().contains_key(&id) {
                return Ok(());
            }
            // 上限は送信の数だけに数える（閉じる頼みは WebSocket ごとに 1 つで、数は限られる）。
            let mut ops = shared.socket_ops.borrow_mut();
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
                // 同じ WebSocket を閉じる頼みは 1 つにまとめる（送信の数の上限には数えない）。
                let open = shared.sockets.borrow().contains_key(&id);
                let mut ops = shared.socket_ops.borrow_mut();
                if open && !ops.contains(&SocketOp::Close(id)) {
                    ops.push(SocketOp::Close(id));
                }
                Ok(())
            })?,
        )?;
        Ok(ws)
    }

    /// 前回から頼まれた、WebSocket を開く頼み（ID と URL）と操作（ホストが行う）。
    pub fn take_sockets(&self) -> (Vec<(u64, String)>, Vec<SocketOp>) {
        (
            std::mem::take(&mut *self.shared.opened.borrow_mut()),
            std::mem::take(&mut *self.shared.socket_ops.borrow_mut()),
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
            Event::Closed(_) => self.shared.sockets.borrow_mut().remove(&id),
            _ => self.shared.sockets.borrow().get(&id).cloned(),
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

    /// 要求 `id` の結果を渡して呼ぶ関数と引数（`{ status, headers, body }` か `{ error }`）。もう待っていなければ `None`。
    pub fn response(
        &self,
        id: u64,
        result: Result<net::Response, String>,
    ) -> mlua::Result<Option<(Function, Value)>> {
        let Some(f) = self.shared.requests.borrow_mut().remove(&id) else {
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

    /// `nyaw.media`: 再生中のメディアを読み、操作を頼む（操作は呼び終えてからホストが行う）。
    fn media(&self) -> mlua::Result<Table> {
        use crate::media::Call;
        use kernel::subsystems::media::Command;
        let lua = &self.lua;
        let media = lua.create_table()?;
        let shared = self.shared.clone();
        media.set(
            "current",
            lua.create_function(move |lua, ()| {
                let Some(m) = shared.media.borrow().clone() else {
                    return Ok(Value::Nil);
                };
                let now = &m.now;
                let app = lua.create_table()?;
                app.set("name", now.app.name.as_str())?;
                app.set("can_open", m.can_open)?;
                let controls = lua.create_table()?;
                controls.set("play_pause", now.controls.play_pause)?;
                controls.set("next", now.controls.next)?;
                controls.set("previous", now.controls.previous)?;
                controls.set("seek", now.controls.seek && now.duration.is_some())?;
                let t = lua.create_table()?;
                t.set("title", now.title.as_str())?;
                t.set("artist", now.artist.as_str())?;
                t.set("album", now.album.as_str())?;
                t.set("playing", now.playing)?;
                t.set("position", m.position.as_secs_f64())?;
                t.set("duration", now.duration.map(|d| d.as_secs_f64()))?;
                t.set("light", now.light)?;
                t.set("sessions", now.sessions)?;
                t.set("app", app)?;
                t.set("controls", controls)?;
                Ok(Value::Table(t))
            })?,
        )?;
        // 1 回の呼び出しで頼める操作は MEDIA_CALLS 件まで（超えるとエラー）。
        let push = |shared: &Rc<Shared>, call: Call| {
            let mut calls = shared.calls.borrow_mut();
            if calls.len() >= MEDIA_CALLS {
                return Err(mlua::Error::runtime(format!(
                    "more than {MEDIA_CALLS} nyaw.media actions in one call"
                )));
            }
            calls.push(call);
            Ok(())
        };
        let simple = [
            ("play_pause", Command::PlayPause),
            ("next", Command::Next),
            ("previous", Command::Previous),
        ];
        for (name, command) in simple {
            let shared = self.shared.clone();
            media.set(
                name,
                lua.create_function(move |_, ()| push(&shared, Call::Command(command)))?,
            )?;
        }
        let shared = self.shared.clone();
        media.set(
            "seek",
            lua.create_function(move |_, seconds: f64| {
                let to = Duration::try_from_secs_f64(seconds)
                    .map_err(|_| mlua::Error::runtime("seconds must be a finite number >= 0"))?;
                push(&shared, Call::Command(Command::Seek(to)))
            })?,
        )?;
        let shared = self.shared.clone();
        media.set(
            "switch",
            lua.create_function(move |_, forward: bool| {
                push(&shared, Call::Command(Command::Switch(forward)))
            })?,
        )?;
        let shared = self.shared.clone();
        media.set(
            "open_app",
            lua.create_function(move |_, ()| push(&shared, Call::OpenApp))?,
        )?;
        Ok(media)
    }

    /// 次の呼び出しで `nyaw.media.current` が返す、再生中のメディア。呼び出しの前に呼び、前の呼び出し（読み込みを含む）で
    /// 頼まれて残った操作を捨てる。操作は、頼んだ呼び出しのものとして扱うためである。
    pub fn set_media(&self, media: Option<crate::media::Snapshot>) {
        *self.shared.media.borrow_mut() = media;
        self.shared.calls.borrow_mut().clear();
    }

    /// この呼び出しで頼まれた `nyaw.media` の操作。
    pub fn take_media_calls(&self) -> Vec<crate::media::Call> {
        std::mem::take(&mut *self.shared.calls.borrow_mut())
    }

    fn with_budget<R>(
        &self,
        budget: Duration,
        run: impl FnOnce() -> mlua::Result<R>,
    ) -> mlua::Result<R> {
        self.deadline.set(Some(Instant::now() + budget));
        self.shared.printed.set(0);
        let result = run();
        self.deadline.set(None);
        result
    }

    /// この VM の文字列（ハンドラに渡す。メモリーの上限に達していれば失敗する）。
    pub fn text(&self, text: &str) -> mlua::Result<Value> {
        Ok(Value::String(self.lua.create_string(text)?))
    }

    /// `f` を時間の上限付きで呼ぶ。`lang` は [`Self::t`] に使う今の言語のコード。
    pub fn call<R: FromLuaMulti>(
        &self,
        f: &Function,
        args: impl IntoLuaMulti,
        lang: &'static str,
    ) -> mlua::Result<R> {
        self.shared.lang.set(lang);
        let begin = Instant::now();
        let result = self.with_budget(CALL_BUDGET, || f.call(args));
        let took = begin.elapsed();
        if took > SLOW_CALL {
            logger::warn!(
                "slow plugin call",
                plugin = self.plugin,
                ms = took.as_secs_f64() * 1000.0
            );
        }
        result
    }

    pub fn page(&self) -> Option<Page> {
        self.shared.page.borrow().clone()
    }

    pub fn faces(&self) -> Vec<Face> {
        self.shared.faces.borrow().clone()
    }

    /// 文字盤 `id` を、時刻 `at` で描く（`render` の戻り値。その文字盤が無ければ `None`）。
    pub fn render_face(
        &self,
        id: &str,
        at: &FaceTime,
        lang: &'static str,
    ) -> mlua::Result<Option<Value>> {
        let Some(face) = self
            .shared
            .faces
            .borrow()
            .iter()
            .find(|f| f.id == id)
            .cloned()
        else {
            return Ok(None);
        };
        let t = self.lua.create_table()?;
        t.set("hour", at.hour)?;
        t.set("minute", at.minute)?;
        t.set("second", at.second)?;
        t.set("date", at.date.as_str())?;
        t.set("awake", at.awake)?;
        let turns = self.lua.create_table()?;
        let [hour, minute, second] = at.turns;
        turns.set("hour", hour)?;
        turns.set("minute", minute)?;
        turns.set("second", second)?;
        turns.set_readonly(true);
        t.set("turns", turns)?;
        t.set_readonly(true);
        self.call(&face.render, t, lang).map(Some)
    }

    /// 前回から動き始めたタイマー。
    /// `nyaw.storage`: プラグインごとに残す文字列（キー 1〜128 バイト、合わせて [`MAX_STORAGE`] まで）。書いた値は、
    /// 呼び終えてからホストがファイルに書く。
    fn storage(&self) -> mlua::Result<Table> {
        let lua = &self.lua;
        let storage = lua.create_table()?;
        let shared = self.shared.clone();
        storage.set(
            "get",
            lua.create_function(move |_, key: String| {
                Ok(shared.storage.borrow().get(&key).cloned())
            })?,
        )?;
        let shared = self.shared.clone();
        let set = move |_: &Lua, (key, value): (mlua::LuaString, Option<mlua::LuaString>)| {
            // 描画の中で変えても、描き終えたときには書かないので、受け付けない。
            if shared.rendering.get() {
                return Err(mlua::Error::runtime(
                    "nyaw.storage.set cannot be called while rendering",
                ));
            }
            let key_len = key.as_bytes().len();
            if key_len == 0 || key_len > 128 {
                return Err(mlua::Error::runtime("a storage key must be 1 to 128 bytes"));
            }
            let key = key.to_str()?.to_string();
            let mut map = shared.storage.borrow_mut();
            let used: usize = (map.iter())
                .filter(|(k, _)| **k != key)
                .map(|(k, v)| k.len() + v.len())
                .sum();
            match value {
                Some(value) => {
                    if used + key.len() + value.as_bytes().len() > MAX_STORAGE {
                        return Err(mlua::Error::runtime(format!(
                            "the storage is larger than {MAX_STORAGE} bytes"
                        )));
                    }
                    let value = value.to_str()?.to_string();
                    if map.get(&key) != Some(&value) {
                        map.insert(key, value);
                        shared.storage_changed.set(true);
                    }
                }
                None => {
                    if map.remove(&key).is_some() {
                        shared.storage_changed.set(true);
                    }
                }
            }
            Ok(())
        };
        storage.set("set", lua.create_function(set)?)?;
        Ok(storage)
    }

    /// 前回から変えた `nyaw.storage` の値（変えていなければ `None`）。
    pub fn take_storage(&self) -> Option<BTreeMap<String, String>> {
        self.shared
            .storage_changed
            .replace(false)
            .then(|| self.shared.storage.borrow().clone())
    }

    /// `nyaw.bar.visible` の値（`None` は固定に従う）。
    pub fn bar(&self) -> Option<bool> {
        self.shared.bar.get()
    }

    /// 書けなかった `nyaw.storage` の値を、次の呼び出しの後にもう一度書かせる。
    pub fn retry_storage(&self) {
        self.shared.storage_changed.set(true);
    }

    /// 描画の中で呼んでいるか（`nyaw.storage.set` と `nyaw.bar.visible` は描画の中では呼べない）。
    pub fn set_rendering(&self, rendering: bool) {
        self.shared.rendering.set(rendering);
    }

    /// 前回から `nyaw.bar.visible` を変えたか。
    pub fn take_bar_changed(&self) -> bool {
        self.shared.bar_changed.replace(false)
    }

    pub fn take_started(&self) -> Vec<Timer> {
        std::mem::take(&mut *self.shared.started.borrow_mut())
    }

    /// テスト用: `code` を実行する関数。
    #[cfg(test)]
    pub fn function(&self, code: &str) -> Function {
        self.lua.load(code).into_function().unwrap()
    }

    /// タイマー `id` が動いているか（止めたか、1 回限りで呼び終えたものは `false`）。
    pub fn has_timer(&self, id: u64) -> bool {
        self.shared.timers.borrow().contains_key(&id)
    }

    /// 時間が来たタイマー `id` の関数（止めたか、1 回限りで呼び終えたものは `None`）。
    pub fn timer(&self, id: u64) -> Option<Function> {
        let mut timers = self.shared.timers.borrow_mut();
        let (f, repeat) = timers.get(&id).cloned()?;
        if !repeat {
            timers.remove(&id);
        }
        Some(f)
    }
}

impl Shared {
    /// 今の言語の文言。無ければ英語、それも無ければキーそのもの。
    fn text(&self, key: &str) -> String {
        [self.lang.get(), "en"]
            .iter()
            .find_map(|l| self.texts.get(*l)?.get(key))
            .cloned()
            .unwrap_or_else(|| key.to_string())
    }
}

/// 入れ子のテーブルを、`a.b` のようにドットでつないだキーにする。
/// 文字盤の ID: 英小文字、数字、ハイフンで 1〜[`MAX_FACE_ID`] バイト（`wrist.design` に `<プラグインの ID>/<文字盤の ID>` で書く）。
fn valid_face_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_FACE_ID
        && (id.bytes()).all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// プラグインの文言（`locales/<言語>.toml`）: 言語のコード → キー → 文言。読めないファイルがあれば理由を返す。
fn texts(files: &[(String, Vec<u8>)]) -> Result<HashMap<String, HashMap<String, String>>, String> {
    let mut texts = HashMap::new();
    for (lang, table) in locales(files)? {
        let mut flat = HashMap::new();
        flatten("", &table, &mut flat);
        texts.insert(lang.to_string(), flat);
    }
    Ok(texts)
}

/// 文言のファイル（`locales/<言語>.toml`）を TOML として読む（言語のコードと表）。読めないファイルがあれば理由を返す。
/// パッケージのインストールは、置き換える前にこれだけを呼ぶ（キーを展開して文言の表は作らない。展開は共通の接頭辞を
/// 項目ごとに複製するので、動かすと決めていないパッケージのために大きな表を作らないため）。
pub(crate) fn locales(files: &[(String, Vec<u8>)]) -> Result<Vec<(&str, toml::Table)>, String> {
    let mut out = Vec::new();
    for (path, bytes) in files {
        let Some(lang) = path
            .strip_prefix("locales/")
            .and_then(|p| p.strip_suffix(".toml"))
        else {
            continue;
        };
        let text = std::str::from_utf8(bytes).map_err(|_| format!("{path}: not UTF-8"))?;
        let table: toml::Table = toml::from_str(text).map_err(|e| format!("{path}: {e}"))?;
        out.push((lang, table));
    }
    Ok(out)
}

fn flatten(prefix: &str, table: &toml::Table, out: &mut HashMap<String, String>) {
    for (k, v) in table {
        let key = if prefix.is_empty() {
            k.clone()
        } else {
            format!("{prefix}.{k}")
        };
        match v {
            toml::Value::Table(t) => flatten(&key, t, out),
            toml::Value::String(s) => {
                out.insert(key, s.clone());
            }
            other => {
                out.insert(key, other.to_string());
            }
        }
    }
}

/// `nyaw.hash` と `nyaw.base64` に渡せる大きさの上限（バイト）。ネイティブの処理は時間の上限で止められないので、
/// 1 回の呼び出しが呼び出しの時間の上限に収まる大きさにする。
const MAX_DIGEST: usize = 1 << 20;

fn check_size(data: &mlua::LuaString) -> mlua::Result<()> {
    if data.as_bytes().len() > MAX_DIGEST {
        return Err(mlua::Error::runtime(format!(
            "the data is larger than {MAX_DIGEST} bytes"
        )));
    }
    Ok(())
}

/// `nyaw.hash`: 要約（今は SHA-256 だけ。obs-websocket の認証などに使う）。戻り値は 32 バイトの生のバイト列。
fn hash(lua: &Lua) -> mlua::Result<Table> {
    use sha2::Digest;
    let t = lua.create_table()?;
    t.set(
        "sha256",
        lua.create_function(|lua, data: mlua::LuaString| {
            check_size(&data)?;
            lua.create_string(sha2::Sha256::digest(data.as_bytes()))
        })?,
    )?;
    Ok(t)
}

/// `nyaw.base64`: Base64（標準の文字と埋め字）。
fn base64(lua: &Lua) -> mlua::Result<Table> {
    use ::base64::Engine;
    use ::base64::engine::general_purpose::STANDARD as engine;
    let t = lua.create_table()?;
    t.set(
        "encode",
        lua.create_function(|_, data: mlua::LuaString| {
            check_size(&data)?;
            Ok(engine.encode(data.as_bytes()))
        })?,
    )?;
    t.set(
        "decode",
        lua.create_function(|lua, text: mlua::LuaString| {
            check_size(&text)?;
            match engine.decode(text.as_bytes()) {
                Ok(bytes) => Ok(Value::String(lua.create_string(bytes)?)),
                Err(_) => Ok(Value::Nil),
            }
        })?,
    )?;
    Ok(t)
}

fn json(lua: &Lua) -> mlua::Result<Table> {
    let json = lua.create_table()?;
    json.set(
        "encode",
        lua.create_function(|lua, v: Value| {
            let value: serde_json::Value = lua.from_value(v)?;
            serde_json::to_string(&value).map_err(mlua::Error::external)
        })?,
    )?;
    json.set(
        "decode",
        lua.create_function(|lua, text: String| {
            let value: serde_json::Value =
                serde_json::from_str(&text).map_err(mlua::Error::external)?;
            lua.to_value(&value)
        })?,
    )?;
    Ok(json)
}

#[cfg(test)]
mod tests;
