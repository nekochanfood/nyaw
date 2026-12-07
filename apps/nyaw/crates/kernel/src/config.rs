//! カーネル内の設定: 設定ファイル。`os::config_dir()/config.toml`（保存先の名前はアプリの識別情報 `os::AppInfo` による）を読む。
//! ファイルが無ければ既定値。優先順位（コマンドライン > 環境変数 > ここ）は呼び出し側が決める。

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use subsystems::{os, vr};

/// 環境変数 `NYAW_LOG` で指定されたログレベル（`trace` / `debug` / `info` / `warn` / `error`）。解釈は呼び出し側。
pub fn log_level() -> Option<String> {
    std::env::var("NYAW_LOG").ok().filter(|v| !v.is_empty())
}

/// 距離 LOD の品質。0 は無効、数字が小さいほど近い距離で解像度を落とす。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "u8")]
pub enum LodQuality {
    Off = 0,
    Low = 1,
    #[default]
    Mid = 2,
    High = 3,
}

impl Serialize for LodQuality {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_u8(*self as u8)
    }
}

impl TryFrom<u8> for LodQuality {
    type Error = &'static str;
    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::Off),
            1 => Ok(Self::Low),
            2 => Ok(Self::Mid),
            3 => Ok(Self::High),
            _ => Err("lod_quality must be 0 (Off), 1 (Low), 2 (Mid), or 3 (High)"),
        }
    }
}

/// トリガーを押下したまま移動した際の動作。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerMode {
    /// マウスのエミュレート: 押下したまま移動するとドラッグ。
    Mouse,
    /// タッチのエミュレート（既定）: 押下したまま移動するとスワイプ（スクロール。離すと慣性スクロール）、移動せずに離すとタップ（クリック）、
    /// 移動せずに長押しするとマウスの押下（そのまま移動するとドラッグ）。
    #[default]
    Touch,
}

/// UI スケール（[`OverlayTable::ui_scale`]）の範囲。パネルごと拡大するため、視野に収まる倍率まで。
pub const UI_SCALE_MIN: f32 = 0.7;
pub const UI_SCALE_MAX: f32 = 1.5;
/// 倍率の刻み。
pub const SCALE_STEP: f32 = 0.1;
/// カーソルの大きさの倍率（[`OverlayTable::cursor_scale`]）の範囲。刻みは [`SCALE_STEP`]。
pub const CURSOR_SCALE_MIN: f32 = 0.5;
pub const CURSOR_SCALE_MAX: f32 = 2.0;

/// 倍率を範囲 `min..=max` に収め、[`SCALE_STEP`] の刻みに丸める（非数値は等倍）。
pub fn clamp_scale(scale: f32, min: f32, max: f32) -> f32 {
    snap(scale, min, max, SCALE_STEP, 1.0)
}

/// 値を範囲 `min..=max` に収め、`step` の刻みに丸める（数でない値は `fallback`。-0 は 0 にする）。
/// 刻みの数を `step` で掛けず `1 / step` で割るので、1.3 が 1.3000001 になるような誤差が出ない。
pub fn snap(value: f32, min: f32, max: f32, step: f32, fallback: f32) -> f32 {
    let value = if value.is_finite() { value } else { fallback };
    ((value.clamp(min, max) / step).round() / (1.0 / step)).clamp(min, max) + 0.0
}

/// 利き手（`right` / `left`）。主に操作する手。左右で動作が変わる機能が、それぞれこの値を参照して決定する。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DominantHand {
    #[default]
    Right,
    Left,
}

impl DominantHand {
    pub fn hand(self) -> vr::Hand {
        match self {
            Self::Right => vr::Hand::Right,
            Self::Left => vr::Hand::Left,
        }
    }

    /// 利き手でない方の手。
    pub fn off_hand(self) -> vr::Hand {
        match self {
            Self::Right => vr::Hand::Left,
            Self::Left => vr::Hand::Right,
        }
    }
}

