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

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use gpui::{App, BorrowAppContext, Global, Task, WeakEntity};
use kernel::PanelId;
use kernel::subsystems::os;
use mlua::{Function, Value};

use tree::Node;
use vm::{Timer, Vm};

/// フォルダーの変更を調べる間隔。
const POLL: Duration = Duration::from_millis(500);
/// 1 つのプラグインのファイルの大きさの合計の上限（バイト）。
pub const SIZE_LIMIT: u64 = 8 << 20;
/// 1 回の見張りで読むフォルダーの数（残りは次の見張りで読む）。読んだ中身は描画のスレッドに渡るまで持つので、
/// 持つ量を SIZE_LIMIT の 2 倍までに抑える。
const READS_PER_SCAN: usize = 2;

static DEV_DIRS: OnceLock<Vec<PathBuf>> = OnceLock::new();
/// 読み込みの通し番号。古い VM の関数を新しい VM で呼ばないよう、ハンドラが持つ。
static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);
/// 更新時刻を調べられなかったフォルダーの印（調べられるまで、読み直しを繰り返さない）。
const UNREADABLE: u64 = u64::MAX;
/// 次の見張りで読み直させる印。
const RELOAD: u64 = u64::MAX - 1;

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
    generation: u64,
    /// ほかのプラグインが使っていたので読み込まなかった ID（そのプラグインが消えたら読み直す）。
    wanted: Option<String>,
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

    /// `generation` の読み込みのまま動いている VM。
    fn running(&self, generation: u64) -> Option<&Vm> {
        self.vm.as_ref().filter(|_| self.generation == generation)
    }
}

/// 一覧に出すプラグインの情報（[`list`]）。
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub key: String,
    /// プラグインのフォルダー（ページを開くときに [`page_spec`] に渡す）。
    pub dir: PathBuf,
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
    /// 時間を待っているタイマー（ID → プラグイン、タスク）。止めたタイマーのタスクは捨てる。
    tasks: HashMap<u64, (String, Task<()>)>,
}

impl Global for Plugins {}

impl Plugins {
    fn find_mut(&mut self, key: &str) -> Option<&mut Plugin> {
        self.list.iter_mut().find(|p| p.key() == key)
    }

    /// 止めたタイマーと、止めたり読み直したりしたプラグイン `key` のタイマーのタスクを捨てる。
    fn prune(&mut self, key: &str) {
        let plugin = self.list.iter().find(|p| p.key() == key);
        self.tasks.retain(|id, (k, _)| {
            k != key
                || plugin
                    .and_then(|p| p.vm.as_ref())
                    .is_some_and(|vm| vm.has_timer(*id))
        });
    }
}

