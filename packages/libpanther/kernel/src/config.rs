//! カーネル内の設定: 設定ファイル。`os::config_dir()/config.toml`（保存先の名前はアプリの識別情報 `os::AppInfo` による）を読む。
//! ファイルが無ければ既定値。優先順位（コマンドライン > 環境変数 > ここ）は呼び出し側が決める。

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use subsystems::{os, vr};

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

/// 数の設定の範囲と刻み。保存する値の丸めと、画面のスライダーの位置が、同じ定義を使う。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Range {
    pub min: f32,
    pub max: f32,
    pub step: f32,
}

impl Range {
    pub const fn new(min: f32, max: f32, step: f32) -> Self {
        Self { min, max, step }
    }

    /// 範囲に収め、刻みに丸める（[`snap`]）。
    pub fn snap(self, value: f32, fallback: f32) -> f32 {
        snap(value, self.min, self.max, self.step, fallback)
    }

    /// 値の、範囲の中での位置（0〜1）。
    pub fn position(self, value: f32) -> f32 {
        ((value - self.min) / (self.max - self.min)).clamp(0.0, 1.0)
    }

    /// 位置 `at`（0〜1）に最も近い刻みの値。
    pub fn at(self, at: f32) -> f32 {
        self.snap(self.min + at * (self.max - self.min), self.min)
    }

    /// 同じ刻みの値か（刻みの計算の誤差を許す）。
    pub fn same(self, a: f32, b: f32) -> bool {
        (a - b).abs() < self.step / 2.0
    }
}

/// UI スケール（[`OverlayTable::ui_scale`]）の範囲。パネルごと拡大するため、視野に収まる倍率まで。
pub const UI_SCALE_MIN: f32 = 0.7;
pub const UI_SCALE_MAX: f32 = 1.5;
/// 倍率の刻み。
pub const SCALE_STEP: f32 = 0.1;
pub const UI_SCALE_RANGE: Range = Range::new(UI_SCALE_MIN, UI_SCALE_MAX, SCALE_STEP);
/// UI の明るさ（[`OverlayTable::brightness`]）の範囲と刻み。1 でそのまま（明るくはできない）。
pub const BRIGHTNESS_MIN: f32 = overlay::BRIGHTNESS_MIN;
pub const BRIGHTNESS_MAX: f32 = 1.0;
pub const BRIGHTNESS_STEP: f32 = 0.05;
pub const BRIGHTNESS_RANGE: Range = Range::new(BRIGHTNESS_MIN, BRIGHTNESS_MAX, BRIGHTNESS_STEP);
/// 空間の暗転幕の濃さ（[`OverlayTable::veil_opacity`]）の範囲と刻み。
pub const VEIL_OPACITY_RANGE: Range = Range::new(0.0, 1.0, SCALE_STEP);
/// 腕時計を見ているとみなす角度（[`OverlayTable::gaze_angle_deg`]）の範囲と刻み。
pub const GAZE_ANGLE_RANGE: Range = Range::new(
    overlay::GAZE_ANGLE_DEG_MIN,
    overlay::GAZE_ANGLE_DEG_MAX,
    overlay::GAZE_ANGLE_DEG_STEP,
);
/// カーソルの大きさの倍率（[`OverlayTable::cursor_scale`]）の範囲。刻みは [`SCALE_STEP`]。
pub const CURSOR_SCALE_MIN: f32 = 0.5;
pub const CURSOR_SCALE_MAX: f32 = 2.0;
pub const CURSOR_SCALE_RANGE: Range = Range::new(CURSOR_SCALE_MIN, CURSOR_SCALE_MAX, SCALE_STEP);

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
    /// ログレベル（`trace` / `debug` / `info` / `warn` / `error`）。解釈は呼び出し側。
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
    /// Windows のモニターの取り込み方式。
    pub monitor_capture: subsystems::desktop::MonitorCapture,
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
    /// ダッシュボードを閉じている間も、レーザーがパネルを指している間はゲームへの入力を止めるか（ダッシュボードが出ている間は
    /// これによらず止める）。省略で `true`。画面での切り替えはここへ書き戻される。
    pub block_input: Option<bool>,
    /// 空間全体の暗転幕の濃さ（黒の不透明度）。ダッシュボードの表示中に背景を暗くする度合いで、0 で暗くせず、1 で真っ黒になる。
    /// 刻みは [`SCALE_STEP`]。省略で `overlay::VEIL`。画面での切り替えはここへ書き戻される。
    pub veil_opacity: Option<f32>,
    /// 腕時計を見ているとみなす角度（度）。頭の正面から時計までの角度がこれより小さいと、見ていない間の暗い表示（AOD）から
    /// 戻る。刻みは 5°（15°〜90°）。省略で `overlay::GAZE_ANGLE_DEG`。画面での切り替えはここへ書き戻される。
    pub gaze_angle_deg: Option<f32>,
    /// UI の明るさ: 全パネルの色に掛ける倍率（[`BRIGHTNESS_MIN`]〜[`BRIGHTNESS_MAX`]、刻みは [`BRIGHTNESS_STEP`]）。
    /// 省略で 1（そのまま）。画面での切り替えはここへ書き戻される。
    pub brightness: Option<f32>,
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

