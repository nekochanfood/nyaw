//! Layer 4: プラグイン。Luau で書いたプラグインを読み込み、メインスレッドで動かし、ページを描く。
//!
//! プラグインは 1 つのフォルダー（`plugin.toml`、任意で `init.luau`、`locales/<言語>.toml`、`themes/<ID>.toml`）。インストール先
//! （[`installed_dir`]）と [`set_dev_dirs`] で指定したフォルダーの下の各フォルダーを読み、ファイルが変わったら読み直す。
//! インストールしたプラグインは、利用者が有効にする（[`enable`]）まで動かさない。設計は AGENT.md。

mod font;
mod freeze;
mod manifest;
mod media;
mod package;
mod page;
mod storage;
mod theme;
mod tree;
mod vm;

pub use font::PluginFont;
pub use freeze::{freeze, frozen};
pub use manifest::{API, Manifest, PERMISSIONS, RESERVED, valid_id};
pub use media::{AppWindow, MediaApps, send as send_media, set_apps as set_media_apps};
pub use package::{EXTENSION, install, is_package};
pub use page::{PluginPage, page_spec};
pub use theme::PluginTheme;
pub use tree::ICONS;
pub use vm::{CALL_BUDGET, FaceTime, LOAD_BUDGET, MEMORY_LIMIT, SLOW_CALL};

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{App, BorrowAppContext, Global, Task, WeakEntity};
use kernel::PanelId;
use kernel::subsystems::{net, os};
use mlua::{Function, Value};

use storage::Stored;
use tree::Node;
use vm::{Timer, Vm};

/// フォルダーの変更を調べる間隔。
const POLL: Duration = Duration::from_millis(500);
/// 1 つのプラグインのファイルの大きさの合計の上限（バイト）。和文の書体はウェイトごとに数 MB あるので、書体を入れられる
/// 大きさにする。
pub const SIZE_LIMIT: u64 = 64 << 20;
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

/// プラグインのインストール先（データの保存先の `plugins`。下の各フォルダーが 1 つのプラグイン）。
pub fn installed_dir() -> Option<PathBuf> {
    Some(os::data_dir()?.join("plugins"))
}

/// どの許可で動かすかを書いたファイルの名前（設定の保存先に置く）。中身の指紋と結び付けた許可を、指紋を見ない
/// 前の版の nyaw が読む `plugins.toml` とは別のファイルに書く。前の版に戻したり、前の版と同時に動かしたりしても、
/// 前の版はこの許可を使えず（どのプラグインも動かさない）、前の版が書き直してもこの許可は消えない。
pub const APPROVALS_FILE: &str = "plugin-approvals.toml";

/// どの許可で動かすかを書いたファイル（[`APPROVALS_FILE`]）。
fn approvals_path() -> Option<PathBuf> {
    Some(os::config_dir()?.join(APPROVALS_FILE))
}

/// 利用者が決めた ID の並び（[`ListKind`]）を保存する先。
#[derive(Debug, Clone, Default)]
enum ListStore {
    /// 保存しない（テスト）。
    #[default]
    Memory,
    File(PathBuf),
    /// 書けない（設定のフォルダーが分からないか、ファイルを読めなかった）。読めなかったファイルを、空から始めた並びで
    /// 上書きしないため、保存は失敗にする。
    Broken(String),
}

/// 利用者が決めた ID の並びの種類。それぞれ設定の保存先の別のファイルに書く。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListKind {
    /// バーに固定したプラグイン（`plugin-pins.toml` の `pinned` に、並べる順）。
    Pins,
    /// 利用者が止めた同梱のプラグイン（`plugin-bundled.toml` の `disabled`）。同梱のプラグインは既定で動く。
    Off,
}

#[derive(Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct PinFile {
    #[serde(default)]
    pinned: Vec<String>,
}

#[derive(Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct OffFile {
    #[serde(default)]
    disabled: Vec<String>,
}

impl ListKind {
    fn path(self) -> Option<PathBuf> {
        let name = match self {
            ListKind::Pins => "plugin-pins.toml",
            ListKind::Off => "plugin-bundled.toml",
        };
        Some(os::config_dir()?.join(name))
    }

    /// 保存に失敗したときの文言のキー。
    fn unsaved(self) -> &'static str {
        match self {
            ListKind::Pins => "plugins.pin_unsaved",
            ListKind::Off => "plugins.bundled_unsaved",
        }
    }

    fn to_text(self, ids: &[String]) -> Result<String, toml::ser::Error> {
        let ids = ids.to_vec();
        match self {
            ListKind::Pins => toml::to_string(&PinFile { pinned: ids }),
            ListKind::Off => toml::to_string(&OffFile { disabled: ids }),
        }
    }

    fn parse(self, text: &str) -> Result<Vec<String>, toml::de::Error> {
        match self {
            ListKind::Pins => toml::from_str::<PinFile>(text).map(|f| f.pinned),
            ListKind::Off => toml::from_str::<OffFile>(text).map(|f| f.disabled),
        }
    }
}

/// 利用者が決めた ID の並びと、それを書く先。
#[derive(Debug, Default)]
struct SavedList {
    ids: Vec<String>,
    store: ListStore,
    /// 保存の通し番号（後から頼んだ保存を、先に頼んだ保存で上書きしないため）と、書けた保存の番号の上限（保存の
    /// スレッドと分け合う）。
    saves: u64,
    written: Arc<AtomicU64>,
}

impl SavedList {
    /// `store` に書く、空の並び（テスト）。
    #[cfg(test)]
    fn stored_in(store: ListStore) -> Self {
        Self {
            store,
            ..Self::default()
        }
    }

    /// 設定の保存先から読む。読めなければ空から始め、保存は失敗にする（読めなかったファイルを上書きしないため）。
    /// 止める同梱プラグインの並びを読めなければ、どれを止めたか分からないので、同梱のものをすべて止めて始める。
    fn open(kind: ListKind) -> Self {
        Self::read_from(kind, kind.path())
    }

    fn read_from(kind: ListKind, path: Option<PathBuf>) -> Self {
        let (ids, store) = match path {
            None => (
                Vec::new(),
                ListStore::Broken("the config folder is unknown".into()),
            ),
            Some(path) => match read_list(kind, &path) {
                Ok(ids) => (ids, ListStore::File(path)),
                Err(e) => {
                    logger::warn!(
                        "cannot read a plugin list",
                        list = format!("{kind:?}"),
                        error = e
                    );
                    let ids = match kind {
                        ListKind::Pins => Vec::new(),
                        ListKind::Off => bundled_ids(),
                    };
                    (ids, ListStore::Broken(e))
                }
            },
        };
        Self {
            ids,
            store,
            ..Self::default()
        }
    }

    fn contains(&self, key: &str) -> bool {
        self.ids.iter().any(|k| k == key)
    }

    /// `key` を足す（`on` が偽なら外す）。足すときは末尾に置く。
    fn set(&mut self, key: &str, on: bool) {
        self.ids.retain(|k| k != key);
        if on {
            self.ids.push(key.to_string());
        }
    }
}

/// プラグインの出どころ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// nyaw に埋め込んだもの（`apps/nyaw/plugins/bundled`）。許可を求めずに動かし、見張らない。
    Bundled,
    /// `--plugins=<dir>` で指定した開発中のもの。起動した人が指定したので、許可を求めずに動かす。
    Dev,
    /// インストール先に置いたもの。利用者が有効にするまで動かさない。
    Installed,
}

/// 埋め込んだファイル（フォルダーの中の場所と中身）。
type Files = &'static [(&'static str, &'static [u8])];

/// `theme-pack` のフォルダーのファイル `$path` を並べる。
macro_rules! theme_pack {
    ($($path:literal),+ $(,)?) => {
        &[$((
            $path,
            include_bytes!(concat!("../../../plugins/bundled/theme-pack/", $path)),
        )),+]
    };
}

/// 色のテーマを足す同梱プラグイン（`apps/nyaw/plugins/bundled/theme-pack`）。
const THEME_PACK: Files = theme_pack![
    "plugin.toml",
    "LICENSE",
    "themes/ayu-dark.toml",
    "themes/ayu-dark-unbordered.toml",
    "themes/ayu-light.toml",
    "themes/ayu-light-unbordered.toml",
    "themes/ayu-mirage.toml",
    "themes/ayu-mirage-unbordered.toml",
    "themes/catppuccin-frappe.toml",
    "themes/catppuccin-latte.toml",
    "themes/catppuccin-macchiato.toml",
    "themes/catppuccin-mocha.toml",
    "themes/kanagawa-dragon.toml",
    "themes/kanagawa-lotus.toml",
    "themes/kanagawa-wave.toml",
    "themes/nord-dark.toml",
    "themes/nord-light.toml",
    "themes/pink-glaze-blossom-rush.toml",
    "themes/pink-glaze-cherry-blossom.toml",
    "themes/pink-glaze-classic.toml",
    "themes/pink-glaze-cotton-candy.toml",
    "themes/pink-glaze-flamingo-sunset.toml",
    "themes/pink-glaze-lavender-dreams.toml",
    "themes/pink-glaze-macaroon.toml",
    "themes/pink-glaze-mercy-rose.toml",
    "themes/pink-glaze-peppermint.toml",
    "themes/pink-glaze-pink-lemonade.toml",
    "themes/pink-glaze-sassy-rose.toml",
    "themes/pink-glaze-strawberry-milk.toml",
    "themes/rose-pine.toml",
    "themes/rose-pine-dawn.toml",
    "themes/rose-pine-moon.toml",
];

/// nyaw に埋め込んだプラグイン（フォルダーの名前と、フォルダーの中のファイル）。
#[cfg(not(test))]
const BUNDLED: &[(&str, Files)] = &[("theme-pack", THEME_PACK)];

/// テスト用の同梱プラグイン（ID は `tests::BUNDLED_SAMPLE`）。
#[cfg(test)]
const BUNDLED: &[(&str, Files)] = &[(
    "sample",
    &[
        (
            "plugin.toml",
            b"id = \"net.chanfoo.nyaw.bundled-sample\"\nname = \"Bundled sample\"\nversion = \"1.0.0\"\napi = 1\n",
        ),
        (
            "init.luau",
            b"nyaw.page({ title = 'Sample', render = function() return nyaw.ui.text('sample') end })\n",
        ),
    ],
)];

/// 埋め込んだプラグインの ID。
fn bundled_ids() -> Vec<String> {
    (BUNDLED.iter())
        .filter_map(|(_, files)| {
            let (_, bytes) = files.iter().find(|(path, _)| *path == "plugin.toml")?;
            let text = std::str::from_utf8(bytes).ok()?;
            Manifest::parse(text, true).ok().map(|m| m.id)
        })
        .collect()
}

/// 埋め込んだプラグイン `name` の、一覧での場所（実際のフォルダーではない）。
pub fn bundled_dir(name: &str) -> PathBuf {
    PathBuf::from(format!("<bundled>/{name}"))
}

/// 埋め込んだプラグインを読む変更（`only` を渡せば、その場所のものだけ）。
fn bundled(only: Option<&Path>) -> Vec<Change> {
    (BUNDLED.iter())
        .map(|(name, files)| (bundled_dir(name), files))
        .filter(|(dir, _)| only.is_none_or(|only| only == dir))
        .map(|(dir, files)| Change::Read {
            dir,
            source: Source::Bundled,
            stamp: 0,
            // 同梱のものは許可を求めないので、指紋は使わない。
            fingerprint: String::new(),
            files: Ok((files.iter())
                .map(|(path, bytes)| (path.to_string(), bytes.to_vec()))
                .collect()),
            disk: None,
        })
        .collect()
}

/// 埋め込んだプラグインをすぐに読み込む（[`start`] が呼ぶ。テストでも使う）。
pub fn load_bundled(cx: &mut App) {
    if !cx.has_global::<Plugins>() {
        cx.set_global(Plugins::default());
    }
    follow_theme(cx);
    apply(bundled(None), cx);
}

/// 読み直しを頼まれた埋め込みのプラグインを読み直す（見張りはフォルダーを読むので、埋め込みのものはここで読む）。
fn reload_bundled(cx: &mut App) {
    let dirs: Vec<PathBuf> = (cx.global::<Plugins>().list.iter())
        .filter(|p| p.source == Source::Bundled && p.stamp == RELOAD)
        .map(|p| p.dir.clone())
        .collect();
    for dir in dirs {
        apply(bundled(Some(&dir)), cx);
    }
}

/// 有効にしたプラグイン（ID → 許可）。[`APPROVALS_FILE`] の `[enabled]`。
type Approvals = BTreeMap<String, Grant>;

