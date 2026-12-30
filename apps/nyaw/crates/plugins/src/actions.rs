//! ユーザーの操作に応えて行うこと（`nyaw.bar.button`、`nyaw.dashboard`、`nyaw.clipboard`、`nyaw.open_url`、`nyaw.sound`）と、
//! それを要求する関数。パネルを開いたりコピーしたりできるのは、ボタンなどを押したときに呼ばれた関数だけにする。プラグインが、
//! ユーザーの操作と関係なく画面を出したり、クリップボードを書き換えたりできないようにするためである。

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{App, Global};
use kernel::audio::Sound;
use kernel::{PanelCommand, PanelId};
use mlua::{Function, Table, Value};

use crate::vm::{Shared, Vm};
use crate::{Plugins, call, frame, hud};

/// 1回の呼び出しで要求できる数。
const MAX_ACTIONS: usize = 16;
/// コピーできる文字の長さと、開ける URL の長さ（バイト）。
const MAX_COPY: usize = 64 << 10;
const MAX_URL: usize = 4096;
/// 音のファイルの大きさの上限（バイト）。
const MAX_SOUND: usize = 4 << 20;

/// 要求。呼び終えてから行う。
pub(crate) enum Action {
    HideDashboard,
    Copy(String, Option<Function>),
    OpenUrl(String),
    OpenHud(Function),
    CloseHud,
    StartFrame(frame::Handlers),
    StopFrame,
    Play(Arc<[u8]>),
}

/// バーのボタン（`nyaw.bar.button`）。
#[derive(Clone)]
pub(crate) struct Button {
    pub(crate) title: String,
    pub(crate) title_key: Option<String>,
    pub(crate) icon: Option<String>,
    /// ランチャーの後に置く。
    pub(crate) last: bool,
    on_press: Function,
}

#[derive(Default)]
pub(crate) struct State {
    queue: RefCell<Vec<Action>>,
    /// ユーザーの操作で呼んでいる間。
    pressed: Cell<bool>,
    /// ダッシュボードを開いているか（呼ぶ前にホストが渡す）と、変わったら呼ぶ関数。
    dashboard_open: Cell<bool>,
    dashboard_changed: RefCell<Option<Function>>,
    button: RefCell<Option<Button>>,
    /// 音のファイル（プラグインの `.wav`）。
    sounds: HashMap<String, Arc<[u8]>>,
}

impl State {
    pub(crate) fn new(files: &[(String, Vec<u8>)]) -> Self {
        let sounds = (files.iter())
            .filter(|(path, bytes)| path.ends_with(".wav") && bytes.len() <= MAX_SOUND)
            .map(|(path, bytes)| (path.clone(), bytes.as_slice().into()))
            .collect();
        Self {
            sounds,
            ..Self::default()
        }
    }

    /// `action` を要求する。`name` は API の名前（エラーに書く）、`press` はユーザーの操作が要るか。
    pub(crate) fn push(
        &self,
        shared: &Shared,
        name: &str,
        press: bool,
        action: Action,
    ) -> mlua::Result<()> {
        let fail = |m: String| Err(mlua::Error::runtime(m));
        if shared.rendering.get() || shared.loading.get() {
            return fail(format!(
                "{name} cannot be called while rendering or loading"
            ));
        }
        if press && !self.pressed.get() {
            return fail(format!(
                "{name} can only be called when the user presses something"
            ));
        }
        let mut queue = self.queue.borrow_mut();
        if queue.len() >= MAX_ACTIONS {
            return fail(format!("more than {MAX_ACTIONS} actions in one call"));
        }
        queue.push(action);
        Ok(())
    }
}