/// 設定の保存を待つ上限。ファイルシステムが応答しなくなっても、終了の処理がこの時間で進むようにする。
const FLUSH_TIMEOUT: Duration = Duration::from_secs(5);

enum SaveCommand {
    Write(String, String, toml::Value),
    Flush(mpsc::SyncSender<bool>),
    Stop,
}

fn warn_save_failed(path: &Path, table: &str, key: &str, error: Error) {
    logger::warn!(
        "failed to save to config file",
        table = table,
        key = key,
        path = path.display(),
        error = error
    );
}

/// 同じファイルへの変更を到着順に書き込む。破棄時には待機中の変更を処理してからスレッドを終了するが、応答しないワーカーは
/// [`FLUSH_TIMEOUT`] で切り離す。スレッドを起動できなかった場合は、呼び出し側のスレッドで同期的に保存する。
pub struct Store {
    path: PathBuf,
    commands: mpsc::Sender<SaveCommand>,
    worker: Option<JoinHandle<()>>,
    finished: mpsc::Receiver<()>,
    started: bool,
    /// ワーカーへ渡せた書き込みと、保存を終えた書き込み。起動後にワーカーが落ちると、差が残った変更は保存されていない。
    progress: Arc<SaveProgress>,
    stalled: AtomicBool,
    fallback_failed: AtomicBool,
}

struct SaveProgress {
    accepted: AtomicU64,
    completed: AtomicU64,
    failed: AtomicBool,
}

