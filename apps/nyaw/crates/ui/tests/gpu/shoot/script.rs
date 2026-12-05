//! 撮影の台本（`apps/web/shots/*.toml`）の形。書き方の説明は `apps/web/shots/README.md`。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Script {
    /// 書き出し先（台本のフォルダから）。`out` はどれもここから
    pub out_dir: PathBuf,
    /// 撮る見た目（テーマと言語）
    pub looks: Vec<Look>,
    /// 時計の時刻（`HH:MM` か `HH:MM:SS`）。どの撮影も、始めにこの時刻で止める
    pub clock: Option<String>,
    #[serde(rename = "shot")]
    pub shots: Vec<Shot>,
    /// 台本のフォルダ（読み込んだ後に入れる）
    #[serde(skip)]
    pub dir: PathBuf,
}

#[derive(Deserialize, Clone)]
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shot {
    pub name: String,
    /// アプリの設定ファイルに書く値（`[setup] done = true` など）。空なら初めての起動（セットアップの画面から始まる）
    #[serde(default)]
    pub config: toml::Table,
    /// 見た目ごとにアプリを起動し直して、その見た目で始めから撮る。録画を含む撮影は、いつもそうする
    #[serde(default)]
    pub each_look: bool,
    /// この撮影だけで撮る見た目（省くと台本の `looks`）
    pub looks: Option<Vec<Look>>,
    pub steps: Vec<Step>,
}

impl Shot {
    pub fn looks<'a>(&'a self, script: &'a Script) -> &'a [Look] {
        self.looks.as_deref().unwrap_or(&script.looks)
    }

    pub fn each_look(&self) -> bool {
        self.each_look || self.steps.iter().any(|s| matches!(s, Step::Record(_)))
    }
}

/// 台本の 1 行。何もない操作は文字列（`"setup"`）、値のある操作は 1 つの鍵の表（`{ wait = 500 }`）で書く。
#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Step {
    /// セットアップの画面を「次へ」で最後まで進める（終えると、次に開くダッシュボードがチュートリアルを始める）
    Setup,
    /// X の二回押しで、ダッシュボードを開く（開いていれば閉じる）
    Dashboard,
    /// チュートリアルを「次へ」で n 番目の手順まで進める
    Tutorial(usize),
    /// ダッシュボードのバーのボタンを押す（`clock`、`monitor`）
    Press(String),
    /// 指す（`screen` は、はめた画面の中央）
    Point(String),
    /// 指すのをやめる
    Release,
    /// 待つ（ミリ秒）
    Wait(u64),
    /// 設定と時計を変える
    Set(Settings),
    /// 文言を差し替える（鍵と文言の表）
    Text(BTreeMap<String, String>),
    /// 見えているパネルの並び（姿勢と大きさの `scene.json` と、絵の PNG）を、見た目ごとに書き出す
    Scene(SceneShot),
    /// 1 枚のパネルの絵を、見た目ごとに PNG で書き出す
    Panel(PanelShot),
    /// 録画を始める（`stop` までを動画にする）
    Record(Film),
    /// 録画を終えて、動画に書き出す
    Stop,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub theme: Option<String>,
    pub lang: Option<String>,
    /// wrist の文字盤のデザイン（`dots` など。設定ファイルの `[wrist] design` と同じ名前）
    pub wrist_design: Option<String>,
    /// パーソナルカラー（`design::Accent::PRESETS` の名前）
    pub color: Option<String>,
    /// 時計の時刻（`HH:MM` か `HH:MM:SS`）
    pub clock: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneShot {
    /// 書き出すフォルダ（`{look}` などを埋める）
    pub out: String,
    /// 書き出す前に指すもの（`screen` で、はめた画面のナビゲーションバーを広げる）
    pub hover: Option<String>,
    /// PNG を書き出すパネル（役割の名前）。`scene.json` には、見えているパネルをすべて書く
    pub png: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelShot {
    /// パネルの役割（`wrist` など）
    pub role: String,
    /// 書き出す PNG（`{look}` などを埋める）
    pub out: String,
    /// 一辺の画素数（縦横比は保つ）。省くと描いた大きさのまま
    pub size: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Film {
    /// 書き出す動画（MP4。`{look}` などを埋める）
    pub out: String,
    /// 最後のコマを書き出す画像（WebP。動画の前に見せる絵）
    pub poster: Option<String>,
    #[serde(default = "fps")]
    pub fps: u32,
    /// 画素の幅と高さ
    pub size: [u32; 2],
    /// 目（原点）から見る範囲
    pub view: View,
    /// 映すパネルの役割（`dashboard`、`nav-bar`、`screen` など）。レーザーやカーソルは映さない
    pub panels: Vec<String>,
    /// はめた画面（`screen`）に、描いた絵の代わりに映す画像（台本のフォルダから）。角を丸め、影を付ける
    pub screen: Option<PathBuf>,
    /// テーマごとの地の色（`#rrggbb`）
    pub background: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct View {
    /// 画面の中央に来る点（m。目から見た位置）
    pub center: [f32; 3],
    /// その点の奥行きで、画面の幅に映る長さ（m）
    pub width: f32,
}

fn fps() -> u32 {
    30
}

/// `HH:MM` か `HH:MM:SS` を `(時, 分, 秒)` にする。
pub fn clock(text: &str) -> (u32, u32, u32) {
    let parts: Vec<u32> = text
        .split(':')
        .map(|p| p.parse().unwrap_or_else(|_| panic!("not a time: {text}")))
        .collect();
    match parts[..] {
        [h, m] => (h, m, 0),
        [h, m, s] => (h, m, s),
        _ => panic!("not a time: {text}"),
    }
}

pub fn load(path: &Path) -> Script {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut script: Script =
        toml::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    script.dir = path.parent().unwrap().to_path_buf();
    script
}
