//! Layer 4: プラグイン。Luau で書いたプラグインを読み込み、メインスレッドで動かし、ページを描く。
//!
//! プラグインは 1 つのフォルダー（`plugin.toml` と `init.luau`、任意で `locales/<言語>.toml`）。[`set_dev_dirs`] で
//! 指定したフォルダーの下の各フォルダーを読み、ファイルが変わったら読み直す。設計は AGENT.md。

mod manifest;
mod page;
mod tree;
mod vm;

pub use manifest::{API, Manifest, RESERVED, valid_id};
pub use page::{PluginPage, page_spec};
pub use tree::ICONS;
pub use vm::{CALL_BUDGET, LOAD_BUDGET, MEMORY_LIMIT, SLOW_CALL};

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use gpui::{App, BorrowAppContext, Global, WeakEntity};
use kernel::PanelId;
use kernel::subsystems::os;
use mlua::{Function, Value};

use tree::Node;
use vm::{Timer, Vm};

/// フォルダーの変更を調べる間隔。
const POLL: Duration = Duration::from_millis(500);
/// 1 つのプラグインのファイルの大きさの合計の上限（バイト）。
pub const SIZE_LIMIT: u64 = 8 << 20;

static DEV_DIRS: OnceLock<Vec<PathBuf>> = OnceLock::new();

/// 開発用に読み込むフォルダー（`--plugins=<dir>`。下の各フォルダーが 1 つのプラグイン）。[`start`] より前に一度だけ指定する。
pub fn set_dev_dirs(dirs: Vec<PathBuf>) {
    let _ = DEV_DIRS.set(dirs);
}

/// 読み込んだ（または読み込みに失敗した）プラグイン。
pub struct Plugin {
    dir: PathBuf,
    manifest: Option<Manifest>,
    vm: Option<Vm>,
    error: Option<String>,
    stamp: u64,
}

impl Plugin {
    /// ページやタイマーがプラグインを指す名前（ID。宣言を読めなかったものはフォルダー）。
    fn key(&self) -> String {
        match &self.manifest {
            Some(m) => m.id.clone(),
            None => self.dir.display().to_string(),
        }
    }

    /// 止める。エラーはページに出し、タイマーは次に時間が来たときに止まる（ファイルを直すと読み直す）。
    fn fail(&mut self, error: String) {
        logger::warn!("plugin stopped", plugin = self.key(), error = error);
        self.error = Some(error);
        self.vm = None;
    }
}

/// 一覧に出すプラグインの情報（[`list`]）。
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub key: String,
    pub name: String,
    /// ページの題名（ページを登録していなければ `None`）。
    pub page: Option<String>,
    pub error: Option<String>,
}

/// 読み込んだプラグインと、開いているページ。
#[derive(Default)]
pub struct Plugins {
    list: Vec<Plugin>,
    views: Vec<(String, PanelId, WeakEntity<PluginPage>)>,
}

impl Global for Plugins {}

impl Plugins {
    fn find_mut(&mut self, key: &str) -> Option<&mut Plugin> {
        self.list.iter_mut().find(|p| p.key() == key)
    }
}

/// 読み込みを始める（2 回目以降は何もしない）。[`set_dev_dirs`] のフォルダーを見張る。
pub fn start(cx: &mut App) {
    if cx.has_global::<Plugins>() {
        return;
    }
    cx.set_global(Plugins::default());
    let roots = DEV_DIRS.get().cloned().unwrap_or_default();
    for root in &roots {
        if let Err(e) = os::subdirs(root) {
            logger::warn!(
                "cannot read the plugin folder",
                path = root.display(),
                error = e
            );
        }
    }
    if roots.is_empty() {
        return;
    }
    cx.spawn(async move |cx| {
        loop {
            let known = cx.update(|cx| {
                let p = cx.global::<Plugins>();
                p.list.iter().map(|p| (p.dir.clone(), p.stamp)).collect()
            });
            let roots = roots.clone();
            let changes = cx
                .background_executor()
                .spawn(async move { scan(&roots, known) })
                .await;
            cx.update(|cx| apply(changes, cx));
            cx.background_executor().timer(POLL).await;
        }
    })
    .detach();
}