/// `config.toml` の内容。トップレベルにはテーブルだけを置き、値はすべていずれかのテーブルに入れる。テーブルの名前は、
/// その値を受け取って動作を変えるクレートの名前にする。ここに定義するのは、カーネルとその下位のクレートが読む設定だけで、
/// アプリの設定はアプリのクレートが定義する。
/// テーブルごとに構造体を 1 つ定義し、このフィールドにする。値をトップレベルに直接置くと、どのクレートの設定かをキーから
/// 判別できなくなるためである。この決まりはテスト（`every_top_level_key_is_a_crate_table`）で検査する。
/// フィールドは `AGENT.md` のクレート一覧と同じ層の順に並べる。すべてのキーは省略可能で、未知のキーは無視する。
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub logger: LoggerTable,
    pub vr: VrTable,
    pub input: InputTable,
    pub desktop: DesktopTable,
    pub overlay: OverlayTable,
    pub kernel: KernelTable,
    /// カーネルが解釈しないテーブル。アプリが自身の設定を読み取る（[`crate::Kernel::app_config`]）。
    #[serde(flatten)]
    pub app: toml::Table,
}

/// `[logger]`: ログの出力。
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LoggerTable {
    /// ログレベル（`trace` / `debug` / `info` / `warn` / `error`）。環境変数 `NYAW_LOG` があればそちらを優先する。解釈は呼び出し側。
    pub level: Option<String>,
}

/// `[vr]`: VR ランタイムとエミュレーター。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VrTable {
    /// novr のエミュレーターの合成に GPU を使うか。省略で `true`。`false` にすると CPU で合成する（互換性のための切り替え）。
    pub emulator_gpu: bool,
}

impl Default for VrTable {
    fn default() -> Self {
        Self { emulator_gpu: true }
    }
}

/// `[input]`: コントローラと手の入力。
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InputTable {
    /// コントローラを持たない手（スケルタル入力）の判定しきい値とレーザーの揺れ抑制（`[input.hand]`）。書いたキーだけが変わり、
    /// ほかは既定値になる。画面での調整はここへテーブルごと書き戻される。
    pub hand: subsystems::input::HandTuning,
}

/// `[desktop]`: ミラーリング（デスクトップの画面・ウィンドウの配信）。
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopTable {
    /// 取得の上限 FPS（1〜240）。省略で `desktop::DEFAULT_FRAME_RATE`。画面での切り替えはここへ書き戻される。
    pub frame_rate: Option<u32>,
}

/// `[overlay]`: パネルの大きさ、レーザーとカーソル、空間の暗転。
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverlayTable {
    /// UI スケール: パネルの大きさの倍率（[`UI_SCALE_MIN`]〜[`UI_SCALE_MAX`]）。省略で等倍。画面での切り替えはここへ書き戻される。
    pub ui_scale: Option<f32>,
    /// レーザーの手ブレ抑え（0 = 抑えない 〜 1 未満。大きいほど強く、遅れる）。省略で既定値。
    pub pointer_smoothing: Option<f32>,
    /// 手ブレ抑えを緩める角度（度）。抑えたレーザーが手の向きからこれだけ遅れると抑えが半分になる。省略で既定値。
    pub pointer_release_deg: Option<f32>,
    /// レーザーの見える長さ（m）。手元からこの長さで消える（カーソルが近ければその手前で消える）。省略で既定値。
    pub laser_length: Option<f32>,
    /// カーソルの大きさの倍率（[`CURSOR_SCALE_MIN`]〜[`CURSOR_SCALE_MAX`]）。省略で等倍。画面での切り替えはここへ書き戻される。
    pub cursor_scale: Option<f32>,
    /// ダッシュボードが出ている間、ゲームへの入力を止めるか。省略で `true`。画面での切り替えはここへ書き戻される。
    pub block_input: Option<bool>,
    /// 空間全体の暗転幕の濃さ（黒の不透明度）。ダッシュボードの表示中に背景を暗くする度合いで、0 で暗くせず、1 で真っ黒になる。
    /// 刻みは [`SCALE_STEP`]。省略で `overlay::VEIL`。画面での切り替えはここへ書き戻される。
    pub veil_opacity: Option<f32>,
}