/// 1 つのプラグインへの許可。許可したフォルダーにある、許可したときと同じ中身のプラグインだけを動かす。フォルダーを
/// 記録するのは、宣言を読めなくなったプラグインを（起動し直した後でも）削除するときに、その許可を消すためでもある。
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct Grant {
    dir: PathBuf,
    /// 許可した中身の指紋（[`fingerprint`]）。指紋を記録しない版の nyaw が書いた許可では空で、どの中身にも合わない。
    #[serde(default)]
    fingerprint: String,
    #[serde(default)]
    permissions: Vec<String>,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct ApprovalFile {
    #[serde(default)]
    enabled: Approvals,
}

/// 許可を保存する先。
#[derive(Debug, Clone, Default)]
enum Store {
    /// 保存しない（テスト）。
    #[default]
    Memory,
    File(PathBuf),
    /// 設定のフォルダーが分からない。保存は失敗にする（起動し直すと戻ることを知らせるため）。
    Unknown,
}

/// 許可のファイルを読む（無ければ空）。読めないときや形が壊れているときは失敗にする（空として上書きしないため）。
fn read_approvals(path: &Path) -> Result<Approvals, String> {
    match os::read_text(path) {
        Ok(text) => toml::from_str::<ApprovalFile>(&text)
            .map(|file| file.enabled)
            .map_err(|e| format!("{}: {}", path.display(), e.message())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Approvals::new()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// 読み込んだ（または読み込みに失敗した）プラグイン。
pub struct Plugin {
    dir: PathBuf,
    source: Source,
    manifest: Option<Manifest>,
    vm: Option<Vm>,
    error: Option<String>,
    stamp: u64,
    /// 読んだ中身の指紋（[`fingerprint`]）。
    fingerprint: String,
    generation: u64,
    /// ほかのプラグインが使っていたので読み込まなかった ID（そのプラグインが消えたら読み直す）。
    wanted: Option<String>,
    /// 利用者が有効にしていないので動かしていない。
    disabled: bool,
    /// プラグインのテーマと書体（読み込めたときだけ）。
    themes: Vec<PluginTheme>,
    fonts: Vec<PluginFont>,
    /// 読み直しを頼まれた番号（[`Plugins::requests`]）。頼まれる前に始まった見張りの結果では、頼みを消さない。
    requested: u64,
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
    pub source: Source,
    pub name: String,
    /// 宣言を読めたときの版と、使う権限。
    pub version: Option<String>,
    pub permissions: Vec<String>,
    /// 中身の指紋（[`enable`] に渡す）。
    pub fingerprint: String,
    /// 利用者が有効にしていないので動かしていない（[`enable`]）。
    pub disabled: bool,
    /// ページの題名（ページを登録していなければ `None`）。
    pub page: Option<String>,
    /// ページのアイコンの名前（[`icon`] で引く）。
    pub icon: Option<String>,
    /// バーに固定している（[`pin`]）。
    pub pinned: bool,
    /// プラグインが `nyaw.bar.visible` で決めた、バーに出すか（`None` は固定に従う）。
    pub bar: Option<bool>,
    pub error: Option<String>,
}

/// 文字盤の一覧が変わったら呼ぶもの（[`on_faces_changed`]）と、最後に知らせた一覧の名前。[`Plugins`] とは別に持つ
/// （[`start`] は [`Plugins`] があれば何もしないので、読み込みを始める前に頼まれても、[`Plugins`] を作らないため）。
#[derive(Default)]
struct FaceListeners {
    listeners: Vec<FaceListener>,
    names: Vec<String>,
}

impl Global for FaceListeners {}

type FaceListener = std::rc::Rc<dyn Fn(&mut App)>;

/// 読み込んだプラグインと、開いているページ。
#[derive(Default)]
pub struct Plugins {
    list: Vec<Plugin>,
    views: Vec<(String, PanelId, WeakEntity<PluginPage>)>,
    /// 時間を待っているタイマー（ID → プラグイン、タスク）。止めたタイマーのタスクは捨てる。
    tasks: HashMap<u64, (String, Task<()>)>,
    /// 有効にしたプラグインと、それを保存する先。
    approvals: Approvals,
    store: Store,
    /// まだファイルに書けていない、この nyaw での許可の変更。
    pending: Arc<Mutex<Pending>>,
    /// バーに固定したプラグインの ID（並べる順）と、それを書く先。
    pins: SavedList,
    /// 利用者が止めた同梱のプラグインの ID と、それを書く先。
    off: SavedList,
    /// 最後に読んだ許可のファイルの中身（ほかの nyaw が変えたら、読み直して反映する）。
    on_disk: Option<Approvals>,
    /// インストール先。削除はこの直下のフォルダーに限る。
    installed_root: Option<PathBuf>,
    /// 読み直しの頼みの通し番号。
    requests: u64,
    /// 管理の操作の失敗と、それが解けたと分かる出来事。設定の画面に出す。
    notices: Vec<(Notice, Clears)>,
    /// ファイルに書けたと分かった変更の番号の最大（それまでの変更の保存の失敗は、もう解けているので知らせない）。
    written: u64,
    /// 削除している途中のフォルダー（終わるまで、ほかの操作を受け付けない）。
    removing: HashSet<PathBuf>,
    /// フォルダーごとの、無効にしたり消したりした回数（ほかの nyaw がしたものも含む）。有効にする確定が今の中身を
    /// 読んでいる間に無効にされたら、その確定では有効にしない（遅れて終わった確定で、利用者が無効にしたものを戻さない
    /// ため）。
    revoked: HashMap<PathBuf, u64>,
    /// ID ごとの、今の許可をこの nyaw で与えた変更の番号（[`Pending`]）。保存で書かなかった確定を取り消すときに、その
    /// 確定が与えた許可だけを外す（同じ中身を後で有効にし直して書けた許可は残す）。
    granted_by: HashMap<String, u64>,
    /// 開いている WebSocket（ID → 開いたプラグインと読み込み、つないでいるもの）。落とすと閉じる。
    sockets: HashMap<u64, (String, u64, net::websocket::WebSocket)>,
    /// 開いている OSCQuery のサーバー（プラグイン → 開いた読み込みと、サーバー）。落とすと止まる。
    osc_servers: HashMap<String, (u64, net::oscquery::Server)>,
    /// `nyaw.storage` を書く先（`None` なら書かず、この起動の間だけ残す）と、読んだ値（プラグインの ID → 値）。
    data_dir: Option<PathBuf>,
    stored: HashMap<String, Stored>,
    /// 値のファイルを書く頼みの通し番号（後の頼みを、先の頼みで上書きしないため）。
    storage_saves: u64,
    /// まだ書いていない、値のファイルの最新の頼み（ID → 置き場、番号、書く値）と、書いているタスクがある ID。
    unwritten: HashMap<String, (PathBuf, u64, storage::Write)>,
    writing: HashSet<String>,
    /// 削除しているフォルダーと、そのプラグインの ID（フォルダーを消せたら、残した値も消す）。
    forget: HashMap<PathBuf, (String, Option<Stored>)>,
}

impl Global for Plugins {}

impl Plugins {
    fn saved_list(&mut self, kind: ListKind) -> &mut SavedList {
        match kind {
            ListKind::Pins => &mut self.pins,
            ListKind::Off => &mut self.off,
        }
    }

    fn find_mut(&mut self, key: &str) -> Option<&mut Plugin> {
        self.list.iter_mut().find(|p| p.key() == key)
    }

    /// 次の見張りでプラグイン `key` を読み直させる。
    fn request_reload(&mut self, key: &str) {
        self.requests += 1;
        let n = self.requests;
        if let Some(p) = self.find_mut(key) {
            p.stamp = RELOAD;
            p.requested = n;
        }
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
        // 読み直したり止めたりしたプラグインの WebSocket は閉じる（落とすと閉じる）。
        let running = plugin.filter(|p| p.vm.is_some()).map(|p| p.generation);
        self.sockets
            .retain(|_, (k, generation, _)| k != key || running == Some(*generation));
        // OSCQuery のサーバーも同じ。
        self.osc_servers
            .retain(|k, (generation, _)| k != key || running == Some(*generation));
    }
}

/// 読み込みを始める（2 回目以降は何もしない）。[`set_dev_dirs`] のフォルダーを見張る。凍結していれば（[`freeze`]）、
/// 読み込みも見張りもしない。
pub fn start(cx: &mut App) {
    if cx.has_global::<Plugins>() {
        return;
    }
    if frozen() {
        cx.set_global(Plugins::default());
        return;
    }
    follow_theme(cx);
    let store = approvals_path().map_or(Store::Unknown, Store::File);
    let file = match &store {
        Store::File(path) => Some(path.clone()),
        _ => None,
    };
    // 読めなければ、どのプラグインも動かさない（保存のときに読み直すので、ファイルの許可は消えない）。
    let on_disk = file.as_deref().map(read_approvals).and_then(|read| {
        read.inspect_err(|e| logger::warn!("cannot read the plugin approvals", error = e))
            .ok()
    });
    cx.set_global(Plugins {
        approvals: on_disk.clone().unwrap_or_default(),
        on_disk,
        store,
        pins: SavedList::open(ListKind::Pins),
        off: SavedList::open(ListKind::Off),
        installed_root: installed_dir(),
        data_dir: os::config_dir().map(|d| d.join("plugin-data")),
        ..Plugins::default()
    });
    let installed = installed_dir();
    if let Some(dir) = &installed {
        // 利用者がファイルを置けるよう、先に作っておく。
        if let Err(e) = os::create_dir(dir) {
            logger::warn!(
                "cannot create the plugin folder",
                path = dir.display(),
                error = e
            );
        }
    }
    // インストール先を `--plugins` にも指定されたら、インストール先として扱う（有効にしたものだけを動かす）。
    let mut roots: Vec<(PathBuf, Source)> = (DEV_DIRS.get().into_iter().flatten())
        .filter(|d| !installed.as_deref().is_some_and(|i| os::same_path(d, i)))
        .map(|d| (d.clone(), Source::Dev))
        .collect();
    if let Some(dir) = installed {
        roots.push((dir, Source::Installed));
    }
    let data_dir = cx.global::<Plugins>().data_dir.clone();
    cx.spawn(async move |cx| {
        // 埋め込んだプラグインを先に読み、その ID を利用者のプラグインに使わせない（残した値は別のスレッドで読んでから）。
        let dir = data_dir.clone();
        let changes = cx
            .background_executor()
            .spawn(async move {
                let mut changes = bundled(None);
                attach_disk(&mut changes, dir.as_deref());
                changes
            })
            .await;
        cx.update(|cx| apply(changes, cx));
        let mut watch = Watch::default();
        loop {
            let (known, since) = cx.update(|cx| {
                let p = cx.global::<Plugins>();
                // 埋め込んだプラグインはフォルダーに無いので、見張りに渡さない（渡すと消えたものとして扱う）。
                let known = (p.list.iter())
                    .filter(|p| p.source != Source::Bundled)
                    .map(|p| (p.dir.clone(), p.stamp))
                    .collect();
                (known, p.requests)
            });
            let roots = roots.clone();
            let file = file.clone();
            let dir = data_dir.clone();
            let pending = cx.update(|cx| cx.global::<Plugins>().pending.clone());
            let (changes, on_disk);
            (changes, on_disk, watch) = cx
                .background_executor()
                .spawn(async move {
                    let mut changes = scan(&roots, known, &mut watch);
                    attach_disk(&mut changes, dir.as_deref());
                    // ほかの nyaw が変えた許可も、次に読み込むプラグインに効かせる。
                    let saved = lock(&pending).saved;
                    let on_disk = file.as_deref().and_then(|f| read_approvals(f).ok());
                    (changes, on_disk.map(|on_disk| (on_disk, saved)), watch)
                })
                .await;
            cx.update(|cx| {
                if let Some((on_disk, saved)) = on_disk {
                    refresh_approvals(on_disk, saved, cx);
                }
                apply_scan(changes, since, cx);
                reload_bundled(cx);
            });
            cx.background_executor().timer(POLL).await;
        }
    })
    .detach();
}

/// 読み直した許可のファイル `on_disk` を反映する（ほかの nyaw が変えたとき）。まだ書けていないこの nyaw の変更は、その
/// 上に当てて保つ。許可が変わったインストール済みのプラグインは、次の見張りで読み直す（取り消されたら止まる）。
///
/// `saved` はファイルを読む直前の [`Pending::saved`]。読んだ後にこの nyaw の保存が終わっていたら、`on_disk` は保存前の
/// 中身かもしれず、書けた変更はもう列に無いので、当てると取り消した許可が戻る。反映せずに、次の見張りで読み直す。
fn refresh_approvals(on_disk: Approvals, saved: u64, cx: &mut App) {
    cx.update_global::<Plugins, _>(|plugins, _| {
        let pending = plugins.pending.clone();
        // 確かめてから当てるまでの間に、保存に変更を外させない。
        let pending = lock(&pending);
        if pending.saved != saved {
            return;
        }
        if plugins.on_disk.as_ref() == Some(&on_disk) {
            return;
        }
        // ほかの nyaw が無効にしたり消したりした許可も、無効にした回数に数える（読み取り中の確定で戻さないため）。
        if let Some(before) = &plugins.on_disk {
            for grant in (before.iter())
                .filter(|(id, grant)| on_disk.get(*id).is_none_or(|now| now.dir != grant.dir))
                .map(|(_, grant)| grant)
            {
                *plugins.revoked.entry(grant.dir.clone()).or_default() += 1;
            }
        }
        let mut approvals = on_disk.clone();
        plugins.on_disk = Some(on_disk);
        pending.apply(&mut approvals);
        let changed: Vec<String> = (plugins.list.iter())
            .filter(|p| p.source == Source::Installed)
            .filter(|p| {
                let id = p.manifest.as_ref().map(|m| &m.id);
                id.is_some_and(|id| approvals.get(id) != plugins.approvals.get(id))
            })
            .map(Plugin::key)
            .collect();
        plugins.approvals = approvals;
        for key in changed {
            plugins.request_reload(&key);
        }
        // 許可を取り消したプラグインの WebSocket は、読み直すのを待たずに閉じる（落とすと閉じる）。
        let list = &plugins.list;
        let approvals = &plugins.approvals;
        plugins.sockets.retain(|_, (key, _, _)| {
            list.iter()
                .find(|p| &p.key() == key)
                .is_some_and(|p| allowed_by(p, approvals))
        });
        plugins.osc_servers.retain(|key, _| {
            list.iter()
                .find(|p| &p.key() == key)
                .is_some_and(|p| allowed_by(p, approvals))
        });
    });
}

/// 読み込んだプラグインの一覧（読み込んだ順）。
pub fn list(cx: &App) -> Vec<Summary> {
    let Some(plugins) = cx.try_global::<Plugins>() else {
        return Vec::new();
    };
    plugins
        .list
        .iter()
        .map(|p| (p, p.vm.as_ref().and_then(|vm| vm.page())))
        .map(|(p, page)| Summary {
            key: p.key(),
            dir: p.dir.clone(),
            source: p.source,
            version: p.manifest.as_ref().map(|m| m.version.clone()),
            permissions: p
                .manifest
                .as_ref()
                .map(|m| m.permissions.clone())
                .unwrap_or_default(),
            fingerprint: p.fingerprint.clone(),
            disabled: p.disabled,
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
            page: page.as_ref().map(|page| page.title.clone()),
            icon: page.and_then(|page| page.icon),
            pinned: plugins.pins.contains(&p.key()),
            bar: p.vm.as_ref().and_then(|vm| vm.bar()),
            error: p.error.clone(),
        })
        .collect()
}

/// バーに並べるプラグイン（固定した順。続けて、固定していないがプラグインが出すと決めたもの）。動いていて、ページを
/// 登録しているものだけ。プラグインが隠したものは、固定していても出さない（`nyaw.bar.visible`）。
pub fn bar(cx: &App) -> Vec<Summary> {
    let Some(plugins) = cx.try_global::<Plugins>() else {
        return Vec::new();
    };
    let list = list(cx);
    let shown = |p: &&Summary| p.page.is_some() && p.error.is_none() && !p.disabled;
    // 固定した順に並べ、プラグインが隠したものは除く。固定していなくても、プラグインが出すと決めたものは後ろに足す。
    let pinned = (plugins.pins.ids.iter())
        .filter_map(|key| list.iter().find(|p| &p.key == key))
        .filter(|p| p.bar != Some(false));
    let asked = (list.iter()).filter(|p| !p.pinned && p.bar == Some(true));
    pinned.chain(asked).filter(shown).cloned().collect()
}

/// アイコンの名前 `name` の絵（[`ICONS`] に無ければ `None`）。
pub fn icon(name: &str) -> Option<&'static design::Icon> {
    tree::icon(name).ok()
}

/// プラグイン `key` をバーに固定する（`on` が偽なら外す）。固定したものは末尾に足す。保存に失敗したら、設定の画面に
/// 出す（固定は今回の起動の間は効く）。
pub fn pin(key: &str, on: bool, cx: &mut App) {
    cx.update_global::<Plugins, _>(|plugins, _| plugins.pins.set(key, on));
    cx.refresh_windows();
    save_list(ListKind::Pins, cx);
}

/// 同梱のプラグイン `key` を動かす（`on` が偽なら止める）。止めるときはすぐに止め（そのプラグインのテーマを選んでいたら
/// 組み込みのテーマに戻す）、動かすときはすぐに読み込み直す。
/// 止めたことは設定の保存先に書き、起動し直しても止めたままにする（保存に失敗したら、設定の画面に出す）。同梱でない
/// プラグインには何もしない（インストールしたものは [`enable`] と [`disable`]）。
pub fn set_bundled(key: &str, on: bool, cx: &mut App) {
    let dir = cx.update_global::<Plugins, _>(|plugins, _| {
        let i =
            (plugins.list.iter()).position(|p| p.source == Source::Bundled && p.key() == key)?;
        plugins.off.set(key, !on);
        let plugin = &mut plugins.list[i];
        if !on {
            plugin.vm = None;
            plugin.disabled = true;
            // 止めたものは動いていないので、止まった理由も出さない。
            plugin.error = None;
            plugins.prune(key);
        }
        Some(plugins.list[i].dir.clone())
    });
    let Some(dir) = dir else {
        return;
    };
    if on {
        apply(bundled(Some(&dir)), cx);
    } else {
        notify(key, cx);
        cx.refresh_windows();
        forget_theme(key, cx);
    }
    save_list(ListKind::Off, cx);
}

/// 並び `kind` を今の中身で保存する（ファイルの操作なので別のスレッドで）。
fn save_list(kind: ListKind, cx: &mut App) {
    let save = cx.update_global::<Plugins, _>(|plugins, _| {
        let list = plugins.saved_list(kind);
        list.saves += 1;
        let text = kind.to_text(&list.ids).map_err(|e| e.to_string());
        (list.store.clone(), list.saves, text, list.written.clone())
    });
    let (store, n, text, written) = save;
    let path = match store {
        ListStore::Memory => return,
        ListStore::Broken(e) => return list_saved(kind, n, Err(e), cx),
        ListStore::File(path) => path,
    };
    let text = match text {
        Ok(text) => text,
        Err(e) => return list_saved(kind, n, Err(e), cx),
    };
    cx.spawn(async move |cx| {
        let result = cx
            .background_executor()
            .spawn(async move { write_list(&path, n, &text, &written).map_err(|e| e.to_string()) })
            .await;
        cx.update(|cx| list_saved(kind, n, result, cx));
    })
    .detach();
}

/// 並び `kind` の `n` 番の保存の結果を反映する。成功したら、それまでの保存の失敗の通知を消す（保存は並びをすべて
/// 書くので、前の失敗も解ける）。後の保存がもう書けていたら、遅れて届いた失敗は出さない。
fn list_saved(kind: ListKind, n: u64, result: Result<(), String>, cx: &mut App) {
    let plugins = cx.global_mut::<Plugins>();
    let solved = |plugins: &mut Plugins, n| {
        (plugins.notices)
            .retain(|(_, c)| !matches!(c, Clears::Saved(k, m) if *k == kind && *m <= n));
    };
    match result {
        Ok(()) => {
            solved(plugins, n);
            cx.refresh_windows();
        }
        Err(_) if plugins.saved_list(kind).written.load(Ordering::Acquire) >= n => {}
        Err(e) => {
            // 同じ失敗を保存のたびに重ねない。
            solved(plugins, n);
            add_notice(Notice::new(kind.unsaved(), e), Clears::Saved(kind, n), cx);
        }
    }
}

/// 並びの保存を 1 つずつ行うためのロック（UI のスレッドは取らない）。
static WRITING_LISTS: Mutex<()> = Mutex::new(());

/// 並びの `n` 番の保存で `text` を書く。`written` は書けた保存の番号の上限で、後から頼んだ保存が先に書けていたら、
/// 先に頼んだ保存は書かない。
fn write_list(path: &Path, n: u64, text: &str, written: &AtomicU64) -> std::io::Result<()> {
    let _writing = lock(&WRITING_LISTS);
    if written.load(Ordering::Acquire) > n {
        return Ok(());
    }
    os::replace_file(path, text)?;
    written.fetch_max(n, Ordering::AcqRel);
    Ok(())
}

/// 並びのファイルを読む（無ければ空）。読めないときや形が壊れているときは失敗にする。
fn read_list(kind: ListKind, path: &Path) -> Result<Vec<String>, String> {
    match os::read_text(path) {
        Ok(text) => kind
            .parse(&text)
            .map_err(|e| format!("{}: {}", path.display(), e.message())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

enum Change {
    Read {
        dir: PathBuf,
        source: Source,
        stamp: u64,
        /// `files` の指紋（[`fingerprint`]。大きなファイルでは時間がかかるので、読んだスレッドで求める）。
        fingerprint: String,
        files: Result<Vec<(String, Vec<u8>)>, String>,
        /// 別のスレッドで読んだ、`plugin.toml` の ID の残した値（[`storage::read_for`]。書く先が無ければ `None`）。
        disk: Option<(String, Result<storage::Values, String>)>,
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
/// プラグインはフォルダーか、パッケージ（[`package`]）のファイルとして置く。
fn scan(roots: &[(PathBuf, Source)], known: Vec<(PathBuf, u64)>, watch: &mut Watch) -> Vec<Change> {
    let mut candidates = Vec::new();
    let mut seen = Vec::new();
    for (root, source) in roots {
        let entries = os::subdirs(root).and_then(|mut dirs| {
            let files = os::files(root)?;
            dirs.extend(files.into_iter().filter(|f| package::is_package(f)));
            Ok(dirs)
        });
        let dirs = match entries {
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
            let (stamp, failed) = match stamp(&dir) {
                Ok(stamp) => (stamp, None),
                Err(e) => (UNREADABLE, Some(e.to_string())),
            };
            if !known.iter().any(|(d, s)| *d == dir && *s == stamp) {
                candidates.push((dir, *source, stamp, failed));
            }
        }
    }
    // 前の回に最後に読んだフォルダーより後ろのものから読む。
    candidates.sort_by(|a, b| a.0.cmp(&b.0));
    let after_last = |d: &PathBuf| watch.last.as_ref().is_none_or(|last| d > last);
    candidates.sort_by_key(|(d, ..)| !after_last(d));
    let mut changes: Vec<Change> = known
        .into_iter()
        .filter(|(dir, _)| !seen.contains(dir))
        .map(|(dir, _)| Change::Removed(dir))
        .collect();
    // 1 つのフォルダーは SIZE_LIMIT までしか読まないので、1 回に読む量（失敗した読み取りを含む）は数で抑えられる。
    for (dir, source, stamp, failed) in candidates.into_iter().take(READS_PER_SCAN) {
        let files = match failed {
            Some(e) => Err(e),
            None => read(&dir),
        };
        watch.last = Some(dir.clone());
        changes.push(Change::Read {
            dir,
            source,
            stamp,
            fingerprint: files.as_deref().map(fingerprint).unwrap_or_default(),
            files,
            disk: None,
        });
    }
    changes
}

/// プラグインの中身（相対パスとファイルの中身）の指紋（SHA-256 の 16 進）。有効にしたときの中身から替わっていないかを
/// 見る。パスと中身の境目をずらした別の中身が同じ指紋にならないよう、それぞれの長さも含める。
fn fingerprint(files: &[(String, Vec<u8>)]) -> String {
    use sha2::Digest;
    let mut hasher = sha2::Sha256::new();
    for part in (files.iter()).flat_map(|(path, bytes)| [path.as_bytes(), bytes.as_slice()]) {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part);
    }
    (hasher.finalize().iter())
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// プラグインのフォルダーかパッケージ `path` の、今の中身の指紋（許可に記録する値）。撮影用の見本など、許可の
/// ファイルを外から書くときに使う。
pub fn content_fingerprint(path: &Path) -> Result<String, String> {
    read(path).map(|files| fingerprint(&files))
}

/// `path` のプラグインがパッケージか（拡張子がパッケージのものでも、フォルダーならフォルダーとして扱う）。
fn packed(path: &Path) -> bool {
    package::is_package(path) && !os::is_dir(path)
}

/// プラグインのフォルダーかパッケージ `path` の、変わったかを見る値（[`os::tree_stamp`]、[`package::stamp`]）。
fn stamp(path: &Path) -> std::io::Result<u64> {
    if packed(path) {
        package::stamp(path)
    } else {
        os::tree_stamp(path)
    }
}

/// プラグインのフォルダーかパッケージ `path` のファイル（相対パスと中身）。
fn read(path: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    freeze::check()?;
    if packed(path) {
        package::read(path)
    } else {
        os::read_tree(path, SIZE_LIMIT).map_err(|e| e.to_string())
    }
}

/// プラグインのフォルダーかパッケージ `path` があるか。
fn exists(path: &Path) -> bool {
    if packed(path) {
        os::is_file(path)
    } else {
        os::is_dir(path)
    }
}

/// プラグインのフォルダーかパッケージ `path` を消す。
///
/// `shown`（[`Plugin::fingerprint`]）は、削除を頼んだときの中身の指紋。頼んだ後にインストールで新しい版に置き換わって
/// いたら、利用者が見ていない版なので消さずに失敗にする。確かめてから消すまでの間は、[`package::install`] を待たせる。
fn remove_entry(path: &Path, shown: &str) -> std::io::Result<()> {
    package::locked(path.parent().unwrap_or(path), || {
        if exists(path) && (read(path).as_deref().map(fingerprint)).unwrap_or_default() != shown {
            return Err(std::io::Error::other(
                "the plugin changed while it was being removed",
            ));
        }
        if packed(path) {
            os::remove_file(path)
        } else {
            os::remove_tree(path)
        }
    })
}

/// 変更を一覧に当てる（見張りを始めた後の読み直しの頼みは無い）。
fn apply(changes: Vec<Change>, cx: &mut App) -> bool {
    let since = cx.try_global::<Plugins>().map_or(0, |p| p.requests);
    apply_scan(changes, since, cx)
}

/// 見張りの結果を一覧に当てる。`since` は見張りを始めたときの読み直しの頼みの番号で、それより後の頼みは、この結果で
/// 消さずに次の見張りへ残す（頼む前の中身を読んだかもしれないため）。変わったものがあれば、開いているページと
/// ウィンドウを描き直して `true` を返す。
fn apply_scan(changes: Vec<Change>, since: u64, cx: &mut App) -> bool {
    // 凍結していれば、コードだけでなく、テーマと書体も読み込まない。
    if changes.is_empty() || frozen() {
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
                Change::Read {
                    dir,
                    source,
                    stamp,
                    fingerprint,
                    files,
                    disk,
                } => {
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
                    let mut requested = 0;
                    if let Some(i) = old {
                        // ID を変えたときも、前の ID のタイマーを捨てる。
                        let gone = plugins.list.remove(i);
                        requested = gone.requested;
                        let gone = gone.key();
                        plugins.prune(&gone);
                        touched.push(gone);
                    }
                    let taken: Vec<String> = plugins.list.iter().map(Plugin::key).collect();
                    let (stored, known) = (&mut plugins.stored, plugins.data_dir.is_some());
                    let mut disk = disk;
                    let mut storage = |id: &str| stored_values(stored, known, disk.take(), id);
                    let mut plugin = load(
                        dir,
                        source,
                        stamp,
                        fingerprint,
                        files,
                        &taken,
                        &plugins.approvals,
                        &plugins.off.ids,
                        lang,
                        &mut storage,
                    );
                    if requested > since {
                        plugin.stamp = RELOAD;
                        plugin.requested = requested;
                    }
                    let key = plugin.key();
                    if let Some(vm) = &plugin.vm {
                        started.push((key.clone(), vm.take_started()));
                    }
                    // 読み直したものは元の位置に戻す（一覧の並びを、読み直しや有効・無効の切り替えで変えない）。
                    match old {
                        Some(i) => plugins.list.insert(i.min(plugins.list.len()), plugin),
                        None => plugins.list.push(plugin),
                    }
                    plugins.prune(&key);
                    touched.push(key);
                }
            }
        }
    });
    for (key, timers) in started {
        start_timers(&key, timers, cx);
        send_requests(&key, cx);
        open_sockets(&key, cx);
        save_storage(&key, cx);
        // 送るのはサーバーが動いている間だけなので、init.luau の中で頼んだ分も送れるよう、先にサーバーを開く。
        serve_osc(&key, cx);
        send_osc(&key, cx);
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
/// インストールしたプラグインは、同じ中身に宣言した権限をすべて許可して有効にしたときだけ動かす（`approvals`）。同梱のプラグインは、
/// 利用者が止めたもの（`off`）を除いて動かす。
#[allow(clippy::too_many_arguments)]
fn load(
    dir: PathBuf,
    source: Source,
    stamp: u64,
    fingerprint: String,
    files: Result<Vec<(String, Vec<u8>)>, String>,
    taken: &[String],
    approvals: &Approvals,
    off: &[String],
    lang: &'static str,
    storage: &mut dyn FnMut(&str) -> BTreeMap<String, String>,
) -> Plugin {
    let mut plugin = Plugin {
        dir,
        source,
        manifest: None,
        vm: None,
        error: None,
        stamp,
        fingerprint,
        generation: NEXT_GENERATION.fetch_add(1, Ordering::Relaxed),
        wanted: None,
        disabled: false,
        requested: 0,
        themes: Vec::new(),
        fonts: Vec::new(),
    };
    let result = files.and_then(|files| {
        let manifest = files
            .iter()
            .find(|(p, _)| p == "plugin.toml")
            .ok_or("plugin.toml is missing")?;
        let text = std::str::from_utf8(&manifest.1).map_err(|_| "plugin.toml: not UTF-8")?;
        let manifest =
            Manifest::parse(text, source == Source::Bundled).map_err(|e| e.to_string())?;
        if taken.contains(&manifest.id) {
            plugin.wanted = Some(manifest.id.clone());
            return Err(format!(
                "another plugin already uses the id {:?}",
                manifest.id
            ));
        }
        plugin.manifest = Some(manifest.clone());
        if source == Source::Installed
            && !approved(&manifest, &plugin.dir, &plugin.fingerprint, approvals)
        {
            return Ok(None);
        }
        if source == Source::Bundled && off.contains(&manifest.id) {
            // 起動のときに読んだ値を覚えておく（有効にし直すときはファイルを読まないため）。
            storage(&manifest.id);
            return Ok(None);
        }
        let themes = theme::read(&files)?;
        let fonts = font::read(&files)?;
        let vm = Vm::start(
            &manifest.id,
            &files,
            lang,
            &manifest.permissions,
            storage(&manifest.id),
        )?;
        Ok(Some((vm, themes, fonts)))
    });
    match result {
        Ok(None) => {
            logger::info!(
                "plugin is not enabled",
                plugin = plugin.key(),
                path = plugin.dir.display()
            );
            plugin.disabled = true;
        }
        Ok(Some((vm, themes, fonts))) => {
            logger::info!(
                "plugin loaded",
                plugin = plugin.key(),
                path = plugin.dir.display()
            );
            plugin.vm = Some(vm);
            plugin.themes = themes;
            plugin.fonts = fonts;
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

/// フォルダー `dir` の、中身の指紋が `fingerprint` のプラグインを有効にしてあり、宣言した権限をすべて許可しているか
/// （中身が替わったら、もう一度有効にしてもらう。別のフォルダーに置いた同じ ID のプラグインにも、もう一度求める）。
fn approved(manifest: &Manifest, dir: &Path, fingerprint: &str, approvals: &Approvals) -> bool {
    approvals.get(&manifest.id).is_some_and(|grant| {
        grant.dir == dir
            && grant.fingerprint == fingerprint
            && manifest
                .permissions
                .iter()
                .all(|p| grant.permissions.contains(p))
    })
}

/// 管理の操作の対象: 一覧（[`list`]）で利用者に見せたプラグイン。見せた後に一覧が変わっていたら（同じ ID の別の
/// フォルダーに替わった、権限が増えたなど）、操作せずに失敗を返す。
pub struct Target<'a> {
    pub key: &'a str,
    pub dir: &'a Path,
}

/// 管理の操作の失敗。`key` は文言のキー（`plugins.*`）で、`{error}` に `error` を入れて出す。
#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub key: &'static str,
    pub error: String,
}

impl Notice {
    fn new(key: &'static str, error: impl ToString) -> Self {
        Self {
            key,
            error: error.to_string(),
        }
    }
}

/// 操作の対象が、見せたときから変わったときの失敗。
fn changed() -> Notice {
    Notice::new("plugins.changed", "")
}

/// インストールしたプラグインを、見せた権限 `permissions` を許可して有効にし、次の見張りで読み直す。`shown` は
/// 見せたときの中身の指紋（[`Summary::fingerprint`]）で、今の中身と違えば有効にしない。今の中身は、読むのに時間が
/// かかるのでほかのスレッドで読み、読み終えてから有効にする。
pub fn enable(target: Target, permissions: &[String], shown: &str, cx: &mut App) {
    let key = target.key.to_string();
    let dir = target.dir.to_path_buf();
    let permissions = permissions.to_vec();
    let shown = shown.to_string();
    let reading = dir.clone();
    let revoked = revoked_count(&dir, cx);
    let plugins = cx.global::<Plugins>();
    let (store, pending) = (plugins.store.clone(), plugins.pending.clone());
    let id = (plugins.list.iter())
        .find(|p| p.dir == dir)
        .and_then(|p| p.manifest.as_ref().map(|m| m.id.clone()));
    let before = id
        .as_ref()
        .and_then(|id| plugins.approvals.get(id).cloned());
    cx.spawn(async move |cx| {
        let (current, on_file) = cx
            .background_executor()
            .spawn(async move {
                let on_file = id.map_or(OnFile::Unchecked, |id| on_file(&store, &pending, &id));
                (read(&reading).map(|files| fingerprint(&files)), on_file)
            })
            .await;
        cx.update(|cx| {
            let target = Target {
                key: &key,
                dir: &dir,
            };
            let current = current.ok();
            let started = Started {
                revoked,
                before,
                on_file,
            };
            enable_read(
                target,
                &permissions,
                &shown,
                current.as_deref(),
                started,
                cx,
            );
        });
    })
    .detach();
}

/// 確定を読み始めたときの様子。
struct Started {
    /// [`revoked_count`]（読んでいる間に、この nyaw で無効にされたら有効にしない）。
    revoked: u64,
    /// この nyaw が知っていた、この ID への許可。読んだファイルの許可（[`OnFile::Read`]）と違えば、読み始めるまでの
    /// 間にほかの nyaw が替えたので、有効にしない。
    before: Option<Grant>,
    /// 許可のファイルにあった、この ID への許可（[`on_file`]）。
    on_file: OnFile,
}

/// 確定を読み始めたときの、許可のファイルでのこの ID への許可。
#[derive(Debug)]
enum OnFile {
    /// ファイルに保存しない（確かめない）。
    Unchecked,
    /// 読めた許可。保存のときにこれと違えば、ほかの nyaw がその間に無効にしたり替えたりしたので、この許可は書かない
    /// （[`Edit::GrantIf`]）。
    Read(Option<Grant>),
    /// 読めなかった。確かめられないので、有効にしない（その間にほかの nyaw が無効にしていても分からないため）。
    Unreadable(String),
}

/// 許可のファイルにある ID `id` への許可に、この nyaw のまだ書いていない変更を当てたもの。この nyaw の保存とは重ならない
/// ように読む（変更を書いて列から外す途中を見ない）。ファイルが無ければ、許可は無い。
fn on_file(store: &Store, pending: &Mutex<Pending>, id: &str) -> OnFile {
    let Store::File(path) = store else {
        return OnFile::Unchecked;
    };
    let _writing = lock(&WRITING);
    match read_approvals(path) {
        Ok(mut enabled) => {
            lock(pending).apply(&mut enabled);
            OnFile::Read(enabled.remove(id))
        }
        Err(e) => OnFile::Unreadable(e),
    }
}

/// フォルダー `dir` を無効にしたり消したりした回数（[`Plugins::revoked`]）。
fn revoked_count(dir: &Path, cx: &App) -> u64 {
    (cx.global::<Plugins>().revoked.get(dir).copied()).unwrap_or(0)
}

/// [`enable`] の続き。`current` は今の中身の指紋（読めなければ `None`）、`started` は読み始めたときの様子。
fn enable_read(
    target: Target,
    permissions: &[String],
    shown: &str,
    current: Option<&str>,
    started: Started,
    cx: &mut App,
) {
    let permissions = permissions.to_vec();
    let fingerprint = shown.to_string();
    let unchanged = current == Some(shown);
    let dir = target.dir.to_path_buf();
    manage(
        target,
        "plugins.enable_unsaved",
        cx,
        move |plugins, manifest| {
            // 消したフォルダーの行が一覧に残っていても、そのフォルダーへの許可は作らない。見張りがまだ読み直して
            // いなくても、見せた後に中身が替わっていたら許可しない。
            let same = unchanged
                && plugins.revoked.get(&dir).copied().unwrap_or(0) == started.revoked
                && (plugins.list.iter()).any(|p| p.dir == dir && p.fingerprint == fingerprint)
                && manifest.permissions == permissions;
            let moved = matches!(&started.on_file, OnFile::Read(read) if *read != started.before);
            if frozen() || !same || moved || !exists(&dir) {
                return Err(changed());
            }
            // 許可のファイルは UTF-8 なので、書けないパスは先に断る（書けない変更が残ると、後の保存がすべて失敗する）。
            if dir.to_str().is_none() {
                return Err(Notice::new("plugins.unsupported_path", dir.display()));
            }
            let grant = Grant {
                dir,
                fingerprint,
                permissions,
            };
            match started.on_file {
                OnFile::Read(on_file) => plugins.grant_if(&manifest.id, grant, on_file),
                OnFile::Unchecked => plugins.grant(&manifest.id, grant),
                OnFile::Unreadable(e) => return Err(Notice::new("plugins.enable_unchecked", e)),
            }
            Ok(())
        },
    );
}

/// インストールしたプラグインを無効にし、すぐに止める。そのプラグインのテーマを選んでいたら、組み込みのテーマに戻す。
pub fn disable(target: Target, cx: &mut App) {
    let dir = target.dir.to_path_buf();
    let id = manage(
        target,
        "plugins.disable_unsaved",
        cx,
        move |plugins, manifest| {
            plugins.revoke(&manifest.id, dir);
            Ok(())
        },
    );
    if let Some(id) = id {
        forget_theme(&id, cx);
    }
}

/// 利用者がプラグイン `id` を止めたり消したりしたときに呼ぶ。そのプラグインのテーマを選んでいたら、明暗が同じ組み込みの
/// テーマ（ダークかライト）に戻す（設定に書く）。エラーで止まったときや読み直しの間は呼ばない（選んだまま残し、動いたら戻る）。
fn forget_theme(id: &str, cx: &mut App) {
    let ours = |name: &str| {
        name.strip_prefix(id)
            .is_some_and(|rest| rest.starts_with('/'))
    };
    if let preferences::ThemeChoice::Plugin(name) = preferences::get(cx).theme
        && ours(name)
    {
        let theme = match design::Scheme::current(cx).mode {
            design::Mode::Dark => preferences::ThemeChoice::Dark,
            design::Mode::Light => preferences::ThemeChoice::Light,
        };
        preferences::set(preferences::Preference::Theme(theme), cx);
    }
}

/// 一覧で見せたプラグイン `target` の位置（替わっていたら [`changed`]、削除している途中なら操作しない）。
fn position(plugins: &Plugins, target: &Target) -> Result<usize, Notice> {
    if plugins.removing.contains(target.dir) {
        return Err(Notice::new("plugins.removing", ""));
    }
    plugins
        .list
        .iter()
        .position(|p| p.dir == target.dir && p.key() == target.key && p.source == Source::Installed)
        .ok_or_else(changed)
}

/// 対象のプラグインの許可を `change` で変え、止めてから次の見張りで読み直させ、許可を保存する。保存に失敗したら
/// `unsaved` の文言で知らせる。変えられたら、そのプラグインの ID を返す。
fn manage(
    target: Target,
    unsaved: &'static str,
    cx: &mut App,
    change: impl FnOnce(&mut Plugins, &Manifest) -> Result<(), Notice>,
) -> Option<String> {
    let result = cx.update_global::<Plugins, _>(|plugins, _| {
        plugins.notices.retain(|(_, c)| *c != Clears::NextAction);
        let i = position(plugins, &target)?;
        let manifest = plugins.list[i].manifest.clone().ok_or_else(changed)?;
        change(plugins, &manifest)?;
        // 無効にするときは、保存を待たずにすぐ止める。有効にするときは、読み直して動かす。
        let plugin = &mut plugins.list[i];
        plugin.vm = None;
        plugin.disabled = true;
        let key = plugin.key();
        plugins.request_reload(&key);
        plugins.prune(&key);
        Ok::<_, Notice>((key, manifest.id, plugins.save(None)))
    });
    match result {
        Ok((key, id, save)) => {
            notify(&key, cx);
            persist(save, unsaved, None, cx);
            Some(id)
        }
        Err(e) => {
            add_notice(e, Clears::NextAction, cx);
            None
        }
    }
}

/// インストールしたプラグインを止め、許可を消してから、フォルダーごと消す（見張りが一覧から外す）。宣言を読めなく
/// なったプラグインも、許可に記録したフォルダーで分かるので消せる。許可の保存に失敗したら、フォルダーは消さない。
/// 終わるまで、このプラグインへのほかの操作（有効にし直すなど）は受け付けない。
pub fn remove(target: Target, cx: &mut App) {
    let dir = target.dir.to_path_buf();
    let result = cx.update_global::<Plugins, _>(|plugins, _| {
        plugins.notices.retain(|(_, c)| *c != Clears::NextAction);
        let i = position(plugins, &target)?;
        // ponytail: 直下のフォルダーかはパスで確かめるだけで、インストール先の親をリンクへ差し替える競合は防いでいない。
        // インストール先の親を差し替えられる人は、利用者のファイルを自由に消せる。
        let inside = plugins
            .installed_root
            .as_deref()
            .is_some_and(|root| dir.parent() == Some(root));
        if !inside {
            return Err(Notice::new("plugins.outside", dir.display()));
        }
        // 残した値は、フォルダーを消せてから消す（`finished`）。ID は宣言から、読めなければこのフォルダーへの許可から
        // 引く（フォルダーのパスは ID に使わない）。消し終えるまでの間も、同じ ID の別のプラグインには空の値を渡し、
        // 書かない。それまで覚えていた値は、削除をやめたら戻す。
        let declared = plugins.list[i].manifest.as_ref().map(|m| m.id.clone());
        let id = declared.clone().or_else(|| {
            (plugins.approvals.iter())
                .find(|(_, grant)| grant.dir == dir)
                .map(|(id, _)| id.clone())
        });
        // 同じ ID のプラグインを削除している途中なら、終わるまで受け付けない（値の退避と戻しを重ねないため）。
        if id
            .as_ref()
            .is_some_and(|id| plugins.forget.values().any(|(other, _)| other == id))
        {
            return Err(Notice::new("plugins.removing", ""));
        }
        let plugin = &mut plugins.list[i];
        plugin.vm = None;
        plugin.disabled = true;
        let shown = plugin.fingerprint.clone();
        let key = plugin.key();
        if let Some(id) = &id {
            let hidden = Stored {
                values: storage::Values::new(),
                writable: false,
            };
            let before = plugins.stored.insert(id.clone(), hidden);
            plugins.forget.insert(dir.clone(), (id.clone(), before));
        }
        // このフォルダーへの許可も消す（ファイルにだけある許可も、保存で消す）。後から同じフォルダーに同じ ID の
        // 別のプラグインを置かれても、許可を求めずに動かさないため。
        plugins.approvals.retain(|_, grant| grant.dir != dir);
        lock(&plugins.pending).push(Edit::Removed(dir.clone()));
        *plugins.revoked.entry(dir.clone()).or_default() += 1;
        plugins.removing.insert(dir.clone());
        plugins.prune(&key);
        Ok((key, declared, plugins.save(Some((dir.clone(), shown)))))
    });
    match result {
        // テーマは止めた時点で一覧から消えるので、削除の結果を待たずに戻す。宣言を読めないプラグインはテーマを出して
        // いないので、許可から引いた ID（今は別のプラグインのものかもしれない）では戻さない。
        Ok((key, declared, save)) => {
            notify(&key, cx);
            persist(save, "plugins.remove_unsaved", Some(dir), cx);
            if let Some(id) = declared {
                forget_theme(&id, cx);
            }
        }
        Err(e) => add_notice(e, Clears::NextAction, cx),
    }
}

/// 失敗の通知が解けたと分かる出来事。ほかの操作が成功しても、関係のない失敗の通知は消さない。
#[derive(Debug, Clone, PartialEq)]
enum Clears {
    /// 次の操作（確かめた対象が替わっていたなど、その場の失敗）。
    NextAction,
    /// この番号までの変更を書けた保存の成功（保存は、まだ書けていない変更をすべて書くので、失敗した変更も書かれる）。
    Written(u64),
    /// このフォルダーの削除の成功。
    Removed(PathBuf),
    /// この並びの、この番号以降の保存の成功。
    Saved(ListKind, u64),
}

/// 許可を保存し、`remove` があればそのフォルダーを消す（ファイルの操作なので別のスレッドで）。結果は設定の画面に出す。
fn persist(save: Save, unsaved: &'static str, remove: Option<PathBuf>, cx: &mut App) {
    let (upto, write) = save;
    cx.spawn(async move |cx| {
        let (written, removed, dropped) =
            cx.background_executor().spawn(async move { write() }).await;
        let (written, gone) = match written {
            Ok((n, gone)) => (Ok(n), gone),
            Err(e) => (Err(Notice::new(unsaved, e)), Vec::new()),
        };
        let removed = removed.map(|r| r.map_err(|e| Notice::new("plugins.remove_failed", e)));
        cx.update(|cx| {
            finished(upto, written, remove, removed, cx);
            // 有効にしてから書くまでの間にフォルダーが無くなったら、有効にしたことは書いていない。
            if !gone.is_empty() {
                let notice = Notice::new("plugins.enable_gone", gone.join(", "));
                add_notice(notice, Clears::NextAction, cx);
            }
            // ほかの nyaw が無効にしたり替えたりしたので書かなかった有効は、この nyaw でも取り消す。
            if !dropped.is_empty() {
                withdraw(dropped, cx);
                add_notice(changed(), Clears::NextAction, cx);
            }
        });
    })
    .detach();
}

/// 保存で書かなかった有効 `dropped`（変更の番号と ID、許可）を取り消す。今の許可がその変更で与えたもののままなら外し
/// （同じ中身を後で有効にし直して書けた許可や、ほかの nyaw が書いた許可は残す）、今の許可で動かせないインストール済みの
/// プラグインは、すぐに止める（[`manage`] で
/// 無効にするのと同じ手順）。許可は次の見張りでファイルから作り直す（書いた時点のファイルは、ほかの保存が後で終わると
/// 古いので使わない。見張りがもうそのファイルを読んでいても作り直すよう、前に読んだファイルは忘れる）。
fn withdraw(dropped: Vec<Dropped>, cx: &mut App) {
    let keys: Vec<String> = cx.update_global::<Plugins, _>(|plugins, _| {
        plugins.on_disk = None;
        for (n, id, grant) in dropped {
            if plugins.granted_by.get(&id) == Some(&n) && plugins.approvals.get(&id) == Some(&grant)
            {
                plugins.granted_by.remove(&id);
                plugins.approvals.remove(&id);
            }
        }
        let approvals = &plugins.approvals;
        let keys: Vec<String> = (plugins.list.iter())
            .filter(|p| (p.vm.is_some() || !p.disabled) && !allowed_by(p, approvals))
            .map(Plugin::key)
            .collect();
        for key in &keys {
            if let Some(plugin) = plugins.find_mut(key) {
                plugin.vm = None;
                plugin.disabled = true;
            }
            plugins.request_reload(key);
            plugins.prune(key);
        }
        keys
    });
    for key in keys {
        notify(&key, cx);
    }
}

/// 番号 `upto` までの変更の保存（と削除）の結果を通知に当てる。成功なら、書けた変更の番号の上限が届く。
fn finished(
    upto: u64,
    written: Result<u64, Notice>,
    dir: Option<PathBuf>,
    removed: Option<Result<(), Notice>>,
    cx: &mut App,
) {
    if let Some(dir) = &dir {
        cx.global_mut::<Plugins>().removing.remove(dir);
    }
    let plugins = cx.global_mut::<Plugins>();
    match (written, &dir) {
        // 削除をやめた失敗は、後の保存で許可の取り消しが書かれても、フォルダーを消すまで残す。
        (Err(e), Some(dir)) => add_notice(e, Clears::Removed(dir.clone()), cx),
        (Ok(w), _) => {
            plugins.written = plugins.written.max(w);
            plugins
                .notices
                .retain(|(_, c)| !matches!(c, Clears::Written(m) if *m <= w));
        }
        // ほかの保存がこの変更をもう書いていたら、この失敗は解けている（結果は頼んだ順に届くとは限らない）。
        (Err(_), None) if plugins.written >= upto => {}
        (Err(e), None) => add_notice(e, Clears::Written(upto), cx),
    }
    let forget = dir
        .as_ref()
        .and_then(|d| cx.global_mut::<Plugins>().forget.remove(d));
    // フォルダーを残したら、値も削除の前に戻す（覚えていなければ、次に読み込むときにファイルから読む）。
    let restore = |forget: Option<(String, Option<Stored>)>, cx: &mut App| {
        if let Some((id, before)) = forget {
            let stored = &mut cx.global_mut::<Plugins>().stored;
            match before {
                Some(before) => stored.insert(id, before),
                None => stored.remove(&id),
            };
        }
    };
    match (dir, removed) {
        (Some(dir), Some(Ok(()))) => {
            cx.global_mut::<Plugins>()
                .notices
                .retain(|(_, c)| *c != Clears::Removed(dir.clone()));
            if let Some((id, _)) = forget {
                forget_storage(&id, cx);
            }
        }
        (Some(dir), Some(Err(e))) => {
            restore(forget, cx);
            add_notice(e, Clears::Removed(dir), cx)
        }
        (_, _) => restore(forget, cx),
    }
    cx.refresh_windows();
}

fn add_notice(notice: Notice, clears: Clears, cx: &mut App) {
    logger::warn!(
        "plugin management failed",
        reason = notice.key,
        error = notice.error
    );
    if cx.has_global::<Plugins>() {
        cx.global_mut::<Plugins>().notices.push((notice, clears));
    }
    cx.refresh_windows();
}

/// 管理の操作（有効、無効、削除）の、まだ解けていない失敗（設定の画面に出す）。
pub fn notices(cx: &App) -> Vec<Notice> {
    cx.try_global::<Plugins>()
        .map(|p| p.notices.iter().map(|(n, _)| n.clone()).collect())
        .unwrap_or_default()
}

/// 許可を書く処理: [`Written`] と、フォルダーを消した結果（消すように頼んだときだけ）、条件が合わずに書かなかった
/// 有効（書けなかったときも）を返す。
type Write = Box<
    dyn FnOnce() -> (
            std::io::Result<Written>,
            Option<std::io::Result<()>>,
            Vec<Dropped>,
        ) + Send,
>;

/// 書けた変更の番号の上限と、フォルダーが無くて書かなかった有効の ID。
type Written = (u64, Vec<String>);

/// 条件が合わずに書かなかった有効（[`Edit::GrantIf`]）の、変更の番号と ID、許可。
type Dropped = (u64, String, Grant);

/// 頼んだ時点の変更の番号と、許可を書く処理。
type Save = (u64, Write);

/// 許可の変更。
#[derive(Debug, Clone, PartialEq)]
enum Edit {
    /// ID にこの許可を与える。
    Grant(String, Grant),
    /// 保存するときに、ファイル（とこの nyaw の先の変更）でのこの ID への許可が 3 つ目のままなら、ID にこの許可を
    /// 与える。確定を読んでいる間に、ほかの nyaw が無効にしたり替えたりしていたら書かない。
    GrantIf(String, Grant, Option<Grant>),
    /// ID のこのフォルダーへの許可を消す（同じ ID でも、別のフォルダーへの許可は残す）。
    Revoke(String, PathBuf),
    /// このフォルダーへの許可を、すべて消す（削除）。
    Removed(PathBuf),
}

/// まだファイルに書けていない許可の変更。保存はこれを読み直したファイルに当て、書けた分だけを外す。失敗した変更は
/// 残るので、次の保存で書く。
#[derive(Debug, Clone, Default)]
struct Pending {
    /// 変更の通し番号。
    n: u64,
    changes: Vec<(u64, Edit)>,
    /// ファイルに書き終えた保存の回数。
    saved: u64,
}

impl Pending {
    fn push(&mut self, change: Edit) {
        self.n += 1;
        self.changes.push((self.n, change));
    }

    /// 許可 `enabled` に、変えた順に当てる。無くなったフォルダーへの許可は書かない（ほかの nyaw が、このフォルダーを
    /// 確かめた後で消した場合）。書かなかった許可のうち、後の変更で取り消されていないものの ID を返す。
    fn apply(&self, enabled: &mut Approvals) -> Vec<String> {
        self.apply_with(enabled, None)
    }

    /// 読み直したファイル `enabled` に当てて書く（[`Edit::GrantIf`] の条件を確かめる）。条件が合わずに書かなかった
    /// 有効の、変更の番号と ID、許可も返す。
    fn write_to(&self, enabled: &mut Approvals) -> (Vec<String>, Vec<Dropped>) {
        let mut dropped = Vec::new();
        let gone = self.apply_with(enabled, Some(&mut dropped));
        (gone, dropped)
    }

    fn apply_with(
        &self,
        enabled: &mut Approvals,
        mut writing: Option<&mut Vec<Dropped>>,
    ) -> Vec<String> {
        let mut gone: Vec<(String, PathBuf)> = Vec::new();
        for (n, change) in &self.changes {
            match change {
                Edit::GrantIf(id, grant, expected)
                    if writing.is_some() && enabled.get(id) != expected.as_ref() =>
                {
                    logger::info!(
                        "plugin approval dropped (changed by another nyaw)",
                        plugin = id
                    );
                    if let Some(dropped) = writing.as_deref_mut() {
                        dropped.push((*n, id.clone(), grant.clone()));
                    }
                }
                Edit::Grant(id, grant) | Edit::GrantIf(id, grant, _) => {
                    gone.retain(|(g, _)| g != id);
                    if exists(&grant.dir) {
                        enabled.insert(id.clone(), grant.clone());
                    } else {
                        gone.push((id.clone(), grant.dir.clone()));
                    }
                }
                Edit::Revoke(id, dir) => {
                    gone.retain(|(g, d)| !(g == id && d == dir));
                    if enabled.get(id).is_some_and(|grant| grant.dir == *dir) {
                        enabled.remove(id);
                    }
                }
                Edit::Removed(dir) => {
                    gone.retain(|(_, d)| d != dir);
                    enabled.retain(|_, grant| grant.dir != *dir);
                }
            }
        }
        gone.into_iter().map(|(id, _)| id).collect()
    }

    /// 書けた `written` の変更を外す（書いている間に増えた変更は残る）。
    fn forget(&mut self, written: &Pending) {
        self.changes.retain(|(n, _)| *n > written.n);
        self.saved += 1;
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// この nyaw の保存は 1 つずつ（書けた変更を列から外すまでを、ほかの保存と混ぜないため）。ほかの nyaw とは、ロックの
/// ファイルで取り合う。
static WRITING: Mutex<()> = Mutex::new(());

impl Plugins {
    /// ID `id` に許可 `grant` を与え、保存を待つ変更に加える。
    fn grant(&mut self, id: &str, grant: Grant) {
        self.approvals.insert(id.to_string(), grant.clone());
        let mut pending = lock(&self.pending);
        pending.push(Edit::Grant(id.to_string(), grant));
        self.granted_by.insert(id.to_string(), pending.n);
    }

    /// [`Plugins::grant`] と同じだが、保存のときにファイルでのこの ID への許可が `on_file` のままのときだけ書く
    /// （[`Edit::GrantIf`]）。
    fn grant_if(&mut self, id: &str, grant: Grant, on_file: Option<Grant>) {
        self.approvals.insert(id.to_string(), grant.clone());
        let mut pending = lock(&self.pending);
        pending.push(Edit::GrantIf(id.to_string(), grant, on_file));
        self.granted_by.insert(id.to_string(), pending.n);
    }

    /// ID `id` のフォルダー `dir` への許可を消し、保存を待つ変更に加える。
    fn revoke(&mut self, id: &str, dir: PathBuf) {
        *self.revoked.entry(dir.clone()).or_default() += 1;
        if self.approvals.get(id).is_some_and(|grant| grant.dir == dir) {
            self.approvals.remove(id);
            self.granted_by.remove(id);
        }
        lock(&self.pending).push(Edit::Revoke(id.to_string(), dir));
    }

    /// 許可を保存する処理（グローバルを借りている間は書かないので、返して別のスレッドで呼ぶ）。どの保存も、その時点で
    /// 書けていない変更をすべて書くので、頼んだ順に終わらなくても、最後に終わった保存の内容が新しい。`remove` があれば、
    /// 許可を書けた後に、同じロックの中でそのフォルダーを消す（ほかの nyaw が、その間にこのフォルダーへの許可を
    /// 書かないように）。`remove` はフォルダーと、消してよい中身の指紋（[`remove_entry`]）。
    fn save(&mut self, remove: Option<(PathBuf, String)>) -> Save {
        let pending = self.pending.clone();
        let upto = lock(&pending).n;
        let store = self.store.clone();
        let write: Write = Box::new(move || {
            let _writing = lock(&WRITING);
            let snapshot = lock(&pending).clone();
            let path = match store {
                Store::Memory => {
                    lock(&pending).forget(&snapshot);
                    return (
                        Ok((snapshot.n, Vec::new())),
                        remove.map(|(dir, shown)| remove_entry(&dir, &shown)),
                        Vec::new(),
                    );
                }
                Store::Unknown => {
                    let e = std::io::Error::other("the config folder is unknown");
                    return (Err(e), None, Vec::new());
                }
                Store::File(path) => path,
            };
            // ほかの nyaw が同じファイルを書いていても、その変更を戻さないよう、読み直してから、この nyaw の変更だけを
            // 当てる。読み直してから書くまでは、ほかの nyaw にも書かせない。
            let mut removed = None;
            let mut dropped = Vec::new();
            let written = os::locked(&path.with_extension("lock"), || {
                let mut enabled = read_approvals(&path).map_err(std::io::Error::other)?;
                let (gone, rejected) = snapshot.write_to(&mut enabled);
                dropped = rejected;
                // 消すフォルダーへの許可は、ここで必ず消す（取り消しの変更をほかの保存が先に書いた後で、ほかの nyaw が
                // このフォルダーへの許可を書いていることがある）。
                if let Some((dir, _)) = &remove {
                    enabled.retain(|_, grant| grant.dir != *dir);
                }
                let text =
                    toml::to_string(&ApprovalFile { enabled }).map_err(std::io::Error::other)?;
                os::replace_file(&path, &text)?;
                removed = (remove.as_ref()).map(|(dir, shown)| remove_entry(dir, shown));
                Ok((snapshot.n, gone))
            });
            // 条件が合わずに書かなかった確定は、書けなかったときも列から外す（読み直したファイルで、もう条件が合わないと
            // 分かったので、次の保存で書いたり、見張りが当て直したりしない）。
            if !dropped.is_empty() {
                let numbers: Vec<u64> = dropped.iter().map(|(n, _, _)| *n).collect();
                lock(&pending).changes.retain(|(n, _)| !numbers.contains(n));
            }
            if written.is_ok() {
                lock(&pending).forget(&snapshot);
            }
            (written, removed, dropped)
        });
        (upto, write)
    }
}

/// プラグイン `key` を次の見張りで読み直す（ファイルの更新時刻が変わらない差し替えにも使う）。
pub fn reload(key: &str, cx: &mut App) {
    cx.update_global::<Plugins, _>(|plugins, _| plugins.request_reload(key));
}

/// インストール先を OS のファイルマネージャーで開く（利用者がプラグインのフォルダーを置く）。
pub fn open_installed_dir() {
    let Some(dir) = installed_dir() else { return };
    if let Err(e) = os::create_dir(&dir).and_then(|_| os::open_folder(&dir)) {
        logger::warn!(
            "cannot open the plugin folder",
            path = dir.display(),
            error = e
        );
    }
}

/// プラグイン `key` の関数を呼ぶ（ハンドラとタイマー）。`generation` は関数を作った読み込みで、読み直した後に古い関数は呼ばない
/// （古い VM の関数を呼ぶと mlua がパニックする）。エラーなら止め、開いているページを描き直す。`from` は操作したページの
/// パネル（タイマーなら `None`）。`nyaw.media` の操作は、ページの操作から呼んで、エラーなく終わったときだけ行う。タイマー
/// から頼めると、利用者の操作と関係なく、プラグインが再生の操作を送り続けられるためである。
pub(crate) fn call(
    key: &str,
    generation: u64,
    f: &Function,
    args: Value,
    from: Option<PanelId>,
    cx: &mut App,
) {
    let lang = i18n::current(cx).code();
    let media = media_for(key, cx);
    let done = cx.update_global::<Plugins, _>(|plugins, _| {
        let plugin = plugins.find_mut(key)?;
        let vm = plugin.running(generation)?;
        vm.set_media(media);
        let result = vm.call::<()>(f, args, lang);
        let mut calls = vm.take_media_calls();
        if from.is_none() || result.is_err() {
            calls.clear();
        }
        let done = (vm.take_started(), calls);
        // 呼んだ関数がエラーでも、それまでに変えた値は書く（止めると VM から取り出せなくなるので、先に取り出す）。
        let kept = (vm.take_storage(), vm.take_bar_changed());
        if let Err(e) = result {
            plugin.fail(e.to_string());
        }
        plugins.prune(key);
        Some((done, kept))
    });
    let ((timers, calls), (values, bar)) = done.unwrap_or_default();
    start_timers(key, timers, cx);
    keep_storage(key, values, bar, cx);
    send_requests(key, cx);
    open_sockets(key, cx);
    send_osc(key, cx);
    media::dispatch(calls, from, cx);
    notify(key, cx);
}

/// プラグイン `id` の、VM に渡す `nyaw.storage` の値。覚えていればそれを渡す（ファイルより新しいことがあるため）。
/// 覚えていなければ、別のスレッドで読んだ値 `disk` を覚えて渡す。書く先がある（`known`）のに読めていなければ、空を渡し、
/// その起動の間は書かない。
fn stored_values(
    stored: &mut HashMap<String, Stored>,
    known: bool,
    disk: Option<(String, Result<storage::Values, String>)>,
    id: &str,
) -> storage::Values {
    if let Some(kept) = stored.get(id) {
        return kept.values.clone();
    }
    let kept = match disk.filter(|(d, _)| d == id) {
        Some((_, Ok(values))) => Stored {
            values,
            writable: true,
        },
        Some((_, Err(e))) => {
            logger::warn!("cannot read the plugin storage", plugin = id, error = e);
            Stored {
                values: storage::Values::new(),
                writable: false,
            }
        }
        // 書く先が無ければ（試験）、この起動の間だけ覚える。
        None => Stored {
            values: storage::Values::new(),
            writable: !known,
        },
    };
    let values = kept.values.clone();
    stored.insert(id.to_string(), kept);
    values
}

/// 読んだプラグインのファイルに、その ID の残した値を添える（ファイルを読むので、別のスレッドで呼ぶ）。
fn attach_disk(changes: &mut [Change], dir: Option<&Path>) {
    let Some(dir) = dir else {
        return;
    };
    for change in changes {
        if let Change::Read {
            files: Ok(files),
            disk,
            ..
        } = change
        {
            *disk = storage::read_for(dir, files);
        }
    }
}

/// プラグイン `key` が `nyaw.storage` を変えていれば、覚えている値を変え、別のスレッドでファイルに書く。書けなければ、
/// 次の呼び出しでもう一度書く。読んでいる途中なら、読み終えてから読んだ値に重ねて書く。バーに出すかを変えていれば、
/// 描き直す。
fn save_storage(key: &str, cx: &mut App) {
    let changed = cx.try_global::<Plugins>().and_then(|plugins| {
        let plugin = plugins.list.iter().find(|p| p.key() == key)?;
        let vm = plugin.vm.as_ref()?;
        Some((vm.take_storage(), vm.take_bar_changed()))
    });
    if let Some((values, bar)) = changed {
        keep_storage(key, values, bar, cx);
    }
}

/// [`save_storage`] の、VM から取り出した後の処理（呼んだ関数がエラーでも、それまでに変えた値は書くため、止める前に
/// 取り出して渡す）。
fn keep_storage(key: &str, values: Option<storage::Values>, bar: bool, cx: &mut App) {
    if bar {
        cx.refresh_windows();
    }
    let Some(values) = values else {
        return;
    };
    let job = cx.update_global::<Plugins, _>(|plugins, _| {
        let known = plugins.data_dir.is_some();
        let kept = (plugins.stored)
            .entry(key.to_string())
            .or_insert_with(|| Stored {
                values: storage::Values::new(),
                writable: !known,
            });
        kept.values = values.clone();
        if !kept.writable {
            logger::warn!(
                "the plugin storage is not saved (it could not be read)",
                plugin = key
            );
            return None;
        }
        let dir = plugins.data_dir.clone()?;
        plugins.storage_saves += 1;
        Some((storage::path(&dir, key), plugins.storage_saves))
    });
    if let Some((path, n)) = job {
        write_storage(key, path, n, Some(values), cx);
    }
}

/// `n` 番の頼みとして、プラグイン `id` の値のファイルを別のスレッドで書く（`None` なら消す）。ID ごとに、まだ書いて
/// いない最新の頼みだけを持ち（[`Plugins::unwritten`]）、書くタスクは 1 つにする（頼みが続いても、持つ値は増えない）。
/// 書けなければ記録に残し、少し待ってから（[`FORGET_RETRIES`] 回まで）書き直す。その間に新しい頼みが来たら、そちらを
/// 書く。VM が止まっていても書けるよう、値は頼みが持つ。
fn write_storage(id: &str, path: PathBuf, n: u64, write: storage::Write, cx: &mut App) {
    let start = cx.update_global::<Plugins, _>(|plugins, _| {
        let busy = plugins.unwritten.contains_key(id) || plugins.writing.contains(id);
        plugins.unwritten.insert(id.to_string(), (path, n, write));
        !busy && plugins.writing.insert(id.to_string())
    });
    if !start {
        return;
    }
    let id = id.to_string();
    cx.spawn(async move |cx| {
        // 書き直した回数は、同じ番号の頼みの間だけ数える（新しい頼みは、また FORGET_RETRIES 回まで書き直す）。
        let (mut tries, mut last) = (0, 0);
        loop {
            let next = cx.update(|cx| {
                cx.update_global::<Plugins, _>(|plugins, _| {
                    let next = plugins.unwritten.remove(&id);
                    if next.is_none() {
                        plugins.writing.remove(&id);
                    }
                    next
                })
            });
            let Some((path, n, write)) = next else {
                return;
            };
            if n != last {
                (tries, last) = (0, n);
            }
            let (p, i, w) = (path.clone(), id.clone(), write.clone());
            let written = cx
                .background_executor()
                .spawn(async move { storage::write(&p, &i, n, &w) })
                .await;
            let Err(e) = written else {
                continue;
            };
            logger::warn!("cannot save the plugin storage", plugin = id, error = e);
            tries += 1;
            if tries < FORGET_RETRIES {
                // 新しい頼みが来ていなければ、同じ頼みを書き直す。
                cx.update(|cx| {
                    cx.update_global::<Plugins, _>(|plugins, _| {
                        plugins
                            .unwritten
                            .entry(id.clone())
                            .or_insert((path, n, write));
                    })
                });
                cx.background_executor().timer(FORGET_RETRY).await;
            }
        }
    })
    .detach();
}

/// 値のファイルを書き直す回数と間隔。
const FORGET_RETRIES: u32 = 5;
const FORGET_RETRY: Duration = Duration::from_secs(2);

/// 削除したプラグイン `id` の残した値を空にし、ファイルを消す（後から同じ ID の別のプラグインに渡さないため）。覚えた値は
/// 空のまま残し、この起動の間はファイルを読み直さない。
fn forget_storage(id: &str, cx: &mut App) {
    let job = cx.update_global::<Plugins, _>(|plugins, _| {
        let empty = Stored {
            values: storage::Values::new(),
            writable: true,
        };
        plugins.stored.insert(id.to_string(), empty);
        let dir = plugins.data_dir.clone()?;
        plugins.storage_saves += 1;
        Some((storage::path(&dir, id), plugins.storage_saves))
    });
    if let Some((path, n)) = job {
        write_storage(id, path, n, None, cx);
    }
    // 消している間に、同じ ID の別のプラグインが動き出していれば、その値を次の呼び出しで書かせる（消している間は
    // 書かなかったため）。
    if let Some(vm) = (cx.try_global::<Plugins>())
        .and_then(|p| p.list.iter().find(|p| p.key() == id))
        .and_then(|p| p.vm.as_ref())
    {
        vm.retry_storage();
    }
}

/// 文字列 `text` を渡して、プラグイン `key` の関数を呼ぶ（入力欄）。文字列を VM で作れなければ（メモリーの上限など）、
/// 呼ばない。
pub(crate) fn call_text(
    key: &str,
    generation: u64,
    f: &Function,
    text: &str,
    from: Option<PanelId>,
    cx: &mut App,
) {
    let value = (cx.try_global::<Plugins>())
        .and_then(|plugins| plugins.list.iter().find(|p| p.key() == key))
        .and_then(|plugin| {
            plugin
                .vm
                .as_ref()
                .filter(|_| plugin.generation == generation)
        })
        .and_then(|vm| vm.text(text).ok());
    if let Some(value) = value {
        call(key, generation, f, value, from, cx);
    }
}

/// プラグイン `key` が `media` の権限を宣言していれば、今の再生中のメディア（呼ぶ前に VM へ渡す）。
fn media_for(key: &str, cx: &mut App) -> Option<media::Snapshot> {
    uses_media(key, cx).then(|| media::snapshot(cx)).flatten()
}

fn uses_media(key: &str, cx: &App) -> bool {
    cx.try_global::<Plugins>().is_some_and(|plugins| {
        (plugins.list.iter()).any(|p| {
            p.key() == key
                && (p.manifest.as_ref())
                    .is_some_and(|m| m.permissions.iter().any(|p| p == media::PERMISSION))
        })
    })
}

/// ページの描画木と、それを作った読み込みの番号（ハンドラに渡す）、`ui.image` に出す画像。描画中に呼ぶので、ほかのページは
/// 描き直さない。`dir` はページを開いたときのプラグインのフォルダー。同じ ID を別のフォルダーのプラグインが使っても、そのページ
/// には出さない。描画の中で頼まれた `nyaw.media` の操作は捨てる（描くたびに操作が起きないよう、操作はハンドラから頼む）。
pub(crate) fn render(
    key: &str,
    dir: &Path,
    cx: &mut App,
) -> Result<(Node, u64, tree::Images), String> {
    // ページが無いのは、読み直してページを外したときなど。開いたままのページには理由を出すが、プラグインは止めない。
    let call = |vm: &Vm, lang| {
        (vm.page())
            .map(|p| vm.call::<Value>(&p.render, (), lang))
            .transpose()
    };
    run(
        key,
        Some(dir),
        cx,
        "the plugin has no page",
        Node::parse,
        call,
    )
}

/// 文字盤を書く座標の一辺（px）。描くときに実際の大きさへ縮める（wrist の組み込みの文字盤と同じ基準）。
pub const FACE_SIZE: f32 = 400.0;

/// 選べるプラグインの文字盤（[`faces`]）。
#[derive(Debug, Clone, PartialEq)]
pub struct FaceInfo {
    /// `<プラグインの ID>/<文字盤の ID>`（設定の `wrist.design` の値）。
    pub name: String,
    /// 選ぶ画面に出す名前。
    pub title: String,
}

/// 動いているプラグインが登録した文字盤（プラグインの並び順、登録した順）。
pub fn faces(cx: &App) -> Vec<FaceInfo> {
    let Some(plugins) = cx.try_global::<Plugins>() else {
        return Vec::new();
    };
    (plugins.list.iter())
        .filter(|p| !p.disabled && p.error.is_none())
        .filter_map(|p| Some((p.key(), p.vm.as_ref()?.faces())))
        .flat_map(|(key, faces)| {
            faces.into_iter().map(move |f| FaceInfo {
                name: format!("{key}/{}", f.id),
                title: f.name,
            })
        })
        .collect()
}

/// プラグインの文字盤 `name`（[`FaceInfo::name`]）を、時刻 `at` で一辺 `d` の正方形に描く（背景の丸いカードは呼び出し側が
/// 置く）。文字盤は [`FACE_SIZE`] の座標で書かれたものを縮めて描く。操作は受け付けない。無いか、動いていないか、描けなければ
/// 理由を返す（描くときのエラーではプラグインを止める）。
pub fn face(
    name: &str,
    at: &FaceTime,
    theme: &design::Theme,
    d: f32,
    cx: &mut App,
) -> Result<gpui::AnyElement, String> {
    use gpui::{IntoElement, ParentElement, Styled};
    let (key, id) = name.rsplit_once('/').unwrap_or_default();
    let missing = format!("no watch face {name:?}");
    let call = |vm: &Vm, lang| vm.render_face(id, at, lang);
    let (mut node, _, images) = run(key, None, cx, &missing, Node::parse_face, call)?;
    node.scale(d / FACE_SIZE);
    Ok(gpui::div()
        // 図形（`ui.hand` など）は文字盤全体に重ねる。
        .relative()
        .flex_none()
        .size(gpui::px(d))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .text_color(gpui::rgba(theme.neutral_text))
        // 文字盤の文字の大きさは文字盤の大きさで決めるので、全域の文字の大きさと太字には従わない（組み込みの文字盤と同じ）。
        .text_exact()
        .child(tree::element(node, theme, &Inert, &images))
        .into_any_element())
}

/// 操作を受け付けない描画木のハンドラ（文字盤）。
#[derive(Clone)]
struct Inert;

impl tree::Handler for Inert {
    fn call(&self, _: &Function, _: Value, _: &mut gpui::Window, _: &mut App) {}
    fn call_text(&self, _: &Function, _: String, _: &mut gpui::Window, _: &mut App) {}
    fn focus(&self, _: &str) -> Option<gpui::FocusHandle> {
        None
    }
    fn edit(&self, _: &gpui::FocusHandle, _: bool, _: &mut gpui::Window, _: &mut App) {}
}

/// プラグイン `key` の VM で `call` を呼び、戻り値を `parse` で描画木にする（[`render`] と [`face`]）。`dir` があれば、
/// そのフォルダーのプラグインに限る。呼ぶものが無ければ（`call` が `None`）、`missing` を返し、プラグインは止めない。
/// 呼んだ関数のエラーと、描画木の誤りでは、プラグインを止める。
fn run(
    key: &str,
    dir: Option<&Path>,
    cx: &mut App,
    missing: &str,
    parse: fn(Value) -> Result<Node, String>,
    call: impl FnOnce(&Vm, &'static str) -> mlua::Result<Option<Value>>,
) -> Result<(Node, u64, tree::Images), String> {
    if !cx.has_global::<Plugins>() {
        return Err("the plugin was removed".to_string());
    }
    let lang = i18n::current(cx).code();
    let media = media_for(key, cx);
    let images = if uses_media(key, cx) {
        media::images(cx)
    } else {
        tree::Images::default()
    };
    let (result, timers) = cx.update_global::<Plugins, _>(|plugins, _| {
        let Some(plugin) = (plugins.find_mut(key)).filter(|p| dir.is_none_or(|d| p.dir == d))
        else {
            return (Err("the plugin was removed".to_string()), Vec::new());
        };
        if let Some(e) = &plugin.error {
            return (Err(e.clone()), Vec::new());
        }
        let Some(vm) = plugin.vm.as_ref() else {
            return (Err("the plugin is not running".to_string()), Vec::new());
        };
        vm.set_media(media);
        vm.set_rendering(true);
        let called = call(vm, lang).map_err(|e| e.to_string());
        vm.set_rendering(false);
        let timers = vm.take_started();
        vm.take_media_calls();
        vm.drop_requests();
        let result = match called {
            Ok(None) => return (Err(missing.to_string()), timers),
            Ok(Some(value)) => parse(value),
            Err(e) => Err(e),
        };
        let result = result.map(|node| (node, plugin.generation, images));
        if let Err(e) = &result {
            plugin.fail(e.clone());
        }
        plugins.prune(key);
        (result, timers)
    });
    start_timers(key, timers, cx);
    if result.is_err() {
        // 止めたプラグインの文字盤は一覧から外れるので、腕時計に知らせる。
        faces_changed(cx);
    }
    result
}

/// プラグイン `key` が頼んだ HTTP の要求を、別のスレッドで送る。応答（か失敗）が来たら、頼んだ読み込みのまま動いていれば、
/// 渡された関数を呼ぶ（読み直したり止めたりしたら呼ばない）。
fn send_requests(key: &str, cx: &mut App) {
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
        } else if busy >= vm::MAX_REQUESTS {
            Some(format!(
                "more than {} requests are pending",
                vm::MAX_REQUESTS
            ))
        } else {
            None
        };
        if let Some(reason) = refused {
            // 断った失敗も、この呼び出しの中では渡さない（渡した関数がすぐ頼み直すと、同じ呼び出しの中で送る処理に
            // 戻り続けるため）。少し待ってから、ほかの応答と同じく、頼んだ読み込みのまま動いているときに渡す。
            let owner = key.to_string();
            cx.spawn(async move |cx| {
                cx.background_executor().timer(REFUSED_DELAY).await;
                cx.update(|cx| respond(&owner, generation, id, Err(reason), cx))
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
                respond(&owner, generation, id, result, cx);
            })
        })
        .detach();
    }
}

/// プラグインが今つないでよいか（インストールしたものは、今の許可で有効になっていること。ほかの nyaw が許可を
/// 取り消し、読み直す前の VM が頼んだ通信はしない）。凍結した後は、どの出どころのものもつながない。
fn may_connect(plugin: &Plugin, plugins: &Plugins) -> bool {
    !frozen() && allowed_by(plugin, &plugins.approvals)
}

/// [`may_connect`] の、許可 `approvals` で調べる形。
fn allowed_by(plugin: &Plugin, approvals: &Approvals) -> bool {
    plugin.source != Source::Installed
        || (plugin.manifest.as_ref())
            .is_some_and(|m| approved(m, &plugin.dir, &plugin.fingerprint, approvals))
}

/// プラグイン `key` が頼んだ WebSocket を開き、送信と閉じる頼みを渡す。知らせ（つながった、受け取った、閉じた）は、
/// 同時に送っている OSC のまとまりの数（プラグインごと。読み直しをまたいで数える）。
#[derive(Default)]
struct OscInFlight(HashMap<String, usize>);
impl Global for OscInFlight {}

/// 1 つのプラグインが同時に送れる OSC のまとまりの数。超えた分は捨てる（UDP なので、届かないこともある前提）。
const MAX_OSC_IN_FLIGHT: usize = 4;

/// プラグイン `key` が頼んだ OSC のメッセージを、別のスレッドで、mDNS で見つけた受け口へ送る（呼び出し 1 回分を 1 つの
/// まとまりにする）。許可が無いか、送っているまとまりが多すぎれば捨てる。送れなかったことは、プラグインには知らせない。
fn send_osc(key: &str, cx: &mut App) {
    let found = cx.try_global::<Plugins>().and_then(|plugins| {
        let plugin = plugins.list.iter().find(|p| p.key() == key)?;
        let messages = plugin.vm.as_ref()?.take_osc();
        // 送るのは、このプラグインのサーバーが動いている間だけ（読み直し、停止、許可の取り消しで落とすと、別のスレッドに
        // 渡した後でも、送る直前にやめる）。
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

/// 読み込んだプラグイン `key` が `[oscquery]` を書いていて、許可されていれば、その OSCQuery のサーバーを開く（受け取る
/// アドレスは `nyaw.osc.listen` で登録したもの）。受け取ったメッセージは、WebSocket の知らせと同じく、メインスレッドで
/// [`SOCKET_POLL`] ごとに取りに行き、開いた読み込みのまま動いていれば、登録した関数を呼ぶ。
fn serve_osc(key: &str, cx: &mut App) {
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
                cx.update(|cx| osc_message(&owner, generation, &address, args, cx));
            }
        }
    })
    .detach();
}

/// 受け取った OSC のメッセージを、プラグイン `key` の登録した関数に渡す（開いた読み込みのまま動いているときだけ）。
fn osc_message(key: &str, generation: u64, address: &str, args: Vec<net::osc::Arg>, cx: &mut App) {
    let mut failed = false;
    let reply = cx.try_global::<Plugins>().is_some().then(|| {
        cx.update_global::<Plugins, _>(|plugins, _| {
            // 受け取った後にサーバーを落としていれば（読み直し、停止、許可の取り消し）、渡さない。
            let open = plugins.osc_servers.get(key);
            if open.is_none_or(|(g, _)| *g != generation) {
                return None;
            }
            let plugin = plugins.find_mut(key)?;
            match plugin.running(generation)?.osc_message(address, args) {
                Ok(reply) => reply,
                Err(e) => {
                    plugin.fail(e.to_string());
                    plugins.prune(key);
                    failed = true;
                    None
                }
            }
        })
    });
    match reply.flatten() {
        Some((f, args)) => call(key, generation, &f, args, None, cx),
        // 止めたことを、開いているページと文字盤に知らせる。
        None if failed => notify(key, cx),
        None => {}
    }
}

/// 開いた読み込みのまま動いていれば、その関数を呼ぶ。許可が無ければ開かず、閉じた知らせを（少し待ってから）渡す。
fn open_sockets(key: &str, cx: &mut App) {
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
        // 知らせは、つないでいるスレッドから起こさず、メインスレッドで [`SOCKET_POLL`] ごとに取りに行く（GPUI のタスクを
        // ほかのスレッドから起こさない）。1 回に渡すのは [`SOCKET_EVENTS`] 件までにし、入力や描画に戻る。断ったものは、
        // 少し待ってから閉じた知らせを渡す。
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
                    cx.update(|cx| socket_event(&owner, generation, id, event, cx));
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
                // 許可が無ければ送らない（閉じる頼みは受け付ける）。
                vm::SocketOp::Send(id, text) if allowed => {
                    if let Some((_, _, socket)) = plugins.sockets.get(&id) {
                        socket.send(text);
                    }
                }
                vm::SocketOp::Send(..) => {}
                vm::SocketOp::Close(id) => {
                    if let Some((_, _, socket)) = plugins.sockets.get(&id) {
                        socket.close();
                    }
                }
            }
        }
    });
}

/// WebSocket `id` の知らせを、プラグイン `key` の関数に渡す（開いた読み込みのまま動いているときだけ）。閉じたら
/// 忘れる。知らせを Luau の値にできなければ（メモリーの上限など）、プラグインを止めて理由を出す。
fn socket_event(key: &str, generation: u64, id: u64, event: net::websocket::Event, cx: &mut App) {
    let closed = matches!(event, net::websocket::Event::Closed(_));
    let reply = cx.try_global::<Plugins>().is_some().then(|| {
        cx.update_global::<Plugins, _>(|plugins, _| {
            if closed {
                plugins.sockets.remove(&id);
            }
            let plugin = plugins.find_mut(key)?;
            match plugin.running(generation)?.socket_event(id, event) {
                Ok(reply) => reply,
                Err(e) => {
                    plugin.fail(e.to_string());
                    // 止めたプラグインの WebSocket も閉じる。
                    plugins.prune(key);
                    None
                }
            }
        })
    });
    match reply.flatten() {
        Some((f, args)) => call(key, generation, &f, args, None, cx),
        None => notify(key, cx),
    }
}

/// WebSocket の知らせを取りに行く間隔と、1 回に渡す知らせの数。
const SOCKET_POLL: Duration = Duration::from_millis(30);
const SOCKET_EVENTS: usize = 32;

/// 送らずに断った要求に失敗を渡すまでの間（すぐ頼み直すプラグインが、メインスレッドを使い続けないため）。
const REFUSED_DELAY: Duration = Duration::from_millis(250);

/// プラグインごとの、送っていて応答を待っている HTTP の要求の数（読み直しをまたいで数える）。
#[derive(Default)]
struct InFlight(HashMap<String, usize>);

impl Global for InFlight {}

/// 要求 `id` の結果を渡して、プラグイン `key` の関数を呼ぶ（頼んだ読み込みのまま動いているときだけ）。結果を Luau の
/// 値にできなければ（メモリーの上限など）、プラグインを止めて理由を出す。
fn respond(
    key: &str,
    generation: u64,
    id: u64,
    result: Result<net::Response, String>,
    cx: &mut App,
) {
    let reply = cx.try_global::<Plugins>().is_some().then(|| {
        cx.update_global::<Plugins, _>(|plugins, _| {
            let plugin = plugins.find_mut(key)?;
            match plugin.running(generation)?.response(id, result) {
                Ok(reply) => reply,
                Err(e) => {
                    plugin.fail(e.to_string());
                    // 止めたプラグインの WebSocket も閉じる。
                    plugins.prune(key);
                    None
                }
            }
        })
    });
    match reply.flatten() {
        Some((f, args)) => call(key, generation, &f, args, None, cx),
        None => notify(key, cx),
    }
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
            call(key, generation, &f, Value::Nil, None, cx);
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
    faces_changed(cx);
    sync_looks(cx);
}

/// 設定で選んだ色のテーマと書体を、今のものにする。
fn sync_looks(cx: &mut App) {
    sync_theme(cx);
    sync_font(cx);
}

/// 選べるプラグインの書体（[`fonts`]）。
#[derive(Debug, Clone, PartialEq)]
pub struct FontInfo {
    /// `<プラグインの ID>/<書体の ID>`（設定の `design.plugin_font` の値）。
    pub name: String,
    /// 書体の名前（選ぶ画面に出す）。
    pub family: String,
    /// 書体を出したプラグインの名前。
    pub plugin: String,
}

/// 読み込めたプラグインの書体（プラグインの並び順、ID の順）。無効にしたプラグインのものは出さない。
pub fn fonts(cx: &App) -> Vec<FontInfo> {
    let Some(plugins) = cx.try_global::<Plugins>() else {
        return Vec::new();
    };
    (plugins.list.iter())
        .filter(|p| !p.disabled)
        .flat_map(|p| {
            let key = p.key();
            let plugin = (p.manifest.as_ref()).map_or_else(|| key.clone(), |m| m.name.clone());
            p.fonts.iter().map(move |f| FontInfo {
                name: format!("{key}/{}", f.id),
                family: f.family.clone(),
                plugin: plugin.clone(),
            })
        })
        .collect()
}

/// テキストシステムに登録した書体（登録した名前。[`PluginFont::registered_family`]）。登録したものは外せないので、
/// 同じものを何度も登録しない。
#[derive(Default)]
struct RegisteredFonts(HashSet<String>);

impl Global for RegisteredFonts {}

/// 設定で選んだ書体（`design.plugin_font`）を画面の本文の書体にする。選んだときに初めて、その書体のファイルを、名前表の
/// 書体の名前を登録用の名前に書き換えてテキストシステムに登録する（登録できたものだけを覚え、失敗したら次に選んだときに
/// やり直す）。そのプラグインが無ければ、組み込みの書体で描く（選んだ書体は設定に残す）。
// ponytail: 登録した書体は外せない（GPUI に外す手段が無い）。中身が変わった書体を選ぶたびに増える。
fn sync_font(cx: &mut App) {
    let chosen = match preferences::get(cx).plugin_font {
        preferences::FontChoice::Standard => None,
        preferences::FontChoice::Plugin(name) => cx.try_global::<Plugins>().and_then(|plugins| {
            let (key, id) = name.rsplit_once('/')?;
            let plugin = (plugins.list.iter()).find(|p| !p.disabled && p.key() == key)?;
            let font = plugin.fonts.iter().find(|f| f.id == id)?;
            Some((font.clone(), font.registered_family(key)))
        }),
    };
    let Some((font, family)) = chosen else {
        design::font::set_family(None, cx);
        return;
    };
    let registered = cx.default_global::<RegisteredFonts>().0.contains(&family);
    if !registered {
        let files: Option<Vec<_>> = (font.files.iter())
            .map(|bytes| font::renamed(bytes, &family).map(std::borrow::Cow::Owned))
            .collect();
        let result = match files {
            Some(files) => cx.text_system().add_fonts(files).map_err(|e| e.to_string()),
            None => Err("cannot rename the font".to_string()),
        };
        if let Err(e) = result {
            logger::warn!(
                "cannot register a plugin font",
                family = font.family,
                error = e
            );
            design::font::set_family(None, cx);
            return;
        }
        cx.default_global::<RegisteredFonts>()
            .0
            .insert(family.clone());
    }
    design::font::set_family(Some(family.into()), cx);
}

/// 選べるプラグインのテーマ（[`themes`]）。
#[derive(Debug, Clone, PartialEq)]
pub struct ThemeInfo {
    /// `<プラグインの ID>/<テーマの ID>`（設定の `design.theme` の値）。
    pub name: String,
    /// 選ぶ画面に出す名前。
    pub title: String,
    /// 種類の名前（選ぶ画面で、同じ種類のテーマを 1 つの見出しにまとめる）。
    pub group: Option<String>,
    /// テーマを出したプラグインの ID と名前（選ぶ画面で、プラグインごとに分ける）。
    pub key: String,
    pub plugin: String,
    pub scheme: design::Scheme,
}

/// 読み込めたプラグインのテーマ（プラグインの並び順、ID の順）。テーマはファイルだけで決まるので、読み込んだ後に
/// プラグインのコードがエラーで止まっても出す（無効にしたプラグインと、読み込めなかったプラグインのテーマは出さない）。
pub fn themes(cx: &App) -> Vec<ThemeInfo> {
    let Some(plugins) = cx.try_global::<Plugins>() else {
        return Vec::new();
    };
    (plugins.list.iter())
        .filter(|p| !p.disabled)
        .flat_map(|p| {
            let key = p.key();
            let plugin = (p.manifest.as_ref()).map_or_else(|| key.clone(), |m| m.name.clone());
            p.themes.iter().map(move |t| ThemeInfo {
                name: format!("{key}/{}", t.id),
                title: t.name.clone(),
                group: t.group.clone(),
                key: key.clone(),
                plugin: plugin.clone(),
                scheme: t.scheme,
            })
        })
        .collect()
}

/// 選んだテーマが変わったら、今のテーマにする（プラグインの読み込みや停止では `notify` から）。プラグインを読み込む入口
/// （[`start`]、[`load_bundled`]、[`load_now`]）がどれも呼び、見張りは 1 回だけ登録する。
fn follow_theme(cx: &mut App) {
    if cx.has_global::<FollowingTheme>() {
        return;
    }
    cx.set_global(FollowingTheme);
    cx.observe_global::<preferences::State>(sync_looks).detach();
}

/// 設定のテーマの見張りを登録した印（[`follow_theme`]）。
struct FollowingTheme;

impl Global for FollowingTheme {}

/// 設定で選んだテーマ（`design.theme`）を今のテーマにする。そのテーマのプラグインが動いていなければ、今と明暗が同じ
/// 組み込みのテーマで描く（選んだテーマは設定に残す）。
fn sync_theme(cx: &mut App) {
    let chosen = preferences::get(cx).theme;
    let scheme = ui::prefs::built_in(chosen)
        .or_else(|| {
            let mut themes = themes(cx).into_iter();
            themes.find(|t| t.name == chosen.key()).map(|t| t.scheme)
        })
        .unwrap_or_else(|| design::Scheme::of(design::Scheme::current(cx).mode));
    scheme.set(cx);
}

/// 文字盤の一覧（[`faces`]）が変わったら `f` を呼ぶ（腕時計が、選んだ文字盤のプラグインが止まったり戻ったりしたときに描き直す
/// のに使う）。プラグインの描画中にも呼ぶので、`f` は描いているビューを更新せず、描き直しを頼むだけにする。
pub fn on_faces_changed(cx: &mut App, f: impl Fn(&mut App) + 'static) {
    let listeners = cx.default_global::<FaceListeners>();
    listeners.listeners.push(std::rc::Rc::new(f));
}

/// 文字盤の一覧が前に知らせたときと違えば、[`on_faces_changed`] で頼まれたものを呼ぶ。
fn faces_changed(cx: &mut App) {
    let names: Vec<String> = faces(cx).into_iter().map(|f| f.name).collect();
    let state = cx.default_global::<FaceListeners>();
    if state.names == names {
        return;
    }
    state.names = names;
    let listeners = state.listeners.clone();
    for f in listeners {
        f(cx);
    }
}

/// テストと検証用: フォルダー `dir` のプラグインを、出どころ `source` としてすぐに読み込む（見張りはしない）。
/// インストールしたものとして読み込むときは、`dir` の親をインストール先とする（まだ決まっていなければ）。
pub fn load_now(dir: &Path, source: Source, cx: &mut App) {
    if !cx.has_global::<Plugins>() {
        cx.set_global(Plugins::default());
    }
    follow_theme(cx);
    if source == Source::Installed {
        let plugins = cx.global_mut::<Plugins>();
        if plugins.installed_root.is_none() {
            plugins.installed_root = dir.parent().map(Path::to_path_buf);
        }
    }
    let stamp = stamp(dir).unwrap_or_default();
    let files = read(dir);
    let mut changes = vec![Change::Read {
        dir: dir.to_path_buf(),
        source,
        stamp,
        fingerprint: files.as_deref().map(fingerprint).unwrap_or_default(),
        files,
        disk: None,
    }];
    let data_dir = cx.global::<Plugins>().data_dir.clone();
    attach_disk(&mut changes, data_dir.as_deref());
    apply(changes, cx);
}

#[cfg(test)]
mod tests;