impl Store {
    pub fn new(path: PathBuf) -> Self {
        let (commands, receiver) = mpsc::channel();
        let (finished_tx, finished) = mpsc::channel();
        let destination = path.clone();
        let progress = Arc::new(SaveProgress {
            accepted: AtomicU64::new(0),
            completed: AtomicU64::new(0),
            failed: AtomicBool::new(false),
        });
        let worker_progress = Arc::clone(&progress);
        let worker = thread::Builder::new()
            .name("config-writer".into())
            .spawn(move || {
                while let Ok(command) = receiver.recv() {
                    match command {
                        SaveCommand::Write(table, key, value) => {
                            if let Err(error) = save_at(&destination, &table, &key, value) {
                                worker_progress.failed.store(true, Ordering::SeqCst);
                                warn_save_failed(&destination, &table, &key, error);
                            }
                            worker_progress.completed.fetch_add(1, Ordering::SeqCst);
                        }
                        SaveCommand::Flush(reply) => {
                            // 返信が届いた場合だけ結果をリセットする。届かなかった失敗は次の flush で報告する。
                            let ok = !worker_progress.failed.load(Ordering::SeqCst);
                            if reply.send(ok).is_ok() && !ok {
                                worker_progress.failed.store(false, Ordering::SeqCst);
                            }
                        }
                        SaveCommand::Stop => break,
                    }
                }
                let _ = finished_tx.send(());
            });
        let (worker, started) = match worker {
            Ok(worker) => (Some(worker), true),
            Err(error) => {
                logger::error!(
                    "cannot start config writer, saving synchronously",
                    path = path.display(),
                    error = error
                );
                (None, false)
            }
        };
        Self {
            path,
            commands,
            worker,
            finished,
            started,
            progress,
            stalled: AtomicBool::new(false),
            fallback_failed: AtomicBool::new(false),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 書き込みを依頼する。実際の I/O はワーカーが行い、ワーカーが使えない場合はこのスレッドで同期的に行う。
    pub fn write(&self, table: &str, key: &str, value: impl Into<toml::Value>) {
        let value = value.into();
        // 送る前に数える。ワーカーが保存を終える前に落ちても、flush が成功と扱わないようにする。
        self.progress.accepted.fetch_add(1, Ordering::SeqCst);
        if self
            .commands
            .send(SaveCommand::Write(table.into(), key.into(), value.clone()))
            .is_err()
        {
            self.progress.accepted.fetch_sub(1, Ordering::SeqCst);
        } else {
            return;
        }
        // ワーカーが起動しなかった、または終了済みであれば、依頼したこのスレッドで保存する。
        if let Err(error) = save_at(&self.path, table, key, value) {
            self.fallback_failed.store(true, Ordering::SeqCst);
            warn_save_failed(&self.path, table, key, error);
        }
    }

    /// それまでの依頼を最大 [`FLUSH_TIMEOUT`] まで待ち、前回の flush 以降に失敗がなければ true を返す。
    /// ワーカーが応答しない場合は時間切れで false を返し、終了の処理が進むようにする。時間切れの場合、ワーカーに残っていた
    /// 未保存の変更は失われる可能性がある。
    pub fn flush(&self) -> bool {
        self.flush_within(FLUSH_TIMEOUT)
    }

    fn flush_within(&self, timeout: Duration) -> bool {
        let (reply, received) = mpsc::sync_channel(0);
        if self.commands.send(SaveCommand::Flush(reply)).is_err() {
            return self.saved_after_worker_exit();
        }
        match received.recv_timeout(timeout) {
            Ok(success) => {
                self.stalled.store(false, Ordering::SeqCst);
                success
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.stalled.store(true, Ordering::SeqCst);
                logger::warn!(
                    "timed out waiting for config writer",
                    path = self.path.display(),
                    timeout = ?timeout
                );
                false
            }
            // 返信の前にワーカーが落ちた。保存を終えていない受理済みの変更があれば失敗にする。
            Err(mpsc::RecvTimeoutError::Disconnected) => self.saved_after_worker_exit(),
        }
    }

    /// ワーカーが起動していなければ、同期保存の成否だけを返す。起動後に終了していれば、受理したが保存を終えていない
    /// 変更が残る間は `false` を返す。
    fn saved_after_worker_exit(&self) -> bool {
        if !self.started {
            return !self.fallback_failed.swap(false, Ordering::SeqCst);
        }
        let caught_up = self.progress.accepted.load(Ordering::SeqCst)
            == self.progress.completed.load(Ordering::SeqCst);
        let failed = self.progress.failed.load(Ordering::SeqCst);
        let fallback = self.fallback_failed.swap(false, Ordering::SeqCst);
        caught_up && !failed && !fallback
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        let _ = self.commands.send(SaveCommand::Stop);
        if self.stalled.load(Ordering::SeqCst) {
            // 応答しないワーカーを待ち続けると終了できない。ハンドルを切り離し、プロセスの終了で止める。
            logger::warn!(
                "detaching stalled config writer",
                path = self.path.display()
            );
            let _ = self.worker.take();
            return;
        }
        match self.finished.recv_timeout(FLUSH_TIMEOUT) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                if let Some(worker) = self.worker.take()
                    && worker.join().is_err()
                {
                    logger::error!("config writer panicked", path = self.path.display());
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                logger::warn!(
                    "detaching stalled config writer",
                    path = self.path.display()
                );
                let _ = self.worker.take();
            }
        }
    }
}

/// 既存ファイルの所有者とグループを一時ファイルに引き継ぐ。引き継げない場合は警告して保存を続ける。
#[cfg(unix)]
fn copy_ownership(destination: &Path, temp_path: &Path) {
    use std::os::unix::fs::{MetadataExt, chown};

    let Ok(metadata) = fs::metadata(destination) else {
        return;
    };
    if let Err(error) = chown(temp_path, Some(metadata.uid()), Some(metadata.gid())) {
        logger::warn!(
            "failed to copy config file ownership",
            path = temp_path.display(),
            error = error
        );
    }
}

/// 既存ファイルの拡張属性 (ACL を含む) を一時ファイルに引き継ぐ。設定できない属性は警告して保存を続ける。
#[cfg(target_os = "linux")]
fn copy_xattrs(destination: &Path, temp_path: &Path) {
    use std::os::unix::ffi::OsStrExt;

    fn c_path(path: &Path) -> Vec<u8> {
        let mut bytes = path.as_os_str().as_bytes().to_vec();
        bytes.push(0);
        bytes
    }
    fn warn(name: &[u8], path: &Path) {
        logger::warn!(
            "failed to copy config file attribute",
            path = path.display(),
            name = String::from_utf8_lossy(name)
        );
    }

    let source = c_path(destination);
    let target = c_path(temp_path);
    // SAFETY: いずれも終端つきのパスで、バッファは呼び出しの間だけ使います。
    let listed = unsafe { libc::listxattr(source.as_ptr().cast(), std::ptr::null_mut(), 0) };
    if listed <= 0 {
        return;
    }
    let mut names = vec![0u8; listed as usize];
    // SAFETY: `listed` は名前の一覧の大きさで、`names` はその分だけ確保しています。
    let listed = unsafe {
        libc::listxattr(
            source.as_ptr().cast(),
            names.as_mut_ptr().cast(),
            names.len(),
        )
    };
    if listed <= 0 {
        return;
    }
    names.truncate(listed as usize);
    for name in names
        .split(|byte| *byte == 0)
        .filter(|name| !name.is_empty())
    {
        let mut c_name = name.to_vec();
        c_name.push(0);
        // SAFETY: 名前は一覧から得たもので、バッファは呼び出しの間だけ使います。
        let size = unsafe {
            libc::getxattr(
                source.as_ptr().cast(),
                c_name.as_ptr().cast(),
                std::ptr::null_mut(),
                0,
            )
        };
        if size < 0 {
            warn(name, destination);
            continue;
        }
        let mut value = vec![0u8; size as usize];
        // SAFETY: `size` は属性値の大きさで、バッファはその分だけ確保しています。
        let got = unsafe {
            libc::getxattr(
                source.as_ptr().cast(),
                c_name.as_ptr().cast(),
                value.as_mut_ptr().cast(),
                value.len(),
            )
        };
        if got < 0 {
            warn(name, destination);
            continue;
        }
        value.truncate(got as usize);
        // SAFETY: 名前と値は一覧から得たもので、バッファは呼び出しの間だけ使います。
        let set = unsafe {
            libc::setxattr(
                target.as_ptr().cast(),
                c_name.as_ptr().cast(),
                value.as_ptr().cast(),
                value.len(),
                0,
            )
        };
        if set < 0 {
            warn(name, destination);
        }
    }
}

/// 既存ファイルの DACL を一時ファイルに引き継ぐ。引き継げない場合は警告して保存を続ける。
#[cfg(windows)]
fn copy_dacl(destination: &Path, temp_path: &Path) {
    use std::os::windows::ffi::OsStrExt;

    use windows::Win32::{
        Foundation::{HLOCAL, LocalFree},
        Security::Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT, SetNamedSecurityInfoW},
        Security::{ACL, DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR},
    };
    use windows::core::PCWSTR;