/// 権限の要らないものを `nyaw` に入れる。`bar` は `nyaw.bar`。
pub(crate) fn install(vm: &Vm, nyaw: &Table, bar: &Table) -> mlua::Result<()> {
    let lua = &vm.lua;
    let simple = |name: &'static str, press: bool, action: fn() -> Action| {
        let shared = vm.shared.clone();
        lua.create_function(move |_, ()| shared.actions.push(&shared, name, press, action()))
    };
    let shared = vm.shared.clone();
    bar.set(
        "button",
        lua.create_function(move |_, spec: Table| {
            if !shared.loading.get() {
                return Err(mlua::Error::runtime(
                    "the bar button can only be registered while init.luau runs",
                ));
            }
            let (title, title_key) = shared.title(&spec, "bar button")?;
            let icon: Option<String> = spec.get("icon")?;
            if let Some(name) = &icon {
                crate::tree::icon(name).map_err(mlua::Error::runtime)?;
            }
            let last: Option<bool> = spec.get("last")?;
            *shared.actions.button.borrow_mut() = Some(Button {
                title,
                title_key,
                icon,
                last: last.unwrap_or(false),
                on_press: spec.get("on_press")?,
            });
            Ok(())
        })?,
    )?;

    let dashboard = lua.create_table()?;
    let shared = vm.shared.clone();
    let is_open = lua.create_function(move |_, ()| Ok(shared.actions.dashboard_open.get()))?;
    dashboard.set("is_open", is_open)?;
    let hide = simple("nyaw.dashboard.hide", true, || Action::HideDashboard)?;
    dashboard.set("hide", hide)?;
    let shared = vm.shared.clone();
    dashboard.set(
        "on_change",
        lua.create_function(move |_, f: Option<Function>| {
            *shared.actions.dashboard_changed.borrow_mut() = f;
            Ok(())
        })?,
    )?;
    nyaw.set("dashboard", dashboard)?;

    let hud = lua.create_table()?;
    let shared = vm.shared.clone();
    hud.set(
        "open",
        lua.create_function(move |_, render: Function| {
            let action = Action::OpenHud(render);
            shared.actions.push(&shared, "nyaw.hud.open", true, action)
        })?,
    )?;
    hud.set(
        "close",
        simple("nyaw.hud.close", false, || Action::CloseHud)?,
    )?;
    nyaw.set("hud", hud)?;

    let clipboard = lua.create_table()?;
    let shared = vm.shared.clone();
    clipboard.set(
        "copy",
        lua.create_function(move |_, (text, f): (String, Option<Function>)| {
            if text.len() > MAX_COPY {
                let m = format!("nyaw.clipboard.copy takes at most {MAX_COPY} bytes");
                return Err(mlua::Error::runtime(m));
            }
            let action = Action::Copy(text, f);
            (shared.actions).push(&shared, "nyaw.clipboard.copy", true, action)
        })?,
    )?;
    nyaw.set("clipboard", clipboard)?;

    let shared = vm.shared.clone();
    nyaw.set(
        "open_url",
        lua.create_function(move |_, url: String| {
            let web = url.split_once("://").is_some_and(|(scheme, rest)| {
                !rest.is_empty()
                    && ["http", "https"]
                        .iter()
                        .any(|s| scheme.eq_ignore_ascii_case(s))
            });
            if !web || url.len() > MAX_URL {
                return Err(mlua::Error::runtime(
                    "nyaw.open_url takes an http or https URL",
                ));
            }
            let action = Action::OpenUrl(url);
            shared.actions.push(&shared, "nyaw.open_url", true, action)
        })?,
    )?;

    let sound = lua.create_table()?;
    let shared = vm.shared.clone();
    sound.set(
        "play",
        lua.create_function(move |_, file: String| {
            let Some(bytes) = shared.actions.sounds.get(&file).cloned() else {
                let m =
                    format!("{file:?} is not a .wav file of this plugin (up to {MAX_SOUND} bytes)");
                return Err(mlua::Error::runtime(m));
            };
            let action = Action::Play(bytes);
            shared
                .actions
                .push(&shared, "nyaw.sound.play", false, action)
        })?,
    )?;
    nyaw.set("sound", sound)
}

impl Vm {
    /// 呼ぶ前に、ユーザーの操作で呼ぶのかと、読める状態を渡す。前の呼び出しから残った要求は捨てる。
    pub(crate) fn begin(&self, pressed: bool, cx: &App) {
        let state = &self.shared.actions;
        state.pressed.set(pressed);
        state.queue.borrow_mut().clear();
        state.dashboard_open.set(dashboard_open(cx));
        self.shared.frame.set_available(frame::available(cx));
    }

    pub(crate) fn take_actions(&self) -> Vec<Action> {
        self.shared.actions.pressed.set(false);
        self.shared.actions.queue.take()
    }

    /// バーのボタンと、言語 `lang` での題名。
    pub(crate) fn button(&self, lang: &'static str) -> Option<Button> {
        let mut button = self.shared.actions.button.borrow().clone()?;
        if let Some(key) = &button.title_key {
            button.title = self.shared.text_in(lang, key);
        }
        Some(button)
    }
}

/// ダッシュボードの状態と操作（ダッシュボードが [`set_dashboard`] で入れる）。
pub trait DashboardHost {
    /// 開いているか（コンパクトでは、コンポーズモードを開いているか）。
    fn is_open(&self, cx: &App) -> bool;
    fn hide(&self, cx: &mut App);
    /// HUD を出していないプラグインの音を鳴らすパネル。
    fn panel(&self) -> PanelId;
}

