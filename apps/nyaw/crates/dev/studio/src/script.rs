//! 撮影シナリオ（`apps/web/studio/*.toml`）の構造と、読み込みと検査。書き方の説明は `apps/web/studio/README.md`。
//!
//! 読み込むと（[`load`]、[`parse`]）、手順のまとまり（`run`）を展開し、アプリを起動する前に分かる誤り（ない役割、
//! ない見え方、録画の始めと終わりの対応、書き出す先の重なりなど）をすべて調べる。

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::roles::{Role, Roles};

/// ダッシュボードのバーのボタンの名前（[`is_bar_button`]）。
pub const BAR_BUTTONS: [&str; 5] = ["menu", "clock", "now-playing", "launcher", "monitor"];

/// `name` がその撮影で押せるバーのボタンかどうかを返す（`now-playing` は `media` 指定時のみ）。
pub fn is_bar_button(name: &str, has_media: bool) -> bool {
    match name {
        "now-playing" => has_media,
        _ => BAR_BUTTONS.contains(&name),
    }
}
/// コントローラーのボタンの名前（`tap`、`hold`）。
pub const BUTTONS: [&str; 3] = ["trigger", "grab", "x"];
/// テーマの名前。
pub const THEMES: [&str; 2] = ["dark", "light"];

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Script {
    /// 書き出し先（シナリオのディレクトリーから）。`out` はどれもここから
    pub out_dir: PathBuf,
    /// 撮る見た目（テーマと言語）
    pub looks: Vec<Look>,
    /// 時計の時刻（`HH:MM` か `HH:MM:SS`）。どの撮影も、始めにこの時刻で止める
    pub clock: Option<String>,
    /// パネルの役割の決まり。決まった役割（[`crate::roles::DEFAULTS`]）より先に調べる
    #[serde(default, rename = "role")]
    pub roles: Vec<Role>,
    /// 名前を付けた見え方（`still` と `record` の `view` に名前で書ける）
    #[serde(default)]
    pub views: BTreeMap<String, View>,
    /// 名前を付けた手順のまとまり（`{ run = "名前" }` で差し込む）
    #[serde(default)]
    pub sequences: BTreeMap<String, Vec<Step>>,
    #[serde(rename = "shot")]
    pub shots: Vec<Shot>,
    /// シナリオのディレクトリー（読み込んだ後に入れる）
    #[serde(skip)]
    pub dir: PathBuf,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Look {
    /// `dark` か `light`
    pub theme: String,
    /// 言語のコード（`en`、`ja` など）
    pub lang: String,
}

impl Look {
    pub fn name(&self) -> String {
        format!("{}-{}", self.theme, self.lang)
    }

    /// `{look}`、`{theme}`、`{lang}` を埋める。
    pub fn fill(&self, pattern: &str) -> String {
        pattern
            .replace("{look}", &self.name())
            .replace("{theme}", &self.theme)
            .replace("{lang}", &self.lang)
    }
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Shot {
    pub name: String,
    /// アプリの設定ファイルに書く値（`[setup] done = true` など）。空なら初めての起動（セットアップの画面から始まる）
    #[serde(default)]
    pub config: toml::Table,
    /// 見た目ごとにアプリを再起動して、その見た目で始めから撮る。録画を含む撮影は、いつもそうする
    #[serde(default)]
    pub each_look: bool,
    /// この撮影だけで撮る見た目（省略するとシナリオの `looks`）
    pub looks: Option<Vec<Look>>,
    /// 通知センターに並べるサンプルの通知（省略すると空）
    #[serde(default)]
    pub notifications: Vec<SampleNotification>,
    /// 再生中パネルとバーに表示するサンプルのメディア（省略するとなし）
    #[serde(default)]
    pub media: Option<SampleMedia>,
    /// ランチャーの「すべてのアプリ」に並べるサンプルのアプリ（省略すると OS の一覧）
    #[serde(default)]
    pub apps: Option<Vec<SampleApp>>,
    /// ランチャーの「実行中のアプリ」に並べるサンプルのウィンドウ（省略すると OS の一覧）
    #[serde(default)]
    pub windows: Option<Vec<SampleWindow>>,
    /// 撮影に使うサンプルのプラグイン（シナリオのディレクトリーからの相対パス）
    #[serde(default)]
    pub plugins: Vec<SamplePlugin>,
    /// バージョン情報とアップデート詳細に表示するサンプルのリリース（省略すると更新非対応）
    #[serde(default)]
    pub update: Option<SampleUpdate>,
    pub steps: Vec<Step>,
}

/// バージョン情報とアップデート詳細に表示するサンプルのリリース。
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SampleUpdate {
    pub version: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub notes: String,
    /// インストール済みで再起動待ちの状態にするか（省略すると未ダウンロード）
    #[serde(default)]
    pub ready: bool,
}

/// 撮影に使うサンプルのプラグイン。
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SamplePlugin {
    /// プラグインのディレクトリー（`plugin.toml` を置く場所。シナリオのディレクトリーからの相対パス）
    pub path: PathBuf,
    /// インストール済みのプラグインを有効にした状態で始めるか
    #[serde(default)]
    pub enabled: bool,
    /// ダッシュボードのバーに固定した状態で始めるか
    #[serde(default)]
    pub pinned: bool,
    /// `--plugins` の開発用プラグインとして読み込むか（`false` ならインストール先に置く）
    #[serde(default)]
    pub dev: bool,
}

/// 通知センターに並べるサンプルの通知。
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SampleNotification {
    pub app: String,
    pub title: String,
    #[serde(default)]
    pub body: String,
    /// 現在の時計から何分前に届いたか（省略すると0）
    #[serde(default)]
    pub minutes_ago: u64,
}

/// ランチャーの「すべてのアプリ」に並べるサンプルのアプリ。
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SampleApp {
    pub name: String,
    #[serde(default)]
    pub exe: Option<String>,
}

/// ランチャーの「実行中のアプリ」に並べるサンプルのウィンドウ。
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SampleWindow {
    pub title: String,
    #[serde(default)]
    pub app: Option<String>,
}

/// 再生中パネルに表示するサンプルのメディア。
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SampleMedia {
    pub app: String,
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub position_secs: u64,
    #[serde(default)]
    pub duration_secs: Option<u64>,
    #[serde(default = "default_playing")]
    pub playing: bool,
    #[serde(default = "default_sessions")]
    pub sessions: usize,
    /// ジャケット画像（シナリオのディレクトリーからの相対パス）
    #[serde(default)]
    pub art: Option<String>,
}

fn default_playing() -> bool {
    true
}

fn default_sessions() -> usize {
    1
}

impl Shot {
    pub fn looks<'a>(&'a self, script: &'a Script) -> &'a [Look] {
        self.looks.as_deref().unwrap_or(&script.looks)
    }

    pub fn each_look(&self) -> bool {
        self.each_look
            || self
                .steps
                .iter()
                .any(|s| matches!(s, Step::Record(_) | Step::Strip(_)))
    }
}

/// シナリオの1行。何もない操作は文字列（`"setup"`）、値のある操作は1つのキーの表（`{ wait = 500 }`）で書く。
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Step {
    /// セットアップの画面を「次へ」で最後まで進める（終えると、次に開くダッシュボードがチュートリアルを始める）
    Setup,
    /// X の二回押しで、ダッシュボードを開く（開いていれば閉じる）
    Dashboard,
    /// チュートリアルを「次へ」で n 番目の手順まで進める
    Tutorial(usize),
    /// ダッシュボードのバーのボタンを押す（[`BAR_BUTTONS`]）
    Press(String),
    /// 読み込んだプラグインのページを開く（プラグインの ID）
    OpenPlugin(String),
    /// パネルの1点を指す
    Point(Target),
    /// パネルの1点をトリガーで押す
    Click(Target),
    /// 同じパネルのキーを等間隔で入力する。`ms` はキー入力全体の所要時間の下限。
    Type {
        on: String,
        at: Vec<[f32; 2]>,
        ms: u32,
    },
    /// 指すのをやめる
    Release,
    /// コントローラーのボタンを押して離す（[`BUTTONS`]）
    Tap(String),
    /// コントローラーのボタンを押したままにする（`{ hold = "grab" }`）か離す（`{ hold = { button = "grab", down = false } }`）
    Hold(Hold),
    /// 右手のスティックを倒す（`[x, y]`。それぞれ -1〜1。`[0, 0]` で戻す）
    Stick([f32; 2]),
    /// 待つ（ミリ秒）
    Wait(u64),
    /// その役割のパネルが見えるまで待つ
    Until(String),
    /// その役割のパネルを隠す（アプリの操作を通さないので、案内の最中でも隠せる）
    Hide(String),
    /// 隠したパネルを出し、動き終わるまで待つ
    Show(String),
    /// その役割のパネルの角を、掴んで大きさを変えられるようにする（ウィンドウを映したパネルと同じ。モニターを映したパネルは
    /// 本番では角で変えられないので、角を囲む線を撮るために使う）
    Resizable(String),
    /// 設定と時計を変える
    Set(Settings),
    /// 文言を差し替える（鍵と文言の表）
    Text(BTreeMap<String, String>),
    /// 見えているパネル（キー、役割、幅、ピクセル数）を表示する（役割のルールを書く手がかり）
    Panels,
    /// 名前を付けた手順のまとまりを差し込む（読み込むときに展開する）
    Run(String),
    /// 見えているパネルの配置（姿勢と大きさの `scene.json` と、画像の PNG）を、見た目ごとに書き出す
    Scene(SceneShot),
    /// 1枚のパネルの画像を、見た目ごとに PNG で書き出す
    Panel(PanelShot),
    /// 目から見た1枚の画像を、見た目ごとに書き出す（拡張子で PNG か WebP）
    Still(Picture),
    /// 録画を始める（`stop` までを動画にする）
    Record(Picture),
    /// 1枚のパネルの画像の遷移を記録開始する（`stop` までの、画像が変わっている間を、縦に並べた1枚にする）
    Strip(Strip),
    /// 録画か `strip` を終えて書き出す
    Stop,
}

/// 指す所: 役割の名前だけならパネルの中央。`{ on = "dashboard", at = [0.25, 0.5] }` はパネルの左上を0、右下を1と
/// した位置。
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(untagged, deny_unknown_fields)]
pub enum Target {
    Center(String),
    At { on: String, at: [f32; 2] },
}

impl Target {
    pub fn role(&self) -> &str {
        match self {
            Target::Center(role) | Target::At { on: role, .. } => role,
        }
    }

    pub fn at(&self) -> [f32; 2] {
        match self {
            Target::Center(_) => [0.5, 0.5],
            Target::At { at, .. } => *at,
        }
    }
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(untagged, deny_unknown_fields)]
pub enum Hold {
    Down(String),
    Set { button: String, down: bool },
}

impl Hold {
    pub fn button(&self) -> &str {
        match self {
            Hold::Down(button) | Hold::Set { button, .. } => button,
        }
    }

    pub fn down(&self) -> bool {
        match self {
            Hold::Down(_) => true,
            Hold::Set { down, .. } => *down,
        }
    }
}

#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub theme: Option<String>,
    pub lang: Option<String>,
    /// wrist の文字盤のデザイン（設定ファイルの `[wrist] design` と同じ `<ID>/<名前>`）
    pub wrist_design: Option<String>,
    /// パーソナルカラー（`design::Accent::PRESETS` の名前）
    pub color: Option<String>,
    /// 時計の時刻（`HH:MM` か `HH:MM:SS`）
    pub clock: Option<String>,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SceneShot {
    /// 書き出すディレクトリー（`{look}` などを埋める）
    pub out: String,
    /// 書き出す前に指すもの。指して初めて出たパネル（はめた画面のナビゲーションバーなど）も書き出す
    pub hover: Option<String>,
    /// 画像（可逆の WebP）を書き出すパネル（役割の名前）。`scene.json` には、見えているパネルをすべて書く
    #[serde(default)]
    pub images: Vec<String>,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PanelShot {
    /// パネルの役割（`wrist` など）
    pub role: String,
    /// 書き出す WebP（可逆。`{look}` などを埋める）
    pub out: String,
    /// 長い方の辺のピクセル数（縦横比は保つ）。省略すると描画した大きさのまま
    pub size: Option<u32>,
}

/// 1枚のパネルの画像の遷移（[`crate::film::strip`]）。パネルのウィンドウを2倍のピクセルで描画してリードバックし続け
/// （案内が暗くしたオーバーレイの画像は使わない）、見えている間の、画像が変わっている区間を縦に並べる。ウェブで1フレームずつ
/// 見せて、アプリの中の動きを再現する。
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Strip {
    /// パネルの役割
    pub role: String,
    /// 書き出す先（`.webp`。`{look}` などを埋める）
    pub out: String,
    /// 1秒あたりのフレーム数（省略すると60）
    pub fps: Option<u32>,
}

impl Strip {
    pub fn fps(&self) -> u32 {
        self.fps.unwrap_or(60)
    }
}

/// 目から見た画像（`still` の1枚と、`record` の動画）。
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Picture {
    /// 書き出す先（`{look}` などを埋める）。`still` は `.png` か `.webp`、`record` は `.webm`
    pub out: String,
    /// 最後のフレームを書き出す画像（WebP。動画の前に見せる画像）。`record` のみ
    pub poster: Option<String>,
    /// 1秒あたりのフレーム数（省略すると30）。`record` のみ
    pub fps: Option<u32>,
    /// ピクセルの幅と高さ
    pub size: [u32; 2],
    /// 目（原点）から見る範囲。`[views]` の名前か、その場で書いた見え方
    pub view: Option<ViewRef>,
    /// 正面から写す範囲。役割ごとに `[左, 上, 幅, 高さ, 貼る左, 貼る上]`（px。末尾に `[貼る幅, 貼る高さ]` を足すと縮小）
    #[serde(default)]
    pub flat: BTreeMap<String, FlatCrop>,
    /// 写すパネルの役割
    #[serde(default)]
    pub panels: Vec<String>,
    /// 役割ごとに、描画した画像の代わりに写す画像（シナリオのディレクトリーから）。角を丸め、影を付ける
    #[serde(default)]
    pub replace: BTreeMap<String, PathBuf>,
    /// テーマごとの背景色（`#rrggbb`）
    pub background: BTreeMap<String, String>,
}

impl Picture {
    pub fn fps(&self) -> u32 {
        self.fps.unwrap_or(30)
    }
}

/// `flat` で1枚のパネルを切り抜いて貼る範囲。6要素なら等倍、8要素なら末尾の2つへ縮小して貼る。
#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(untagged)]
pub enum FlatCrop {
    Exact([u32; 6]),
    Scaled([u32; 8]),
}

impl FlatCrop {
    /// `(左, 上, 幅, 高さ, 貼る左, 貼る上, 貼る幅, 貼る高さ)` を返す。
    pub fn parts(self) -> (u32, u32, u32, u32, u32, u32, u32, u32) {
        match self {
            Self::Exact([l, t, w, h, dx, dy]) => (l, t, w, h, dx, dy, w, h),
            Self::Scaled([l, t, w, h, dx, dy, dw, dh]) => (l, t, w, h, dx, dy, dw, dh),
        }
    }
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(untagged, deny_unknown_fields)]
pub enum ViewRef {
    Named(String),
    Inline(View),
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct View {
    /// 画面の中央に来る点（m。目から見た位置）
    pub center: [f32; 3],
    /// その点の奥行きで、画面の幅に写る長さ（m）
    pub width: f32,
}

/// 撮る1回: 撮影の番号と、見た目の番号（`None` なら、すべての見た目を1回で撮る）。
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    /// `<台本の名前>/<撮影の名前>`（見た目ごとなら、後ろに ` (dark-en)`）
    pub name: String,
    pub shot: usize,
    pub look: Option<usize>,
}

impl Script {
    /// 書き出す先の絶対パス
    pub fn out(&self, path: &str) -> PathBuf {
        self.dir.join(&self.out_dir).join(path)
    }

    pub fn view(&self, view: &ViewRef) -> View {
        match view {
            ViewRef::Inline(view) => *view,
            ViewRef::Named(name) => self.views[name],
        }
    }

    pub fn roles(&self) -> Roles {
        Roles::new(&self.roles)
    }

    /// 撮る回の並び。`<台本の名前>/<撮影の名前>` が `filter` で始まる撮影だけ。
    pub fn runs(&self, stem: &str, filter: &str) -> Vec<Run> {
        let mut runs = Vec::new();
        for (shot, s) in self.shots.iter().enumerate() {
            let id = format!("{stem}/{}", s.name);
            if !id.starts_with(filter) {
                continue;
            }
            if s.each_look() {
                for (look, l) in s.looks(self).iter().enumerate() {
                    runs.push(Run {
                        name: format!("{id} ({})", l.name()),
                        shot,
                        look: Some(look),
                    });
                }
            } else {
                runs.push(Run {
                    name: id,
                    shot,
                    look: None,
                });
            }
        }
        runs
    }

    /// 手順のまとまり（`run`）を、撮影の手順に展開する。
    fn expand(&mut self) -> Vec<String> {
        let mut errors = Vec::new();
        for shot in &mut self.shots {
            let steps = std::mem::take(&mut shot.steps);
            let mut stack = Vec::new();
            shot.steps = inline(&steps, &self.sequences, &mut stack, &mut errors, &shot.name);
        }
        errors
    }

    /// 起動する前に分かる誤りを、すべて集める。
    fn check(&self) -> Vec<String> {
        let mut errors = Vec::new();
        let roles = self.roles();
        let mut outs: BTreeMap<String, String> = BTreeMap::new();
        if let Some(clock) = &self.clock {
            errors.extend(self::clock(clock).err());
        }
        let mut names = BTreeSet::new();
        for shot in &self.shots {
            let mut e = |m: String| errors.push(format!("{}: {m}", shot.name));
            if !names.insert(&shot.name) {
                e("two shots have this name".into());
            }
            let looks = shot.looks(self);
            if looks.is_empty() {
                e("no looks".into());
            }
            for look in looks {
                if !THEMES.contains(&look.theme.as_str()) {
                    e(format!("unknown theme {}", look.theme));
                }
            }
            let role = |name: &str, e: &mut dyn FnMut(String)| {
                if !roles.contains(name) {
                    e(format!("no role {name} (add it with [[role]])"));
                }
            };
            let mut written = |pattern: &str, e: &mut dyn FnMut(String)| {
                for look in looks {
                    let path = look.fill(pattern);
                    if let Some(other) = outs.insert(path.clone(), shot.name.clone()) {
                        e(format!("{path} is also written by {other}"));
                    }
                }
            };
            if let Some(art) = shot.media.as_ref().and_then(|m| m.art.as_deref())
                && !self.dir.join(art).is_file()
            {
                e(format!("no image for media.art: {art}"));
            }
            let mut known_plugins = BTreeSet::new();
            for plugin in &shot.plugins {
                let dir = self.dir.join(&plugin.path);
                let manifest = dir.join("plugin.toml");
                if !dir.is_dir() {
                    e(format!("no plugin folder: {}", plugin.path.display()));
                } else if !manifest.is_file() {
                    e(format!("no plugin.toml in {}", plugin.path.display()));
                } else {
                    match std::fs::read_to_string(&manifest)
                        .map_err(|err| err.to_string())
                        .and_then(|t| check_plugin_manifest(&t))
                    {
                        Ok(id) => {
                            known_plugins.insert(id);
                        }
                        Err(reason) => e(format!(
                            "invalid plugin.toml in {}: {reason}",
                            plugin.path.display()
                        )),
                    }
                }
            }
            let has_media = shot.media.is_some();
            let mut recording = false;
            for step in &shot.steps {
                match step {
                    Step::Press(name) if !is_bar_button(name, has_media) => {
                        e(format!("no button {name} on the bar"));
                    }
                    Step::OpenPlugin(id) if !known_plugins.contains(id) => {
                        e(format!("no plugin {id} (add it to plugins)"));
                    }
                    Step::Point(target) | Step::Click(target) => role(target.role(), &mut e),
                    Step::Type { on, at, ms } => {
                        role(on, &mut e);
                        if at.is_empty()
                            || *ms == 0
                            || !at.iter().flatten().all(|v| (0.0..=1.0).contains(v))
                        {
                            e("type needs key positions in [0, 1] and a positive duration".into());
                        }
                    }
                    Step::Until(name)
                    | Step::Hide(name)
                    | Step::Show(name)
                    | Step::Resizable(name) => role(name, &mut e),
                    Step::Tap(button)
                    | Step::Hold(Hold::Down(button) | Hold::Set { button, .. })
                        if !BUTTONS.contains(&button.as_str()) =>
                    {
                        e(format!("no button {button}"));
                    }
                    Step::Set(s) => {
                        if let Some(clock) = &s.clock {
                            errors_of(self::clock(clock), &mut e);
                        }
                        if let Some(theme) = &s.theme
                            && !THEMES.contains(&theme.as_str())
                        {
                            e(format!("unknown theme {theme}"));
                        }
                    }
                    Step::Scene(scene) => {
                        scene.hover.iter().for_each(|r| role(r, &mut e));
                        scene.images.iter().for_each(|r| role(r, &mut e));
                        written(&scene.out, &mut e);
                    }
                    Step::Panel(panel) => {
                        role(&panel.role, &mut e);
                        written(&panel.out, &mut e);
                    }
                    Step::Still(picture) | Step::Record(picture) => {
                        let still = matches!(step, Step::Still(_));
                        if still && (picture.poster.is_some() || picture.fps.is_some()) {
                            e(format!("{}: poster and fps are for record", picture.out));
                        }
                        if !still && recording {
                            e("record while recording".into());
                        }
                        recording |= !still;
                        self.check_picture(picture, looks, &roles, &mut e);
                        written(&picture.out, &mut e);
                        picture.poster.iter().for_each(|p| written(p, &mut e));
                    }
                    Step::Strip(strip) => {
                        if recording {
                            e("strip while recording".into());
                        }
                        recording = true;
                        role(&strip.role, &mut e);
                        written(&strip.out, &mut e);
                    }
                    Step::Stop if !recording => e("stop without record".into()),
                    Step::Stop => recording = false,
                    _ => {}
                }
            }
            if recording {
                e("record without stop".into());
            }
        }
        errors
    }

    fn check_picture(
        &self,
        picture: &Picture,
        looks: &[Look],
        roles: &Roles,
        e: &mut dyn FnMut(String),
    ) {
        if picture.flat.is_empty() {
            if picture.view.is_none() {
                e("a picture needs view and panels or flat".into());
            }
        } else if picture.view.is_some()
            || !picture.panels.is_empty()
            || !picture.replace.is_empty()
        {
            e("flat cannot be combined with view, panels or replace".into());
        }
        for (name, crop) in &picture.flat {
            let (_, _, w, h, x, y, dw, dh) = crop.parts();
            if w == 0
                || h == 0
                || dw == 0
                || dh == 0
                || dw > picture.size[0].saturating_sub(x)
                || dh > picture.size[1].saturating_sub(y)
            {
                e(format!("invalid flat bounds for {name}"));
            }
        }
        if let Some(ViewRef::Named(name)) = &picture.view
            && !self.views.contains_key(name)
        {
            e(format!("no view {name} (add it to [views])"));
        }
        if picture.size.contains(&0) || picture.size.iter().any(|s| s % 2 == 1) {
            e(format!("{}: the size must be even and not 0", picture.out));
        }
        for name in picture
            .panels
            .iter()
            .chain(picture.replace.keys())
            .chain(picture.flat.keys())
        {
            if !roles.contains(name) {
                e(format!("no role {name} (add it with [[role]])"));
            }
        }
        for (name, path) in &picture.replace {
            if !self.dir.join(path).is_file() {
                e(format!("no image for {name}: {}", path.display()));
            }
        }
        for theme in looks.iter().map(|l| &l.theme) {
            match picture.background.get(theme) {
                Some(hex) => errors_of(crate::image::color(hex), e),
                None => e(format!("{}: no background for {theme}", picture.out)),
            }
        }
    }
}

fn errors_of<T>(result: Result<T, String>, e: &mut dyn FnMut(String)) {
    if let Err(error) = result {
        e(error);
    }
}

fn inline(
    steps: &[Step],
    sequences: &BTreeMap<String, Vec<Step>>,
    stack: &mut Vec<String>,
    errors: &mut Vec<String>,
    shot: &str,
) -> Vec<Step> {
    let mut out = Vec::new();
    for step in steps {
        let Step::Run(name) = step else {
            out.push(step.clone());
            continue;
        };
        if stack.contains(name) {
            errors.push(format!("{shot}: the sequence {name} runs itself"));
        } else if let Some(inner) = sequences.get(name) {
            stack.push(name.clone());
            out.extend(inline(inner, sequences, stack, errors, shot));
            stack.pop();
        } else {
            errors.push(format!(
                "{shot}: no sequence {name} (add it to [sequences])"
            ));
        }
    }
    out
}

/// `HH:MM` か `HH:MM:SS` を `(時, 分, 秒)` にする。
pub fn clock(text: &str) -> Result<(u32, u32, u32), String> {
    let bad = || format!("not a time (HH:MM or HH:MM:SS): {text}");
    let parts = text
        .split(':')
        .map(|p| p.parse::<u32>().map_err(|_| bad()))
        .collect::<Result<Vec<_>, _>>()?;
    let (h, m, s) = match parts[..] {
        [h, m] => (h, m, 0),
        [h, m, s] => (h, m, s),
        _ => return Err(bad()),
    };
    if h < 24 && m < 60 && s < 60 {
        Ok((h, m, s))
    } else {
        Err(bad())
    }
}

/// シナリオを読み込み、展開して検査する。`dir` はシナリオのディレクトリー（書き出し先と画像のパスの基準）。
pub fn parse(text: &str, dir: &Path) -> Result<Script, String> {
    let mut script: Script = toml::from_str(text).map_err(|e| e.to_string())?;
    script.dir = dir.to_path_buf();
    let mut errors = script.expand();
    errors.extend(script.check());
    if errors.is_empty() {
        Ok(script)
    } else {
        Err(errors.join("\n"))
    }
}

pub fn load(path: &Path) -> Result<Script, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse(&text, path.parent().unwrap_or(Path::new(".")))
        .map_err(|e| format!("{}:\n{e}", path.display()))
}

/// ディレクトリー内のシナリオ（`*.toml`）を、名前順に読む。
pub fn scripts(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|e| e == "toml"))
        .collect();
    paths.sort();
    Ok(paths)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PluginManifest {
    id: String,
    #[allow(dead_code)]
    name: String,
    #[allow(dead_code)]
    version: String,
    api: u32,
    #[serde(default)]
    permissions: Vec<String>,
}

