//! Layer 4: プラグイン。Luau で書いたプラグインを読み込み、メインスレッドで動かし、ページを描く。
//!
//! プラグインは1つのディレクトリー（`plugin.toml`、任意で `init.luau`、`locales/<言語>.toml`、`themes/<ID>.toml`）。インストール先
//! （[`installed_dir`]）と [`set_dev_dirs`] で指定したディレクトリー配下の各ディレクトリーを読み込み、ファイル変更時にリロードする。
//! インストールしたプラグインは、ユーザーが有効にする（[`enable`]）まで動かさない。設計は AGENT.md。

mod actions;
#[cfg(test)]
mod bundle;
mod font;
mod frame;
mod freeze;
mod http;
mod hud;
mod key_sound;
mod limit;
mod manifest;
mod media;
mod osc;
mod package;
mod page;
mod save;
mod storage;
mod theme;
mod tree;
mod vm;
mod worker;
mod ws;

pub use actions::{DashboardHost, press, set_dashboard};
pub use font::PluginFont;
pub use freeze::{freeze, frozen};
pub use hud::hud_spot;
pub use key_sound::PluginKeySound;
pub use manifest::{API, Manifest, PERMISSIONS, RESERVED, valid_id};
pub use media::{AppWindow, MediaApps, set_apps as set_media_apps};
pub use package::{EXTENSION, install, is_package};
pub use page::{PluginPage, page_spec};
pub use theme::PluginTheme;
pub use tree::ICONS;
pub use vm::{CALL_BUDGET, FaceTime, LOAD_BUDGET, MEMORY_LIMIT, SLOW_CALL};
pub use worker::{JOB_BUDGET, JOB_MEMORY};

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{App, BorrowAppContext, Global, Task, WeakEntity};
use kernel::PanelId;
use kernel::subsystems::os;
use mlua::{Function, Value};

use storage::Stored;
use tree::Node;
use vm::{Timer, Vm};

/// ディレクトリーの変更を調べる間隔。
const POLL: Duration = Duration::from_millis(500);
/// 1つのプラグインのファイルサイズ合計の上限（バイト）。和文フォントはウェイトごとに数 MB あるため、フォントを入れられる
/// 大きさにする。
pub const SIZE_LIMIT: u64 = 64 << 20;
/// 1回の監視で読むディレクトリー数（残りは次の監視で読む）。読んだ内容は描画スレッドに渡るまで保持するため、
/// 保持量を `SIZE_LIMIT` の2倍までに抑える。
const READS_PER_SCAN: usize = 2;
/// エラーで止まったプラグインを自動でリロードするまでの間隔（1回目、2回目、3回目）。[`RESTART_WINDOW`] の間に
/// これより多く止まったら、止めたままにする。
const RESTART_DELAYS: [Duration; 3] = [
    Duration::from_secs(2),
    Duration::from_secs(10),
    Duration::from_secs(60),
];
const RESTART_WINDOW: Duration = Duration::from_secs(10 * 60);

static DEV_DIRS: OnceLock<Vec<PathBuf>> = OnceLock::new();
/// 読み込みの通し番号。古い VM の関数を新しい VM で呼ばないよう、ハンドラーが保持する。
static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);
/// 更新時刻を調べられなかったディレクトリーのフラグ（調べられるまでリロードを繰り返さない）。
const UNREADABLE: u64 = u64::MAX;
/// 次の監視でリロードさせるフラグ。
const RELOAD: u64 = u64::MAX - 1;

/// 開発用に読み込むディレクトリー（`--plugins=<dir>`。配下の各ディレクトリーが1つのプラグイン）。[`start`] より前に一度だけ指定する。
pub fn set_dev_dirs(dirs: Vec<PathBuf>) {
    let _ = DEV_DIRS.set(dirs);
}

/// プラグインのインストール先（データの保存先の `plugins`。配下の各ディレクトリーが1つのプラグイン）。
pub fn installed_dir() -> Option<PathBuf> {
    Some(os::data_dir()?.join("plugins"))
}

/// どの許可で動かすかを書いたファイル名（設定の保存先に置く）。内容の指紋と結び付けた許可を、指紋を見ない
/// 旧バージョンの nyaw が読む `plugins.toml` とは別ファイルに書く。旧バージョンに戻したり同時に動かしたりしても、
/// 旧バージョンはこの許可を使えず（どのプラグインも動かさない）、旧バージョンが書き直してもこの許可は消えない。
pub const APPROVALS_FILE: &str = "plugin-approvals.toml";

/// どの許可で動かすかを書いたファイル（[`APPROVALS_FILE`]）。
fn approvals_path() -> Option<PathBuf> {
    Some(os::config_dir()?.join(APPROVALS_FILE))
}

/// 設定の保存先のうち、このクレートが書くもの: 許可、ナビゲーションバーへの固定、停止した同梱プラグイン、プラグインの保存値。
/// `plugins.toml` は、旧バージョンの nyaw が許可を書いたファイル。インストール先（[`installed_dir`]）は含まない。
pub fn saved_paths() -> Vec<PathBuf> {
    let old = os::config_dir().map(|d| d.join("plugins.toml"));
    let lists = [ListKind::Pins.path(), ListKind::Off.path()];
    [approvals_path(), old, values_dir()]
        .into_iter()
        .chain(lists)
        .flatten()
        .collect()
}

/// プラグインが保存した値の置き場。
fn values_dir() -> Option<PathBuf> {
    Some(os::config_dir()?.join("plugin-data"))
}

/// ユーザーが定めた ID リスト（[`ListKind`]）の保存先。
#[derive(Debug, Clone, Default)]
enum ListStore {
    /// 保存しない（テスト）。
    #[default]
    Memory,
    File(PathBuf),
    /// 書き込み不可（設定ディレクトリーが不明か、ファイルを読めなかった）。読めなかったファイルを空のリストで
    /// 上書きしないため、保存は失敗にする。
    Broken(String),
}

/// ユーザーが定めた ID リストの種類。それぞれ設定保存先の別ファイルに書く。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListKind {
    /// ナビゲーションバーに固定したプラグイン（`plugin-pins.toml` の `pinned` に並び順）。
    Pins,
    /// ユーザーが停止した同梱プラグイン（`plugin-bundled.toml` の `disabled`）。同梱プラグインは既定で動作する。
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

/// ユーザーが定めた ID リストとその保存先。
#[derive(Debug, Default)]
struct SavedList {
    ids: Vec<String>,
    store: ListStore,
}