/// `[kernel]`: カーネル自身が解釈する設定。
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KernelTable {
    /// 利き手（`right` / `left`）。省略で `right`。画面での切り替えはここへ書き戻される。
    pub dominant_hand: DominantHand,
    /// レーザーのエミュレート方式（`mouse` / `touch`）。省略でタッチ。設定画面には無く、書き戻されない。
    pub pointer_mode: Option<PointerMode>,
    /// 距離 LOD の品質（0 = Off、1 = Low、2 = Mid、3 = High）。省略で 2。画面での切り替えはここへ書き戻される。
    pub lod_quality: LodQuality,
}

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Parse(toml::de::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => e.fmt(f),
            Error::Parse(e) => e.fmt(f),
        }
    }
}

/// 設定ファイルのパス。ディレクトリが決定できなければ `None`。
pub fn path() -> Option<PathBuf> {
    os::config_dir().map(|d| d.join("config.toml"))
}

pub fn parse(text: &str) -> Result<Config, Error> {
    toml::from_str(text).map_err(Error::Parse)
}

/// 設定ファイルを読み込む。ディレクトリが決定できない場合やファイルが存在しない場合は既定値を返す。
pub fn load() -> Result<Config, Error> {
    let Some(path) = path() else {
        return Ok(Config::default());
    };
    match fs::read_to_string(path) {
        Ok(text) => parse(&text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Config::default()),
        Err(e) => Err(Error::Io(e)),
    }
}

/// 設定の値（列挙型は文字列）を、設定ファイルに書き込む TOML 値に変換する。
pub fn value(v: impl serde::Serialize) -> toml::Value {
    toml::Value::try_from(v).expect("settings serialize to TOML values")
}

/// `path` の設定ファイルのテーブル `table` の 1 つのキー `key` のみを書き換える（他のキーは保持する。ファイルやテーブルが
/// 存在しなければ作成する）。既存のファイルが読み込めない・TOML として不正な場合は、上書きせずにエラーを返す。
pub fn save_at(
    path: &Path,
    table: &str,
    key: &str,
    value: impl Into<toml::Value>,
) -> Result<(), Error> {
    let value = value.into();
    let mut doc = match fs::read_to_string(path) {
        Ok(text) => text.parse::<toml::Table>().map_err(Error::Parse)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => toml::Table::new(),
        Err(e) => return Err(Error::Io(e)),
    };
    // テーブルの位置にテーブル以外の値があれば、起動時の読み込みが失敗して既定値で動いているので、テーブルで置き換える。
    let mut section = match doc.remove(table) {
        Some(toml::Value::Table(t)) => t,
        _ => toml::Table::new(),
    };
    section.insert(key.into(), value);
    doc.insert(table.into(), section.into());
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(Error::Io)?;
    }
    // ponytail: 書き換えでコメントは消える。残したければ toml_edit。
    write_atomic(path, |file| file.write_all(doc.to_string().as_bytes())).map_err(Error::Io)
}

type Edit = (&'static str, &'static str, toml::Value);

fn persist_edit(path: &Path, (table, key, value): Edit) {
    if let Err(e) = save_at(path, table, key, value) {
        logger::warn!(
            "failed to save to config file",
            table = table,
            key = key,
            path = path.display(),
            error = e
        );
    }
}

/// 設定は受け付けた順に保存し、破棄時に完了を待つ。
pub struct Writer(Queue);