/// 読み込みを始める（2 回目以降は何もしない）。[`set_dev_dirs`] のフォルダーを見張る。
pub fn start(cx: &mut App) {
    if cx.has_global::<Plugins>() {
        return;
    }
    cx.set_global(Plugins::default());
    let roots = DEV_DIRS.get().cloned().unwrap_or_default();
    if roots.is_empty() {
        return;
    }
    cx.spawn(async move |cx| {
        let mut watch = Watch::default();
        loop {
            let known = cx.update(|cx| {
                let p = cx.global::<Plugins>();
                p.list.iter().map(|p| (p.dir.clone(), p.stamp)).collect()
            });
            let roots = roots.clone();
            let changes;
            (changes, watch) = cx
                .background_executor()
                .spawn(async move {
                    let changes = scan(&roots, known, &mut watch);
                    (changes, watch)
                })
                .await;
            cx.update(|cx| {
                apply(changes, cx);
            });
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
            dir: p.dir.clone(),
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

/// 見張りが次の回に持ち越す状態。
#[derive(Default)]
struct Watch {
    /// 読めなかった親のフォルダー（読めなくなったときと戻ったときだけ記録に残す）。
    failing: HashSet<PathBuf>,
    /// 前の回に最後に読んだフォルダー（次の回はその次から読み、後ろのフォルダーを待たせ続けない）。
    last: Option<PathBuf>,
}

/// 変わったフォルダーを読む（ファイルを読むので、別のスレッドで呼ぶ）。`known` は読み込み済みのフォルダーと印。
/// 消えたフォルダーを先に並べる（フォルダーの名前を変えたとき、同じ ID の新しいフォルダーを読み込めるように）。
/// 1 回に読むのは [`READS_PER_SCAN`] 個までで、残りは次の回に読む。
fn scan(roots: &[PathBuf], known: Vec<(PathBuf, u64)>, watch: &mut Watch) -> Vec<Change> {
    let mut candidates = Vec::new();
    let mut seen = Vec::new();
    for root in roots {
        let dirs = match os::subdirs(root) {
            Ok(dirs) => {
                if watch.failing.remove(root) {
                    logger::info!("the plugin folder is readable again", path = root.display());
                }
                dirs
            }
            Err(e) => {
                if watch.failing.insert(root.clone()) {
                    logger::warn!(
                        "cannot read the plugin folder",
                        path = root.display(),
                        error = e
                    );
                }
                // 読めないだけで消えたとは限らないので、このフォルダーの直下の読み込み済みのものは残す
                // （入れ子にしたほかのフォルダーが読めて、消えたと分かったものまでは残さない）。
                seen.extend(
                    known
                        .iter()
                        .filter(|(d, _)| d.parent() == Some(root.as_path()))
                        .map(|(d, _)| d.clone()),
                );
                continue;
            }
        };
        for dir in dirs {
            seen.push(dir.clone());
            let (stamp, failed) = match os::tree_stamp(&dir) {
                Ok(stamp) => (stamp, None),
                Err(e) => (UNREADABLE, Some(e.to_string())),
            };
            if !known.iter().any(|(d, s)| *d == dir && *s == stamp) {
                candidates.push((dir, stamp, failed));
            }
        }
    }
    // 前の回に最後に読んだフォルダーより後ろのものから読む。
    candidates.sort_by(|a, b| a.0.cmp(&b.0));
    let after_last = |d: &PathBuf| watch.last.as_ref().is_none_or(|last| d > last);
    candidates.sort_by_key(|(d, _, _)| !after_last(d));
    let mut changes: Vec<Change> = known
        .into_iter()
        .filter(|(dir, _)| !seen.contains(dir))
        .map(|(dir, _)| Change::Removed(dir))
        .collect();
    // 1 つのフォルダーは SIZE_LIMIT までしか読まないので、1 回に読む量（失敗した読み取りを含む）は数で抑えられる。
    for (dir, stamp, failed) in candidates.into_iter().take(READS_PER_SCAN) {
        let files = match failed {
            Some(e) => Err(e),
            None => os::read_tree(&dir, SIZE_LIMIT).map_err(|e| e.to_string()),
        };
        watch.last = Some(dir.clone());
        changes.push(Change::Read { dir, stamp, files });
    }
    changes
}

/// 変更を一覧に当てる。変わったものがあれば、開いているページとウィンドウを描き直して `true` を返す。
fn apply(changes: Vec<Change>, cx: &mut App) -> bool {
    if changes.is_empty() {
        return false;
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
                        plugins.prune(&gone.key());
                        touched.push(gone.key());
                    }
                }
                Change::Read { dir, stamp, files } => {
                    // 中身を読めなかったときは印を UNREADABLE にし、次の見張りで読み直す（一時的に読めなかっただけなら戻る）。
                    // 同じ理由で失敗し続ける間は、記録と描き直しを繰り返さない。
                    let stamp = if files.is_err() { UNREADABLE } else { stamp };
                    if let Err(e) = &files
                        && let Some(p) = plugins.list.iter().find(|p| p.dir == dir)
                        && p.stamp == UNREADABLE
                        && p.error.as_ref() == Some(e)
                    {
                        continue;
                    }
                    let old = plugins.list.iter().position(|p| p.dir == dir);
                    if let Some(i) = old {
                        // ID を変えたときも、前の ID のタイマーを捨てる。
                        let gone = plugins.list.remove(i).key();
                        plugins.prune(&gone);
                        touched.push(gone);
                    }
                    let taken: Vec<String> = plugins.list.iter().map(Plugin::key).collect();
                    let plugin = load(dir, stamp, files, &taken, lang);
                    let key = plugin.key();
                    if let Some(vm) = &plugin.vm {
                        started.push((key.clone(), vm.take_started()));
                    }
                    plugins.list.push(plugin);
                    plugins.prune(&key);
                    touched.push(key);
                }
            }
        }
    });
    for (key, timers) in started {
        start_timers(&key, timers, cx);
    }
    if touched.is_empty() {
        return false;
    }
    // ID が重なって読み込まなかったフォルダーは、その ID が空いたら次の見張りで読み直す。
    cx.update_global::<Plugins, _>(|plugins, _| {
        let taken: Vec<String> = plugins
            .list
            .iter()
            .filter(|p| p.wanted.is_none())
            .map(Plugin::key)
            .collect();
        for p in &mut plugins.list {
            if p.wanted.as_ref().is_some_and(|id| !taken.contains(id)) {
                p.stamp = RELOAD;
            }
        }
    });
    for key in touched {
        notify(&key, cx);
    }
    cx.refresh_windows();
    true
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
        generation: NEXT_GENERATION.fetch_add(1, Ordering::Relaxed),
        wanted: None,
    };
    let result = files.and_then(|files| {
        let manifest = files
            .iter()
            .find(|(p, _)| p == "plugin.toml")
            .ok_or("plugin.toml is missing")?;
        let text = std::str::from_utf8(&manifest.1).map_err(|_| "plugin.toml: not UTF-8")?;
        let manifest = Manifest::parse(text, false).map_err(|e| e.to_string())?;
        if taken.contains(&manifest.id) {
            plugin.wanted = Some(manifest.id.clone());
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
                plugin = plugin.key(),
                path = plugin.dir.display(),
                error = e
            );
            plugin.error = Some(e);
        }
    }
    plugin
}