impl SavedList {
    /// `store` に書く、空の並び（テスト）。
    #[cfg(test)]
    fn stored_in(store: ListStore) -> Self {
        Self {
            ids: Vec::new(),
            store,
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
        Self { ids, store }
    }

    fn contains(&self, key: &str) -> bool {
        self.ids.iter().any(|k| k == key)
    }

    /// `key` を追加する（`on` が `false` なら外す）。追加時は末尾に置く。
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
    /// ビルド時に nyaw へ埋め込んだもの（`BUNDLED`）。許可を求めずに動かし、見張らない。
    Bundled,
    /// `--plugins=<dir>` で指定した開発中のもの。起動した人が指定したので、許可を求めずに動かす。
    Dev,
    /// インストール先に置いたもの。ユーザーが有効にするまで動かさない。
    Installed,
}

/// 埋め込んだファイル（ディレクトリー内の相対パスと内容）。
type Files = &'static [(&'static str, &'static [u8])];

// nyaw に埋め込んだプラグイン `BUNDLED`（ID と、ディレクトリーの中のファイル）。`build.rs` が作る。
#[cfg(not(test))]
include!(concat!(env!("OUT_DIR"), "/bundled.rs"));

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

/// 埋め込んだプラグイン `id` の、一覧での場所（実際のフォルダーではない）。
pub fn bundled_dir(id: &str) -> PathBuf {
    PathBuf::from(format!("<bundled>/{id}"))
}

/// 埋め込んだプラグインを読む変更（`only` を渡せば、その場所のものだけ）。
fn bundled(only: Option<&Path>) -> Vec<Change> {
    (BUNDLED.iter())
        .map(|(id, files)| (bundled_dir(id), files))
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

/// 埋め込んだプラグインをすぐに読み込む。
#[cfg(test)]
fn load_bundled(cx: &mut App) {
    if !cx.has_global::<Plugins>() {
        cx.set_global(Plugins::default());
    }
    follow_theme(cx);
    media::follow(cx);
    actions::follow(cx);
    apply(bundled(None), cx);
}

/// テストと検証用: nyaw のリポジトリにある同梱用のプラグイン（`plugins/extras`）を、すぐに読み込む。ビルドで何を同梱したかには
/// よらない。
pub fn load_extras(cx: &mut App) {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugins/extras");
    for name in ["now-playing", "qr-reader", "watch", "theme", "key-sound"] {
        load_now(&Path::new(root).join(name), Source::Bundled, cx);
    }
}

/// リロードを要求された埋め込みプラグインをリロードする（監視はディレクトリーを読むため、埋め込みのものはここで読む）。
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

/// 1つのプラグインへの許可。許可したディレクトリーにあり、許可時と同じ内容のプラグインのみ動かす。ディレクトリーを
/// 記録するのは、宣言を読めなくなったプラグインを（再起動後も）削除する際にその許可を消すためでもある。
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct Grant {
    dir: PathBuf,
    /// 許可した内容の指紋（[`fingerprint`]）。指紋を記録しないバージョンの nyaw が書いた許可では空で、どの内容にも一致しない。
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
    /// 設定ディレクトリーが不明。保存は失敗にする（再起動すると元に戻ることを通知するため）。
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
    /// 動いている間のエラーか、読み込みの時間切れで止まった時刻（自動でリロードする。[`RESTART_DELAYS`]）。
    stopped: Option<Instant>,
    stamp: u64,
    /// 読んだ内容の指紋（[`fingerprint`]）。
    fingerprint: String,
    generation: u64,
    /// 他のプラグインが使用していたため読み込まなかった ID（そのプラグインが消えたらリロードする）。
    wanted: Option<String>,
    /// ユーザーが有効にしていないため動かしていない。
    disabled: bool,
    /// プラグインのテーマ、フォント、打鍵音（読み込めたときのみ）。
    themes: Vec<PluginTheme>,
    fonts: Vec<PluginFont>,
    key_sounds: Vec<PluginKeySound>,
    /// リロード要求番号（[`Plugins::requests`]）。要求前に開始した監視の結果では要求を消さない。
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

    /// 停止する。エラーはページに表示し、タイマーは次回の発火時に停止する（ファイルを修正するとリロードする）。
    fn fail(&mut self, error: String) {
        logger::warn!("plugin stopped", plugin = self.key(), error = error);
        self.error = Some(error);
        self.stopped = Some(Instant::now());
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
    /// プラグインのディレクトリー（ページを開くときに [`page_spec`] に渡す）。
    pub dir: PathBuf,
    pub source: Source,
    pub name: String,
    /// 宣言を読めたときのバージョンと使用権限。
    pub version: Option<String>,
    pub permissions: Vec<String>,
    /// 内容の指紋（[`enable`] に渡す）。
    pub fingerprint: String,
    /// ユーザーが有効にしていないため動かしていない（[`enable`]）。
    pub disabled: bool,
    /// ページの題名（ページを登録していなければ `None`）。
    pub page: Option<String>,
    /// ページのアイコンの名前（[`icon`] で引く）。
    pub icon: Option<String>,
    /// ページを開かずに、押すとプラグインの関数を呼ぶバーのボタン（`nyaw.bar.button`。[`press`]）。
    pub button: Option<BarButton>,
    /// バーに固定している（[`pin`]）。
    pub pinned: bool,
    /// プラグインが `nyaw.bar.visible` で決めた、バーに出すか（`None` は固定に従う）。
    pub bar: Option<bool>,
    pub error: Option<String>,
}

/// プラグインのバーのボタン。
#[derive(Debug, Clone, PartialEq)]
pub struct BarButton {
    pub title: String,
    /// アイコンの名前（[`icon`] で引く）。
    pub icon: Option<String>,
    /// ランチャーの後に置く。
    pub last: bool,
}

/// 文字盤一覧が変更されたときに呼ぶリスナー（[`on_faces_changed`]）と、最後に通知した一覧の名前。[`Plugins`] とは別に保持する
/// （[`start`] は [`Plugins`] があれば何もしないため、読み込み開始前に登録されても [`Plugins`] を生成しないように）。
#[derive(Default)]
struct FaceListeners {
    listeners: Vec<FaceListener>,
    names: Vec<String>,
    /// 手首の画面を並べているプラグインの状態が変わりうるときに呼ぶリスナー（[`on_screen_changed`]）。
    screens: Vec<ScreenListener>,
}

impl Global for FaceListeners {}

type FaceListener = std::rc::Rc<dyn Fn(&mut App)>;
type ScreenListener = std::rc::Rc<dyn Fn(&str, &mut App)>;

/// 読み込んだプラグインと、開いているページ。
#[derive(Default)]
pub struct Plugins {
    list: Vec<Plugin>,
    /// 読み込みを始めてから、同梱プラグインを読み込み終えるまで。
    starting: bool,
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
    /// ユーザーが停止した同梱プラグインの ID と保存先。
    off: SavedList,
    /// 最後に読んだ許可ファイルの内容（他の nyaw が変更したらリロードして反映する）。
    on_disk: Option<Approvals>,
    /// インストール先。削除はこの直下のディレクトリーに限る。
    installed_root: Option<PathBuf>,
    /// リロード要求の通し番号。
    requests: u64,
    /// 管理操作の失敗と、その解消が分かる出来事。設定画面に表示する。
    notices: Vec<(Notice, Clears)>,
    /// ファイルに書けたと分かった変更番号の最大値（そこまでの変更の保存失敗は解消済みのため通知しない）。
    written: u64,
    /// 削除処理中のディレクトリー（完了まで他の操作を受け付けない）。
    removing: HashSet<PathBuf>,
    /// ディレクトリーごとの無効化・削除回数（他の nyaw によるものも含む）。有効化の確定が現在の内容を
    /// 読んでいる間に無効化されたら、その確定では有効にしない（遅延完了した確定で、ユーザーが無効にしたものを戻さない
    /// ため）。
    revoked: HashMap<PathBuf, u64>,
    /// ID ごとの、現在の許可をこの nyaw で与えた変更番号（[`Pending`]）。保存で書かなかった確定を取り消す際に、その
    /// 確定が与えた許可のみ外す（同じ内容を後で再有効化して書けた許可は残す）。
    granted_by: HashMap<String, u64>,
    /// 開いている WebSocket（ID → 開いたプラグインと読み込み、つないでいるもの）。落とすと閉じる。
    sockets: HashMap<u64, (String, u64, net::websocket::WebSocket)>,
    /// 開いている OSCQuery のサーバー（プラグイン → 開いた読み込みと、サーバー）。落とすと止まる。
    osc_servers: HashMap<String, (u64, net::oscquery::Server)>,
    /// `nyaw.worker` の計算を行うスレッド（プラグイン → 始めた読み込みと、スレッド）。落とすと計算を打ち切る。
    workers: HashMap<String, (u64, worker::Worker)>,
    /// 出している HUD（プラグイン → HUD）と、枠を使っているプラグイン。
    huds: HashMap<String, hud::Hud>,
    frame: Option<frame::Running>,
    /// 止まったプラグインを自動でリロードした時刻（プラグイン → 古い順）。
    restarts: HashMap<String, Vec<Instant>>,
    /// `nyaw.storage` を書く先（`None` なら書かず、この起動の間だけ残す）と、読んだ値（プラグインの ID → 値）。
    data_dir: Option<PathBuf>,
    stored: HashMap<String, Stored>,
    /// 削除中のディレクトリーと、そのプラグインの ID（ディレクトリーを削除できたら保存値も消す）。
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

    /// 次の監視でプラグイン `key` をリロードさせる。
    fn request_reload(&mut self, key: &str) {
        self.requests += 1;
        let n = self.requests;
        if let Some(p) = self.find_mut(key) {
            p.stamp = RELOAD;
            p.requested = n;
        }
    }

    /// 停止したタイマーと、停止またはリロードしたプラグイン `key` のタイマータスクを破棄する。
    fn prune(&mut self, key: &str) {
        let plugin = self.list.iter().find(|p| p.key() == key);
        self.tasks.retain(|id, (k, _)| {
            k != key
                || plugin
                    .and_then(|p| p.vm.as_ref())
                    .is_some_and(|vm| vm.has_timer(*id))
        });
        // リロードまたは停止したプラグインの WebSocket は閉じる（ドロップすると閉じる）。
        let running = plugin.filter(|p| p.vm.is_some()).map(|p| p.generation);
        self.sockets
            .retain(|_, (k, generation, _)| k != key || running == Some(*generation));
        // OSCQuery のサーバーも同じ。
        self.osc_servers
            .retain(|k, (generation, _)| k != key || running == Some(*generation));
        // 計算のスレッドも同じ（実行中の計算は打ち切る）。
        self.workers
            .retain(|k, (generation, _)| k != key || running == Some(*generation));
    }

    /// 時刻 `now` に、止まってから [`RESTART_DELAYS`] の間隔が過ぎたプラグインのリロードを要求する。PC の負荷で上限を超えた
    /// だけのプラグインを、ユーザーが直さなくても戻すためのもの。同じエラーで止まり続けるものは、数回で諦める。開発用の
    /// ディレクトリーのプラグインは、作者がエラーを読んで直せるよう、止めたままにする。
    fn restart_stopped(&mut self, now: Instant) {
        let mut due = Vec::new();
        for p in &mut self.list {
            let Some(stopped) = p.stopped else { continue };
            if p.source == Source::Dev || p.disabled || p.stamp == RELOAD {
                continue;
            }
            let times = self.restarts.entry(p.key()).or_default();
            times.retain(|&t| now.saturating_duration_since(t) < RESTART_WINDOW);
            match RESTART_DELAYS.get(times.len()) {
                Some(&delay) if now.saturating_duration_since(stopped) >= delay => {
                    times.push(now);
                    due.push(p.key());
                }
                Some(_) => {}
                // 諦めた後は、[`RESTART_WINDOW`] が過ぎても試さない（ユーザーのリロードを待つ）。
                None => p.stopped = None,
            }
        }
        for key in due {
            logger::info!("restarting a stopped plugin", plugin = key);
            self.request_reload(&key);
        }
    }
}

/// 読み込みを開始する（2回目以降は何もしない）。[`set_dev_dirs`] のディレクトリーを監視する。凍結していれば（[`freeze`]）、
/// 読み込みも監視もしない。
pub fn start(cx: &mut App) {
    if cx.has_global::<Plugins>() {
        return;
    }
    if frozen() {
        cx.set_global(Plugins::default());
        return;
    }
    follow_theme(cx);
    media::follow(cx);
    actions::follow(cx);
    let store = approvals_path().map_or(Store::Unknown, Store::File);
    let file = match &store {
        Store::File(path) => Some(path.clone()),
        _ => None,
    };
    // 読めなければどのプラグインも動かさない（保存時にリロードするため、ファイルの許可は消えない）。
    let on_disk = file.as_deref().map(read_approvals).and_then(|read| {
        read.inspect_err(|e| logger::warn!("cannot read the plugin approvals", error = e))
            .ok()
    });
    cx.set_global(Plugins {
        approvals: on_disk.clone().unwrap_or_default(),
        on_disk,
        store,
        starting: true,
        pins: SavedList::open(ListKind::Pins),
        off: SavedList::open(ListKind::Off),
        installed_root: installed_dir(),
        data_dir: values_dir(),
        ..Plugins::default()
    });
    let installed = installed_dir();
    if let Some(dir) = &installed {
        // ユーザーがファイルを置けるよう、先に作っておく。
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
        // 同梱プラグインを先に読み込み、その ID をユーザーのプラグインに使わせない（保存値は別スレッドで読んでから）。
        let dir = data_dir.clone();
        let changes = cx
            .background_executor()
            .spawn(async move {
                let mut changes = bundled(None);
                storage::attach_disk(&mut changes, dir.as_deref());
                warm_theme_shaders(&changes);
                changes
            })
            .await;
        cx.update(|cx| {
            cx.global_mut::<Plugins>().starting = false;
            apply(changes, cx);
        });
        let mut watch = Watch::default();
        loop {
            let (known, since) = cx.update(|cx| {
                let p = cx.global::<Plugins>();
                // 同梱プラグインはディレクトリーに無いため、監視対象に渡さない（渡すと消えたものと扱われる）。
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
                    storage::attach_disk(&mut changes, dir.as_deref());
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
                cx.global_mut::<Plugins>().restart_stopped(Instant::now());
                reload_bundled(cx);
            });
            cx.background_executor().timer(POLL).await;
        }
    })
    .detach();
}

/// リロードした許可ファイル `on_disk` を反映する（他の nyaw が変更した場合）。未書き込みのこの nyaw の変更は、その
/// 上に適用して保つ。許可が変わったインストール済みプラグインは、次の監視でリロードする（取り消されたら停止する）。
///
/// `saved` はファイル読み込み直前の [`Pending::saved`]。読み込み後にこの nyaw の保存が完了していたら、`on_disk` は保存前の
/// 内容かもしれず、書けた変更はもうキューに無いため、適用すると取り消した許可が戻る。反映せず次の監視でリロードする。
fn refresh_approvals(on_disk: Approvals, saved: u64, cx: &mut App) {
    cx.update_global::<Plugins, _>(|plugins, _| {
        let pending = plugins.pending.clone();
        // 確認してから適用するまでの間に、保存で変更を外させない。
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
        // 許可を取り消したプラグインの WebSocket は、リロードを待たずに閉じる（ドロップすると閉じる）。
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
    let lang = i18n::current(cx).code();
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
            page: p.vm.as_ref().and_then(|vm| vm.page_title(lang)),
            icon: page.and_then(|page| page.icon),
            button: (p.vm.as_ref().and_then(|vm| vm.button(lang))).map(|b| BarButton {
                title: b.title,
                icon: b.icon,
                last: b.last,
            }),
            pinned: plugins.pins.contains(&p.key()),
            bar: p.vm.as_ref().and_then(|vm| vm.bar()),
            error: p.error.clone(),
        })
        .collect()
}

/// バーに並べるプラグイン（固定していないがプラグインが出すと決めたもの。続けて、固定した順）。動いていて、ページか
/// ボタン（`nyaw.bar.button`）を登録しているものだけ。プラグインが隠したものは、固定していても出さない（`nyaw.bar.visible`）。
pub fn bar(cx: &App) -> Vec<Summary> {
    let Some(plugins) = cx.try_global::<Plugins>() else {
        return Vec::new();
    };
    let list = list(cx);
    let shown =
        |p: &&Summary| (p.page.is_some() || p.button.is_some()) && p.error.is_none() && !p.disabled;
    // 固定していなくても、プラグインが出すと決めたもの（再生中の間だけ出すものなど）を先に並べる。続けて固定した順に並べ、
    // プラグインが隠したものは除く。
    let pinned = (plugins.pins.ids.iter())
        .filter_map(|key| list.iter().find(|p| &p.key == key))
        .filter(|p| p.bar != Some(false));
    let asked = (list.iter()).filter(|p| !p.pinned && p.bar == Some(true));
    asked.chain(pinned).filter(shown).cloned().collect()
}

/// アイコン名 `name` の画像（[`ICONS`] に無ければ `None`）。
pub fn icon(name: &str) -> Option<&'static design::Icon> {
    tree::icon(name).ok()
}

/// プラグイン `key` をナビゲーションバーに固定する（`on` が `false` なら外す）。固定したものは末尾に追加する。保存に失敗したら設定画面に
/// 表示する（固定はこの起動中は有効）。
pub fn pin(key: &str, on: bool, cx: &mut App) {
    cx.update_global::<Plugins, _>(|plugins, _| plugins.pins.set(key, on));
    cx.refresh_windows();
    save_list(ListKind::Pins, cx);
}

/// 同梱プラグイン `key` を有効にする（`on` が `false` なら停止する）。停止時は即座に止め（そのプラグインのテーマを選択中なら
/// 組み込みテーマに戻す）、有効化時は即座にリロードする。
/// 停止したことは設定の保存先に書き、再起動しても停止のままにする（保存に失敗したら設定画面に表示する）。同梱でない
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

/// リスト `kind` を現在の内容で保存する（ファイル操作のため別スレッドで）。
fn save_list(kind: ListKind, cx: &mut App) {
    let list = cx.global_mut::<Plugins>().saved_list(kind);
    let text = kind.to_text(&list.ids).map_err(|e| e.to_string());
    match (list.store.clone(), text) {
        (ListStore::Memory, _) => {}
        (ListStore::Broken(e), _) | (_, Err(e)) => list_saved(kind, Err(e), cx),
        (ListStore::File(path), Ok(text)) => save::save(
            path.clone(),
            1,
            move || os::replace_file(&path, &text).map_err(|e| e.to_string()),
            move |result, cx| list_saved(kind, result, cx),
            cx,
        ),
    }
}

/// リスト `kind` の保存結果を反映する。前回の保存失敗通知は、書けたら解消済みのため（保存はリスト全体を書く）、再失敗時に
/// 同じ通知を重ねないよう消す。
fn list_saved(kind: ListKind, result: Result<(), String>, cx: &mut App) {
    let notices = &mut cx.global_mut::<Plugins>().notices;
    notices.retain(|(_, c)| *c != Clears::Saved(kind));
    match result {
        Ok(()) => cx.refresh_windows(),
        Err(e) => add_notice(Notice::new(kind.unsaved(), e), Clears::Saved(kind), cx),
    }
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

/// 監視が次回へ持ち越す状態。
#[derive(Default)]
struct Watch {
    /// 読めなかった親ディレクトリー（読めなくなったときと復旧したときだけ記録する）。
    failing: HashSet<PathBuf>,
    /// 前回最後に読んだディレクトリー（次回はその次から読み、後ろのディレクトリーを待たせ続けない）。
    last: Option<PathBuf>,
}

/// 変更されたディレクトリーを読む（ファイル読み込みのため別スレッドで呼ぶ）。`known` は読み込み済みのディレクトリーとフラグ。
/// 削除されたディレクトリーを先に並べる（リネーム時に、同じ ID の新しいディレクトリーを読み込めるように）。
/// 1回に読むのは [`READS_PER_SCAN`] 個までで、残りは次回に読む。
/// プラグインはディレクトリーか、パッケージ（[`package`]）ファイルとして配置する。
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
                // 読めないだけで削除されたとは限らないため、このディレクトリー直下の読み込み済み項目は残す
                // （入れ子の他のディレクトリーが読めて削除と判明したものまでは残さない）。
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
    // 1つのディレクトリーは `SIZE_LIMIT` までしか読まないため、1回に読む量（失敗した読み込みを含む）は数で抑えられる。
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
    warm_theme_shaders(&changes);
    changes
}

/// ファイル走査のバックグラウンドスレッドから、変更のあったテーマのシェーダーを事前にコンパイルする。
fn warm_theme_shaders(changes: &[Change]) {
    let files: Vec<&[(String, Vec<u8>)]> = changes
        .iter()
        .filter_map(|c| match c {
            Change::Read {
                files: Ok(files), ..
            } => Some(files.as_slice()),
            _ => None,
        })
        .collect();
    theme::warm_shaders(&files);
}

/// プラグインの内容（相対パスとファイル内容）の指紋（SHA-256 の16進）。有効化時の内容から変わっていないかを
/// 確認する。パスと内容の境界をずらした別内容が同じ指紋にならないよう、それぞれの長さも含める。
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

/// プラグインのディレクトリーまたはパッケージ `path` の、現在の内容の指紋（許可に記録する値）。スクリーンショット用のサンプルなど、許可
/// ファイルを外部から書く際に使用する。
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

/// プラグインのディレクトリーかパッケージ `path` のファイル（相対パスと内容）。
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

/// `path` のプラグインを消す。
///
/// `shown`（[`Plugin::fingerprint`]）は削除要求時の内容の指紋。要求後にインストールで新しいバージョンに置き換わって
/// いたら、ユーザーが見ていないバージョンのため消さずに失敗にする。確認から削除までは [`package::install`] を待たせる。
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

/// 変更を一覧に適用する（監視開始後のリロード要求は無い）。
fn apply(changes: Vec<Change>, cx: &mut App) -> bool {
    let since = cx.try_global::<Plugins>().map_or(0, |p| p.requests);
    apply_scan(changes, since, cx)
}

/// 監視結果を一覧に適用する。`since` は監視開始時のリロード要求番号で、それ以降の要求はこの結果で
/// 消さずに次の監視へ残す（要求前の内容を読んだ可能性があるため）。変更があれば開いているページと
/// ウィンドウを再描画して `true` を返す。
fn apply_scan(changes: Vec<Change>, since: u64, cx: &mut App) -> bool {
    // 凍結していれば、コードだけでなくテーマとフォントも読み込まない。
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
                    // 内容を読めなかったときはフラグを `UNREADABLE` にし、次の監視でリロードする（一時的に読めなかっただけなら復旧する）。
                    // 同じ理由で失敗し続ける間は、ログ記録と再描画を繰り返さない。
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
                    let mut storage =
                        |id: &str| storage::stored_values(stored, known, disk.take(), id);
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
                    // 自動のリロードでまた失敗したら、理由によらず、残りの回数も試す（[`Plugins::restart_stopped`]）。
                    let retrying = (plugins.restarts.get(&key).and_then(|times| times.last()))
                        .is_some_and(|t| t.elapsed() < RESTART_WINDOW);
                    if retrying && plugin.error.is_some() {
                        plugin.stopped.get_or_insert_with(Instant::now);
                    }
                    if let Some(vm) = &plugin.vm {
                        started.push((key.clone(), vm.take_started()));
                    }
                    // リロードしたものは元の位置に戻す（一覧の順序をリロードや有効・無効の切り替えで変えない）。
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
        http::dispatch(&key, cx);
        ws::dispatch(&key, cx);
        storage::save(&key, cx);
        // 送るのはサーバーが動いている間のみのため、`init.luau` 内で要求した分も送れるよう先にサーバーを開く。
        osc::serve(&key, cx);
        osc::dispatch(&key, cx);
        worker::dispatch(&key, cx);
        media::changed(&key, cx);
        frame::loaded(&key, cx);
    }
    if touched.is_empty() {
        return false;
    }
    // ID が重複して読み込まなかったディレクトリーは、その ID が空いたら次の監視でリロードする。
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
/// インストールしたプラグインは、同じ内容に宣言した権限をすべて許可して有効にしたときだけ動かす（`approvals`）。同梱プラグインは
/// ユーザーが停止したもの（`off`）を除いて動かす。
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
        stopped: None,
        stamp,
        fingerprint,
        generation: NEXT_GENERATION.fetch_add(1, Ordering::Relaxed),
        wanted: None,
        disabled: false,
        requested: 0,
        themes: Vec::new(),
        fonts: Vec::new(),
        key_sounds: Vec::new(),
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
            // 起動時に読んだ値を保持しておく（再有効化時はファイルを読まないため）。
            storage(&manifest.id);
            return Ok(None);
        }
        let themes = theme::read(&files)?;
        let fonts = font::read(&files)?;
        let key_sounds = key_sound::read(&files)?;
        let vm = Vm::start(
            &manifest.id,
            &files,
            lang,
            &manifest.permissions,
            storage(&manifest.id),
        )?;
        Ok(Some((vm, themes, fonts, key_sounds)))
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
        Ok(Some((vm, themes, fonts, key_sounds))) => {
            logger::info!(
                "plugin loaded",
                plugin = plugin.key(),
                path = plugin.dir.display()
            );
            plugin.vm = Some(vm);
            plugin.themes = themes;
            plugin.fonts = fonts;
            plugin.key_sounds = key_sounds;
        }
        Err(e) => {
            logger::warn!(
                "plugin failed to load",
                plugin = plugin.key(),
                path = plugin.dir.display(),
                error = e
            );
            // 読み込みの時間切れは、起動の直後で PC が重いときにも起きる。初めての読み込みのほかの失敗は、同じ内容なら
            // 繰り返すので、自動ではリロードしない。
            if e.contains(limit::EXCEEDED) {
                plugin.stopped = Some(Instant::now());
            }
            plugin.error = Some(e);
        }
    }
    plugin
}