    fn wide(path: &Path) -> Vec<u16> {
        let mut wide = path.as_os_str().encode_wide().collect::<Vec<_>>();
        wide.push(0);
        wide
    }

    let source = wide(destination);
    let target = wide(temp_path);
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    let mut dacl: *mut ACL = std::ptr::null_mut();
    // SAFETY: いずれも終端つきのパスで、バッファは呼び出しの間だけ使います。
    let result = unsafe {
        GetNamedSecurityInfoW(
            PCWSTR(source.as_ptr()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(&mut dacl),
            None,
            &mut descriptor,
        )
    };
    if result.is_err() {
        logger::warn!(
            "failed to copy config file ACL",
            path = destination.display(),
            error = ?result
        );
        return;
    }
    // SAFETY: `descriptor` は `GetNamedSecurityInfoW` が割り当てたもので、DACL はその中を指します。
    let result = unsafe {
        SetNamedSecurityInfoW(
            PCWSTR(target.as_ptr()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(dacl.cast_const()),
            None,
        )
    };
    if !descriptor.0.is_null() {
        // SAFETY: `descriptor` は `GetNamedSecurityInfoW` が割り当てたもので、一度だけ解放します。
        unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
    }
    if result.is_err() {
        logger::warn!(
            "failed to copy config file ACL",
            path = destination.display(),
            error = ?result
        );
    }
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
    // ponytail: 書き換えでコメントは消える。残したければ toml_edit。
    write_atomic(path, |file| file.write_all(doc.to_string().as_bytes())).map_err(Error::Io)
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
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if dir != Path::new(".") {
        fs::create_dir_all(dir)?;
    }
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
        // ACL のマスクはモードと連動する。先に元のモードを適用してから属性を引き継ぐ。
        temp.as_file()
            .set_permissions(file.metadata()?.permissions())?;
        #[cfg(target_os = "linux")]
        copy_xattrs(&target, temp.path());
        #[cfg(unix)]
        copy_ownership(&target, temp.path());
        // 継承された DACL を書き戻すと継承の印が外れ、同じ内容でも別のアクセス制御になる。元と違うときだけ引き継ぐ。
        #[cfg(windows)]
        if let Err(error) = access::check(file, temp.as_file()) {
            if error.kind() != io::ErrorKind::PermissionDenied {
                return Err(error);
            }
            copy_dacl(&target, temp.path());
        }
        access::check(file, temp.as_file())?;
    }
    // Windows では開いたままのファイルは置換できない。
    drop(original);
    write(temp.as_file_mut())?;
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
            let is_crate = ["", "subsystems", "kernel", "foundation"]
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
        let dir = std::env::temp_dir().join(format!("test-config-{}", std::process::id()));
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

    /// テスト専用の設定ファイルを、排他的に作成したディレクトリの中に置くパスを返す。
    fn exclusive_config(name: &str, initial: &str) -> (PathBuf, PathBuf) {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let dir = loop {
            let n = NEXT.fetch_add(1, Ordering::SeqCst);
            let dir = std::env::temp_dir().join(format!("test-{name}-{}-{n}", std::process::id()));
            match fs::create_dir(&dir) {
                Ok(()) => break dir,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => panic!("create exclusive temp dir {}: {e}", dir.display()),
            }
        };
        let path = dir.join("config.toml");
        fs::write(&path, initial).unwrap();
        (dir, path)
    }

    #[test]
    fn writer_orders_changes_flushes_and_preserves_other_tables() {
        let (dir, path) = exclusive_config("writer", "[other]\nvalue = 7\n");
        let store = Store::new(path.clone());
        store.write("overlay", "ui_scale", 0.8);
        let table = String::from("design");
        let key = String::from("bold_text");
        store.write(&table, &key, true);
        drop((table, key));
        store.write("overlay", "ui_scale", 1.2);
        assert!(store.flush());
        let result: toml::Table = fs::read_to_string(&path).unwrap().parse().unwrap();
        assert_eq!(result["overlay"]["ui_scale"].as_float(), Some(1.2));
        assert_eq!(result["design"]["bold_text"].as_bool(), Some(true));
        assert_eq!(result["other"]["value"].as_integer(), Some(7));
        store.write("design", "bold_text", false);
        drop(store);
        let result: toml::Table = fs::read_to_string(&path).unwrap().parse().unwrap();
        assert_eq!(result["design"]["bold_text"].as_bool(), Some(false));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn writer_reports_failure_and_does_not_overwrite_invalid_file() {
        let (dir, path) = exclusive_config("writer-invalid", "[broken\n");
        let store = Store::new(path.clone());
        store.write("overlay", "ui_scale", 1.0);
        assert!(!store.flush());
        assert_eq!(fs::read_to_string(&path).unwrap(), "[broken\n");
        fs::write(&path, "").unwrap();
        store.write("overlay", "ui_scale", 0.8);
        assert!(store.flush());
        drop(store);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn writer_without_worker_saves_synchronously_and_reports_failure() {
        let (dir, path) = exclusive_config("writer-fallback", "[other]\nvalue = 7\n");
        let (commands, receiver) = mpsc::channel();
        drop(receiver);
        let (finished_tx, finished) = mpsc::channel();
        drop(finished_tx);
        let store = Store {
            path: path.clone(),
            commands,
            worker: None,
            finished,
            started: false,
            progress: save_progress(0, 0),
            stalled: AtomicBool::new(false),
            fallback_failed: AtomicBool::new(false),
        };
        store.write("overlay", "block_input", true);
        // 同期保存なので、flush の前に反映されている。
        let result: toml::Table = fs::read_to_string(&path).unwrap().parse().unwrap();
        assert_eq!(result["overlay"]["block_input"].as_bool(), Some(true));
        assert!(store.flush());
        fs::write(&path, "[broken\n").unwrap();
        store.write("overlay", "block_input", false);
        assert!(!store.flush());
        assert_eq!(fs::read_to_string(&path).unwrap(), "[broken\n");
        drop(store);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn flush_times_out_and_drop_detaches_stalled_worker() {
        let (commands, receiver) = mpsc::channel();
        let (finished_tx, finished) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let (exited_tx, exited) = mpsc::channel::<()>();
        let worker = thread::spawn(move || {
            // 最初の依頼を受けたあと止まることで、応答しないファイルシステムを代わりに再現する。
            if receiver.recv().is_ok() {
                let _ = released.recv();
            }
            let _ = finished_tx.send(());
            let _ = exited_tx.send(());
        });
        let store = Store {
            path: PathBuf::from("config.toml"),
            commands,
            worker: Some(worker),
            finished,
            started: true,
            progress: save_progress(0, 0),
            stalled: AtomicBool::new(false),
            fallback_failed: AtomicBool::new(false),
        };
        store.write("overlay", "block_input", true);
        let started = std::time::Instant::now();
        assert!(!store.flush_within(Duration::from_millis(100)));
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "flush は期限で返る: {:?}",
            started.elapsed()
        );
        let started = std::time::Instant::now();
        drop(store);
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "破棄は止まったワーカーを切り離す: {:?}",
            started.elapsed()
        );
        release.send(()).unwrap();
        exited.recv_timeout(Duration::from_secs(2)).unwrap();
    }

    #[test]
    fn flush_reports_failure_when_started_worker_exited_with_queued_write() {
        let (commands, receiver) = mpsc::channel();
        drop(receiver);
        let (finished_tx, finished) = mpsc::channel();
        drop(finished_tx);
        let store = Store {
            path: PathBuf::from("config.toml"),
            commands,
            worker: Some(thread::spawn(|| {})),
            finished,
            started: true,
            // 終了前に受理した変更がある状態を再現する。
            progress: save_progress(1, 0),
            stalled: AtomicBool::new(false),
            fallback_failed: AtomicBool::new(false),
        };
        assert!(!store.flush());
        assert!(!store.flush(), "失われた変更は次の flush でも成功にしない");
        drop(store);
    }

    #[test]
    fn flush_stays_false_when_the_worker_panics_before_saving() {
        let (dir, path) = exclusive_config("writer-panic", "[overlay]\nui_scale = 0.7\n");
        let (commands, receiver) = mpsc::channel();
        let (finished_tx, finished) = mpsc::channel();
        let worker = thread::spawn(move || {
            while let Ok(command) = receiver.recv() {
                if matches!(command, SaveCommand::Write(_, _, _)) {
                    panic!("config writer stopped");
                }
            }
            let _ = finished_tx.send(());
        });
        let store = Store {
            path: path.clone(),
            commands,
            worker: Some(worker),
            finished,
            started: true,
            progress: save_progress(0, 0),
            stalled: AtomicBool::new(false),
            fallback_failed: AtomicBool::new(false),
        };
        store.write("overlay", "ui_scale", 0.8);
        assert!(!store.flush());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "[overlay]\nui_scale = 0.7\n"
        );
        assert!(!store.flush());
        drop(store);
        let _ = fs::remove_dir_all(&dir);
    }

    fn save_progress(accepted: u64, completed: u64) -> Arc<SaveProgress> {
        Arc::new(SaveProgress {
            accepted: AtomicU64::new(accepted),
            completed: AtomicU64::new(completed),
            failed: AtomicBool::new(false),
        })
    }

    #[cfg(unix)]
    #[test]
    fn failed_save_keeps_existing_file_and_leaves_no_temp_file() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, path) = exclusive_config("atomic-save", "[overlay]\nui_scale = 0.7\n");
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
        let result = save_at(&path, "overlay", "ui_scale", value(0.8f32));
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(result.is_err());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "[overlay]\nui_scale = 0.7\n"
        );
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        save_at(&path, "overlay", "ui_scale", value(0.8f32)).unwrap();
        let saved = parse(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved.overlay.ui_scale, Some(0.8));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn save_keeps_existing_file_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, path) = exclusive_config("permissions", "[overlay]\nui_scale = 0.7\n");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        save_at(&path, "overlay", "ui_scale", value(0.8f32)).unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn save_through_dangling_symlink_keeps_link_and_creates_target() {
        let (dir, path) = exclusive_config("symlink", "[other]\nvalue = 7\n");
        fs::remove_file(&path).unwrap();
        let target = dir.join("real.toml");
        std::os::unix::fs::symlink("real.toml", &path).unwrap();
        save_at(&path, "overlay", "ui_scale", value(0.8f32)).unwrap();
        assert!(
            fs::symlink_metadata(&path)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(target.is_file());
        let saved = parse(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved.overlay.ui_scale, Some(0.8));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn save_keeps_existing_group_and_xattrs() {
        use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};

        let (dir, path) = exclusive_config("xattrs", "[overlay]\nui_scale = 0.7\n");
        let mut c_path = path.as_os_str().as_bytes().to_vec();
        c_path.push(0);
        // SAFETY: 終端つきのパスと属性名で、バッファは呼び出しの間だけ使います。
        let set = unsafe {
            libc::setxattr(
                c_path.as_ptr().cast(),
                c"user.test".as_ptr(),
                b"keep".as_ptr().cast(),
                4,
                0,
            )
        };
        if set < 0 {
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        // 一時ファイルの既定のグループと異なるグループへ変えられる場合に、引き継ぎを確かめる。
        let egid = unsafe { libc::getegid() };
        let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
        let alt_gid = status
            .lines()
            .find_map(|line| line.strip_prefix("Groups:"))
            .and_then(|groups| {
                groups
                    .split_whitespace()
                    .filter_map(|group| group.parse::<u32>().ok())
                    .find(|group| *group != egid)
            });
        let kept_gid =
            alt_gid.filter(|gid| std::os::unix::fs::chown(&path, None, Some(*gid)).is_ok());
        save_at(&path, "overlay", "ui_scale", value(0.8f32)).unwrap();
        if let Some(gid) = kept_gid {
            assert_eq!(fs::metadata(&path).unwrap().gid(), gid);
        }
        let mut value = [0u8; 16];
        // SAFETY: 終端つきのパスと属性名で、バッファは呼び出しの間だけ使います。
        let got = unsafe {
            libc::getxattr(
                c_path.as_ptr().cast(),
                c"user.test".as_ptr(),
                value.as_mut_ptr().cast(),
                value.len(),
            )
        };
        assert_eq!(got, 4);
        assert_eq!(&value[..4], b"keep");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn save_keeps_existing_dacl() {
        let (dir, path) = exclusive_config("dacl", "[overlay]\nui_scale = 0.7\n");
        let granted = std::process::Command::new("icacls")
            .arg(&path)
            .args(["/grant:r", "Everyone:R"])
            .status()
            .is_ok_and(|status| status.success());
        if !granted {
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        save_at(&path, "overlay", "ui_scale", value(0.8f32)).unwrap();
        let shown = std::process::Command::new("icacls")
            .arg(&path)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&shown.stdout);
        assert!(text.contains("Everyone:(R)"), "{text}");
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
        match save_at(&path, "ui", "tooltips", false) {
            Ok(()) => {
                assert_eq!(
                    parse(&fs::read_to_string(&path).unwrap()).unwrap().app["ui"]["tooltips"]
                        .as_bool(),
                    Some(false)
                );
                let shown = std::process::Command::new("icacls")
                    .arg(&path)
                    .output()
                    .unwrap();
                let text = String::from_utf8_lossy(&shown.stdout);
                assert!(
                    !text.contains("(I)"),
                    "inherited ACL replaced the protected DACL: {text}"
                );
            }
            Err(Error::Io(e)) if e.kind() == io::ErrorKind::PermissionDenied => {
                assert_eq!(
                    fs::read_to_string(&path).unwrap(),
                    "[ui]\ntooltips = true\n"
                );
            }
            Err(e) => panic!("{e}"),
        }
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
        drop(file);
        match save_at(&path, "ui", "tooltips", false) {
            Ok(()) => {
                assert_eq!(
                    parse(&fs::read_to_string(&path).unwrap()).unwrap().app["ui"]["tooltips"]
                        .as_bool(),
                    Some(false)
                );
                let saved = fs::File::open(&path).unwrap();
                let mut got = vec![0u8; acl.len()];
                let len = rustix::fs::fgetxattr(&saved, "system.posix_acl_access", &mut got)
                    .expect("copied ACL");
                assert_eq!(&got[..len], acl.as_slice());
            }
            Err(Error::Io(e)) if e.kind() == io::ErrorKind::PermissionDenied => {
                assert_eq!(
                    fs::read_to_string(&path).unwrap(),
                    "[ui]\ntooltips = true\n"
                );
            }
            Err(e) => panic!("{e}"),
        }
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