struct Host(Rc<dyn DashboardHost>);

impl Global for Host {}

/// ダッシュボードの状態と操作を入れる。
pub fn set_dashboard(host: impl DashboardHost + 'static, cx: &mut App) {
    cx.set_global(Host(Rc::new(host)));
}

fn host(cx: &App) -> Option<Rc<dyn DashboardHost>> {
    cx.try_global::<Host>().map(|h| h.0.clone())
}

fn dashboard_open(cx: &App) -> bool {
    host(cx).is_some_and(|h| h.is_open(cx))
}

/// 最後に伝えた、ダッシュボードを開いているか。
struct Told(bool);

impl Global for Told {}

/// ダッシュボードの開閉と、枠の状態の監視を始める（2回目以降は何もしない）。
pub(crate) fn follow(cx: &mut App) {
    if cx.has_global::<Told>() {
        return;
    }
    cx.set_global(Told(dashboard_open(cx)));
    cx.observe_global::<ui::PanelControl>(|cx| {
        let open = dashboard_open(cx);
        if std::mem::replace(&mut cx.global_mut::<Told>().0, open) != open {
            tell(
                |vm| vm.shared.actions.dashboard_changed.borrow().clone(),
                open,
                cx,
            );
        }
        frame::tick(cx);
    })
    .detach();
}

/// `find` で関数を登録しているすべてのプラグインを、`value` を渡して呼ぶ。
pub(crate) fn tell(find: impl Fn(&Vm) -> Option<Function>, value: bool, cx: &mut App) {
    let found: Vec<_> = (cx.try_global::<Plugins>().into_iter())
        .flat_map(|plugins| &plugins.list)
        .filter_map(|p| Some((p.key(), p.generation, find(p.vm.as_ref()?)?)))
        .collect();
    for (key, generation, f) in found {
        call(&key, generation, &f, Value::Boolean(value), None, cx);
    }
}

/// バーのボタンを押した。`panel` は押したパネル。開くよう要求された URL を返す（呼び出し側が、押したウィンドウで開く）。
pub fn press(key: &str, panel: PanelId, cx: &mut App) -> Vec<String> {
    let lang = i18n::current(cx).code();
    let found = cx.try_global::<Plugins>().and_then(|plugins| {
        let plugin = plugins.list.iter().find(|p| p.key() == key)?;
        Some((
            plugin.vm.as_ref()?.button(lang)?.on_press,
            plugin.generation,
        ))
    });
    let Some((f, generation)) = found else {
        return Vec::new();
    };
    let origin = crate::Origin { panel, media: None };
    call(key, generation, &f, Value::Nil, Some(&origin), cx)
}

/// 要求されたことを行う。URL は返す（開く前の確認を、押したウィンドウに出すため）。
pub(crate) fn dispatch(
    key: &str,
    generation: u64,
    actions: Vec<Action>,
    cx: &mut App,
) -> Vec<String> {
    let mut urls = Vec::new();
    for action in actions {
        match action {
            Action::OpenUrl(url) => urls.push(url),
            Action::HideDashboard => {
                if let Some(host) = host(cx) {
                    host.hide(cx);
                }
            }
            Action::Copy(text, done) => copy(key, generation, text, done, cx),
            Action::OpenHud(render) => hud::open(key, generation, render, cx),
            Action::CloseHud => hud::close(key, cx),
            Action::StartFrame(handlers) => frame::start(key, generation, handlers, cx),
            Action::StopFrame => frame::stop(key, cx),
            Action::Play(bytes) => {
                let panel = hud::panel(key, cx).or_else(|| host(cx).map(|h| h.panel()));
                if let Some(panel) = panel {
                    ui::command(panel, PanelCommand::Play(Sound::Shared(bytes), false), cx);
                }
            }
        }
    }
    urls
}

/// 文字をクリップボードへ写す。貼り付け（ゲームなどへの文字の転送）が終わるのを待つことがあるので、別のスレッドで行う。
/// 要求した順は、要求された時点で決める（最後の要求を残す）。
fn copy(key: &str, generation: u64, text: String, done: Option<Function>, cx: &mut App) {
    let copy = kernel::desktop::copy_text(text);
    let copy = cx.background_executor().spawn(async move { copy() });
    let key = key.to_string();
    cx.spawn(async move |cx| {
        let result = copy.await;
        if let Err(e) = &result {
            logger::warn!("cannot copy for a plugin", plugin = key, error = e);
        }
        if let Some(f) = done {
            let ok = Value::Boolean(result.is_ok());
            cx.update(|cx| drop(call(&key, generation, &f, ok, None, cx)));
        }
    })
    .detach();
}