/// ディレクトリー `dir` の、内容の指紋が `fingerprint` のプラグインを有効にしてあり、宣言した権限をすべて許可しているか
/// （内容が変わったら再度有効にしてもらう。別のディレクトリーに置いた同じ ID のプラグインにも再度求める）。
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

/// 管理操作の対象: 一覧（[`list`]）でユーザーに見せたプラグイン。提示後に一覧が変わっていたら（同じ ID の別
/// ディレクトリーへ替わった、権限が増えたなど）、操作せず失敗を返す。
pub struct Target<'a> {
    pub key: &'a str,
    pub dir: &'a Path,
}

/// 管理操作の失敗。`key` はメッセージキー（`plugins.*`）で、`{error}` に `error` を入れて表示する。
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

/// インストールしたプラグインを、提示した権限 `permissions` を許可して有効にし、次の監視でリロードする。`shown` は
/// 提示時の内容の指紋（[`Summary::fingerprint`]）で、現在の内容と違えば有効にしない。現在の内容は読み込みに時間が
/// かかるため別スレッドで読み、読み込み完了後に有効にする。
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
    /// [`revoked_count`]（読み込み中にこの nyaw で無効化されたら有効にしない）。
    revoked: u64,
    /// この nyaw が知っていたこの ID への許可。読んだファイルの許可（[`OnFile::Read`]）と違えば、読み込み開始までの
    /// 間に他の nyaw が変更したため有効にしない。
    before: Option<Grant>,
    /// 許可ファイルにあったこの ID への許可（[`on_file`]）。
    on_file: OnFile,
}