/// 読み込んだプラグインの一覧（読み込んだ順）。
pub fn list(cx: &App) -> Vec<Summary> {
    let Some(plugins) = cx.try_global::<Plugins>() else {
        return Vec::new();
    };
    plugins
        .list
        .iter()
        .map(|p| Summary {
            key: p.key(),
            name: p.manifest.as_ref().map_or_else(
                || {
                    p.dir
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into()
                },
                |m| m.name.clone(),
            ),
            page: p
                .vm
                .as_ref()
                .and_then(|vm| vm.page())
                .map(|page| page.title),
            error: p.error.clone(),
        })
        .collect()
}

enum Change {
    Read {
        dir: PathBuf,
        stamp: u64,
        files: Result<Vec<(String, Vec<u8>)>, String>,
    },
    Removed(PathBuf),
}

/// 変わったフォルダーを読む（ファイルを読むので、別のスレッドで呼ぶ）。`known` は読み込み済みのフォルダーと印。
fn scan(roots: &[PathBuf], known: Vec<(PathBuf, u64)>) -> Vec<Change> {
    let mut changes = Vec::new();
    let mut seen = Vec::new();
    for root in roots {
        for dir in os::subdirs(root).unwrap_or_default() {
            seen.push(dir.clone());
            let Ok(stamp) = os::tree_stamp(&dir) else {
                continue;
            };
            if known.iter().any(|(d, s)| *d == dir && *s == stamp) {
                continue;
            }
            let files = os::read_tree(&dir, SIZE_LIMIT).map_err(|e| e.to_string());
            changes.push(Change::Read { dir, stamp, files });
        }
    }
    for (dir, _) in known {
        if !seen.contains(&dir) {
            changes.push(Change::Removed(dir));
        }
    }
    changes
}

fn apply(changes: Vec<Change>, cx: &mut App) {
    if changes.is_empty() {
        return;
    }
    let lang = i18n::current(cx).code();
    let mut touched = Vec::new();
    let mut started = Vec::new();
    cx.update_global::<Plugins, _>(|plugins, _| {
        for change in changes {
            match change {
                Change::Removed(dir) => {
                    if let Some(i) = plugins.list.iter().position(|p| p.dir == dir) {
                        let gone = plugins.list.remove(i);
                        logger::info!("plugin removed", plugin = gone.key());
                        touched.push(gone.key());
                    }
                }
                Change::Read { dir, stamp, files } => {
                    let old = plugins.list.iter().position(|p| p.dir == dir);
                    if let Some(i) = old {
                        touched.push(plugins.list.remove(i).key());
                    }
                    let taken: Vec<String> = plugins.list.iter().map(Plugin::key).collect();
                    let plugin = load(dir, stamp, files, &taken, lang);
                    if let Some(vm) = &plugin.vm {
                        started.push((plugin.key(), vm.take_started()));
                    }
                    touched.push(plugin.key());
                    plugins.list.push(plugin);
                }
            }
        }
    });
    for (key, timers) in started {
        start_timers(&key, timers, cx);
    }
    for key in touched {
        notify(&key, cx);
    }
    cx.refresh_windows();
}

/// 読んだファイルからプラグインを作る。失敗しても一覧に残し、理由を出す。`taken` は読み込み済みの ID。
fn load(
    dir: PathBuf,
    stamp: u64,
    files: Result<Vec<(String, Vec<u8>)>, String>,
    taken: &[String],
    lang: &'static str,
) -> Plugin {
    let mut plugin = Plugin {
        dir,
        manifest: None,
        vm: None,
        error: None,
        stamp,
    };
    let result = files.and_then(|files| {
        let manifest = files
            .iter()
            .find(|(p, _)| p == "plugin.toml")
            .ok_or("plugin.toml is missing")?;
        let text = std::str::from_utf8(&manifest.1).map_err(|_| "plugin.toml: not UTF-8")?;
        let manifest = Manifest::parse(text, false).map_err(|e| e.to_string())?;
        if taken.contains(&manifest.id) {
            return Err(format!(
                "another plugin already uses the id {:?}",
                manifest.id
            ));
        }
        plugin.manifest = Some(manifest.clone());
        Vm::start(&manifest.id, &files, lang)
    });
    match result {
        Ok(vm) => {
            logger::info!(
                "plugin loaded",
                plugin = plugin.key(),
                path = plugin.dir.display()
            );
            plugin.vm = Some(vm);
        }
        Err(e) => {
            logger::warn!(
                "plugin failed to load",
                path = plugin.dir.display(),
                error = e
            );
            plugin.error = Some(e);
        }
    }
    plugin
}