enum Queue {
    Worker(
        Option<std::sync::mpsc::Sender<Edit>>,
        Option<std::thread::JoinHandle<()>>,
    ),
    OnExit(PathBuf, std::sync::Mutex<Vec<Edit>>),
}

impl Writer {
    pub fn start(path: PathBuf) -> io::Result<Self> {
        let (sender, receiver) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("config-writer".into())
            .spawn(move || {
                for edit in receiver {
                    persist_edit(&path, edit);
                }
            })?;
        Ok(Self(Queue::Worker(Some(sender), Some(thread))))
    }

    pub(crate) fn on_exit(path: PathBuf) -> Self {
        Self(Queue::OnExit(path, Default::default()))
    }

    pub fn save(&self, table: &'static str, key: &'static str, value: toml::Value) {
        let edit = (table, key, value);
        match &self.0 {
            Queue::Worker(sender, _) => {
                if sender.as_ref().is_none_or(|s| s.send(edit).is_err()) {
                    logger::warn!("failed to queue config save", table = table, key = key);
                }
            }
            Queue::OnExit(_, edits) => edits.lock().unwrap().push(edit),
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        match &mut self.0 {
            Queue::Worker(sender, thread) => {
                drop(sender.take());
                if let Some(thread) = thread.take()
                    && thread.join().is_err()
                {
                    logger::warn!("config writer stopped unexpectedly");
                }
            }
            Queue::OnExit(path, edits) => {
                for edit in edits.get_mut().unwrap().drain(..) {
                    persist_edit(path, edit);
                }
            }
        }
    }
}

/// 最後の構成要素のリンクをたどる。未作成のリンク先も最後のパスとして返す。
fn resolve_target(path: &Path) -> io::Result<PathBuf> {
    let mut target = path.to_path_buf();
    for depth in 0..=40 {
        match fs::symlink_metadata(&target) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                if depth == 40 {
                    break;
                }
                let next = fs::read_link(&target)?;
                target = if next.is_absolute() {
                    next
                } else {
                    target.parent().unwrap_or(Path::new(".")).join(next)
                };
            }
            Ok(_) => return Ok(target),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(target),
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("too many config symlinks"))
}

mod access;

