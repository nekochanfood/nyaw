//! Luau の VM（1つのプラグインに1つ）と、プラグインに渡す API（`nyaw`）。API の型は `apps/nyaw/plugins/nyaw.d.luau`。
//! 呼び出しはメインスレッドで行い、1回の時間とメモリーに上限を設ける（AGENT.md の「実行モデル」）。

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use chrono::{DateTime, Datelike, Local, Timelike};
use mlua::chunk::ChunkMode;
use mlua::{FromLuaMulti, Function, IntoLuaMulti, Lua, LuaSerdeExt, Table, Value};
use preferences::WristFace;

use crate::limit::Limit;
use crate::{actions, frame, http, media, osc, storage, worker, ws};

/// 呼び出し1回（描画、ハンドラー、タイマー）の時間上限。超過したら打ち切ってエラーにする。
/// 時間は実時間で計測するため、OS がメインスレッドを止めた分も含む。停止分で正常なプラグインを止めないよう、
/// 無限ループと見なせる長さにする。
pub const CALL_BUDGET: Duration = Duration::from_millis(50);
/// 呼び出し1回がこれより長ければ、フレームを落とし得るため記録に残す。
pub const SLOW_CALL: Duration = Duration::from_millis(4);
/// 読み込み（`init.luau` の実行）の時間上限。
pub const LOAD_BUDGET: Duration = Duration::from_millis(200);
/// メインスレッドの VM が使えるメモリーの上限（バイト）。大きなヒープでは、GC の1回分と VM の破棄がフレームより長くなるので、
/// 大きなデータを使う計算は別スレッドの VM（`nyaw.worker`）で行う。
pub const MEMORY_LIMIT: usize = 128 << 20;
/// 繰り返すタイマーの最短の間隔。
const MIN_INTERVAL: f64 = 0.01;
/// 1回の呼び出しで `print` できる行数と、1行の長さ（バイト）。
const MAX_PRINTS: u32 = 100;
const MAX_PRINT: usize = 1024;
/// 1つのプラグインが同時に動かせるタイマー数（ホストがタイマーごとにタスクで待つため）。
const MAX_TIMERS: usize = 256;
/// 1つのプラグインが登録できる文字盤数と、文字盤 ID の長さ（バイト）。
const MAX_FACES: usize = 16;
/// 1つのプラグインが登録できる手首の画面数（文字盤の隣に並べ、スワイプで1枚ずつめくるため、少なくする）。
const MAX_SCREENS: usize = 4;
const MAX_FACE_ID: usize = 64;
/// 文字盤の名前の長さ（バイト。選ぶ画面に出すたびに複製するので、上限を設ける）。
const MAX_FACE_NAME: usize = 256;

/// `nyaw.ui` の要素を生成する関数。要素はただのテーブルで、ホストが検査して描画する（`tree.rs`）。
const UI: &str = include_str!("ui.luau");

/// タイマー、HTTP リクエスト、WebSocket の ID。リロードしたプラグインのタイマーと混ざらないよう、全プラグインで通し番号にする。
pub(crate) static NEXT_TIMER: AtomicU64 = AtomicU64::new(1);

/// プラグインが登録したページ。
#[derive(Clone)]
pub struct Page {
    pub title: String,
    /// 題名にする文言のキー（あれば `title` より優先し、言語を切り替えると題名も替わる）。
    pub title_key: Option<String>,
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
    /// 名前にする文言のキー（あれば `name` より優先し、言語を切り替えると名前も替わる）。
    pub name_key: Option<String>,
    /// 種類（選ぶ画面の絞り込みに使う）。
    pub kind: Option<WristFace>,
    pub render: Function,
}

/// プラグインが登録した手首の画面（`nyaw.watch.screen`）。
#[derive(Clone)]
struct Screen {
    /// プラグインの中での ID（文字盤と同じ文字）。
    id: String,
    /// 文字盤の隣に並べるか（`nyaw.watch.visible`）。
    visible: bool,
    render: Function,
}