/// プラグイン `key` の関数を呼ぶ（ハンドラとタイマー）。`generation` は関数を作った読み込みで、読み直した後に古い関数は呼ばない
/// （古い VM の関数を呼ぶと mlua がパニックする）。エラーなら止め、開いているページを描き直す。
pub(crate) fn call(key: &str, generation: u64, f: &Function, args: Value, cx: &mut App) {
    let lang = i18n::current(cx).code();
    let timers = cx.update_global::<Plugins, _>(|plugins, _| {
        let plugin = plugins.find_mut(key)?;
        let vm = plugin.running(generation)?;
        let result = vm.call::<()>(f, args, lang);
        let timers = vm.take_started();
        if let Err(e) = result {
            plugin.fail(e.to_string());
        }
        plugins.prune(key);
        Some(timers)
    });
    start_timers(key, timers.unwrap_or_default(), cx);
    notify(key, cx);
}

/// ページの描画木と、それを作った読み込みの番号（ハンドラに渡す）。描画中に呼ぶので、ほかのページは描き直さない。
/// `dir` はページを開いたときのプラグインのフォルダー。同じ ID を別のフォルダーのプラグインが使っても、そのページには出さない。
pub(crate) fn render(key: &str, dir: &Path, cx: &mut App) -> Result<(Node, u64), String> {
    let lang = i18n::current(cx).code();
    let (result, timers) = cx.update_global::<Plugins, _>(|plugins, _| {
        let Some(plugin) = plugins.find_mut(key).filter(|p| p.dir == dir) else {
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
            .and_then(Node::parse)
            .map(|node| (node, plugin.generation));
        let timers = vm.take_started();
        if let Err(e) = &result {
            plugin.fail(e.clone());
        }
        plugins.prune(key);
        (result, timers)
    });
    start_timers(key, timers, cx);
    result
}

/// 動き始めたタイマーを待つ。プラグインを止めたり読み直したりしたら、タスクを捨てて待つのをやめる（[`Plugins::prune`]）。
fn start_timers(key: &str, timers: Vec<Timer>, cx: &mut App) {
    for timer in timers {
        // 呼んだ関数がエラーでプラグインを止めていたら、待たない。
        let running = cx.try_global::<Plugins>().is_some_and(|plugins| {
            plugins
                .list
                .iter()
                .find(|p| p.key() == key)
                .and_then(|p| p.vm.as_ref())
                .is_some_and(|vm| vm.has_timer(timer.id))
        });
        if !running {
            continue;
        }
        let owner = key.to_string();
        let task = cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(timer.after).await;
                let alive = cx.update(|cx| fire(&owner, timer.id, cx));
                if !alive || !timer.repeat {
                    break;
                }
            }
        });
        cx.update_global::<Plugins, _>(|plugins, _| {
            plugins.tasks.insert(timer.id, (key.to_string(), task));
        });
    }
}

/// 時間が来たタイマーを呼ぶ。止めたタイマーと、読み直したり止めたりしたプラグインのタイマーは `false`。
fn fire(key: &str, id: u64, cx: &mut App) -> bool {
    let found = cx.try_global::<Plugins>().and_then(|plugins| {
        let plugin = plugins.list.iter().find(|p| p.key() == key)?;
        Some((plugin.vm.as_ref()?.timer(id)?, plugin.generation))
    });
    match found {
        Some((f, generation)) => {
            call(key, generation, &f, Value::Nil, cx);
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