/// 元の設定を残したまま同じファイルシステムに書き、書き込みが完了してから置き換える。
fn write_atomic(
    path: &Path,
    write: impl FnOnce(&mut fs::File) -> io::Result<()>,
) -> io::Result<()> {
    // シンボリックリンクを使った設定も、従来どおりリンク先を更新する。
    let target = resolve_target(path)?;
    let dir = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    // 既存ファイルの書き込み権限がない場合は、直接の上書きと同様に失敗させる。
    let original = match fs::OpenOptions::new().write(true).open(&target) {
        Ok(file) => Some(file),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    if let Some(file) = &original {
        // ハードリンクの他の名前は置換されず旧内容を指し続けるため、黙って成功させない。
        if access::has_multiple_links(file)? {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "config file is hard-linked; atomic replacement would update only this path",
            ));
        }
        // ACL のマスクはモードと連動する。先に元のモードを適用してから最終的なアクセス制御を比べる。
        temp.as_file()
            .set_permissions(file.metadata()?.permissions())?;
        access::check(file, temp.as_file())?;
    }
    // Windows では開いたままのファイルは置換できない。
    drop(original);
    write(temp.as_file_mut())?;
    temp.as_file().sync_all()?;
    temp.as_file().sync_all()?;
    temp.persist(target).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// トップレベルはすべてテーブルで、名前はワークスペースのクレートの名前（[`Config`] の決まり）。JSON に変換して調べるのは、
    /// TOML への変換では `None` のフィールドが落ちて、トップレベルに直接置いた `Option` の値を見逃すため。
    #[test]
    fn every_top_level_key_is_a_crate_table() {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let serde_json::Value::Object(top) = serde_json::to_value(Config::default()).unwrap()
        else {
            panic!("Config はテーブル");
        };
        assert!(!top.is_empty());
        for (name, value) in top {
            assert!(
                value.is_object(),
                "{name}: 値はトップレベルに置かず、クレートのテーブルの構造体に入れる"
            );
            let is_crate = ["", "subsystems", "kernel", "screens", "foundation"]
                .iter()
                .any(|dir| crates.join(dir).join(&name).join("Cargo.toml").is_file());
            assert!(is_crate, "{name}: テーブルの名前はクレートの名前にする");
        }
    }

    /// `[input.hand]` は書いたキーだけ変わり、ほかは既定値。範囲の外はカーネルが範囲に収める。
    #[test]
    fn hand_table_overrides_only_given_keys() {
        let c = parse(
            "[input.hand]
pinch_mm = 32.0
smoothing = 0.2
",
        )
        .unwrap();
        assert_eq!(c.input.hand.pinch_mm, 32.0);
        assert_eq!(c.input.hand.smoothing, 0.2);
        let d = subsystems::input::HandTuning::default();
        assert_eq!(c.input.hand.grip_deg, d.grip_deg);
        assert_eq!(parse("").unwrap().input.hand, d);
    }

    /// 以前のトップレベルのキーは読まない（互換性は持たない）。カーネルは解釈せず、アプリのテーブルと同じく保持する。
    #[test]
    fn old_top_level_keys_are_not_read() {
        let c = parse("setup_done = true\ntheme = \"light\"\nruntime = \"novr\"").unwrap();
        assert_eq!(c.app.len(), 3);
        assert_eq!(
            c,
            Config {
                app: c.app.clone(),
                ..Config::default()
            }
        );
    }

    /// カーネルが解釈しないテーブルは、中身を調べずに保持してアプリに渡す。
    #[test]
    fn app_tables_are_kept_without_being_read() {
        let c = parse("[design]\ntheme = \"blue\"\n[overlay]\ncursor_scale = 1.5").unwrap();
        assert_eq!(c.app["design"]["theme"].as_str(), Some("blue"));
        assert!(
            !c.app.contains_key("overlay"),
            "カーネルのテーブルは含まない"
        );
    }

    #[test]
    fn lod_quality_defaults_to_mid_and_validates_numbers() {
        assert_eq!(parse("").unwrap().kernel.lod_quality, LodQuality::Mid);
        for (n, quality) in [
            (0, LodQuality::Off),
            (1, LodQuality::Low),
            (2, LodQuality::Mid),
            (3, LodQuality::High),
        ] {
            let text = format!("kernel.lod_quality = {n}");
            assert_eq!(parse(&text).unwrap().kernel.lod_quality, quality);
        }
        for value in ["4", "-1", "2.5", "\"Mid\""] {
            assert!(parse(&format!("kernel.lod_quality = {value}")).is_err());
        }
    }

    #[test]
    fn parses_known_keys_and_ignores_unknown() {
        let c = parse(
            "[logger]
level = \"debug\"
[overlay]
pointer_smoothing = 0.5
future = 1
[future]
key = 1
",
        )
        .unwrap();
        assert_eq!(c.overlay.pointer_smoothing, Some(0.5));
        assert_eq!(c.logger.level.as_deref(), Some("debug"));
    }

    #[test]
    fn emulator_gpu_defaults_on_and_switches_off() {
        assert!(Config::default().vr.emulator_gpu);
        assert!(!parse("[vr]\nemulator_gpu = false").unwrap().vr.emulator_gpu);
    }

    #[test]
    fn empty_is_default_and_bad_toml_is_error() {
        assert_eq!(parse("").unwrap(), Config::default());
        assert!(parse("[logger]\nlevel = ").is_err());
        // カーネルのテーブルの位置に値を置くのは不正。
        assert!(parse("overlay = \"light\"").is_err());
    }

    #[test]
    fn dominant_hand_defaults_to_right_and_parses() {
        let right = parse("").unwrap().kernel.dominant_hand;
        assert_eq!(right, DominantHand::Right);
        let left = parse("kernel.dominant_hand = \"left\"").unwrap();
        let left = left.kernel.dominant_hand;
        assert_eq!(
            (left.hand(), left.off_hand()),
            (vr::Hand::Left, vr::Hand::Right)
        );
        assert!(parse("kernel.dominant_hand = \"both\"").is_err());
    }

    #[test]
    fn mirror_frame_rate_and_block_input_parse() {
        assert_eq!(parse("").unwrap().desktop.frame_rate, None);
        let c = parse("desktop.frame_rate = 30").unwrap();
        assert_eq!(c.desktop.frame_rate, Some(30));
        assert_eq!(parse("").unwrap().overlay.block_input, None);
        let off = parse("overlay.block_input = false").unwrap();
        assert_eq!(off.overlay.block_input, Some(false));
    }

    #[test]
    fn scales_parse_and_stay_in_range() {
        let c = parse("overlay.ui_scale = 0.8\noverlay.cursor_scale = 1.5").unwrap();
        assert_eq!(
            (c.overlay.ui_scale, c.overlay.cursor_scale),
            (Some(0.8), Some(1.5))
        );
        assert!((clamp_scale(0.71, UI_SCALE_MIN, UI_SCALE_MAX) - UI_SCALE_MIN).abs() < 1e-6);
        let cursor = |s| clamp_scale(s, CURSOR_SCALE_MIN, CURSOR_SCALE_MAX);
        assert_eq!(
            [cursor(0.0), cursor(9.0), cursor(f32::NAN)],
            [CURSOR_SCALE_MIN, CURSOR_SCALE_MAX, 1.0]
        );
        // 刻みは範囲の端にちょうど乗り、等倍は範囲の中。
        for (min, max) in [
            (UI_SCALE_MIN, UI_SCALE_MAX),
            (CURSOR_SCALE_MIN, CURSOR_SCALE_MAX),
        ] {
            assert!((clamp_scale(min, min, max) - min).abs() < 1e-6);
            assert!((clamp_scale(max, min, max) - max).abs() < 1e-6);
            assert!(min < 1.0 && 1.0 < max, "等倍は範囲の中");
        }
    }

    #[test]
    fn save_keeps_other_keys_and_round_trips() {
        let dir = std::env::temp_dir().join(format!("nyaw-config-{}", std::process::id()));
        let path = dir.join("nested").join("config.toml");
        let read = || parse(&fs::read_to_string(&path).unwrap()).unwrap();
        // ファイルもディレクトリも無くても作る。
        save_at(&path, "overlay", "ui_scale", value(0.7f32)).unwrap();
        assert_eq!(read().overlay.ui_scale, Some(0.7));
        fs::write(
            &path,
            "[logger]
level = \"debug\"
[vr]
emulator_gpu = false
[overlay]
block_input = false
[design]
bold_text = true
",
        )
        .unwrap();
        // 同じテーブルの他のキーも、他のテーブル（アプリのテーブルを含む）も残る。
        save_at(&path, "overlay", "pointer_smoothing", 0.5).unwrap();
        let c = read();
        assert_eq!(
            (
                c.overlay.pointer_smoothing,
                c.overlay.block_input,
                c.logger.level.as_deref(),
                c.vr.emulator_gpu
            ),
            (Some(0.5), Some(false), Some("debug"), false)
        );
        assert_eq!(c.app["design"]["bold_text"].as_bool(), Some(true));
        // テーブルの位置にあるテーブル以外の値は、テーブルで置き換える。
        fs::write(&path, "overlay = 1").unwrap();
        save_at(&path, "overlay", "block_input", value(true)).unwrap();
        assert_eq!(read().overlay.block_input, Some(true));
        // 壊れたファイルは上書きしない。
        fs::write(&path, "[logger]\nlevel = ").unwrap();
        assert!(save_at(&path, "overlay", "block_input", value(false)).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "[logger]\nlevel = ");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn path_is_config_toml_under_config_dir() {
        assert_eq!(path(), os::config_dir().map(|d| d.join("config.toml")));
    }

    #[test]
    fn a_failed_write_keeps_the_original_config_and_removes_the_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "[ui]\ntooltips = true\n").unwrap();
        let result = write_atomic(&path, |file| {
            file.write_all(b"partial")?;
            Err(io::Error::other("disk full"))
        });
        assert!(result.is_err());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "[ui]\ntooltips = true\n"
        );
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn saving_follows_a_symlink_and_preserves_permissions() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target.toml");
        let link = dir.path().join("config.toml");
        fs::write(&target, "[ui]\ntooltips = true\n").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o640)).unwrap();
        symlink(&target, &link).unwrap();
        save_at(&link, "ui", "tooltips", false).unwrap();
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o640
        );
        assert_eq!(
            parse(&fs::read_to_string(target).unwrap()).unwrap().app["ui"]["tooltips"].as_bool(),
            Some(false)
        );
    }

    #[cfg(unix)]
    #[test]
    fn saving_follows_dangling_relative_link_chain() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("other")).unwrap();
        let link = dir.path().join("config.toml");
        let middle = dir.path().join("other/middle.toml");
        let target = dir.path().join("other/target.toml");
        symlink("other/middle.toml", &link).unwrap();
        symlink("target.toml", &middle).unwrap();
        save_at(&link, "ui", "tooltips", true).unwrap();
        assert!(fs::symlink_metadata(link).unwrap().file_type().is_symlink());
        assert!(
            fs::symlink_metadata(middle)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            parse(&fs::read_to_string(target).unwrap()).unwrap().app["ui"]["tooltips"].as_bool(),
            Some(true)
        );
    }

    #[test]
    fn fallback_persists_edits_in_order_at_shutdown() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let writer = Writer::on_exit(path.clone());
        writer.save("ui", "tooltips", value(true));
        writer.save("overlay", "block_input", value(true));
        writer.save("ui", "tooltips", value(false));
        assert!(!path.exists());
        drop(writer);
        let saved = parse(&fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(saved.app["ui"]["tooltips"].as_bool(), Some(false));
        assert_eq!(saved.overlay.block_input, Some(true));
    }

    #[test]
    fn writer_drains_in_order_and_keeps_other_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let writer = Writer::start(path.clone()).unwrap();
        writer.save("ui", "tooltips", value(true));
        writer.save("overlay", "block_input", value(false));
        writer.save("ui", "tooltips", value(false));
        drop(writer);
        let saved = parse(&fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(saved.app["ui"]["tooltips"].as_bool(), Some(false));
        assert_eq!(saved.overlay.block_input, Some(false));
    }

    #[cfg(windows)]
    #[test]
    fn a_protected_dacl_is_not_replaced_with_inherited_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "[ui]\ntooltips = true\n").unwrap();
        // Preserve the current ACEs but protect the file from inheriting the directory ACL.
        assert!(
            std::process::Command::new("icacls")
                .arg(&path)
                .arg("/inheritance:d")
                .status()
                .unwrap()
                .success()
        );
        assert!(
            matches!(save_at(&path, "ui", "tooltips", false), Err(Error::Io(e)) if e.kind() == io::ErrorKind::PermissionDenied)
        );
        assert_eq!(fs::read_to_string(path).unwrap(), "[ui]\ntooltips = true\n");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_custom_access_acl_is_not_discarded() {
        use rustix::fs::{XattrFlags, fsetxattr};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "[ui]\ntooltips = true\n").unwrap();
        let file = fs::File::open(&path).unwrap();
        // Linux POSIX ACL version 2: owner rw, named uid r, group ---, mask r, other ---.
        let mut acl = 2u32.to_le_bytes().to_vec();
        for (tag, perm, id) in [
            (1u16, 6u16, u32::MAX),
            (2, 4, 42424),
            (4, 0, u32::MAX),
            (16, 4, u32::MAX),
            (32, 0, u32::MAX),
        ] {
            acl.extend(tag.to_le_bytes());
            acl.extend(perm.to_le_bytes());
            acl.extend(id.to_le_bytes());
        }
        match fsetxattr(&file, "system.posix_acl_access", &acl, XattrFlags::empty()) {
            Ok(()) => {}
            Err(rustix::io::Errno::NOTSUP) => return,
            Err(e) => panic!("cannot create ACL fixture: {e}"),
        }
        assert!(
            matches!(save_at(&path, "ui", "tooltips", false), Err(Error::Io(e)) if e.kind() == io::ErrorKind::PermissionDenied)
        );
        assert_eq!(fs::read_to_string(path).unwrap(), "[ui]\ntooltips = true\n");
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn a_hard_linked_config_is_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let other = dir.path().join("link.toml");
        fs::write(&path, "[ui]\ntooltips = true\n").unwrap();
        fs::hard_link(&path, &other).unwrap();
        assert!(
            matches!(save_at(&path, "ui", "tooltips", false), Err(Error::Io(e)) if e.kind() == io::ErrorKind::PermissionDenied)
        );
        // どちらの名前も旧内容のままで、一時ファイルも残らない。
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "[ui]\ntooltips = true\n"
        );
        assert_eq!(
            fs::read_to_string(&other).unwrap(),
            "[ui]\ntooltips = true\n"
        );
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn saving_under_a_default_acl_keeps_the_file_mode() {
        use rustix::fs::{XattrFlags, setxattr};
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        // Linux POSIX ACL version 2: rw な owner、名前付き uid の r、group なし、マスク r、other なし。
        let mut acl = 2u32.to_le_bytes().to_vec();
        for (tag, perm, id) in [
            (1u16, 6u16, u32::MAX),
            (2, 4, 42424),
            (4, 0, u32::MAX),
            (16, 4, u32::MAX),
            (32, 0, u32::MAX),
        ] {
            acl.extend(tag.to_le_bytes());
            acl.extend(perm.to_le_bytes());
            acl.extend(id.to_le_bytes());
        }
        match setxattr(
            dir.path(),
            "system.posix_acl_default",
            &acl,
            XattrFlags::empty(),
        ) {
            Ok(()) => {}
            Err(rustix::io::Errno::NOTSUP) => return,
            Err(e) => panic!("cannot create the default ACL fixture: {e}"),
        }
        let path = dir.path().join("config.toml");
        fs::write(&path, "[ui]\ntooltips = true\n").unwrap();
        // マスクも含めてモードに合わせる（0640 ならマスクは rw-）。
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        save_at(&path, "ui", "tooltips", false).unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o640
        );
        assert_eq!(
            parse(&fs::read_to_string(&path).unwrap()).unwrap().app["ui"]["tooltips"].as_bool(),
            Some(false)
        );
    }

    #[cfg(unix)]
    #[test]
    fn replacement_requires_a_writable_directory() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "[ui]\ntooltips = true\n").unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o555)).unwrap();
        if tempfile::NamedTempFile::new_in(dir.path()).is_err() {
            fs::OpenOptions::new().write(true).open(&path).unwrap();
            assert!(save_at(&path, "ui", "tooltips", false).is_err());
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                "[ui]\ntooltips = true\n"
            );
        }
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_read_only_config_is_not_replaced() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "[ui]\ntooltips = true\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
        // root は読み取り専用のファイルにも書ける。
        if fs::OpenOptions::new().write(true).open(&path).is_err() {
            assert!(save_at(&path, "ui", "tooltips", false).is_err());
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                "[ui]\ntooltips = true\n"
            );
        }
    }
}