/// 文字盤を描く時刻と、AOD から通常の表示へどこまで移ったか（`render` に渡す）。
#[derive(Debug, Clone, PartialEq)]
pub struct FaceTime {
    pub now: DateTime<Local>,
    /// 設定（12時間か24時間か）に合わせた時の数字。
    pub clock_hour: u32,
    /// 12時間の設定なら `AM` か `PM`。
    pub period: Option<&'static str>,
    /// 今の言語での日付と、曜日の無い短い日付。
    pub date: String,
    pub date_short: String,
    /// 0が AOD、1が通常の表示。
    pub awake: f32,
    /// AOD へ戻る動きか（通常の表示から始まった移り変わりか）。
    pub leaving: bool,
    /// 時針、分針、秒針の向き（12時から時計回りの周の割合。時針は分で、分針は秒で進む）。
    pub turns: [f32; 3],
}

/// 動き始めたタイマー（ホストが待ち、時間が来たら [`Vm::timer`] で呼ぶ）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Timer {
    pub id: u64,
    pub after: Duration,
    pub repeat: bool,
}

/// プラグインの関数とホストが分け合う状態。`nyaw` の機能ごとの状態は、その機能のモジュールが決める。
#[derive(Default)]
pub(crate) struct Shared {
    lang: Cell<&'static str>,
    /// 言語のコード → キー → 文言（`locales/<言語>.toml`）。
    texts: HashMap<String, HashMap<String, String>>,
    page: RefCell<Option<Page>>,
    faces: RefCell<Vec<Face>>,
    screens: RefCell<Vec<Screen>>,
    pub(crate) http: http::State,
    pub(crate) ws: ws::State,
    pub(crate) osc: osc::State,
    pub(crate) storage: storage::State,
    pub(crate) media: media::State,
    pub(crate) worker: worker::State,
    pub(crate) actions: actions::State,
    pub(crate) frame: frame::State,
    /// `nyaw.bar.visible` の値（`None` は固定に従う）と、前回から変えたか。
    bar: Cell<Option<bool>>,
    bar_changed: Cell<bool>,
    /// 描画（ページと文字盤の `render`）を呼んでいる間。
    pub(crate) rendering: Cell<bool>,
    /// `init.luau` を実行している間（文字盤と OSC のアドレスはこの間だけ登録できる）。
    pub(crate) loading: Cell<bool>,
    timers: RefCell<HashMap<u64, (Function, bool)>>,
    started: RefCell<Vec<Timer>>,
}

pub struct Vm {
    plugin: String,
    pub(crate) lua: Lua,
    limit: Limit,
    /// この呼び出しで `print` した行の数。
    printed: Rc<Cell<u32>>,
    pub(crate) shared: Rc<Shared>,
}