/// 確定を読み始めたときの、許可ファイルでのこの ID への許可。
#[derive(Debug)]
enum OnFile {
    /// ファイルに保存しない（確認しない）。
    Unchecked,
    /// 読めた許可。保存時にこれと違えば、他の nyaw がその間に無効化または変更したため、この許可は書かない
    /// （[`Edit::GrantIf`]）。
    Read(Option<Grant>),
    /// 読めなかった。確認できないため有効にしない（その間に他の nyaw が無効化していても分からないため）。
    Unreadable(String),
}

/// 許可ファイルにある ID `id` への許可に、この nyaw の未書き込みの変更を当てたもの。この nyaw の保存とは重ならない
/// ように読む（変更を書いてキューから外す途中を見ない）。ファイルが無ければ許可は無い。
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

/// [`enable`] の続き。`current` は現在の内容の指紋（読めなければ `None`）、`started` は読み込み開始時の様子。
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
            // 消したディレクトリーの行が一覧に残っていても、そのディレクトリーへの許可は作らない。監視がまだリロードして
            // いなくても、提示後に内容が変わっていたら許可しない。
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

/// ユーザーがプラグイン `id` を停止・削除したときに呼ぶ。そのプラグインのテーマを選択中なら、明暗が同じ組み込み
/// テーマ（ダークかライト）に戻す（設定に書く）。エラーで停止したときやリロード中は呼ばない（選択を残し、復帰したら戻る）。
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