/// `plugin.toml` の書式を、`plugins::Manifest::parse` と同じ規則で確認する（`studio` のライブラリーは `plugins` に依存しないため）。
fn check_plugin_manifest(text: &str) -> Result<String, String> {
    const API: u32 = 1;
    const RESERVED: &str = "net.chanfoo.nyaw";
    // 予約した名前空間のうち、例とテスト用のプラグインが使うもの（`plugins::manifest::SAMPLES` と同じ）。
    const SAMPLES: &[&str] = &["net.chanfoo.nyaw.example.", "net.chanfoo.nyaw.test."];
    const PERMISSIONS: &[&str] = &["media"];
    const MAX_ID: usize = 128;
    const MAX_NAME: usize = 256;

    let m: PluginManifest = toml::from_str(text).map_err(|e| e.message().to_string())?;
    let valid_part = |s: &str| {
        !s.is_empty()
            && !s.starts_with('-')
            && !s.ends_with('-')
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    if m.id.len() > MAX_ID || m.id.split('.').count() < 3 || !m.id.split('.').all(valid_part) {
        return Err(format!("invalid plugin id: {:?}", m.id));
    }
    let sample = SAMPLES.iter().any(|prefix| m.id.starts_with(prefix));
    if !sample && (m.id == RESERVED || m.id.starts_with(&format!("{RESERVED}."))) {
        return Err(format!("plugin id {:?} is reserved", m.id));
    }
    if m.name.is_empty() || m.name.len() > MAX_NAME {
        return Err(format!("plugin name must be 1 to {MAX_NAME} bytes"));
    }
    if m.api != API {
        return Err(format!("plugin api {} is not supported", m.api));
    }
    if let Some(p) = (m.permissions.iter()).find(|p| !PERMISSIONS.contains(&p.as_str())) {
        return Err(format!("unknown permission: {p:?}"));
    }
    Ok(m.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = r##"
out_dir = "out"
looks = [{ theme = "dark", lang = "en" }, { theme = "light", lang = "ja" }]
clock = "10:09"
"##;

    fn script(body: &str) -> Result<Script, String> {
        parse(&format!("{HEAD}{body}"), Path::new("shots"))
    }

    fn errors(body: &str) -> String {
        script(body).expect_err("the script has errors")
    }

    #[test]
    fn looks_fill_the_patterns() {
        let look = Look {
            theme: "dark".into(),
            lang: "ja".into(),
        };
        assert_eq!(look.name(), "dark-ja");
        assert_eq!(
            look.fill("a/{look}/{theme}-{lang}.png"),
            "a/dark-ja/dark-ja.png"
        );
    }

    #[test]
    fn clocks_are_times_of_day() {
        assert_eq!(clock("10:09"), Ok((10, 9, 0)));
        assert_eq!(clock("23:59:59"), Ok((23, 59, 59)));
        for bad in ["24:00", "10:60", "1:2:60", "10", "1:2:3:4", "aa:bb", ""] {
            assert!(clock(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn every_step_parses() {
        let s = script(
            r##"
[views.desk]
center = [0.0, -0.1, -1.3]
width = 1.6

[[role]]
name = "keyboard"
pixels = [[1200, 400]]

[[shot]]
name = "all"
looks = [{ theme = "dark", lang = "en" }]
config = { setup = { done = true } }
steps = [
  "setup", "dashboard", { tutorial = 3 }, { press = "monitor" },
  { point = "screen" }, { click = { on = "dashboard", at = [0.1, 0.5] } }, "release",
  { tap = "x" }, { hold = "grab" }, { hold = { button = "grab", down = false } }, { stick = [0.0, 1.0] },
  { wait = 10 }, { until = "keyboard" },
  { set = { theme = "light", lang = "ja", wrist_design = "net.chanfoo.nyaw.extras.watch/zoom", color = "pink", clock = "06:26:13" } },
  { text = { "a.b" = "c" } }, "panels",
  { scene = { out = "scene/{look}", hover = "screen", images = ["dashboard"] } },
  { panel = { role = "wrist", out = "w/{look}.png", size = 64 } },
  { still = { out = "s/{look}.webp", size = [8, 8], view = "desk", panels = ["screen"], background = { dark = "#000000" } } },
  { record = { out = "r/{theme}.webm", poster = "r/{theme}.webp", fps = 60, size = [8, 8], view = { center = [0.0, 0.0, -1.0], width = 1.0 }, panels = ["screen"], background = { dark = "#000000" } } },
  "stop",
]
"##,
        )
        .unwrap();
        let steps = &s.shots[0].steps;
        assert_eq!(steps.len(), 21);
        assert_eq!(
            steps[5],
            Step::Click(Target::At {
                on: "dashboard".into(),
                at: [0.1, 0.5]
            })
        );
        let Step::Point(target) = &steps[4] else {
            panic!()
        };
        assert_eq!((target.role(), target.at()), ("screen", [0.5, 0.5]));
        let (Step::Hold(down), Step::Hold(up)) = (&steps[8], &steps[9]) else {
            panic!()
        };
        assert_eq!((down.button(), down.down()), ("grab", true));
        assert_eq!((up.button(), up.down()), ("grab", false));
        let Step::Still(still) = &steps[18] else {
            panic!()
        };
        assert_eq!(s.view(still.view.as_ref().unwrap()).width, 1.6);
        assert_eq!(still.fps(), 30);
        let Step::Record(film) = &steps[19] else {
            panic!()
        };
        assert_eq!(s.view(film.view.as_ref().unwrap()).center, [0.0, 0.0, -1.0]);
        assert_eq!(film.fps(), 60);
        assert_eq!(s.out("a.png"), Path::new("shots").join("out").join("a.png"));
        assert!(s.roles().contains("keyboard"));
        assert!(s.shots[0].each_look());
    }

    #[test]
    fn sequences_are_inlined() {
        let s = script(
            r##"
[sequences]
open = ["dashboard", { run = "wait" }]
wait = [{ wait = 5 }]

[[shot]]
name = "a"
steps = [{ run = "open" }, { press = "monitor" }, { run = "wait" }]
"##,
        )
        .unwrap();
        assert_eq!(
            s.shots[0].steps,
            [
                Step::Dashboard,
                Step::Wait(5),
                Step::Press("monitor".into()),
                Step::Wait(5)
            ]
        );
    }

    #[test]
    fn missing_and_recursive_sequences_are_errors() {
        let e = errors(
            r##"
[sequences]
a = [{ run = "b" }]
b = [{ run = "a" }]

[[shot]]
name = "s"
steps = [{ run = "a" }, { run = "nope" }]
"##,
        );
        assert!(e.contains("s: the sequence a runs itself"), "{e}");
        assert!(e.contains("s: no sequence nope"), "{e}");
    }

    #[test]
    fn runs_follow_the_filter_and_each_look() {
        let s = script(
            r##"
[[shot]]
name = "hero"
steps = []

[[shot]]
name = "wrist"
each_look = true
steps = []

[[shot]]
name = "film"
looks = [{ theme = "light", lang = "en" }]
steps = [{ record = { out = "f.webm", size = [2, 2], view = { center = [0.0, 0.0, -1.0], width = 1.0 }, panels = [], background = { light = "#ffffff" } } }, "stop"]
"##,
        )
        .unwrap();
        let names = |filter| {
            s.runs("features", filter)
                .into_iter()
                .map(|r| r.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(""),
            [
                "features/hero",
                "features/wrist (dark-en)",
                "features/wrist (light-ja)",
                "features/film (light-en)"
            ]
        );
        assert_eq!(names("features/w").len(), 2);
        assert!(names("other").is_empty());
        let film = &s.runs("features", "features/film")[0];
        assert_eq!((film.shot, film.look), (2, Some(0)));
        assert_eq!(s.runs("features", "features/hero")[0].look, None);
    }

    #[test]
    fn typing_needs_keys_in_the_panel_and_time_to_press_them() {
        let e = errors(
            r#"
[[shot]]
name = "typing"
steps = [
  { type = { on = "screen", at = [], ms = 100 } },
  { type = { on = "screen", at = [[1.1, 0.5]], ms = 100 } },
  { type = { on = "screen", at = [[0.1, 0.5]], ms = 0 } },
]
"#,
        );
        assert_eq!(e.matches("type needs key positions").count(), 3);
    }

    #[test]
    fn unknown_names_are_errors() {
        let e = errors(
            r##"
[[shot]]
name = "a"
steps = [
  { press = "nope" }, { point = "ghost" }, { click = { on = "ghost2", at = [0.0, 0.0] } }, { until = "ghost3" },
  { tap = "y" }, { hold = { button = "z", down = true } },
  { set = { theme = "blue", clock = "25:00" } },
  { panel = { role = "ghost4", out = "p.png" } },
  { scene = { out = "s/{look}", hover = "ghost5", images = ["ghost6"] } },
]

[[shot]]
name = "a"
looks = [{ theme = "sepia", lang = "en" }]
steps = []

[[shot]]
name = "b"
looks = []
steps = []
"##,
        );
        for wanted in [
            "a: no button nope on the bar",
            "a: no role ghost (add",
            "no role ghost2",
            "no role ghost3",
            "a: no button y",
            "a: no button z",
            "a: unknown theme blue",
            "not a time (HH:MM or HH:MM:SS): 25:00",
            "no role ghost4",
            "no role ghost5",
            "no role ghost6",
            "a: two shots have this name",
            "a: unknown theme sepia",
            "b: no looks",
        ] {
            assert!(e.contains(wanted), "{wanted} in\n{e}");
        }
        // 見た目ごとに名前を変えない書き出しは、見た目どうしで重なる
        assert!(e.contains("a: p.png is also written by a"), "{e}");
    }

    #[test]
    fn pictures_are_checked() {
        let e = errors(
            r##"
[[shot]]
name = "a"
steps = [
  { still = { out = "s/{look}.png", poster = "p.webp", size = [3, 0], view = "nope", panels = ["ghost"], replace = { screen = "missing.webp" }, background = { dark = "#000" } } },
  "stop",
  { record = { out = "r/{look}.webm", size = [4, 4], view = { center = [0.0, 0.0, -1.0], width = 1.0 }, panels = [], background = {} } },
  { record = { out = "q/{look}.webm", size = [4, 4], view = { center = [0.0, 0.0, -1.0], width = 1.0 }, panels = [], background = {} } },
]
"##,
        );
        for wanted in [
            "s/{look}.png: poster and fps are for record",
            "no view nope",
            "s/{look}.png: the size must be even and not 0",
            "no role ghost",
            "no image for screen: missing.webp",
            "not a color (#rrggbb): #000",
            "s/{look}.png: no background for light",
            "a: stop without record",
            "a: record while recording",
            "a: record without stop",
            "r/{look}.webm: no background for dark",
        ] {
            assert!(e.contains(wanted), "{wanted} in\n{e}");
        }
    }

    #[test]
    fn strips_are_checked() {
        let e = errors(
            r##"
[[shot]]
name = "a"
steps = [
  { hide = "ghost" },
  { show = "phantom" },
  { resizable = "wraith" },
  { strip = { role = "spook", out = "s/{look}.webp" } },
  { strip = { role = "dashboard", out = "t/{look}.webp", fps = 30 } },
  "stop",
]
"##,
        );
        for wanted in [
            "no role ghost",
            "no role phantom",
            "no role wraith",
            "no role spook",
            "a: strip while recording",
        ] {
            assert!(
                e.contains(wanted),
                "{wanted} in
{e}"
            );
        }
        let script = script(
            r#"
[[shot]]
name = "a"
steps = [{ strip = { role = "nav-bar", out = "n/{look}.webp" } }, "stop"]
"#,
        )
        .unwrap();
        assert!(script.shots[0].each_look());
        let Step::Strip(strip) = &script.shots[0].steps[0] else {
            panic!("not a strip");
        };
        assert_eq!(strip.fps(), 60);
    }

    #[test]
    fn parse_and_load_errors_name_the_problem() {
        assert!(parse("out_dir = 1", Path::new(".")).is_err());
        assert!(errors("[[shot]]\nname = \"a\"\nsteps = [\"jump\"]").contains("jump"));
        let e = parse(&format!("{HEAD}clock = \"x\""), Path::new(".")).unwrap_err();
        assert!(e.contains("duplicate"), "{e}");
        let bad_clock = HEAD.replace("10:09", "99:99") + "[[shot]]\nname = \"a\"\nsteps = []";
        assert!(
            parse(&bad_clock, Path::new("."))
                .unwrap_err()
                .contains("99:99")
        );
        assert!(load(Path::new("no/such/file.toml")).is_err());
        assert!(scripts(Path::new("no/such/dir")).is_err());
    }

    #[test]
    fn sample_data_and_bar_buttons_parse() {
        let s = script(
            r##"
[[shot]]
name = "samples"
notifications = [
  { app = "Calendar", title = "Team sync", body = "Starts in 10 minutes", minutes_ago = 5 },
  { app = "Mail", title = "Release notes" },
]
media = { app = "Music", title = "Morning Light", artist = "Quiet Harbor", position_secs = 84, duration_secs = 225, sessions = 2 }
apps = [
  { name = "Browser", exe = "browser.exe" },
  { name = "Notes" },
]
windows = [
  { title = "nyaw Docs", app = "browser.exe" },
  { title = "Scratchpad" },
]
steps = [{ press = "menu" }, { press = "clock" }, { press = "now-playing" }, { press = "launcher" }, { press = "monitor" }]

[[shot]]
name = "media-defaults"
media = { app = "Music", title = "Night Breeze" }
steps = [{ press = "now-playing" }]
"##,
        )
        .unwrap();
        let shot = &s.shots[0];
        assert_eq!(shot.notifications.len(), 2);
        assert_eq!(shot.notifications[0].minutes_ago, 5);
        assert_eq!(shot.notifications[1].body, "");
        let media = shot.media.as_ref().unwrap();
        assert_eq!(media.title, "Morning Light");
        assert!(media.playing);
        assert_eq!(media.sessions, 2);
        assert_eq!(shot.apps.as_ref().unwrap().len(), 2);
        assert_eq!(shot.windows.as_ref().unwrap().len(), 2);
        let defaults = s.shots[1].media.as_ref().unwrap();
        assert!(defaults.playing);
        assert_eq!(defaults.sessions, 1);
        assert!(is_bar_button("menu", false));
        assert!(is_bar_button("clock", false));
        assert!(!is_bar_button("now-playing", false));
        assert!(is_bar_button("now-playing", true));
        assert!(is_bar_button("launcher", false));
        assert!(is_bar_button("monitor", true));
        assert!(!is_bar_button("unknown", true));

        let missing_art = errors(
            r#"
[[shot]]
name = "bad-media"
media = { app = "Music", title = "Song", art = "missing.webp" }
steps = []

[[shot]]
name = "no-media-press"
steps = [{ press = "now-playing" }]
"#,
        );
        assert!(
            missing_art.contains("bad-media: no image for media.art: missing.webp"),
            "{missing_art}"
        );
        assert!(
            missing_art.contains("no-media-press: no button now-playing on the bar"),
            "{missing_art}"
        );
    }

    #[test]
    fn sample_plugins_and_open_plugin_parse_and_check() {
        let dir = std::env::temp_dir().join(format!("studio-plugin-test-{}", std::process::id()));
        let good = dir.join("good");
        let empty = dir.join("empty");
        let invalid = dir.join("invalid");
        std::fs::create_dir_all(&good).unwrap();
        std::fs::create_dir_all(&empty).unwrap();
        std::fs::create_dir_all(&invalid).unwrap();
        std::fs::write(
            good.join("plugin.toml"),
            "id = \"com.example.a\"\nname = \"A\"\nversion = \"1.0.0\"\napi = 1\npermissions = [\"media\"]\n",
        )
        .unwrap();
        std::fs::write(invalid.join("plugin.toml"), "id = \"com.example.a\"\n").unwrap();

        assert!(
            check_plugin_manifest("id = \"bad\"\nname = \"A\"\nversion = \"1\"\napi = 1").is_err()
        );
        assert!(
            check_plugin_manifest(
                "id = \"net.chanfoo.nyaw.x\"\nname = \"A\"\nversion = \"1\"\napi = 1"
            )
            .is_err()
        );
        // 名前は空にできない（どの ID でも）。
        assert!(
            check_plugin_manifest(
                "id = \"net.chanfoo.nyaw.test.bad\"\nname = \"\"\nversion = \"1\"\napi = 1"
            )
            .is_err()
        );
        // 例とテスト用のプラグインの名前空間は使える。
        for id in [
            "net.chanfoo.nyaw.test.ui-text",
            "net.chanfoo.nyaw.example.counter",
        ] {
            let text = format!("id = \"{id}\"\nname = \"A\"\nversion = \"1\"\napi = 1");
            assert!(check_plugin_manifest(&text).is_ok(), "{id}");
        }
        assert!(
            check_plugin_manifest("id = \"com.example.a\"\nname = \"A\"\nversion = \"1\"\napi = 2")
                .is_err()
        );
        assert!(
            check_plugin_manifest(
                "id = \"com.example.a\"\nname = \"A\"\nversion = \"1\"\napi = 1\npermissions = [\"net\"]"
            )
            .is_err()
        );

        let s = parse(
            &format!(
                r#"{HEAD}
[[shot]]
name = "ok"
plugins = [
  {{ path = "good", enabled = true, pinned = true }},
  {{ path = "good", dev = true }},
]
steps = [{{ open_plugin = "com.example.a" }}]
"#
            ),
            &dir,
        )
        .unwrap();
        assert_eq!(s.shots[0].plugins.len(), 2);
        assert!(s.shots[0].plugins[0].enabled);
        assert!(s.shots[0].plugins[0].pinned);
        assert!(!s.shots[0].plugins[0].dev);
        assert!(s.shots[0].plugins[1].dev);
        assert_eq!(s.shots[0].steps, [Step::OpenPlugin("com.example.a".into())]);

        let updated = parse(
            &format!(
                r#"{HEAD}
[[shot]]
name = "update"
update = {{ version = "2026.5.0", notes = "Changes\n- One", ready = true }}
steps = []
"#
            ),
            &dir,
        )
        .unwrap();
        assert_eq!(
            updated.shots[0].update,
            Some(SampleUpdate {
                version: "2026.5.0".into(),
                title: None,
                notes: "Changes\n- One".into(),
                ready: true,
            })
        );

        let err = parse(
            &format!(
                r#"{HEAD}
[[shot]]
name = "bad"
plugins = [
  {{ path = "missing" }},
  {{ path = "empty" }},
  {{ path = "invalid" }},
]
steps = [{{ open_plugin = "com.example.typo" }}]
"#
            ),
            &dir,
        )
        .unwrap_err();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(err.contains("bad: no plugin folder: missing"), "{err}");
        assert!(err.contains("bad: no plugin.toml in empty"), "{err}");
        assert!(err.contains("bad: invalid plugin.toml in invalid"), "{err}");
        assert!(
            err.contains("bad: no plugin com.example.typo (add it to plugins)"),
            "{err}"
        );
    }

    /// 実際のシナリオ（`apps/web/studio`）が読めて、エラーがない。
    #[test]
    fn the_site_scripts_are_valid() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../web/studio");
        let paths = scripts(&dir).unwrap();
        assert!(!paths.is_empty());
        for path in paths {
            let script = load(&path).unwrap_or_else(|e| panic!("{e}"));
            assert!(!script.runs("x", "").is_empty());
        }
    }
}