/// プラグイン `key` の関数を呼ぶ（ハンドラとタイマー）。エラーなら止め、開いているページを描き直す。
pub(crate) fn call(key: &str, f: &Function, args: Value, cx: &mut App) {
    let lang = i18n::current(cx).code();
    let timers = cx.update_global::<Plugins, _>(|plugins, _| {
        let plugin = plugins.find_mut(key)?;
        let vm = plugin.vm.as_ref()?;
        let result = vm.call::<()>(f, args, lang);
        let timers = vm.take_started();
        if let Err(e) = result {
            plugin.fail(e.to_string());
        }
        Some(timers)
    });
    start_timers(key, timers.unwrap_or_default(), cx);
    notify(key, cx);
}

/// ページの描画木（`render` を呼ぶ）。返すのは題名と木。描画中に呼ぶので、ほかのページは描き直さない。
pub(crate) fn render(key: &str, cx: &mut App) -> Result<Node, String> {
    let lang = i18n::current(cx).code();
    let (result, timers) = cx.update_global::<Plugins, _>(|plugins, _| {
        let Some(plugin) = plugins.find_mut(key) else {
            return (Err("the plugin was removed".to_string()), Vec::new());
        };
        if let Some(e) = &plugin.error {
            return (Err(e.clone()), Vec::new());
        }
        let Some(vm) = plugin.vm.as_ref() else {
            return (Err("the plugin is not running".to_string()), Vec::new());
        };
        let Some(page) = vm.page() else {
            return (Err("the plugin has no page".to_string()), Vec::new());
        };
        let result = vm
            .call::<Value>(&page.render, (), lang)
            .map_err(|e| e.to_string())
            .and_then(Node::parse);
        let timers = vm.take_started();
        if let Err(e) = &result {
            plugin.fail(e.clone());
        }
        (result, timers)
    });
    start_timers(key, timers, cx);
    result
}

fn start_timers(key: &str, timers: Vec<Timer>, cx: &mut App) {
    for timer in timers {
        let key = key.to_string();
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(timer.after).await;
                let alive = cx.update(|cx| fire(&key, timer.id, cx));
                if !alive || !timer.repeat {
                    break;
                }
            }
        })
        .detach();
    }
}

/// 時間が来たタイマーを呼ぶ。止めたタイマーと、読み直したり止めたりしたプラグインのタイマーは `false`。
fn fire(key: &str, id: u64, cx: &mut App) -> bool {
    let f = cx.try_global::<Plugins>().and_then(|plugins| {
        let plugin = plugins.list.iter().find(|p| p.key() == key)?;
        plugin.vm.as_ref()?.timer(id)
    });
    match f {
        Some(f) => {
            call(key, &f, Value::Nil, cx);
            true
        }
        None => false,
    }
}

/// プラグイン `key` の開いているページを描き直す（閉じたページは忘れる）。
fn notify(key: &str, cx: &mut App) {
    let views: Vec<_> = cx.update_global::<Plugins, _>(|plugins, _| {
        plugins.views.retain(|(_, _, v)| v.upgrade().is_some());
        plugins
            .views
            .iter()
            .filter(|(k, _, _)| k == key)
            .map(|(_, panel, view)| (*panel, view.clone()))
            .collect()
    });
    for (panel, view) in views {
        let _ = view.update(cx, |_, cx| ui::notify(panel, cx));
    }
}

/// テストと検証用: フォルダー `dir` のプラグインをすぐに読み込む（見張りはしない）。
pub fn load_now(dir: &Path, cx: &mut App) {
    if !cx.has_global::<Plugins>() {
        cx.set_global(Plugins::default());
    }
    let stamp = os::tree_stamp(dir).unwrap_or_default();
    let files = os::read_tree(dir, SIZE_LIMIT).map_err(|e| e.to_string());
    let changes = vec![Change::Read {
        dir: dir.to_path_buf(),
        stamp,
        files,
    }];
    apply(changes, cx);
}

#[cfg(test)]
mod tests;