/// 対象のプラグインの許可を `change` で変え、停止してから次の監視でリロードさせ、許可を保存する。保存に失敗したら
/// `unsaved` のメッセージで通知する。変更できたら、そのプラグインの ID を返す。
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
        // 無効化時は保存を待たずに即停止する。有効化時はリロードして動かす。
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

/// インストールしたプラグインを停止し、許可を消してからディレクトリーごと消す（監視が一覧から外す）。宣言を読めなく
/// なったプラグインも、許可に記録したディレクトリーから特定できるため削除できる。許可の保存に失敗したらディレクトリーは消さない。
/// 完了まで、このプラグインへの他の操作（再有効化など）は受け付けない。
pub fn remove(target: Target, cx: &mut App) {
    let dir = target.dir.to_path_buf();
    let result = cx.update_global::<Plugins, _>(|plugins, _| {
        plugins.notices.retain(|(_, c)| *c != Clears::NextAction);
        let i = position(plugins, &target)?;
        // ponytail: 直下のディレクトリーかはパスで確認するだけで、インストール先の親をリンクへ差し替える競合は防いでいない。
        // インストール先の親を差し替えられる人は、ユーザーのファイルを自由に消せる。
        let inside = plugins
            .installed_root
            .as_deref()
            .is_some_and(|root| dir.parent() == Some(root));
        if !inside {
            return Err(Notice::new("plugins.outside", dir.display()));
        }
        // 保存値はディレクトリー削除後に消す（`finished`）。ID は宣言から、読めなければこのディレクトリーへの許可から
        // 引く（ディレクトリーパスは ID に使わない）。削除完了までの間も、同じ ID の別プラグインには空の値を渡し、
        // 書かない。それまで保持していた値は、削除を中止したら戻す。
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
        // このディレクトリーへの許可も消す（ファイルにだけある許可も保存で消す）。後から同じディレクトリーに同じ ID の
        // 別プラグインを置かれても、許可を求めずに動かさないため。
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
    /// 次の操作（確認した対象が変わっていたなど、その場の失敗）。
    NextAction,
    /// この番号までの変更を書けた保存の成功（保存は未書き込みの変更をすべて書くため、失敗した変更も書かれる）。
    Written(u64),
    /// このディレクトリーの削除成功。
    Removed(PathBuf),
    /// この並びの、次の保存。
    Saved(ListKind),
}

/// 許可を保存し、`remove` があればそのディレクトリーを消す（ファイル操作のため別スレッドで）。結果は設定画面に出す。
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
            // 有効にしてから書くまでの間にディレクトリーが無くなったら、有効にしたことは書いていない。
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

/// 保存で書かなかった有効化 `dropped`（変更番号と ID、許可）を取り消す。現在の許可がその変更で与えたもののままなら外し
/// （同じ内容を後で再有効化して書けた許可や、他の nyaw が書いた許可は残す）、現在の許可で動かせないインストール済み
/// プラグインは即座に停止する（[`manage`] で
/// 無効にするのと同じ手順）。許可は次の監視でファイルから再構築する（書いた時点のファイルは、他の保存が後で終わると
/// 古いため使わない。監視が既にそのファイルを読んでいても再構築するよう、前に読んだファイルは忘れる）。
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
        // 削除を中止した失敗は、後の保存で許可の取り消しが書かれても、ディレクトリー削除まで残す。
        (Err(e), Some(dir)) => add_notice(e, Clears::Removed(dir.clone()), cx),
        (Ok(w), _) => {
            plugins.written = plugins.written.max(w);
            plugins
                .notices
                .retain(|(_, c)| !matches!(c, Clears::Written(m) if *m <= w));
        }
        // 他の保存がこの変更を既に書いていれば、この失敗は解消済み（結果は要求順に届くとは限らない）。
        (Err(_), None) if plugins.written >= upto => {}
        (Err(e), None) => add_notice(e, Clears::Written(upto), cx),
    }
    let forget = dir
        .as_ref()
        .and_then(|d| cx.global_mut::<Plugins>().forget.remove(d));
    // ディレクトリーを残したら、値も削除前に戻す（保持していなければ、次の読み込み時にファイルから読む）。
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
                storage::forget(&id, cx);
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

/// 許可を書く処理: [`Written`] と、ディレクトリーを削除した結果（削除を要求したときのみ）、条件が合わずに書かなかった
/// 有効化（書けなかったときも）を返す。
type Write = Box<
    dyn FnOnce() -> (
            std::io::Result<Written>,
            Option<std::io::Result<()>>,
            Vec<Dropped>,
        ) + Send,
>;

/// 書けた変更の番号の上限と、ディレクトリーが無くて書かなかった有効化の ID。
type Written = (u64, Vec<String>);

/// 条件が合わずに書かなかった有効化（[`Edit::GrantIf`]）の、変更番号と ID、許可。
type Dropped = (u64, String, Grant);

/// 要求時点の変更番号と、許可を書く処理。
type Save = (u64, Write);

/// 許可の変更。
#[derive(Debug, Clone, PartialEq)]
enum Edit {
    /// ID にこの許可を与える。
    Grant(String, Grant),
    /// 保存時にファイル（とこの nyaw の先の変更）でのこの ID への許可が3つ目のままなら、ID にこの許可を
    /// 与える。確定を読み込んでいる間に他の nyaw が無効化・変更していたら書かない。
    GrantIf(String, Grant, Option<Grant>),
    /// ID のこのディレクトリーへの許可を消す（同じ ID でも別ディレクトリーへの許可は残す）。
    Revoke(String, PathBuf),
    /// このディレクトリーへの許可をすべて消す（削除）。
    Removed(PathBuf),
}

/// 未書き込みの許可変更。保存はこれを再読み込みしたファイルに適用し、書けた分だけを外す。失敗した変更は
/// 残るため、次の保存で書く。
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

    /// 許可 `enabled` に変更順で適用する。無くなったディレクトリーへの許可は書かない（他の nyaw がこのディレクトリーを
    /// 確認後に削除した場合）。書かなかった許可のうち、後の変更で取り消されていないものの ID を返す。
    fn apply(&self, enabled: &mut Approvals) -> Vec<String> {
        self.apply_with(enabled, None)
    }

    /// 再読み込みしたファイル `enabled` に当てて書く（[`Edit::GrantIf`] の条件を確認する）。条件が合わずに書かなかった
    /// 有効化の変更番号と ID、許可も返す。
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

/// この nyaw の保存は1つずつ（書けた変更をキューから外すまでを他の保存と混ぜないため）。他の nyaw とはロック
/// ファイルで排他制御する。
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

    /// 許可を保存する処理（グローバル借用中は書かないため、返して別スレッドで呼ぶ）。どの保存もその時点で
    /// 未書き込みの変更をすべて書くため、要求順に終わらなくても最後に終わった保存内容が最新になる。`remove` があれば、
    /// 許可を書き終えた後に同じロック内でそのディレクトリーを消す（他の nyaw がその間にこのディレクトリーへの許可を
    /// 書かないように）。`remove` はディレクトリーと、消してよい内容の指紋（[`remove_entry`]）。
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
            // 他の nyaw が同じファイルを書いていてもその変更を戻さないよう、再読み込みしてからこの nyaw の変更のみを
            // 適用する。再読み込みから書き込みまでは、他の nyaw にも書かせない。
            let mut removed = None;
            let mut dropped = Vec::new();
            let written = os::locked(&path.with_extension("lock"), || {
                let mut enabled = read_approvals(&path).map_err(std::io::Error::other)?;
                let (gone, rejected) = snapshot.write_to(&mut enabled);
                dropped = rejected;
                // 消すディレクトリーへの許可はここで必ず消す（取り消し変更を他の保存が先に書いた後に、他の nyaw が
                // このディレクトリーへの許可を書いていることがある）。
                if let Some((dir, _)) = &remove {
                    enabled.retain(|_, grant| grant.dir != *dir);
                }
                let text =
                    toml::to_string(&ApprovalFile { enabled }).map_err(std::io::Error::other)?;
                os::replace_file(&path, &text)?;
                removed = (remove.as_ref()).map(|(dir, shown)| remove_entry(dir, shown));
                Ok((snapshot.n, gone))
            });
            // 条件が合わずに書かなかった確定は、書けなかったときもキューから外す（再読み込みしたファイルで既に条件が合わないと
            // 分かったため、次の保存で書いたり監視が再適用したりしない）。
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

/// プラグイン `key` を次の監視でリロードする（ファイルの更新時刻が変わらない差し替えにも使う）。自動のリロードの回数も
/// 数え直す。
pub fn reload(key: &str, cx: &mut App) {
    cx.update_global::<Plugins, _>(|plugins, _| {
        plugins.restarts.remove(key);
        plugins.request_reload(key);
    });
}

/// インストール先を OS のファイルマネージャーで開く（ユーザーがプラグインのディレクトリーを置く）。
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

/// プラグイン `key` の関数を呼ぶ（ハンドラーとタイマー）。開くよう要求された URL を返す（ユーザーの操作から呼んだときだけ要求できる）。`generation` は関数を生成した読み込み番号で、リロード後に古い関数は呼ばない
/// （古い VM の関数を呼ぶと `mlua` がパニックする）。エラーなら停止し、開いているページを再描画する。`from` は操作したページの
/// パネル（タイマーなら `None`）。`nyaw.media` の操作は、ページの操作から呼んでエラーなく終わったときだけ行う。タイマー
/// から要求できると、ユーザー操作と無関係にプラグインが再生操作を送り続けられるためである。
pub(crate) fn call(
    key: &str,
    generation: u64,
    f: &Function,
    args: Value,
    from: Option<&Origin>,
    cx: &mut App,
) -> Vec<String> {
    let lang = i18n::current(cx).code();
    let media = media::snapshot_for(key, false, cx);
    let done = cx.update_global::<Plugins, _>(|plugins, cx| {
        let plugin = plugins.find_mut(key)?;
        let vm = plugin.running(generation)?;
        vm.set_media(media);
        vm.begin(from.is_some(), cx);
        let result = vm.call::<()>(f, args, lang);
        let (mut calls, mut actions) = (vm.take_media_calls(), vm.take_actions());
        if from.is_none() || result.is_err() {
            calls.clear();
        }
        if result.is_err() {
            actions.clear();
        }
        let done = (vm.take_started(), calls, actions);
        // 呼んだ関数がエラーでも、それまでに変えた値は書く（止めると VM から取り出せなくなるので、先に取り出す）。
        let kept = (vm.take_storage(), vm.take_bar_changed());
        if let Err(e) = result {
            plugin.fail(e.to_string());
        }
        plugins.prune(key);
        Some((done, kept))
    });
    let ((timers, calls, actions), (values, bar)) = done.unwrap_or_default();
    start_timers(key, timers, cx);
    storage::keep(key, values, bar, cx);
    http::dispatch(key, cx);
    ws::dispatch(key, cx);
    osc::dispatch(key, cx);
    worker::dispatch(key, cx);
    media::dispatch(calls, from, cx);
    let urls = actions::dispatch(key, generation, actions, cx);
    notify(key, cx);
    urls
}

/// 文字列 `text` を渡して、プラグイン `key` の関数を呼ぶ（入力欄）。文字列を VM で作れなければ（メモリーの上限など）、
/// 呼ばない。
pub(crate) fn call_text(
    key: &str,
    generation: u64,
    f: &Function,
    text: &str,
    from: Option<&Origin>,
    cx: &mut App,
) -> Vec<String> {
    let value = (cx.try_global::<Plugins>())
        .and_then(|plugins| plugins.list.iter().find(|p| p.key() == key))
        .and_then(|plugin| {
            plugin
                .vm
                .as_ref()
                .filter(|_| plugin.generation == generation)
        })
        .and_then(|vm| vm.text(text).ok());
    match value {
        Some(value) => call(key, generation, f, value, from, cx),
        None => Vec::new(),
    }
}

/// ページの UI ツリーと、それを生成した読み込み番号（ハンドラーに渡す）、`ui.image` に出す画像。描画中に呼ぶため、他のページは
/// 再描画しない。`dir` はページを開いた時点のプラグインのディレクトリー。同じ ID を別のディレクトリーのプラグインが使っても、そのページ
/// には出さない。描画中に要求された `nyaw.media` の操作は破棄する（描画のたびに操作が起きないよう、操作はハンドラーから要求する）。
pub(crate) fn render(key: &str, dir: &Path, cx: &mut App) -> Result<Drawn, String> {
    // ページが無いのは、リロードしてページを外したときなど。開いたままのページには理由を出すが、プラグインは停止しない。
    let call = |vm: &Vm, _, lang| {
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

/// 起動して間もなく、同梱プラグインをまだ読み込んでいないか。その文字盤が無いのは、停止したからではなく、これから読み込むからである。
pub fn starting(cx: &App) -> bool {
    cx.try_global::<Plugins>().is_some_and(|p| p.starting)
}

/// 選べるプラグインの文字盤（[`faces`]）。
#[derive(Debug, Clone, PartialEq)]
pub struct FaceInfo {
    /// `<プラグインの ID>/<文字盤の ID>`（設定の `wrist.design` の値）。
    pub name: String,
    /// 選ぶ画面に出す名前。
    pub title: String,
    /// 種類（書いていなければ `None`）。
    pub kind: Option<preferences::WristFace>,
    /// nyaw に同梱したプラグインの文字盤か。
    pub bundled: bool,
}

/// 動いているプラグインが登録した文字盤（プラグインの並び順、登録した順）。
pub fn faces(cx: &App) -> Vec<FaceInfo> {
    let Some(plugins) = cx.try_global::<Plugins>() else {
        return Vec::new();
    };
    let lang = i18n::current(cx).code();
    (plugins.list.iter())
        .filter(|p| !p.disabled && p.error.is_none())
        .filter_map(|p| Some((p, p.vm.as_ref()?.faces(lang))))
        .flat_map(|(p, faces)| {
            faces.into_iter().map(move |f| FaceInfo {
                name: format!("{}/{}", p.key(), f.id),
                title: f.name,
                kind: f.kind,
                bundled: p.source == Source::Bundled,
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
    let call = |vm: &Vm, _, lang| vm.render_face(id, at, lang);
    let Drawn {
        mut node, images, ..
    } = run(key, None, cx, &missing, Node::parse_face, call)?;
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

/// 今並べる手首の画面（`nyaw.watch.screen`）の名前（`<プラグインの ID>/<画面の ID>`。プラグインの並び順、登録した順）。
pub fn screens(cx: &App) -> Vec<gpui::SharedString> {
    let Some(plugins) = cx.try_global::<Plugins>() else {
        return Vec::new();
    };
    (plugins.list.iter())
        .filter(|p| !p.disabled && p.error.is_none())
        .filter_map(|p| Some((p.key(), p.vm.as_ref()?.screens())))
        .flat_map(|(key, ids)| ids.into_iter().map(move |id| format!("{key}/{id}").into()))
        .collect()
}

/// 手首の画面 `name`（[`screens`]）を、パネル `panel` に直径 `d` の円で描く。文字盤と同じく、[`FACE_SIZE`] の座標で書かれた
/// ものを縮める。背景が常に黒いので、画面のテーマによらずダークの色を使う。描けなければ理由を返す（描くときのエラーでは
/// プラグインを止める）。
pub fn screen(
    name: &str,
    panel: PanelId,
    d: f32,
    cx: &mut App,
) -> Result<gpui::AnyElement, String> {
    use gpui::{IntoElement, ParentElement, Styled};
    let (key, id) = name.rsplit_once('/').unwrap_or_default();
    let missing = format!("no watch screen {name:?}");
    let call = |vm: &Vm, _, lang| vm.render_screen(id, lang);
    let mut drawn = run(key, None, cx, &missing, Node::parse_screen, call)?;
    drawn.node.scale(d / FACE_SIZE);
    let theme = design::Theme {
        background: design::scale::BLACK,
        ..design::Theme::DARK
    };
    let origin = Origin {
        panel,
        media: drawn.media,
    };
    let invoke = page::Invoke::new(key.into(), drawn.generation, origin);
    Ok(gpui::div()
        .relative()
        .flex_none()
        .size(gpui::px(d))
        // 円への切り抜きは時計に任せる。ここで丸く切り抜くと時計の切り抜きに置き換わり、切り替えの途中で時計の外に
        // はみ出す。敷いた画像は、切り替えの途中で四角い端が見えないよう、画像の側で円にする（`tree::Node::Image`）。
        .overflow_hidden()
        .text_color(gpui::rgba(theme.neutral_text))
        .text_exact()
        .child(tree::element(drawn.node, &theme, &invoke, &drawn.images))
        .into_any_element())
}

/// 操作を受け付けない UI ツリーのハンドラー（文字盤）。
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

/// 描いた UI ツリーと、それを生成した読み込み番号（ハンドラーに渡す）、`ui.image` に出す画像、描いたときの再生元。
pub(crate) struct Drawn<T = Node> {
    node: T,
    generation: u64,
    images: tree::Images,
    media: Option<kernel::subsystems::media::Session>,
}

/// 操作した画面: パネルと、その画面を描いたときの再生元（`nyaw.media` の操作の送信先）。
#[derive(Clone)]
pub(crate) struct Origin {
    panel: PanelId,
    media: Option<kernel::subsystems::media::Session>,
}

/// プラグイン `key` の VM で `call` を呼び、戻り値を `parse` で UI ツリーにする（[`render`]、[`face`]、[`screen`]）。`dir` があれば、
/// そのディレクトリーのプラグインに限る。呼ぶものが無ければ（`call` が `None`）、`missing` を返し、プラグインは停止しない。
/// 呼んだ関数のエラーと UI ツリーの誤りではプラグインを停止する。
fn run<T>(
    key: &str,
    dir: Option<&Path>,
    cx: &mut App,
    missing: &str,
    parse: fn(Value) -> Result<T, String>,
    call: impl FnOnce(&Vm, u64, &'static str) -> mlua::Result<Option<Value>>,
) -> Result<Drawn<T>, String> {
    if !cx.has_global::<Plugins>() {
        return Err("the plugin was removed".to_string());
    }
    let lang = i18n::current(cx).code();
    let media = media::snapshot_for(key, true, cx);
    let session = media.as_ref().map(|m| m.now.session.clone());
    let images = media::images_for(key, cx);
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
        let called = call(vm, plugin.generation, lang).map_err(|e| e.to_string());
        vm.set_rendering(false);
        let timers = vm.take_started();
        vm.drop_requests();
        let result = match called {
            Ok(None) => return (Err(missing.to_string()), timers),
            Ok(Some(value)) => parse(value),
            Err(e) => Err(e),
        };
        let result = result.map(|node| Drawn {
            node,
            generation: plugin.generation,
            images,
            media: session,
        });
        if let Err(e) = &result {
            plugin.fail(e.clone());
        }
        plugins.prune(key);
        (result, timers)
    });
    start_timers(key, timers, cx);
    if result.is_err() {
        // 止めたプラグインの文字盤は一覧から外れるため、腕時計に通知する。
        faces_changed(cx);
    }
    result
}

/// プラグインが今接続してよいか（インストールしたものは、現在の許可で有効になっていること。他の nyaw が許可を
/// 取り消し、リロード前の VM が要求した通信はしない）。凍結した後は、どの出どころのものも接続しない。
fn may_connect(plugin: &Plugin, plugins: &Plugins) -> bool {
    !frozen() && allowed_by(plugin, &plugins.approvals)
}

/// [`may_connect`] の、許可 `approvals` で調べる形。
fn allowed_by(plugin: &Plugin, approvals: &Approvals) -> bool {
    plugin.source != Source::Installed
        || (plugin.manifest.as_ref())
            .is_some_and(|m| approved(m, &plugin.dir, &plugin.fingerprint, approvals))
}

/// 届いたイベント（HTTP 応答、WebSocket と OSC の受信）をプラグイン `key` の関数に渡す。`event` は呼ぶ関数と引数を
/// VM から引く（`None` なら呼ばない）。要求元の読み込み（`generation`）のまま動作しているときだけ渡す。イベントを Luau の値に
/// できなければ（メモリー上限など）、プラグインを停止して理由を出す。
fn deliver(
    key: &str,
    generation: u64,
    event: impl FnOnce(&Vm) -> mlua::Result<Option<(Function, Value)>>,
    cx: &mut App,
) {
    if !cx.has_global::<Plugins>() {
        return;
    }
    let reply = cx.update_global::<Plugins, _>(|plugins, _| {
        let plugin = plugins.find_mut(key)?;
        let reply = event(plugin.running(generation)?);
        if let Err(e) = &reply {
            plugin.fail(e.to_string());
            // 止めたプラグインの WebSocket と OSCQuery のサーバーも閉じる。
            plugins.prune(key);
        }
        Some(reply)
    });
    match reply {
        // ユーザーの操作ではないので、URL を開く要求は返らない。
        Some(Ok(Some((f, args)))) => drop(call(key, generation, &f, args, None, cx)),
        // 止めたことを、開いているページと文字盤に通知する。
        Some(Err(_)) => notify(key, cx),
        _ => {}
    }
}

/// WebSocket と OSC のイベントを取りに行く間隔と、1回に渡すイベント数。
const SOCKET_POLL: Duration = Duration::from_millis(30);
const SOCKET_EVENTS: usize = 32;

/// 送らずに拒否したリクエストに失敗を渡すまでの間隔（すぐ再要求するプラグインがメインスレッドを占有し続けないため）。
const REFUSED_DELAY: Duration = Duration::from_millis(250);

/// 動き始めたタイマーを待つ。プラグインを停止・リロードしたらタスクを破棄して待機を終了する（[`Plugins::prune`]）。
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

/// 時間が来たタイマーを呼ぶ。停止したタイマーと、リロードまたは停止したプラグインのタイマーは `false`。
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

/// プラグイン `key` の開いているページを再描画する（閉じたページは忘れる）。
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
    hud::sync(key, cx);
    faces_changed(cx);
    let screens = cx.default_global::<FaceListeners>().screens.clone();
    for f in screens {
        f(key, cx);
    }
    sync_looks(cx);
}

/// 設定で選んだ色のテーマ、フォント、打鍵音を現在のものにする。
fn sync_looks(cx: &mut App) {
    sync_theme(cx);
    sync_font(cx);
    sync_key_sound(cx);
}

/// 選べるプラグインの打鍵音（[`key_sounds`]）。
#[derive(Debug, Clone, PartialEq)]
pub struct KeySoundInfo {
    /// `<プラグイン ID>/<音の ID>`（設定の `keyboard.key_sound_kind` の値）。
    pub name: String,
    /// 選ぶ画面に出す、今の言語での名前。
    pub title: String,
}

/// 読み込めたプラグインの打鍵音（プラグインの並び順、ID の順）。無効にしたプラグインのものは出さない。
pub fn key_sounds(cx: &App) -> Vec<KeySoundInfo> {
    let Some(plugins) = cx.try_global::<Plugins>() else {
        return Vec::new();
    };
    let lang = i18n::current(cx).code();
    (plugins.list.iter())
        .filter(|p| !p.disabled)
        .flat_map(|p| {
            let key = p.key();
            p.key_sounds.iter().map(move |s| KeySoundInfo {
                name: format!("{key}/{}", s.id),
                title: s.name(lang).to_string(),
            })
        })
        .collect()
}

/// 設定で選んだ打鍵音（`keyboard.key_sound_kind`）をキーボードに渡す。そのプラグインが無ければ標準の音で鳴らす
/// （選んだ音は設定に残す）。
fn sync_key_sound(cx: &mut App) {
    let chosen = match preferences::get(cx).key_sound_kind {
        preferences::KeySoundChoice::Standard => None,
        preferences::KeySoundChoice::Plugin(name) => {
            cx.try_global::<Plugins>().and_then(|plugins| {
                let (key, id) = name.rsplit_once('/')?;
                let plugin = (plugins.list.iter()).find(|p| !p.disabled && p.key() == key)?;
                let sound = plugin.key_sounds.iter().find(|s| s.id == id)?;
                Some(sound.sounds.clone())
            })
        }
    };
    cx.set_global(chosen.unwrap_or_default());
}

/// 選べるプラグインのフォント（[`fonts`]）。
#[derive(Debug, Clone, PartialEq)]
pub struct FontInfo {
    /// `<プラグイン ID>/<フォント ID>`（設定の `design.plugin_font` の値）。
    pub name: String,
    /// フォント名（選択画面に表示する）。
    pub family: String,
    /// フォントを提供したプラグインの名前。
    pub plugin: String,
}

/// 読み込めたプラグインのフォント（プラグインの並び順、ID の順）。無効にしたプラグインのものは出さない。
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

/// テキストシステムに登録したフォント（登録した名前。[`PluginFont::registered_family`]）。登録したものは外せないため、
/// 同じものを何度も登録しない。
#[derive(Default)]
struct RegisteredFonts(HashSet<String>);

impl Global for RegisteredFonts {}

/// 設定で選んだフォント（`design.plugin_font`）を画面の本文フォントにする。選択時に初めてそのフォントファイルの
/// 名前表のフォント名を登録用の名前に書き換えてテキストシステムに登録する（登録できたもののみ保持し、失敗したら次回選択時に
/// 再試行する）。そのプラグインが無ければ組み込みフォントで描画する（選択したフォントは設定に残す）。
// ponytail: 登録したフォントは外せない（GPUI に外す手段が無い）。内容が変わったフォントを選ぶたびに増える。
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
    /// グループ名（選択画面で同じグループのテーマを1つの見出しにまとめる）。
    pub group: Option<String>,
    /// テーマを出したプラグインの ID と名前（選ぶ画面で、プラグインごとに分ける）。
    pub key: String,
    pub plugin: String,
    pub scheme: design::Scheme,
    effects: theme::Effects,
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
                effects: t.effects.clone(),
            })
        })
        .collect()
}

/// 選んだテーマが変わったら現在のテーマにする（プラグインの読み込みや停止では `notify` から）。プラグインを読み込む入口
/// （[`start`] と [`load_now`]）がどちらも呼び、監視は1回だけ登録する。
fn follow_theme(cx: &mut App) {
    if cx.has_global::<FollowingTheme>() {
        return;
    }
    cx.set_global(FollowingTheme);
    cx.observe_global::<preferences::State>(sync_looks).detach();
}

/// 設定のテーマの監視を登録したフラグ（[`follow_theme`]）。
struct FollowingTheme;

impl Global for FollowingTheme {}

/// 設定で選んだテーマ（`design.theme`）を今のテーマにする。そのテーマのプラグインが動いていなければ、今と明暗が同じ
/// 組み込みのテーマで描く（選んだテーマは設定に残す）。
fn sync_theme(cx: &mut App) {
    let chosen = preferences::get(cx).theme;
    let mut effects = theme::Effects::default();
    let scheme = ui::prefs::built_in(chosen)
        .or_else(|| {
            let mut themes = themes(cx).into_iter();
            themes.find(|t| t.name == chosen.key()).map(|t| {
                effects = t.effects;
                t.scheme
            })
        })
        .unwrap_or_else(|| design::Scheme::of(design::Scheme::current(cx).mode));
    if cx.try_global::<theme::Effects>() != Some(&effects) {
        design::animation::set_curves(&effects.curves, &effects.tooltip_frames);
        #[cfg(windows)]
        gpui_renderer_d3d11::Material::select(effects.shader.clone());
        #[cfg(target_os = "linux")]
        gpui_renderer_wgpu::Material::select(effects.shader.clone());
        cx.set_global(effects);
        cx.refresh_windows();
    }
    scheme.set(cx);
}

/// 文字盤の一覧（[`faces`]）が変わったら `f` を呼ぶ（腕時計が、選んだ文字盤のプラグインが停止または復帰したときに再描画する
/// のに使う）。プラグインの描画中にも呼ぶため、`f` は描画中のビューを更新せず、再描画を要求するだけにする。
pub fn on_faces_changed(cx: &mut App, f: impl Fn(&mut App) + 'static) {
    let listeners = cx.default_global::<FaceListeners>();
    listeners.listeners.push(std::rc::Rc::new(f));
}

/// プラグインの関数を呼び終えるたびに `f` を呼ぶ（引数はプラグインの ID）。手首に出している画面を再描画するためのもの。
pub fn on_screen_changed(cx: &mut App, f: impl Fn(&str, &mut App) + 'static) {
    let listeners = cx.default_global::<FaceListeners>();
    listeners.screens.push(std::rc::Rc::new(f));
}

/// 文字盤か手首の画面の一覧が前回通知時と異なれば、[`on_faces_changed`] で登録されたコールバックを呼ぶ。
fn faces_changed(cx: &mut App) {
    let faces = faces(cx).into_iter().map(|f| f.name);
    // 画面は、同じ名前の文字盤と区別する。
    let screens = (screens(cx).into_iter()).map(|s| format!("screen:{s}"));
    let names: Vec<String> = faces.chain(screens).collect();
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

/// テストと検証用: コード `code` だけのプラグイン `id` を、ファイルを作らずに即座に読み込む。
pub fn load_source(id: &str, code: &str, cx: &mut App) {
    if !cx.has_global::<Plugins>() {
        cx.set_global(Plugins::default());
    }
    let manifest = format!("id = {id:?}\nname = {id:?}\nversion = \"1\"\napi = {API}\n");
    let files = vec![
        ("plugin.toml".to_string(), manifest.into_bytes()),
        ("init.luau".to_string(), code.as_bytes().to_vec()),
    ];
    let read = Change::Read {
        dir: Path::new("<source>").join(id),
        source: Source::Dev,
        stamp: 0,
        fingerprint: fingerprint(&files),
        files: Ok(files),
        disk: None,
    };
    apply(vec![read], cx);
}

/// テストと検証用: ディレクトリー `dir` のプラグインを、出どころ `source` として即座に読み込む（監視はしない）。
/// インストールしたものとして読み込むときは、`dir` の親をインストール先とする（まだ決まっていなければ）。
pub fn load_now(dir: &Path, source: Source, cx: &mut App) {
    if !cx.has_global::<Plugins>() {
        cx.set_global(Plugins::default());
    }
    follow_theme(cx);
    media::follow(cx);
    actions::follow(cx);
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
    storage::attach_disk(&mut changes, data_dir.as_deref());
    apply(changes, cx);
}

#[cfg(test)]
mod tests;