impl Vm {
    /// `init.luau` を実行してプラグインを動かす。`plugin` はログに載せる ID、`files` はプラグインのディレクトリーの内容、
    /// `lang` は今の言語のコード、`permissions` は宣言した権限（その権限の API だけを入れる）。
    pub fn start(
        plugin: &str,
        files: &[(String, Vec<u8>)],
        lang: &'static str,
        permissions: &[String],
        storage: BTreeMap<String, String>,
    ) -> Result<Self, String> {
        crate::freeze::check()?;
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
            storage: storage::State::new(storage),
            worker: worker::State::new(files),
            actions: actions::State::new(files),
            ..Default::default()
        });
        let lua = Lua::new();
        // 画面と操作の短い処理は JIT でほとんど速くならず、読み込みが数倍に延びる。
        lua.enable_jit(false);
        let printed = Rc::default();
        let limit = secure(&lua, plugin, MEMORY_LIMIT, &printed).map_err(|e| e.to_string())?;
        let vm = Self {
            plugin: plugin.to_string(),
            lua,
            limit,
            printed,
            shared,
        };
        vm.prepare(permissions).map_err(|e| e.to_string())?;
        vm.shared.loading.set(true);
        let loaded = vm.with_budget(LOAD_BUDGET, || {
            // ソースだけを受け付ける。形式を指定しないと、mlua はバイトコードも読み込む。Luau はバイトコードを検証せずに
            // 実行するので、細工したものでメモリーを壊され、サンドボックスの外に出られる。
            (vm.lua.load(code).set_mode(ChunkMode::Text))
                .set_name("@init.luau")
                .exec()
        });
        vm.shared.loading.set(false);
        loaded.map_err(|e| e.to_string())?;
        Ok(vm)
    }

    /// API を入れてから、グローバルを読み取り専用にする。
    fn prepare(&self, permissions: &[String]) -> mlua::Result<()> {
        self.lua.globals().set("nyaw", self.api(permissions)?)?;
        self.lua.sandbox(true)
    }

    fn api(&self, permissions: &[String]) -> mlua::Result<Table> {
        let lua = &self.lua;
        let nyaw = lua.create_table()?;
        let shared = self.shared.clone();
        nyaw.set(
            "page",
            lua.create_function(move |_, spec: Table| {
                let (title, title_key) = shared.title(&spec, "page")?;
                let icon: Option<String> = spec.get("icon")?;
                if let Some(name) = &icon {
                    crate::tree::icon(name).map_err(mlua::Error::runtime)?;
                }
                let render: Function = spec.get("render")?;
                *shared.page.borrow_mut() = Some(Page {
                    title,
                    title_key,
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
        actions::install(self, &nyaw, &bar)?;
        nyaw.set("bar", bar)?;
        nyaw.set("ui", lua.load(UI).set_name("@ui.luau").eval::<Table>()?)?;
        // 権限の要る機能は、宣言したプラグインにだけ入れる。
        storage::install(self, &nyaw)?;
        media::install(self, &nyaw, permissions)?;
        http::install(self, &nyaw, permissions)?;
        ws::install(self, &nyaw, permissions)?;
        osc::install(self, &nyaw, permissions)?;
        worker::install(self, &nyaw)?;
        frame::install(self, &nyaw, permissions)?;
        close(&nyaw)?;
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
                let name_key: Option<String> = spec.get("name_key")?;
                let name: Option<String> = spec.get("name")?;
                let name = match (&name_key, name) {
                    (Some(key), _) => shared.text(key),
                    (None, Some(name)) => name,
                    (None, None) => {
                        return Err(mlua::Error::runtime("watch face name or name_key is required"));
                    }
                };
                let kind: Option<String> = spec.get("kind")?;
                let kind = kind.map(|kind| {
                    let found = WristFace::ALL.iter().copied().find(|f| f.key() == kind);
                    found.ok_or_else(|| mlua::Error::runtime(format!("unknown watch face kind {kind:?}")))
                });
                let kind = kind.transpose()?;
                let render: Function = spec.get("render")?;
                if !valid_face_id(&id) {
                    return Err(mlua::Error::runtime(format!(
                        "watch face id {id:?} must be 1 to {MAX_FACE_ID} lowercase letters, digits or hyphens"
                    )));
                }
                let mut names = shared.texts.values().filter_map(|t| t.get(name_key.as_ref()?));
                if names.any(|n| n.len() > MAX_FACE_NAME) || name.is_empty() || name.len() > MAX_FACE_NAME {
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
                faces.push(Face { id, name, name_key, kind, render });
                Ok(())
            })?,
        )?;
        let shared = self.shared.clone();
        watch.set(
            "screen",
            lua.create_function(move |_, spec: Table| {
                let fail = |m: String| Err(mlua::Error::runtime(m));
                if !shared.loading.get() {
                    return fail("watch screens can only be registered while init.luau runs".into());
                }
                let id: String = spec.get("id")?;
                if !valid_face_id(&id) {
                    return fail(format!(
                        "watch screen id {id:?} must be 1 to {MAX_FACE_ID} lowercase letters, digits or hyphens"
                    ));
                }
                let visible: Option<bool> = spec.get("visible")?;
                let render: Function = spec.get("render")?;
                let mut screens = shared.screens.borrow_mut();
                if screens.iter().any(|s| s.id == id) {
                    return fail(format!("watch screen {id:?} is already registered"));
                }
                if screens.len() >= MAX_SCREENS {
                    return fail(format!("too many watch screens (at most {MAX_SCREENS})"));
                }
                screens.push(Screen {
                    id,
                    visible: visible.unwrap_or(true),
                    render,
                });
                Ok(())
            })?,
        )?;
        let shared = self.shared.clone();
        watch.set(
            "visible",
            lua.create_function(move |_, (id, visible): (String, bool)| {
                if shared.rendering.get() {
                    return Err(mlua::Error::runtime(
                        "nyaw.watch.visible cannot be called while rendering",
                    ));
                }
                let mut screens = shared.screens.borrow_mut();
                let screen = (screens.iter_mut().find(|s| s.id == id))
                    .ok_or_else(|| mlua::Error::runtime(format!("no watch screen {id:?}")))?;
                screen.visible = visible;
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

    fn with_budget<R>(
        &self,
        budget: Duration,
        run: impl FnOnce() -> mlua::Result<R>,
    ) -> mlua::Result<R> {
        // プラグインの関数は、読み込みも呼び出しもすべてここから実行する。
        crate::freeze::check().map_err(mlua::Error::runtime)?;
        self.printed.set(0);
        self.limit.within(budget, run)
    }

    /// この VM の文字列（ハンドラーに渡す。メモリー上限に達していれば失敗する）。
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

    /// ページの題名（`title_key` があれば、言語 `lang` のもの）。
    pub fn page_title(&self, lang: &'static str) -> Option<String> {
        let page = self.page()?;
        Some(match &page.title_key {
            Some(key) => self.shared.text_in(lang, key),
            None => page.title,
        })
    }

    /// 今並べる手首の画面の ID（登録した順）。
    pub fn screens(&self) -> Vec<String> {
        let screens = self.shared.screens.borrow();
        (screens.iter().filter(|s| s.visible))
            .map(|s| s.id.clone())
            .collect()
    }

    /// 手首の画面 `id` を描く（`render` の戻り値。その画面が無ければ `None`）。
    pub fn render_screen(&self, id: &str, lang: &'static str) -> mlua::Result<Option<Value>> {
        let render = (self.shared.screens.borrow().iter())
            .find(|s| s.id == id)
            .map(|s| s.render.clone());
        render.map(|f| self.call(&f, (), lang)).transpose()
    }

    /// 登録した文字盤。`name_key` のある文字盤の名前は、言語 `lang` のものにする。
    pub fn faces(&self, lang: &'static str) -> Vec<Face> {
        let mut faces = self.shared.faces.borrow().clone();
        self.shared.lang.set(lang);
        for face in &mut faces {
            if let Some(key) = &face.name_key {
                face.name = self.shared.text(key);
            }
        }
        faces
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
        t.set("year", at.now.year())?;
        t.set("month", at.now.month())?;
        t.set("day", at.now.day())?;
        t.set("weekday", at.now.weekday().number_from_sunday())?;
        t.set("week", at.now.iso_week().week())?;
        t.set("utc_offset", at.now.format("%:z").to_string())?;
        t.set("hour", at.now.hour())?;
        t.set("clock_hour", at.clock_hour)?;
        t.set("period", at.period)?;
        t.set("minute", at.now.minute())?;
        t.set("second", at.now.second())?;
        t.set("date", at.date.as_str())?;
        t.set("date_short", at.date_short.as_str())?;
        t.set("awake", at.awake)?;
        t.set("leaving", at.leaving)?;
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

    /// `nyaw.bar.visible` の値（`None` は固定に従う）。
    pub fn bar(&self) -> Option<bool> {
        self.shared.bar.get()
    }

    /// 送ると頼まれて、まだホストに渡していないものを捨てる（描画の中で頼まれたもの。描くたびに送らないため）。
    pub fn drop_requests(&self) {
        self.take_media_calls();
        self.shared.http.drop_queued();
        self.shared.ws.drop_queued();
        self.take_osc();
    }

    /// 描画の中で呼んでいるか（`nyaw.storage.set` と `nyaw.bar.visible` は描画の中では呼べない）。
    pub fn set_rendering(&self, rendering: bool) {
        self.shared.rendering.set(rendering);
    }

    /// 前回から `nyaw.bar.visible` を変えたか。
    pub fn take_bar_changed(&self) -> bool {
        self.shared.bar_changed.replace(false)
    }

    /// 前回から動き始めたタイマー。
    pub fn take_started(&self) -> Vec<Timer> {
        std::mem::take(&mut *self.shared.started.borrow_mut())
    }

    /// テスト用: `code` を実行する関数。
    #[cfg(test)]
    pub fn function(&self, code: &str) -> Function {
        self.lua.load(code).into_function().unwrap()
    }

    /// タイマー `id` が動いているか（停止したか、1回限りで呼び終えたものは `false`）。
    pub fn has_timer(&self, id: u64) -> bool {
        self.shared.timers.borrow().contains_key(&id)
    }

    /// 時間が来たタイマー `id` の関数（停止したか、1回限りで呼び終えたものは `None`）。
    pub fn timer(&self, id: u64) -> Option<Function> {
        let mut timers = self.shared.timers.borrow_mut();
        let (f, repeat) = timers.get(&id).cloned()?;
        if !repeat {
            timers.remove(&id);
        }
        Some(f)
    }
}

/// どの VM にも共通の設定: メモリーと時間の上限、ログに書く `print`。ファイルを読む `require` は外す。`printed` は、
/// この呼び出しで `print` した行の数（呼び出しごとに0へ戻す）。
pub(crate) fn secure(
    lua: &Lua,
    plugin: &str,
    memory: usize,
    printed: &Rc<Cell<u32>>,
) -> mlua::Result<Limit> {
    lua.set_memory_limit(memory)?;
    let limit = Limit::new(lua)?;
    let globals = lua.globals();
    let tostring: Function = globals.get("tostring")?;
    let id = plugin.to_string();
    let count = printed.clone();
    // ログに書く量を抑えるため、1回の呼び出しで出せる行数と1行の長さに上限を設ける。
    let print = lua.create_function(move |_, args: mlua::Variadic<Value>| {
        let printed = count.get();
        if printed >= MAX_PRINTS {
            return Ok(());
        }
        count.set(printed + 1);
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
    Ok(limit)
}

/// API の表 `nyaw` を、中の表も含めて読み取り専用にする（サンドボックスは標準ライブラリーとグローバルのみ閉じる）。
pub(crate) fn close(nyaw: &Table) -> mlua::Result<()> {
    for pair in nyaw.pairs::<String, Value>() {
        if let (_, Value::Table(t)) = pair? {
            t.set_readonly(true);
        }
    }
    nyaw.set_readonly(true);
    Ok(())
}

impl Shared {
    /// 登録の `spec` の題名（`title` か、文言のキー `title_key`）と、そのキー。`what` は登録するもの（エラーに書く）。
    pub(crate) fn title(&self, spec: &Table, what: &str) -> mlua::Result<(String, Option<String>)> {
        let key: Option<String> = spec.get("title_key")?;
        let title: Option<String> = spec.get("title")?;
        let title = (key.as_ref().map(|key| self.text(key)).or(title)).ok_or_else(|| {
            mlua::Error::runtime(format!("{what} title or title_key is required"))
        })?;
        Ok((title, key))
    }

    /// 言語 `lang` の文言。
    pub(crate) fn text_in(&self, lang: &'static str, key: &str) -> String {
        self.lang.set(lang);
        self.text(key)
    }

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
/// 文字盤の ID: 英小文字、数字、ハイフンで1〜[`MAX_FACE_ID`]バイト（`wrist.design` に `<プラグイン ID>/<文字盤 ID>` で書く）。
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

/// `code` が Luau のバイトコードか（[`Vm::start`] は読み込まない）。インストール前に確認し、読み込めないバージョンで動作中の
/// バージョンを置き換えないために使う。判別方法は、読み込み時に `mlua` が使う `luaL_isbytecode`（`mlua-sys`）と同じにする:
/// 先頭バイトがバージョン番号（上限 `BYTECODE_VERSION_MAX`）で、バージョンが9以上なら次のバイトが型情報のバージョン。
pub(crate) fn is_bytecode(code: &[u8]) -> bool {
    match code {
        [version, ..] if *version < b'\t' => true,
        [version, types, ..] if *version <= BYTECODE_VERSION_MAX => (1..=3).contains(types),
        _ => false,
    }
}

/// mlua-sys がバイトコードとみなす版の番号の上限（`LBC_VERSION_MAX`）。
const BYTECODE_VERSION_MAX: u8 = 14;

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

/// `nyaw.hash` と `nyaw.base64` に渡せるサイズの上限（バイト）。ネイティブ処理は時間上限で止められないため、
/// 1回の呼び出しが呼び出し時間の上限に収まるサイズにする。
const MAX_DIGEST: usize = 1 << 20;

fn check_size(data: &mlua::LuaString) -> mlua::Result<()> {
    if data.as_bytes().len() > MAX_DIGEST {
        return Err(mlua::Error::runtime(format!(
            "the data is larger than {MAX_DIGEST} bytes"
        )));
    }
    Ok(())
}

/// `nyaw.hash`: 要約（現状は SHA-256 のみ。obs-websocket の認証などに使う）。戻り値は32バイトの生のバイト列。
pub(crate) fn hash(lua: &Lua) -> mlua::Result<Table> {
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
pub(crate) fn base64(lua: &Lua) -> mlua::Result<Table> {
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

pub(crate) fn json(lua: &Lua) -> mlua::Result<Table> {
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
