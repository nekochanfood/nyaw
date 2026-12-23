//! デスクトップの画面・ウィンドウ取得とポインタ入力。OS 資源と待ちはワーカーだけが所有する。

use pixels::{ExternalImage, ImportFormats, PixelFormat};
use std::{
    fmt,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

pub const DEFAULT_FRAME_RATE: u32 = 60;
pub const MAX_FRAME_RATE: u32 = 240;

/// Windows のモニターの取り込み方式。ウィンドウと他の OS の取り込みには影響しない。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MonitorCapture {
    #[default]
    Wgc,
    Dxgi,
}

/// 配信バックエンドが提供する操作。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Capabilities {
    /// モニターの取り込み方式を選べる。
    pub monitor_capture: bool,
    pub hover: bool,
    pub minimize: bool,
    /// 映しているウィンドウを閉じるようアプリに頼める（[`Stream::close`]）。
    pub close: bool,
    /// 映しているウィンドウの大きさを変えられる（[`Stream::resize`]）。
    pub resize: bool,
    /// 映しているウィンドウが閉じたとき、同じアプリの後継のウィンドウ（[`Source::successor`]）を探す価値がある。
    /// 起動の途中で別のウィンドウへ移るアプリ（スプラッシュの後の本体など）があるデスクトップのウィンドウ（Windows）。
    pub successor: bool,
}

pub fn capabilities() -> Capabilities {
    #[cfg(windows)]
    return windows::CAPABILITIES;
    #[cfg(target_os = "linux")]
    return linux::CAPABILITIES;
    #[cfg(not(any(windows, target_os = "linux")))]
    Capabilities::default()
}

mod clipboard;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(test, feature = "test-support"))]
pub mod mock;
pub use clipboard::{copy_text, release_clipboard};
mod text;
#[cfg(windows)]
mod windows;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    Screen,
    Window,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub name: String,
    pub kind: SourceKind,
    /// ウィンドウのアプリのアイコン（取れなければ `None`。画面には無い）。
    pub icon: Option<Icon>,
    /// ウィンドウのアプリの実行ファイル名（"Spotify.exe" など。Windows のみ。再生中メディアのアプリと照合する）。
    pub app: Option<String>,
    /// アプリの本体のウィンドウに付属する、独立して操作するウィンドウ（Linux の内蔵コンポジタ）。
    pub floating: bool,
    target: isize,
}

impl Source {
    /// テスト用: アプリ `app` の、名前が `name` のウィンドウ（`target` は区別のための番号）。
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_window(name: &str, app: &str, target: isize) -> Self {
        Self {
            name: name.into(),
            kind: SourceKind::Window,
            icon: None,
            app: Some(app.into()),
            floating: false,
            target,
        }
    }

    /// この取得元が `app` のウィンドウか（判定は [`InstalledApp::owns_window`]）。
    pub fn owned_by(&self, app: &InstalledApp) -> bool {
        self.kind == SourceKind::Window && app.owns_window(self.app.as_deref(), &self.name)
    }

    /// 特定の画面・ウィンドウを指す。
    pub fn concrete(&self) -> bool {
        self.target != 0
    }

    /// `other` と同じ画面・ウィンドウを指すか（名前はウィンドウのタイトルで変化するため比較しない）。
    /// 特定のものを指さない一覧（[`Self::concrete`]）は、どれとも一致しない。
    pub fn same_target(&self, other: &Source) -> bool {
        self.concrete() && self.kind == other.kind && self.target == other.target
    }

    /// 内蔵コンポジタのアプリ `id`（[`EmbeddedApp::id`]）のウィンドウか。app_id の無いウィンドウは、ウィンドウごとの識別子で照合する。
    pub fn belongs_to(&self, id: &str) -> bool {
        self.kind == SourceKind::Window
            && match &self.app {
                Some(app) => app.eq_ignore_ascii_case(id),
                None => id == format!("window-{}", self.target),
            }
    }

    /// 同じアプリのウィンドウか（app_id が一致する。大文字小文字は区別しない。[`InstalledApp::owns`] と同じ規則）。
    /// どちらかにアプリが分からなければ偽。
    pub fn same_app(&self, other: &Source) -> bool {
        matches!((&self.app, &other.app), (Some(a), Some(b)) if a.eq_ignore_ascii_case(b))
    }

    /// このウィンドウが消失した後に表示する、同じアプリの後継ウィンドウを `sources` から選択する。
    // ponytail: タイトルと実行ファイル名が結び付かない後継ウィンドウは追跡不可。実例で外れたらプロセスの親子関係も調査する。
    pub fn replacement(&self, sources: &[Source]) -> Option<Source> {
        let app = self.app.as_deref().unwrap_or("");
        let title = self.name.to_lowercase();
        let key = app_key(app);
        sources
            .iter()
            .filter(|s| s.kind == SourceKind::Window && !s.same_target(self))
            .find(|s| {
                let candidate = s.name.to_lowercase();
                title.len() >= 5 && candidate.contains(&title)
                    || key.len() >= 5
                        && title.contains(&key)
                        && candidate.contains(&key)
                        && s.app
                            .as_deref()
                            .is_some_and(|a| a.eq_ignore_ascii_case(app))
            })
            .cloned()
    }

    /// 取得元の一覧が `known` から `current` に変わったときの後継ウィンドウ（[`Self::replacement`]）。
    /// このウィンドウがまだ開いている間は、新規出現ウィンドウのみを候補にする（スプラッシュの後の本体など）。
    pub fn successor(&self, known: &[Source], current: &[Source]) -> Option<Source> {
        let still_open = current.iter().any(|s| s.same_target(self));
        let candidates: Vec<Source> = current
            .iter()
            .filter(|s| !still_open || !known.iter().any(|k| k.same_target(s)))
            .cloned()
            .collect();
        self.replacement(&candidates)
    }
}

pub use apps::{Icon, app_key};

/// ドラッグしているものの複製（[`Stream::selection`]）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    /// 取得元で選択されている文字。
    pub text: Option<String>,
    /// 選択部分の見た目。取れなければ `None`（ホストの画面の配信では、OS の描くドラッグの絵が映像に入る）。
    pub image: Option<Icon>,
    /// 文字の選択ではなく、ファイルや画像などの項目を運ぶ（Windows だけが分かる）。ゲームへは [`Stream::drop_into`]
    /// で落とす。
    pub item: bool,
}

/// OS のマウスカーソル。映像には含めず、上位層がポインタの代わりに描画する。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    pub image: Icon,
    /// 指している点（画像の左上からの画素）。
    pub hotspot: (u32, u32),
}

/// 映しているウィンドウの大きさの範囲（画素）。アプリが申告した最小と最大で、0 はその軸に制限が無い。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SizeLimits {
    pub min: (u32, u32),
    pub max: (u32, u32),
}

/// 取得元のウィンドウの手前に出ている、同じアプリの小さなウィンドウ（右クリックやタイトルバーのメニュー、ツールチップなど）。
/// ウィンドウの取り込みは取得元のウィンドウしか映さないため、メニューのウィンドウを別に取り込んで渡す。上位層が映像の上に重ねて描く。
#[derive(Debug, Clone, PartialEq)]
pub struct Popup {
    /// OS のウィンドウ識別子。出ている間は変わらないので、同じメニューを見分けるのに使う。
    pub id: u64,
    /// 取得元の左上を原点、取得元の幅・高さを 1 とした左上と大きさ（`[x, y, 幅, 高さ]`）。取得元の外へはみ出すことがある。
    pub area: [f32; 4],
    /// メニューのウィンドウだけの画像。[`Icon`] と違い事前乗算アルファで、角の外側や影のための余白は透明（後ろのウィンドウは
    /// 写らない）。
    pub image: Icon,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}

/// 取り込みが停止した理由の分類。画面に表示する際のローカライズに使用する（元のメッセージは英語の自由文）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// 取り込み元のウィンドウが閉じた・隠れた・最小化された。
    WindowUnavailable,
    /// この環境では画面の取り込みが利用不可。
    Unsupported,
    /// 取り込み元から映像が到着しない。
    NoPixels,
    /// 取り込み元のサイズが取得不可。
    InvalidBounds,
    /// グラフィックスの処理で失敗した。
    Graphics,
    /// 画面の共有を OS の確認画面で拒否された（Linux の xdg-desktop-portal）。
    Denied,
    /// OS の確認画面で、この画面が共有の対象に選ばれなかった。
    NotShared,
    /// 上のどれでもない。
    Other,
}

impl Reason {
    pub const ALL: [Reason; 8] = [
        Reason::WindowUnavailable,
        Reason::Unsupported,
        Reason::NoPixels,
        Reason::InvalidBounds,
        Reason::Graphics,
        Reason::Denied,
        Reason::NotShared,
        Reason::Other,
    ];
}

/// 取り込みの失敗メッセージ。[`Error::reason`] がこの値で分類する。
pub mod failure {
    pub const WINDOW_HIDDEN: &str = "capture window is closed or hidden";
    pub const WINDOW_MINIMIZED: &str = "capture window is minimized or closed";
    pub const UNSUPPORTED: &str = "Windows Graphics Capture is unavailable";
    pub const NO_PIXELS: &str = "capture source has no pixels";
    pub const INVALID_BOUNDS: &str = "capture source has invalid bounds";
    pub const D3D_DEVICE: &str = "D3D11 device missing";
    pub const D3D_CONTEXT: &str = "D3D11 context missing";
    pub const D3D_STAGING: &str = "D3D11 staging texture missing";
    pub const INVALID_TEXTURE: &str = "invalid mapped desktop texture";
    pub const NO_DISPLAY_SERVER: &str = "no X11 or Wayland display server to capture";
    pub const UNSUPPORTED_FORMAT: &str = "the screen's pixel format is not supported";
    pub const DENIED: &str = "screen sharing was not allowed";
    pub const NOT_SHARED: &str = "this screen was not chosen for sharing";
}

impl Error {
    pub fn reason(&self) -> Reason {
        use failure::*;
        match self.0.as_str() {
            WINDOW_HIDDEN | WINDOW_MINIMIZED => Reason::WindowUnavailable,
            UNSUPPORTED | NO_DISPLAY_SERVER | UNSUPPORTED_FORMAT => Reason::Unsupported,
            DENIED => Reason::Denied,
            NOT_SHARED => Reason::NotShared,
            NO_PIXELS => Reason::NoPixels,
            INVALID_BOUNDS => Reason::InvalidBounds,
            D3D_DEVICE | D3D_CONTEXT | D3D_STAGING | INVALID_TEXTURE => Reason::Graphics,
            _ => Reason::Other,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Starting,
    /// OS の確認画面で、画面の共有の許可を待っている（Linux の xdg-desktop-portal）。許可されれば、そのまま
    /// [`Status::Starting`] を経て配信が始まる。
    Permission,
    Streaming,
    Minimized,
    Closed,
    Failed(Error),
}

/// [`Frame`] の画素。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pixels {
    /// RGBA（事前乗算済み。行間にパディングなし）。
    Rgba(Vec<u8>),
    /// ランタイムの GPU へ直接取り込む表示サーバーの画像（[`Stream::start_with`] で取り込める形式を渡した場合）。
    External(Arc<ExternalImage>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub pixels: Pixels,
    /// OS が画面を取り込んだ時刻。不明であれば受信時刻。遅延の計測に使用する。
    pub captured: Instant,
    /// ワーカーで GPU から読み出して並べ替えるのに要した時間。
    pub cost: Duration,
}

impl Frame {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self, Error> {
        let bytes = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4));
        if width == 0 || height == 0 || bytes != Some(rgba.len()) || rgba.len() > 256 * 1024 * 1024
        {
            return Err(Error("invalid desktop frame dimensions or buffer".into()));
        }
        Ok(Self {
            width,
            height,
            pixels: Pixels::Rgba(rgba),
            captured: Instant::now(),
            cost: Duration::ZERO,
        })
    }

    /// 表示サーバーの画像をそのまま渡すフレーム。
    pub fn external(image: ExternalImage) -> Self {
        Self {
            width: image.width(),
            height: image.height(),
            pixels: Pixels::External(Arc::new(image)),
            captured: Instant::now(),
            cost: Duration::ZERO,
        }
    }

    /// RGBA の画素。表示サーバーの画像をそのまま渡すフレームは `None`。
    pub fn rgba(&self) -> Option<&[u8]> {
        match &self.pixels {
            Pixels::Rgba(rgba) => Some(rgba),
            Pixels::External(_) => None,
        }
    }

    /// GPU の行パディングを取り除き、事前乗算済み BGRA を RGBA にする。
    // shortcut: 画像転送は CPU 経由。大きな画面の転送が律速になったら GPU の共有テクスチャへ置き換える。
    #[cfg_attr(not(windows), allow(dead_code))]
    fn from_bgra(width: u32, height: u32, stride: usize, data: &[u8]) -> Result<Self, Error> {
        Self::from_pixels(width, height, stride, data, PixelFormat::Bgra)
    }

    /// 行パディングを取り除き、`format` の画素を RGBA にする。透明度の無い形式は不透明にする。
    #[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
    fn from_pixels(
        width: u32,
        height: u32,
        stride: usize,
        data: &[u8],
        format: PixelFormat,
    ) -> Result<Self, Error> {
        let row = (width as usize)
            .checked_mul(4)
            .ok_or_else(|| Error("frame overflow".into()))?;
        let size = row
            .checked_mul(height as usize)
            .filter(|n| *n <= 256 * 1024 * 1024)
            .ok_or_else(|| Error("desktop frame too large".into()))?;
        let required = stride
            .checked_mul(height.saturating_sub(1) as usize)
            .and_then(|n| n.checked_add(row));
        if width == 0 || height == 0 || stride < row || required.is_none_or(|n| data.len() < n) {
            return Err(Error("invalid desktop frame stride or buffer".into()));
        }
        let alpha = if format.opaque() { 0xff00_0000 } else { 0 };
        let swap = format.bgr();
        // 1 画素を u32 として並べ替え、コピーと同じ 1 回の走査で済ませる（バイト単位の入れ替えはベクトル化されず 3 倍遅い）。
        let mut rgba = vec![0; size];
        for (y, dst) in rgba.chunks_exact_mut(row).enumerate() {
            let src = &data[y * stride..y * stride + row];
            for (d, s) in dst
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(src.as_chunks::<4>().0)
            {
                let x = u32::from_le_bytes(*s);
                let x = if swap {
                    x & 0xff00_ff00 | (x >> 16) & 0xff | (x & 0xff) << 16
                } else {
                    x
                };
                *d = (x | alpha).to_le_bytes();
            }
        }
        Self::new(width, height, rgba)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchPhase {
    Down,
    Move,
    Up,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
}

/// 取得元の左上を原点、取得元の幅・高さを 1 とした座標。ID は左右の手に対応する 0 / 1。
/// 取得元の外へはみ出したメニュー（[`Popup`]）を指せるよう、外側も取得元 1 つ分まで受け付け、それより外は端に留める。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Touch {
    pub id: u32,
    pub phase: TouchPhase,
    pub x: f32,
    pub y: f32,
}

/// 入力の座標（[`Touch`]）を受け付ける範囲に留める。
fn reach(v: f32) -> f32 {
    v.clamp(-1.0, 2.0)
}

impl Touch {
    fn validated(mut self) -> Result<Self, Error> {
        if self.id >= 2 || !self.x.is_finite() || !self.y.is_finite() {
            return Err(Error("invalid desktop touch contact".into()));
        }
        self.x = reach(self.x);
        self.y = reach(self.y);
        Ok(self)
    }
}

#[derive(Debug, Clone)]
pub struct Update {
    pub status: Status,
    pub frame: Option<Arc<Frame>>,
}

#[cfg(any(test, feature = "test-support"))]
static ONE_SCREEN: AtomicBool = AtomicBool::new(false);

#[cfg(any(test, feature = "test-support"))]
static SAMPLE_WINDOWS: Mutex<Option<Vec<Source>>> = Mutex::new(None);

/// これ以降の [`Sources`] の画面を 1 台（名前は「Display 1」）にする。撮影（studio）の結果が、撮る PC のモニターの台数と
/// 製品名で変わらないようにする。
#[cfg(any(test, feature = "test-support"))]
pub fn show_one_screen() {
    ONE_SCREEN.store(true, Ordering::Relaxed);
}

/// これ以降の [`InstalledApps`] が返すアプリ一覧を差し替える（撮影やテスト用）。
#[cfg(feature = "test-support")]
pub fn set_sample_apps(apps: Option<Vec<InstalledApp>>) {
    apps::set_installed_apps(apps);
}

/// これ以降の [`Sources`] が返すウィンドウの一覧を差し替える（撮影やテスト用。画面の項目はそのまま残す）。
#[cfg(any(test, feature = "test-support"))]
pub fn set_sample_windows(windows: Option<Vec<Source>>) {
    *SAMPLE_WINDOWS.lock().unwrap() = windows;
}

#[cfg(any(test, feature = "test-support"))]
fn one_screen(mut sources: Vec<Source>) -> Vec<Source> {
    let mut seen = false;
    sources.retain_mut(|source| {
        if source.kind != SourceKind::Screen {
            return true;
        }
        let first = !std::mem::replace(&mut seen, true);
        if first {
            source.name = "Display 1".into();
        }
        first
    });
    sources
}

#[cfg(any(test, feature = "test-support"))]
fn replace_windows(mut sources: Vec<Source>, windows: Vec<Source>) -> Vec<Source> {
    sources.retain(|source| source.kind != SourceKind::Window);
    sources.extend(windows);
    sources
}

/// 一覧の取得もフレームループで OS を待機しない。
pub struct Sources(Receiver<Result<Vec<Source>, Error>>);

impl Sources {
    pub fn refresh() -> Result<Self, Error> {
        let (tx, rx) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("desktop-sources".into())
            .spawn(move || {
                #[cfg(windows)]
                let result = windows::sources();
                #[cfg(target_os = "linux")]
                let result = linux::sources();
                #[cfg(not(any(windows, target_os = "linux")))]
                let result = Err(Error(
                    "desktop capture is not available on this platform yet".into(),
                ));
                #[cfg(any(test, feature = "test-support"))]
                let result = if ONE_SCREEN.load(Ordering::Relaxed) {
                    result.map(one_screen)
                } else {
                    result
                };
                #[cfg(any(test, feature = "test-support"))]
                let result = if let Some(windows) = SAMPLE_WINDOWS.lock().unwrap().clone() {
                    result.map(|sources| replace_windows(sources, windows))
                } else {
                    result
                };
                let _ = tx.send(result);
            })
            .map_err(|e| Error(e.to_string()))?;
        Ok(Self(rx))
    }

    pub fn poll(&self) -> Option<Result<Vec<Source>, Error>> {
        match self.0.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err(Error("desktop source worker stopped".into())))
            }
        }
    }
}

pub use apps::InstalledApp;

/// アプリの一覧の取得。アイコンを読み込むため時間を要する。フレームループで待機しない。
pub struct InstalledApps(apps::InstalledApps);

impl InstalledApps {
    pub fn refresh() -> Result<Self, Error> {
        // 一覧を開いた利用者が最初のアプリを押すまでに、コンポジタを起動しておく（Linux）。
        #[cfg(target_os = "linux")]
        linux::embedded::warm_up();
        Ok(Self(
            apps::InstalledApps::refresh().map_err(|e| Error(e.0))?,
        ))
    }

    pub fn poll(&self) -> Option<Result<Vec<InstalledApp>, Error>> {
        self.0.poll().map(|r| r.map_err(|e| Error(e.0)))
    }
}

/// アプリ（[`InstalledApp::id`] と同じ ID）のスタートメニューのアイコン（64px）。シェルに問い合わせて待機するため、
/// フレームループでは呼び出さない。
pub fn app_icon(id: &str) -> Option<Icon> {
    apps::app_icon(id)
}

/// アプリ（[`InstalledApp::id`] と同じ ID）の名前・実行ファイル名・アイコン。一覧（[`InstalledApps`]）に無いアプリは `None`。
/// Linux では `.desktop` ファイルから引き、ファイル名に一致しなければ `StartupWMClass` か名前が `id` に一致するものを返す。
/// シェルへの問い合わせやファイルの読み込みで待機するため、フレームループでは呼び出さない。
pub fn installed_app(id: &str) -> Option<InstalledApp> {
    apps::installed_app(id)
}

/// `.desktop` の `Icon` と同じ形式の値（画像の絶対パス、またはアイコン名）が指す画像（64px 以内）。Linux 以外では `None`。
/// ファイルの読み込みで待機するため、フレームループでは呼び出さない。
pub fn themed_icon(value: &str) -> Option<Icon> {
    apps::themed_icon(value)
}

/// プロセス `pid` が、文字や項目を送れるウィンドウを持つか。OpenXR のゲームの候補（ランタイムのライブラリを読み込んでいる
/// プロセス。ほかのオーバーレイも含む）を、ウィンドウを持つものに絞るために使う。Linux の sway と Hyprland への
/// 問い合わせはワーカーが行い、ここではその結果を返すため、呼び出しは待たない。照会が終わっていないときは
/// `None` を返すため、呼び出し側は未確認の候補がある間、候補を確定しないこと。
pub fn window_presence(pid: u32) -> Option<bool> {
    #[cfg(windows)]
    return Some(windows::main_window(pid).is_some());
    #[cfg(target_os = "linux")]
    return linux::text::window_presence(pid);
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = pid;
        Some(false)
    }
}

/// 離した後の候補全体を、キャッシュを使わずに照会する。
#[derive(Debug)]
pub struct WindowQuery {
    #[cfg(target_os = "linux")]
    candidates: Vec<u32>,
    #[cfg(target_os = "linux")]
    result: mpsc::Receiver<Option<u32>>,
}

impl WindowQuery {
    /// `None` は照会中、`Some(None)` は一意に確定できなかったことを表す。
    pub fn poll_for(query: &mut Option<Self>, candidates: &[u32]) -> Option<Option<u32>> {
        #[cfg(target_os = "linux")]
        {
            if query.as_ref().is_some_and(|q| q.candidates != candidates) {
                return Some(None);
            }
            if query.is_none() {
                let candidates = candidates.to_vec();
                let checked = candidates.clone();
                let (send, result) = mpsc::channel();
                if let Err(error) = std::thread::Builder::new()
                    .name("forward-window-check".into())
                    .spawn(move || {
                        let _ = send.send(linux::text::unique_window_pid(&checked));
                    })
                {
                    logger::warn!("cannot query forwarding windows", error = error);
                    return Some(None);
                }
                *query = Some(Self { candidates, result });
            }
            match query.as_ref()?.result.try_recv() {
                Ok(pid) => Some(pid),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => Some(None),
            }
        }
        #[cfg(windows)]
        {
            let _ = query;
            Some(windows::unique_window_pid(candidates))
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            let _ = (query, candidates);
            Some(None)
        }
    }
}

/// アプリ（[`InstalledApp::id`] と同じ ID）を起動する（アプリの起動完了は待たない）。どのスレッドからでも呼び出せる。
/// Linux では、アプリを内蔵コンポジタへ接続させる（ウィンドウは取得元の一覧に [`SourceKind::Window`] で出る）。
pub fn launch(id: &str) -> Result<(), Error> {
    #[cfg(windows)]
    return apps::launch(id).map_err(|e| Error(e.0));
    #[cfg(target_os = "linux")]
    return linux::apps::launch(id);
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = id;
        Err(Error(
            "launching apps is not available on this platform yet".into(),
        ))
    }
}

/// `apps` のうち、内蔵コンポジタの外（デスクトップ）ですでに動いているアプリの ID。Linux では、すでに動いているアプリを
/// このプロセスから起動すると、新しいウィンドウがデスクトップ側に開く（ブラウザー、Kate など）。プロセスを調べるので、
/// フレームループでは呼び出さない。他の OS では空（デスクトップのウィンドウをそのまま映す）。
pub fn apps_running_outside(apps: &[InstalledApp]) -> std::collections::HashSet<String> {
    #[cfg(target_os = "linux")]
    return linux::apps::running_outside(apps);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = apps;
        std::collections::HashSet::new()
    }
}

/// このプロセスが起動したアプリのウィンドウ（Linux の内蔵コンポジタのもの。ダイアログは含まない）。取得元の一覧
/// （[`Sources::refresh`]）と違い、画面を調べないので速い。他の OS では空。
pub fn embedded_windows() -> Vec<Source> {
    #[cfg(target_os = "linux")]
    return linux::embedded_windows();
    #[cfg(not(target_os = "linux"))]
    Vec::new()
}

/// [`embedded_windows`] を持つ OS か（内蔵コンポジタでアプリのウィンドウを動かせる OS。今は Linux）。持たない OS では、
/// ウィンドウの出入りを見張る必要がない。
pub fn embedded_windows_supported() -> bool {
    cfg!(target_os = "linux")
}

/// [`embedded_windows`] が変わった回数（ウィンドウの出入りとタイトルの変化）。変わったときだけ取り直せばよい。
pub fn embedded_windows_changed() -> u64 {
    #[cfg(target_os = "linux")]
    return linux::embedded_windows_changed();
    #[cfg(not(target_os = "linux"))]
    0
}

/// 内蔵コンポジタのソケットの名前（アプリの `WAYLAND_DISPLAY` に渡す値）。始まっていなければ始める。
/// [`launch`] で起動したアプリはここへ接続し、そのウィンドウは取得元の一覧に [`SourceKind::Window`] で出る。
#[cfg(target_os = "linux")]
pub fn embedded_display() -> Result<String, Error> {
    Ok(linux::embedded::shared()?.socket().to_owned())
}

/// 内蔵コンポジタに IME をつなぐ接続。この接続のクライアントだけが、input-method-v2 と仮想キーボードを
/// 使える。ホストで動いている fcitx5 は、コンポジタが始まるときに自動でつなぐ。
#[cfg(target_os = "linux")]
pub fn embedded_input_method() -> Result<std::os::unix::net::UnixStream, Error> {
    linux::embedded::connect_input_method()
}

/// 内蔵コンポジタで、ウィンドウを出しているアプリ。このプロセスに画面の出力を頼るので、終了する前に終了
/// させる。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbeddedApp {
    /// 終了の操作（[`close_embedded_app`] など）に使う識別子。
    pub id: String,
    pub name: String,
    pub icon: Option<Icon>,
    /// アプリが出しているダイアログの数。閉じるよう頼んだ後に増えたら、保存の確認などで閉じるのを拒んでいる。
    pub dialogs: usize,
}

/// [`EmbeddedApp`] の一覧（最初のウィンドウが出た順）。コンポジタが始まっていないときと、他の OS では空。
pub fn embedded_apps() -> Vec<EmbeddedApp> {
    #[cfg(target_os = "linux")]
    return linux::embedded::apps();
    #[cfg(not(target_os = "linux"))]
    Vec::new()
}

/// アプリ（[`EmbeddedApp::id`]）の全ウィンドウを閉じるよう頼む。保存の確認などで閉じないことがある。
pub fn close_embedded_app(id: &str) {
    #[cfg(target_os = "linux")]
    linux::embedded::close_app(id);
    #[cfg(not(target_os = "linux"))]
    let _ = id;
}

/// アプリ（[`EmbeddedApp::id`]）のプロセスに終了を求める（SIGTERM）。`force` なら強制的に終了させる（SIGKILL）。
/// 保存していない内容は失われる。
pub fn terminate_embedded_app(id: &str, force: bool) {
    #[cfg(target_os = "linux")]
    linux::embedded::terminate_app(id, force);
    #[cfg(not(target_os = "linux"))]
    let _ = (id, force);
}

/// このプロセスが終了する前に、コンポジタに依存するアプリを終了させる。閉じるよう頼み、残ったプロセスには SIGTERM を送る
/// （強制終了はしない）。アプリが終了するまで最大 8 秒、呼び出し元のスレッドを止める。依存するアプリが無ければ
/// すぐ戻る。
pub fn shutdown_embedded_apps() {
    #[cfg(target_os = "linux")]
    linux::embedded::shutdown();
}

/// 終了のシグナル（SIGINT、SIGTERM、SIGHUP）を受けても直ちに終了せず、[`termination_requested`] で知らせる。
/// 呼び出し側は [`shutdown_embedded_apps`] を呼んでから終了する。Linux 以外では何もしない。
pub fn handle_termination_signals() {
    #[cfg(target_os = "linux")]
    linux::embedded::handle_termination_signals();
}

/// 終了のシグナルを受けた（[`handle_termination_signals`]）。
pub fn termination_requested() -> bool {
    #[cfg(target_os = "linux")]
    return linux::embedded::termination_requested();
    #[cfg(not(target_os = "linux"))]
    false
}

/// OS キーボードの宛先が内蔵コンポジタのウィンドウか（そのウィンドウにキーボードのフォーカスがある）。
pub fn embedded_focused() -> bool {
    #[cfg(target_os = "linux")]
    return compositor::focused().is_some();
    #[cfg(not(target_os = "linux"))]
    false
}

/// 内蔵コンポジタの X11 のアプリが使う X ディスプレイ（`:10` など）。
pub fn embedded_x11_display() -> Option<String> {
    #[cfg(target_os = "linux")]
    return compositor::x11_display();
    #[cfg(not(target_os = "linux"))]
    None
}

/// 仮想キーボードから OS の入力先へキーと文字列を送る監視役（`os::keyboard`）。Linux では表示サーバーとの接続
/// （portal では画面の配信と同じセッション）を使って送るため、ここで作る。接続は監視のスレッドで最初に行う。
pub fn os_keyboard() -> os::keyboard::Watcher {
    #[cfg(target_os = "linux")]
    return os::keyboard::Watcher::with_host(linux::keyboard());
    #[cfg(not(target_os = "linux"))]
    os::keyboard::Watcher::new()
}

/// 中身をファイルにして渡すときに書き出すフォルダ。受け取った側が後で読むので消さず、最近のフォルダーだけを残す。
/// 利用者ごとのアプリ用ディレクトリを使う。Linux では利用者専用の実行時ディレクトリを優先する。
/// フォルダーは排他的に作るため、再起動後に連番が戻っても既存のフォルダーを再利用しない。
pub(crate) fn drop_folder() -> Option<std::path::PathBuf> {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    #[cfg(target_os = "linux")]
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute() && own_dir(path))
    {
        let base = runtime.join(os::app().id);
        ensure_drop_root(&base)?;
        return drop_folder_in(&base, &NEXT);
    }

    let base = os::data_dir()?;
    std::fs::create_dir_all(base.parent()?).ok()?;
    match create_drop_dir(&base) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && own_dir(&base) => {}
        Err(_) => return None,
    }
    drop_folder_in(&base, &NEXT)
}

/// 書き出し用フォルダーの親の名前。旧ビルドは `<識別子>-drop` を初回の書き出しで丸ごと消すため、名前を分ける
/// （戻した旧ビルドや並行して動く旧ビルドに、新しいビルドのパスを消させない）。
pub(crate) fn drop_root_name() -> String {
    format!("{}-drop-v2", os::app().id)
}

/// `base` の下の [`drop_root_name`] に、未使用の番号のフォルダーを排他的に作る。
fn drop_folder_in(
    base: &std::path::Path,
    next: &std::sync::atomic::AtomicU32,
) -> Option<std::path::PathBuf> {
    let root = base.join(drop_root_name());
    ensure_drop_root(&root)?;
    loop {
        let folder = root.join(next.fetch_add(1, Ordering::Relaxed).to_string());
        match create_drop_dir(&folder) {
            Ok(()) => {
                sweep_drop_folders(&root, &folder);
                return Some(folder);
            }
            // 再起動後など、同じ番号が既にあるときは次の番号を試す（既存の中身を上書きしない）。
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return None,
        }
    }
}

/// 書き出し用フォルダーの親を作る。既にあるときは、リンクではなく現在の利用者のフォルダーであることを確かめる。
fn ensure_drop_root(root: &std::path::Path) -> Option<()> {
    match create_drop_dir(root) {
        Ok(()) => Some(()),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && own_dir(root) => {
            #[cfg(target_os = "linux")]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let _ = std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o700));
            }
            Some(())
        }
        _ => None,
    }
}

/// フォルダーを一つ作る。Linux では現在の利用者だけが入れる権限にする。
fn create_drop_dir(path: &std::path::Path) -> std::io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        std::fs::DirBuilder::new().mode(0o700).create(path)
    }
    #[cfg(not(target_os = "linux"))]
    std::fs::create_dir(path)
}

/// `path` がリンクではなく、現在の利用者のフォルダーか。確かめられないときは偽。
fn own_dir(path: &std::path::Path) -> bool {
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return false;
    };
    let file_type = metadata.file_type();
    if file_type.is_symlink() || !file_type.is_dir() {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt as _;
        // SAFETY: ユーザー番号を読むだけである。
        if metadata.uid() != unsafe { libc::geteuid() } {
            return false;
        }
    }
    true
}

/// 書き出し用フォルダーのうち、最近の数件より古いものを消す（セッション中にも積み上げない）。
fn sweep_drop_folders(root: &std::path::Path, keep: &std::path::Path) {
    const KEEP: usize = 32;
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let mut folders: Vec<(std::time::SystemTime, std::path::PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            // 連番のフォルダーだけを対象にする（ほかのファイルには触らない）。
            path.file_name()?.to_str()?.parse::<u32>().ok()?;
            if path == keep {
                return None;
            }
            // リンクや、現在の利用者でないフォルダーは消さない。
            let file_type = entry.file_type().ok()?;
            if file_type.is_symlink() || !file_type.is_dir() || !own_dir(&path) {
                return None;
            }
            let modified = entry.metadata().ok()?.modified().ok()?;
            Some((modified, path))
        })
        .collect();
    folders.sort_by_key(|(time, _)| std::cmp::Reverse(*time));
    for (_, path) in folders.into_iter().skip(KEEP) {
        let _ = std::fs::remove_dir_all(path);
    }
}

/// `items` を、名前に `query` を含むもの（大文字小文字を区別しない）に絞る。空なら全部。
pub fn matching<'a, T>(items: &'a [T], name: impl Fn(&T) -> &str, query: &str) -> Vec<&'a T> {
    let query = query.trim().to_lowercase();
    items
        .iter()
        .filter(|i| query.is_empty() || name(i).to_lowercase().contains(&query))
        .collect()
}

#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
enum Input {
    Touch(Touch),
    Button(Touch, Button),
    Scroll {
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
    },
    /// 押したまま、別の取得元の上へ操作する（[`Stream::drag_to`]）。
    Over(Touch, Source),
    /// 押したまま、プロセスのウィンドウへ運んで離す（[`Stream::drop_into`]）。
    DropInto(Touch, u32),
    /// 取得元のウィンドウを前に出してフォーカスする（[`Stream::focus`]）。
    Focus,
    Minimize,
    /// 取得元のウィンドウを閉じるようアプリに頼む（[`Stream::close`]）。
    Close,
    /// 取得元のウィンドウの大きさを変える（[`Stream::resize`]）。
    Resize(u32, u32),
    /// 前後の入力と順序を保って、ワーカーで実行する（[`Stream::run_in_order`]）。
    Run(Box<dyn FnOnce() + Send>),
    /// 前後の入力と順序を保って実行し、`false` なら配信を止める（[`Stream::run_in_order_or_stop`]）。
    RunOrStop(Box<dyn FnOnce() -> bool + Send>),
    /// 前後の入力と順序を保って確かめ、`false` なら接点 `id` の入力を、その接点が終わるまで捨てる（[`Stream::gate`]）。
    Gate(u32, Box<dyn FnOnce() -> bool + Send>),
    Frame,
}

impl Input {
    /// 接点の入力なら、その接点。運んで離す入力（[`Input::DropInto`]）は、接点を終える入力として返す。
    fn touch(&self) -> Option<Touch> {
        match self {
            Input::Touch(touch) | Input::Button(touch, _) | Input::Over(touch, _) => Some(*touch),
            Input::DropInto(touch, _) => Some(Touch {
                phase: TouchPhase::Up,
                ..*touch
            }),
            _ => None,
        }
    }
}

/// OS からのフレーム到着でワーカーを起こす。通知は一つだけ溜め、タッチの入る余地を潰さない。
#[derive(Clone)]
struct Wake {
    tx: SyncSender<Input>,
    pending: Arc<AtomicBool>,
    /// 配信の状態の出口（開始前に [`Self::ask`] で許可待ちを知らせる）。
    update: Arc<Mutex<Option<Update>>>,
    asked: Arc<AtomicBool>,
    /// 取り込みが閉じられた（確認画面の待ちを終えた後に、次の確認画面を出さないため）。
    stop: Arc<AtomicBool>,
}

impl Wake {
    #[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
    fn wake(&self) {
        if !self.pending.swap(true, Ordering::AcqRel) {
            let _ = self.tx.try_send(Input::Frame);
        }
    }

    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    /// 取り込みが閉じられていなければ `f` を行う。行っている間は閉じる側（[`Stream`] の破棄）が待つので、閉じた後に
    /// `f` が行われることはない。
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fn unless_stopped<T>(&self, f: impl FnOnce() -> T) -> Option<T> {
        let _guard = self.update.lock().unwrap_or_else(|e| e.into_inner());
        (!self.stopped()).then(f)
    }

    /// 取り込みを開始する前に、OS の確認画面で許可を待っていることを知らせる（[`Status::Permission`]）。
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fn ask(&self) {
        if !self.asked.swap(true, Ordering::AcqRel) {
            *self.update.lock().unwrap() = Some(Update {
                status: Status::Permission,
                frame: None,
            });
        }
    }
}

#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
trait Session {
    fn frame(&mut self) -> Result<Option<Frame>, Error>;
    /// 一時停止中（[`Stream::set_paused`]）と次の取得を待つ間に、`frame` の代わりに呼ぶ。読み戻さずに最新の画像だけ持ち、再開したらそれを返す。
    fn skip(&mut self) -> Result<(), Error> {
        Ok(())
    }
    fn touch(&mut self, touch: Touch) -> Result<(), Error>;
    fn button(&mut self, touch: Touch, _button: Button) -> Result<(), Error> {
        self.touch(touch)
    }
    fn scroll(&mut self, _x: f32, _y: f32, _dx: f32, _dy: f32) -> Result<(), Error> {
        Ok(())
    }
    /// この取得元で押した接点を、取得元 `onto` の上の位置で動かす・離す。届けられない場合は解放時に取り消す。
    fn touch_over(&mut self, touch: Touch, _onto: &Source) -> Result<(), Error> {
        if touch.phase == TouchPhase::Up {
            return self.touch(Touch {
                phase: TouchPhase::Cancel,
                ..touch
            });
        }
        Ok(())
    }
    /// この取得元で押した接点を、プロセス `pid` のウィンドウの上へ運んで離す。項目を運べる（[`Selection::item`]）
    /// バックエンドだけが実装する。
    fn drop_into(&mut self, _touch: Touch, _pid: u32) -> Result<(), Error> {
        Ok(())
    }
    fn heartbeat(&mut self) -> Result<(), Error> {
        Ok(())
    }
    /// 取得元のウィンドウを前に出してフォーカスする（画面は何もしない）。
    fn focus(&mut self) -> Result<(), Error> {
        Ok(())
    }
    fn minimize(&mut self) -> Result<(), Error> {
        Ok(())
    }
    /// 取得元のウィンドウを閉じるようアプリに頼む（[`Capabilities::close`]）。
    fn close(&mut self) -> Result<(), Error> {
        Ok(())
    }
    /// 取得元のウィンドウの大きさ（画素）を変える（[`Capabilities::resize`]）。
    fn resize(&mut self, _width: u32, _height: u32) -> Result<(), Error> {
        Ok(())
    }
    fn minimized(&self) -> bool {
        false
    }
    fn closed(&self) -> bool {
        false
    }
    /// 取得元のウィンドウの大きさの範囲（分かる場合だけ）。
    fn size_limits(&self) -> Option<SizeLimits> {
        None
    }
    /// 今の OS のカーソル（隠れていれば `None`）。変わっていなければ同じ `Arc` を返す。
    fn cursor(&mut self) -> Option<Arc<Cursor>> {
        None
    }
    /// OS のポインタの位置（取り込み元の左上原点、0〜1。取り込み元の外や、表示サーバーが知らせなければ `None`）。
    fn pointer(&mut self) -> Option<(f32, f32)> {
        None
    }

    /// 取得元の手前に出ているメニュー（[`Popup`]。手前のものから順に）。
    fn popups(&mut self) -> Vec<Popup> {
        Vec::new()
    }
}

/// 型を消したセッション（Linux は方式ごとの実装を `Box<dyn Session>` にする）。[`Session`] にメソッドを追加したら、
/// ここにも転送を加える（加えなければ、中身ではなく既定の実装が呼ばれる）。
impl<S: Session + ?Sized> Session for Box<S> {
    fn frame(&mut self) -> Result<Option<Frame>, Error> {
        (**self).frame()
    }
    fn skip(&mut self) -> Result<(), Error> {
        (**self).skip()
    }
    fn touch(&mut self, touch: Touch) -> Result<(), Error> {
        (**self).touch(touch)
    }
    fn button(&mut self, touch: Touch, button: Button) -> Result<(), Error> {
        (**self).button(touch, button)
    }
    fn scroll(&mut self, x: f32, y: f32, dx: f32, dy: f32) -> Result<(), Error> {
        (**self).scroll(x, y, dx, dy)
    }
    fn touch_over(&mut self, touch: Touch, onto: &Source) -> Result<(), Error> {
        (**self).touch_over(touch, onto)
    }
    fn drop_into(&mut self, touch: Touch, pid: u32) -> Result<(), Error> {
        (**self).drop_into(touch, pid)
    }
    fn heartbeat(&mut self) -> Result<(), Error> {
        (**self).heartbeat()
    }
    fn focus(&mut self) -> Result<(), Error> {
        (**self).focus()
    }
    fn minimize(&mut self) -> Result<(), Error> {
        (**self).minimize()
    }
    fn close(&mut self) -> Result<(), Error> {
        (**self).close()
    }
    fn resize(&mut self, width: u32, height: u32) -> Result<(), Error> {
        (**self).resize(width, height)
    }
    fn minimized(&self) -> bool {
        (**self).minimized()
    }
    fn closed(&self) -> bool {
        (**self).closed()
    }
    fn size_limits(&self) -> Option<SizeLimits> {
        (**self).size_limits()
    }
    fn cursor(&mut self) -> Option<Arc<Cursor>> {
        (**self).cursor()
    }
    fn pointer(&mut self) -> Option<(f32, f32)> {
        (**self).pointer()
    }
    fn popups(&mut self) -> Vec<Popup> {
        (**self).popups()
    }
}

/// 最新画像は常に一枚だけ保持し、遅れたフレームを蓄積しない。
/// Drop は停止を通知するだけで、OS 資源の解放はワーカーが行う。
pub struct Stream {
    update: Arc<Mutex<Option<Update>>>,
    input: SyncSender<Input>,
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    /// 貸し出した画像をランタイムが取り込めなかった（[`Self::reject_external`]）。
    rejected: Arc<AtomicBool>,
    /// 取得の間隔の下限（ナノ秒。[`Self::set_min_interval`]）。
    min_interval: Arc<AtomicU64>,
    cursor: Arc<Mutex<Option<Arc<Cursor>>>>,
    pointer: Arc<Mutex<Option<(f32, f32)>>>,
    popups: Arc<Mutex<Arc<[Popup]>>>,
    /// 取得元のウィンドウの大きさの範囲（[`Self::size_limits`]）。
    size_limits: Arc<Mutex<Option<SizeLimits>>>,
    /// ウィンドウを映しているとき、そのウィンドウ（OS のウィンドウ識別子）。画面や特定できないものは `None`。
    window: Option<u64>,
    /// ウィンドウの標準の幅（画素）。これより狭いウィンドウは、パネルも同じ割合で狭くする（Linux の内蔵コンポジタ。
    /// ほかは `None`）。
    standard_width: Option<u32>,
    /// 取得元（[`Self::start_with`] で開いたもの）。
    source: Option<Source>,
    /// 選択部分の読み取りと、ゲームへの貼り付け（[`text`]）。
    text: Arc<dyn text::TextHost>,
    /// 配信ワーカー。破棄するときに終了を待つ（上限付き。待たなければ、ブロックされたワーカーがセッションごと残る）。
    thread: Option<thread::JoinHandle<()>>,
    /// ワーカー終了の通知。送信は、セッションを解放した後の最後に行う。
    finished: Option<Receiver<()>>,
}

/// 接点の維持と停止要求の処理のため、待ちはこれより長くしない。
const POLL: Duration = Duration::from_millis(8);
/// 破棄時にワーカーの終了を待つ上限。許可待ち（portal の確認画面）などで返らないワーカーは切り離し、
/// 呼び出し側（フレームループ）を止めない。切り離したワーカーは、戻ったときにセッションを閉じる。
/// フレーム内で複数の配信を閉じることがあるため、1 回の待ちは小さくする（通常の終了は POLL 間隔で収まる）。
const WORKER_JOIN_TIMEOUT: Duration = Duration::from_millis(20);
/// メニューを調べ直す間隔の上限。FPS を下げていても、メニューが出た・消えた・指している項目が変わったのを遅れずに映す。
const POPUP_INTERVAL: Duration = Duration::from_millis(33);

impl Stream {
    pub fn start(source: Source) -> Result<Self, Error> {
        Self::start_at(source, DEFAULT_FRAME_RATE)
    }

    pub fn start_at(source: Source, frame_rate: u32) -> Result<Self, Error> {
        Self::start_with(source, frame_rate, None)
    }

    /// `import` はランタイムが GPU へ直接取り込める画像（`vr::VrBackend::import_formats`）。取り込めるものは
    /// [`Pixels::External`] で渡し、それ以外は RGBA に並べ替えて渡す。取り込みに失敗した場合は
    /// [`Self::reject_external`] を呼び出す。
    pub fn start_with(
        source: Source,
        frame_rate: u32,
        import: Option<ImportFormats>,
    ) -> Result<Self, Error> {
        Self::start_with_capture(source, frame_rate, import, MonitorCapture::default())
    }

    /// [`Self::start_with`] と同じく配信を始め、Windows のモニターに限り `capture` を使う。
    pub fn start_with_capture(
        source: Source,
        frame_rate: u32,
        import: Option<ImportFormats>,
        capture: MonitorCapture,
    ) -> Result<Self, Error> {
        #[cfg(not(windows))]
        let _ = capture;
        #[cfg(target_os = "linux")]
        {
            let window = (source.kind == SourceKind::Window && source.concrete())
                .then_some(source.target as u64);
            let opened = source.clone();
            let mut portal = linux::PortalRef::default();
            let mut stream = Self::spawn_lending(frame_rate, move |_, wake, lend| {
                let import = import.clone().filter(|_| lend);
                linux::open(opened.clone(), wake, import, &mut portal)
            })?;
            stream.window = window;
            stream.standard_width = window.map(|_| compositor::DEFAULT_SIZE.0 as u32);
            stream.source = Some(source);
            Ok(stream)
        }
        // ponytail: Windows は画像を CPU へ読み戻す。共有テクスチャで渡すなら import を使う。
        #[cfg(windows)]
        {
            let _ = import;
            let window = (source.kind == SourceKind::Window && source.concrete())
                .then_some(source.target as usize as u64);
            let opened = source.clone();
            let mut stream = Self::spawn(frame_rate, move |_, wake| {
                windows::Capture::new(opened, wake, capture)
            })?;
            stream.window = window;
            stream.source = Some(source);
            Ok(stream)
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            let _ = (source, frame_rate, import);
            Err(Error(
                "desktop capture is not available on this platform yet".into(),
            ))
        }
    }

    /// 画像を貸し出さない取り込みを開始する（開き直さない）。
    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    fn spawn<S: Session + 'static>(
        frame_rate: u32,
        open: impl FnOnce(Arc<AtomicBool>, Wake) -> Result<S, Error> + Send + 'static,
    ) -> Result<Self, Error> {
        let mut open = Some(open);
        Self::run(frame_rate, false, move |stop, wake, _| {
            let open = open
                .take()
                .ok_or_else(|| Error("desktop session cannot be reopened".into()))?;
            open(stop, wake)
        })
    }

    /// 画像を貸し出す取り込みを開始する。`open` の最後の引数は、貸し出してよいかを示す。[`Self::reject_external`] の後は、
    /// 貸し出さない指定で開き直す。
    #[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
    fn spawn_lending<S: Session + 'static>(
        frame_rate: u32,
        open: impl FnMut(Arc<AtomicBool>, Wake, bool) -> Result<S, Error> + Send + 'static,
    ) -> Result<Self, Error> {
        Self::run(frame_rate, true, open)
    }

    fn run<S: Session + 'static>(
        frame_rate: u32,
        mut lending: bool,
        mut open: impl FnMut(Arc<AtomicBool>, Wake, bool) -> Result<S, Error> + Send + 'static,
    ) -> Result<Self, Error> {
        if !(1..=MAX_FRAME_RATE).contains(&frame_rate) {
            return Err(Error(format!(
                "desktop frame rate must be between 1 and {MAX_FRAME_RATE}"
            )));
        }
        let rate_interval = Duration::from_secs_f64(1. / f64::from(frame_rate));
        let min_interval = Arc::new(AtomicU64::new(0));
        let floor = min_interval.clone();
        let update = Arc::new(Mutex::new(Some(Update {
            status: Status::Starting,
            frame: None,
        })));
        let stop = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        let pausing = paused.clone();
        let rejected = Arc::new(AtomicBool::new(false));
        let rejecting = rejected.clone();
        let cursor = Arc::new(Mutex::new(None));
        let cursor_out = cursor.clone();
        let pointer = Arc::new(Mutex::new(None));
        let pointer_out = pointer.clone();
        let popups = Arc::new(Mutex::new(Arc::from([])));
        let popups_out = popups.clone();
        let size_limits = Arc::new(Mutex::new(None));
        let size_limits_out = size_limits.clone();
        let (input, rx) = mpsc::sync_channel(64);
        let wake = Wake {
            tx: input.clone(),
            pending: Arc::new(AtomicBool::new(false)),
            update: update.clone(),
            asked: Arc::new(AtomicBool::new(false)),
            stop: stop.clone(),
        };
        let output = update.clone();
        let stopping = stop.clone();
        let (finished_tx, finished_rx) = mpsc::sync_channel(1);
        let joined = thread::Builder::new()
            .name("desktop-stream".into())
            .spawn(move || {
                let result = (|| {
                    let mut session = open(stopping.clone(), wake.clone(), lending)?;
                    // 許可されたら、最初の画像が届くまでは開始中に戻す。
                    if wake.asked.load(Ordering::Acquire) {
                        *output.lock().unwrap() = Some(Update {
                            status: Status::Starting,
                            frame: None,
                        });
                    }
                    let mut next_frame = Instant::now();
                    let mut inputs: Vec<Input> = Vec::new();
                    // 確かめられなかった接点（[`Input::Gate`]）。終わるまで、その接点の入力を捨てる。
                    let mut gated: Vec<u32> = Vec::new();
                    let mut minimized = false;
                    let mut shown = None;
                    let mut shown_popups: Arc<[Popup]> = Arc::from([]);
                    let mut next_popups = Instant::now();
                    while !stopping.load(Ordering::Acquire) {
                        if lending && rejecting.load(Ordering::Acquire) {
                            lending = false;
                            wake.pending.store(false, Ordering::Release);
                            // 代入の前に開くため、前の取り込みは次を開いてから閉じる。
                            session = open(stopping.clone(), wake.clone(), lending)?;
                            next_frame = Instant::now();
                        }
                        let floor = Duration::from_nanos(floor.load(Ordering::Relaxed));
                        let interval = rate_interval.max(floor);
                        if session.minimized() {
                            minimized = true;
                            break;
                        }
                        if session.closed() {
                            break;
                        }
                        // 期限を過ぎていれば到着の通知を待ち、まだなら期限まで待つ。どちらもタッチで起きる。
                        let wait = match next_frame.saturating_duration_since(Instant::now()) {
                            Duration::ZERO => POLL,
                            wait => wait.min(POLL),
                        };
                        let first = match rx.recv_timeout(wait) {
                            Ok(input) => Some(input),
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                            Err(mpsc::RecvTimeoutError::Timeout) => None,
                        };
                        // 溜まったタッチを一度に処理し、同じ接点の連続した移動は最新だけ送る。
                        // 一件ずつだと画像の取得中に移動が溜まり、ポインタが遅れて止まって見え、キューも溢れる。
                        for input in first.into_iter().chain(rx.try_iter()) {
                            match (inputs.last_mut(), input) {
                                (Some(Input::Touch(last)), Input::Touch(touch))
                                    if last.id == touch.id
                                        && last.phase == TouchPhase::Move
                                        && touch.phase == TouchPhase::Move =>
                                {
                                    *last = touch
                                }
                                (Some(Input::Over(last, from)), Input::Over(touch, onto))
                                    if last.id == touch.id
                                        && last.phase == TouchPhase::Move
                                        && touch.phase == TouchPhase::Move
                                        && from.same_target(&onto) =>
                                {
                                    *last = touch
                                }
                                (_, input) => inputs.push(input),
                            }
                        }
                        for input in inputs.drain(..) {
                            // 止めた後は、溜まっていた入力も（[`Stream::run_in_order`] の処理も）実行しない。
                            if stopping.load(Ordering::Acquire) {
                                break;
                            }
                            if let Some(touch) = input.touch()
                                && gated.contains(&touch.id)
                            {
                                if matches!(touch.phase, TouchPhase::Up | TouchPhase::Cancel) {
                                    gated.retain(|&id| id != touch.id);
                                }
                                continue;
                            }
                            match input {
                                Input::Touch(touch) => session.touch(touch)?,
                                Input::Button(touch, button) => session.button(touch, button)?,
                                Input::Scroll { x, y, dx, dy } => session.scroll(x, y, dx, dy)?,
                                Input::Over(touch, onto) => session.touch_over(touch, &onto)?,
                                Input::DropInto(touch, pid) => session.drop_into(touch, pid)?,
                                // 前に出せなくても配信は続ける（操作のときにもう一度前に出す）。
                                Input::Focus => {
                                    let _ = session.focus();
                                }
                                Input::Minimize => session.minimize()?,
                                Input::Close => session.close()?,
                                Input::Resize(width, height) => session.resize(width, height)?,
                                Input::Run(run) => run(),
                                Input::RunOrStop(run) => {
                                    if !run() {
                                        return Err(Error(
                                            "desktop input could not be completed".into(),
                                        ));
                                    }
                                }
                                Input::Gate(id, check) => {
                                    if !check() && !gated.contains(&id) {
                                        gated.push(id);
                                    }
                                }
                                Input::Frame => {}
                            }
                        }
                        session.heartbeat()?;
                        let now_cursor = session.cursor();
                        if now_cursor != shown {
                            shown = now_cursor;
                            *cursor_out.lock().unwrap() = shown.clone();
                        }
                        *pointer_out.lock().unwrap() = session.pointer();
                        *size_limits_out.lock().unwrap() = session.size_limits();
                        if session.minimized() {
                            minimized = true;
                            break;
                        }
                        if pausing.load(Ordering::Acquire) {
                            wake.pending.store(false, Ordering::Release);
                            session.skip()?;
                            continue;
                        }
                        let now = Instant::now();
                        // メニューは映像とは別に取り込む。ウィンドウの中身が変わらず画像が届かない間も、出た・消えたを伝える。
                        if now >= next_popups {
                            next_popups = now + interval.min(POPUP_INTERVAL);
                            let popups = session.popups();
                            if popups[..] != shown_popups[..] {
                                shown_popups = popups.into();
                                *popups_out.lock().unwrap() = shown_popups.clone();
                            }
                        }
                        if now < next_frame {
                            // 2 枚の保持枠が埋まると、OS は後から届いた画像を捨てる。待つ間も最新の 1 枚だけを持つ。
                            session.skip()?;
                            continue;
                        }
                        // 取得の前に下ろし、取得中に届いた画像の通知を落とさない。
                        wake.pending.store(false, Ordering::Release);
                        // 画像が無ければ期限を進めず、到着しだい取る（取り逃しで一周期遅れない）。
                        if let Some(mut frame) = session.frame()? {
                            frame.cost = now.elapsed();
                            // 期限から一定の間隔で進める。取った時刻から数えると、次の画像の到着待ちが毎回足されて
                            // 上限より遅くなる（60 で 48 になっていた）。止まっていた後は今から数え直す。
                            next_frame = (next_frame + interval).max(now);
                            *output.lock().unwrap() = Some(Update {
                                status: Status::Streaming,
                                frame: Some(Arc::new(frame)),
                            });
                        }
                    }
                    Ok::<_, Error>(minimized)
                })();
                *cursor_out.lock().unwrap() = None;
                *pointer_out.lock().unwrap() = None;
                *popups_out.lock().unwrap() = Arc::from([]);
                *output.lock().unwrap() = Some(Update {
                    status: match result {
                        Ok(true) => Status::Minimized,
                        Ok(false) => Status::Closed,
                        Err(error) => Status::Failed(error),
                    },
                    frame: None,
                });
                let _ = finished_tx.send(());
            })
            .map_err(|e| Error(e.to_string()))?;
        Ok(Self {
            update,
            input,
            stop,
            paused,
            rejected,
            min_interval,
            cursor,
            pointer,
            popups,
            size_limits,
            window: None,
            standard_width: None,
            source: None,
            text: Arc::new(text::Os),
            thread: Some(joined),
            finished: Some(finished_rx),
        })
    }

    /// 見えていない間は画像の取得（GPU からの読み戻し）を止める。入力と終了の検知は続ける。
    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Release);
    }

    /// 貸し出した画像（[`Pixels::External`]）をランタイムが取り込めなかったことを伝える。ワーカーは取り込み先を開き直し、
    /// 以後は RGBA で渡す。初めての通知であれば `true`。
    pub fn reject_external(&self) -> bool {
        !self.rejected.swap(true, Ordering::AcqRel)
    }

    /// 取得の間隔を `interval` より短くしない（開始時の上限 FPS の間隔のほうが長ければ、そちらに従う）。
    /// VR の表示より速く取り込んだ画像は、使われないまま次の画像に置き換わる。
    pub fn set_min_interval(&self, interval: Duration) {
        let nanos = u64::try_from(interval.as_nanos()).unwrap_or(u64::MAX);
        self.min_interval.store(nanos, Ordering::Relaxed);
    }

    pub fn poll(&self) -> Option<Update> {
        self.update.try_lock().ok()?.take()
    }

    /// 今の OS のカーソル（隠れている・取れなければ `None`）。
    pub fn cursor(&self) -> Option<Arc<Cursor>> {
        self.cursor.lock().ok()?.clone()
    }

    /// OS のポインタの位置（取り込み元の左上原点、0〜1）。取り込み元の外にある場合や、表示サーバーが位置を
    /// 知らせない場合（Windows、wlroots）は `None`。
    pub fn pointer(&self) -> Option<(f32, f32)> {
        *self.pointer.lock().ok()?
    }

    /// 取得元の手前に出ているメニュー（[`Popup`]。手前のものから順に）。変わっていなければ同じ `Arc` を返す。
    pub fn popups(&self) -> Arc<[Popup]> {
        self.popups
            .lock()
            .map_or_else(|_| Arc::from([]), |p| p.clone())
    }

    pub fn touch(&self, touch: Touch) -> Result<(), Error> {
        self.send(Input::Touch(touch.validated()?))
    }

    pub fn button(&self, touch: Touch, button: Button) -> Result<(), Error> {
        self.send(Input::Button(touch.validated()?, button))
    }

    /// `run` を、先に送った入力の後、後に送る入力の前にワーカーで実行する。配信が終わっていれば実行せずに破棄する。
    pub fn run_in_order(&self, run: impl FnOnce() + Send + 'static) -> Result<(), Error> {
        self.send(Input::Run(Box::new(run)))
    }

    /// [`Self::run_in_order`] と同じ順序で `run` を実行し、`false` なら配信を止める（その後の入力を送らない）。修飾キーを
    /// 離せなかった後のマウス入力に、修飾を付けないように。
    pub fn run_in_order_or_stop(
        &self,
        run: impl FnOnce() -> bool + Send + 'static,
    ) -> Result<(), Error> {
        self.send(Input::RunOrStop(Box::new(run)))
    }

    /// [`Self::run_in_order`] と同じ順序で `check` を実行し、`false` なら接点 `id` のその後の入力（押下・移動・離す）を、
    /// その接点が離れるか取り消されるまで送らない（修飾キーを押せなかったクリックを、修飾なしで送らないように）。
    pub fn gate(
        &self,
        id: u32,
        check: impl FnOnce() -> bool + Send + 'static,
    ) -> Result<(), Error> {
        self.send(Input::Gate(id, Box::new(check)))
    }

    pub fn scroll(&self, x: f32, y: f32, dx: f32, dy: f32) -> Result<(), Error> {
        if ![x, y, dx, dy].iter().all(|v| v.is_finite()) {
            return Err(Error("invalid desktop scroll".into()));
        }
        self.send(Input::Scroll {
            x: reach(x),
            y: reach(y),
            dx,
            dy,
        })
    }

    /// 取得元のウィンドウを前に出してフォーカスする（OS のキーボード・マウスの操作がそのウィンドウへ届くように）。
    /// 前面化はワーカーが行い、待たない。
    pub fn focus(&self) -> Result<(), Error> {
        self.send(Input::Focus)
    }

    /// 取得元の `press`（左上原点、0〜1）を押した所で選択されている部分を読む。結果は受信側に届く。アプリはドラッグ中
    /// には応答しないことがあるので、押した直後に呼ぶ。画面の配信では、OS の入力フォーカスのあるアプリの選択を読む。
    pub fn selection(&self, press: [f32; 2]) -> Receiver<Selection> {
        let (reply, selection) = mpsc::channel();
        self.text.selection(self.source.clone(), press, reply);
        selection
    }

    /// ドラッグ中のアプリが指先に出している絵（Linux の内蔵コンポジタだけが分かる）。待たない。
    pub fn drag_image(&self) -> Option<Icon> {
        self.text.drag_image(self.source.as_ref()?)
    }

    /// アプリがドラッグしている中身が、文字ではなくファイルや画像か。このプロセスから起動した Linux のアプリだけが分かる
    /// （Windows は押した時点の [`Selection::item`] で分かる）。
    pub fn dragging_item(&self) -> bool {
        self.source
            .as_ref()
            .is_some_and(|source| self.text.drag_is_item(source))
    }

    /// この取得元で押した接点を、`onto` の取得元の上の位置 `touch` で動かす・離す。ウィンドウをまたぐドラッグ
    /// ＆ドロップは、アプリと OS（Linux の内蔵コンポジタのウィンドウはコンポジタ）がそのまま行う。
    pub fn drag_to(&self, touch: Touch, onto: &Stream) -> Result<(), Error> {
        match &onto.source {
            Some(source) => self.send(Input::Over(touch.validated()?, source.clone())),
            None => Ok(()),
        }
    }

    /// この取得元で押した接点を、プロセス `pid` のウィンドウへ運んで離す。アプリが始めたドラッグ＆ドロップ（ファイル
    /// など）が、そのウィンドウに落ちる。クリップボードは使わない。
    pub fn drop_into(&self, touch: Touch, pid: u32) -> Result<(), Error> {
        self.send(Input::DropInto(touch.validated()?, pid))
    }

    /// プロセス `pid` のウィンドウを前に出して、`text` を文字の入力として送る。待たない。一時的に
    /// クリップボードを借りて貼り付け、元の中身へ戻す（借りた文字は履歴に残らない）。
    /// 改行は空白にする。
    pub fn type_into(&self, pid: u32, text: &str) {
        self.text.type_text(pid, text.to_owned());
    }

    /// 映しているウィンドウ（画面や特定できないものは `None`）。
    pub fn window(&self) -> Option<u64> {
        self.window
    }

    pub fn minimize(&self) -> Result<(), Error> {
        self.send(Input::Minimize)
    }

    /// 映しているウィンドウを閉じるようアプリに頼む（[`Capabilities::close`] が無ければ何もしない）。保存の確認などで
    /// 閉じないこともある。閉じれば [`Status::Closed`] になる。
    pub fn close(&self) -> Result<(), Error> {
        self.send(Input::Close)
    }

    /// 映しているウィンドウの大きさを `width`×`height` 画素にするようアプリに頼む（[`Capabilities::resize`] が
    /// 無ければ何もしない）。変われば、その大きさの画像が届く。
    pub fn resize(&self, width: u32, height: u32) -> Result<(), Error> {
        self.send(Input::Resize(width, height))
    }

    /// 入力が、OS に 1 つのカーソルを動かすか。Linux の内蔵コンポジタのウィンドウだけは、OS のカーソルを使わない。
    pub fn moves_os_cursor(&self) -> bool {
        cfg!(windows)
            || (self.source.as_ref()).is_none_or(|source| source.kind == SourceKind::Screen)
    }

    /// ウィンドウの標準の幅（画素。分かる場合だけ）。
    pub fn standard_width(&self) -> Option<u32> {
        self.standard_width
    }

    /// 映しているウィンドウの大きさの範囲（分かる場合だけ。Linux の内蔵コンポジタ）。
    pub fn size_limits(&self) -> Option<SizeLimits> {
        *self.size_limits.lock().ok()?
    }

    fn send(&self, input: Input) -> Result<(), Error> {
        self.input.try_send(input).map_err(|e| {
            // 押下・解放を落として操作を続けると接点が残るため、入力詰まりはセッションごと停止する。
            self.stop();
            Error(format!("desktop input delivery failed: {e}"))
        })
    }

    /// 取り込みを閉じる（[`Wake::unless_stopped`] の処理の途中なら、終わるのを待つ）。
    fn stop(&self) {
        let _guard = self.update.lock().unwrap_or_else(|e| e.into_inner());
        self.stop.store(true, Ordering::Release);
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.stop();
        // ワーカーがセッション（D3D 装置、PipeWire、portal セッション）を保持したまま残らないよう終了を待つ。
        // ただし portal の許可待ちのように返らない呼び出しがありうるため、上限を過ぎたら切り離す
        // （呼び出し側を止めない。ワーカーは戻ったときにセッションを閉じる）。
        if let Some(finished) = self.finished.take() {
            let _ = finished.recv_timeout(WORKER_JOIN_TIMEOUT);
        }
        if let Some(thread) = self.thread.take()
            && !thread.is_finished()
        {
            logger::warn!(
                "desktop stream worker did not stop in time; detaching it",
                timeout_ms = WORKER_JOIN_TIMEOUT.as_millis() as u64
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_screen_keeps_windows_and_the_first_screen() {
        let sources = [
            ("LG", SourceKind::Screen),
            ("Notes", SourceKind::Window),
            ("DELL", SourceKind::Screen),
        ]
        .map(|(name, kind)| mock::source(name, kind));
        let names: Vec<_> = one_screen(sources.into())
            .into_iter()
            .map(|s| s.name)
            .collect();
        assert_eq!(names, ["Display 1", "Notes"]);
    }
    use std::time::Instant;

    /// 取り込みの失敗メッセージは理由に分類され、知らないものは `Other`。
    #[test]
    fn failure_messages_are_classified() {
        use failure::*;
        let reason = |m: &str| Error(m.into()).reason();
        assert_eq!(reason(WINDOW_HIDDEN), Reason::WindowUnavailable);
        assert_eq!(reason(WINDOW_MINIMIZED), Reason::WindowUnavailable);
        assert_eq!(reason(UNSUPPORTED), Reason::Unsupported);
        assert_eq!(reason(NO_PIXELS), Reason::NoPixels);
        assert_eq!(reason(INVALID_BOUNDS), Reason::InvalidBounds);
        assert_eq!(reason(D3D_STAGING), Reason::Graphics);
        assert_eq!(reason(NO_DISPLAY_SERVER), Reason::Unsupported);
        assert_eq!(reason(DENIED), Reason::Denied);
        assert_eq!(reason(NOT_SHARED), Reason::NotShared);
        assert_eq!(reason("something else"), Reason::Other);
    }

    /// 検索は名前に含むものに絞り（大文字小文字を区別しない）、空なら全部を残す。
    #[test]
    fn search_keeps_names_containing_the_query() {
        let names = ["Google Chrome", "Spotify", "Steam"];
        let found = |q| {
            matching(&names, |n: &&str| *n, q)
                .into_iter()
                .copied()
                .collect::<Vec<_>>()
        };
        assert_eq!(found(" st "), ["Steam"]);
        assert_eq!(found("O"), ["Google Chrome", "Spotify"]);
        assert_eq!(found(""), names);
    }

    /// 名前 `name`・実行ファイル `app` のウィンドウ（`target` が 0 なら特定のウィンドウを指さない）。
    fn window(name: &str, app: &str, target: isize) -> Source {
        let mut source = mock::with_target(mock::source(name, SourceKind::Window), target);
        source.app = Some(app.into());
        source
    }

    /// 終了の一覧の識別子は app_id（大文字小文字を区別しない）で、app_id の無いウィンドウはウィンドウごとの識別子で照合する。
    #[test]
    fn windows_belong_to_an_embedded_app_id() {
        assert!(window("a", "Editor", 3).belongs_to("editor"));
        assert!(!window("a", "Editor", 3).belongs_to("window-3"));
        let mut unnamed = window("a", "x", 3);
        unnamed.app = None;
        assert!(unnamed.belongs_to("window-3"));
        assert!(!unnamed.belongs_to("window-4"));
    }

    /// 同じアプリかは app_id の大文字小文字を区別せずに見る。アプリが分からないウィンドウは、どれとも同じにならない。
    #[test]
    fn windows_of_the_same_app_match_regardless_of_case() {
        let kate = window("a", "org.kde.kate", 1);
        assert!(kate.same_app(&window("b", "org.kde.Kate", 2)));
        assert!(!kate.same_app(&window("c", "org.kde.kwrite", 3)));
        let mut unknown = window("d", "x", 4);
        unknown.app = None;
        assert!(!unknown.same_app(&unknown.clone()));
        assert!(!kate.same_app(&unknown));
    }

    #[test]
    fn app_key_ignores_case_and_the_exe_suffix() {
        assert_eq!(app_key("Chrome.EXE"), "chrome");
        assert_eq!(app_key("spotify"), "spotify");
    }

    /// 実行ファイル名が分かるアプリは名前で見ず、分からないアプリはウィンドウの名前で見る。画面はどのアプリのものでもない。
    #[test]
    fn app_owns_its_windows() {
        let app = |exe: Option<&str>| InstalledApp {
            name: "Spotify".into(),
            id: "spotify".into(),
            exe: exe.map(Into::into),
            icon: None,
        };
        assert!(window("Song", "Spotify.exe", 1).owned_by(&app(Some("spotify.exe"))));
        assert!(!window("Spotify", "chrome.exe", 1).owned_by(&app(Some("spotify.exe"))));
        assert!(window("Spotify Premium", "store.exe", 1).owned_by(&app(None)));
        assert!(!mock::source("Spotify", SourceKind::Screen).owned_by(&app(None)));
        // Linux の app_id が `.desktop` のファイル名（ID）で、`StartupWMClass` と違うアプリ。
        let kate = InstalledApp {
            name: "Kate".into(),
            id: "org.kde.kate".into(),
            exe: Some("kate".into()),
            icon: None,
        };
        assert!(window("Untitled", "org.kde.kate", 1).owned_by(&kate));
        assert!(window("Untitled", "kate", 1).owned_by(&kate));
        assert!(!window("Kate", "org.kde.kwrite", 1).owned_by(&kate));
    }

    #[test]
    fn replacement_prefers_matching_title_when_an_app_has_multiple_windows() {
        let original = window("Project", "Adobe.exe", 0);
        let other = window("Other", "Adobe.exe", 0);
        let next = window("Project", "adobe.exe", 0);
        assert_eq!(original.replacement(&[other, next.clone()]), Some(next));
    }

    #[test]
    fn replacement_does_not_switch_to_an_unrelated_chrome_window() {
        let original = window("Tab A", "chrome.exe", 0);
        assert_eq!(
            original.replacement(&[window("Tab B", "chrome.exe", 0)]),
            None
        );
    }

    #[test]
    fn replacement_follows_an_adobe_window_across_executables() {
        let original = window("Adobe Photoshop", "AdobeLauncher.exe", 0);
        let next = window("Untitled - Adobe Photoshop", "Photoshop.exe", 0);
        assert_eq!(
            original.replacement(std::slice::from_ref(&next)),
            Some(next)
        );
    }

    #[test]
    fn successor_tracks_a_new_adobe_window_while_the_splash_stays_open() {
        let splash = window("Adobe Photoshop", "Photoshop.exe", 1);
        let previous = window("Another - Adobe Photoshop", "Photoshop.exe", 2);
        let opened = window("Untitled - Adobe Photoshop", "Photoshop.exe", 3);
        assert_eq!(
            splash.successor(
                &[splash.clone(), previous.clone()],
                &[splash.clone(), previous, opened.clone()]
            ),
            Some(opened)
        );
    }

    #[test]
    fn successor_does_not_replace_chrome_with_an_existing_window() {
        let chosen = window("New Tab - Google Chrome", "chrome.exe", 1);
        let other = window("New Tab - Google Chrome", "chrome.exe", 2);
        assert_eq!(
            chosen.successor(&[chosen.clone(), other.clone()], &[chosen.clone(), other]),
            None
        );
    }

    #[test]
    fn converts_padded_bgra_and_preserves_premultiplied_alpha() {
        let frame =
            Frame::from_bgra(1, 2, 8, &[10, 20, 30, 40, 0, 0, 0, 0, 50, 60, 70, 80]).unwrap();
        assert_eq!(frame.rgba().unwrap(), [30, 20, 10, 40, 70, 60, 50, 80]);
        for (w, h, stride, buf) in [
            (0, 1, 4, &[0; 4][..]),
            (1, 0, 4, &[][..]),
            (2, 1, 4, &[0; 8][..]),
            (1, 2, 8, &[0; 8][..]),
        ] {
            assert!(Frame::from_bgra(w, h, stride, buf).is_err());
        }
        assert!(Frame::new(u32::MAX, u32::MAX, vec![]).is_err());
    }

    /// はみ出したメニューを指せるよう取得元の外も受け付けるが、取得元 1 つ分より外は端に留める。
    #[test]
    fn touch_rejects_nonfinite_coordinates_and_unknown_contacts() {
        let touch = Touch {
            id: 0,
            phase: TouchPhase::Down,
            x: -3.0,
            y: 1.5,
        };
        assert_eq!(
            touch.validated().unwrap(),
            Touch {
                x: -1.0,
                y: 1.5,
                ..touch
            }
        );
        assert!(Touch { id: 2, ..touch }.validated().is_err());
        assert!(
            Touch {
                x: f32::NAN,
                ..touch
            }
            .validated()
            .is_err()
        );
        assert!(
            Touch {
                y: f32::INFINITY,
                ..touch
            }
            .validated()
            .is_err()
        );
    }

    #[test]
    fn sweeping_drop_folders_keeps_only_the_recent_numbered_ones() {
        let root =
            std::env::temp_dir().join(format!("desktop-drop-sweep-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        for n in 0..40 {
            std::fs::create_dir_all(root.join(n.to_string())).unwrap();
        }
        std::fs::create_dir_all(root.join("keep-me")).unwrap();
        std::fs::write(root.join("a-file"), b"x").unwrap();
        sweep_drop_folders(&root, &root.join("not-there"));
        let remaining: Vec<String> = std::fs::read_dir(&root)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        let numbered = remaining
            .iter()
            .filter(|n| n.parse::<u32>().is_ok())
            .count();
        assert_eq!(numbered, 32, "{remaining:?}");
        assert!(remaining.iter().any(|n| n == "keep-me"), "{remaining:?}");
        assert!(remaining.iter().any(|n| n == "a-file"), "{remaining:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn drop_folders_are_never_reused_across_restarts() {
        let base = std::env::temp_dir().join(format!(
            "desktop-drop-alloc-test-{}-reuse",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let previous = base.join(drop_root_name()).join("0");
        std::fs::create_dir_all(&previous).unwrap();
        std::fs::write(previous.join("image.png"), b"previous").unwrap();
        let next = std::sync::atomic::AtomicU32::new(0);
        let folder = drop_folder_in(&base, &next).unwrap();
        assert_ne!(folder, previous);
        // 連番を 0 に戻したとき（再起動後）も、既存のフォルダーを再利用しない。
        let restarted = std::sync::atomic::AtomicU32::new(0);
        let again = drop_folder_in(&base, &restarted).unwrap();
        assert_ne!(again, previous);
        assert_ne!(again, folder);
        assert_eq!(
            std::fs::read(previous.join("image.png")).unwrap(),
            b"previous"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn drop_folder_refuses_a_root_that_is_a_file() {
        let base = std::env::temp_dir().join(format!(
            "desktop-drop-alloc-test-{}-file",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(base.join(drop_root_name()), b"not a directory").unwrap();
        let next = std::sync::atomic::AtomicU32::new(0);
        assert_eq!(drop_folder_in(&base, &next), None);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn drop_folder_refuses_a_symlinked_root() {
        let base = std::env::temp_dir().join(format!(
            "desktop-drop-alloc-test-{}-link",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let target = base.join("elsewhere");
        std::fs::create_dir_all(&target).unwrap();
        std::os::unix::fs::symlink(&target, base.join(drop_root_name())).unwrap();
        let next = std::sync::atomic::AtomicU32::new(0);
        assert_eq!(drop_folder_in(&base, &next), None);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn drop_folders_are_private_to_the_user() {
        use std::os::unix::fs::MetadataExt as _;
        let base = std::env::temp_dir().join(format!(
            "desktop-drop-alloc-test-{}-mode",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let next = std::sync::atomic::AtomicU32::new(0);
        let folder = drop_folder_in(&base, &next).unwrap();
        assert_eq!(
            std::fs::metadata(&folder).unwrap().mode() & 0o777,
            0o700,
            "{}",
            folder.display()
        );
        assert_eq!(
            std::fs::metadata(folder.parent().unwrap()).unwrap().mode() & 0o777,
            0o700
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    struct Fake {
        dropped: Arc<AtomicBool>,
        input: SyncSender<Touch>,
        frame: u8,
    }
    impl Drop for Fake {
        fn drop(&mut self) {
            self.dropped.store(true, Ordering::Release);
        }
    }
    impl Session for Fake {
        fn frame(&mut self) -> Result<Option<Frame>, Error> {
            self.frame = self.frame.wrapping_add(1);
            Ok(Some(Frame::new(1, 1, vec![self.frame; 4])?))
        }
        fn touch(&mut self, touch: Touch) -> Result<(), Error> {
            self.input.send(touch).unwrap();
            Ok(())
        }
    }

    #[test]
    fn unsupported_drag_releases_the_source_contact() {
        let (tx, rx) = mpsc::sync_channel(4);
        let mut session = Fake {
            dropped: Arc::new(AtomicBool::new(false)),
            input: tx,
            frame: 0,
        };
        let onto = Source {
            name: "destination".into(),
            kind: SourceKind::Window,
            icon: None,
            app: None,
            floating: false,
            target: 1,
        };
        let touch = Touch {
            id: 0,
            phase: TouchPhase::Move,
            x: 0.5,
            y: 0.5,
        };
        session.touch_over(touch, &onto).unwrap();
        assert!(rx.try_recv().is_err());
        session
            .touch_over(
                Touch {
                    phase: TouchPhase::Up,
                    ..touch
                },
                &onto,
            )
            .unwrap();
        assert_eq!(
            rx.try_recv().unwrap(),
            Touch {
                phase: TouchPhase::Cancel,
                ..touch
            }
        );
    }

    fn until(mut predicate: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while !predicate() {
            assert!(Instant::now() < deadline, "worker timed out");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn worker_delivers_frames_and_touch_and_releases_session_on_drop() {
        let dropped = Arc::new(AtomicBool::new(false));
        let observer = dropped.clone();
        let (tx, rx) = mpsc::sync_channel(4);
        let stream = Stream::spawn(DEFAULT_FRAME_RATE, move |_, _| {
            Ok(Fake {
                dropped,
                input: tx,
                frame: 0,
            })
        })
        .unwrap();
        until(|| stream.poll().is_some_and(|u| u.frame.is_some()));
        let touch = Touch {
            id: 1,
            phase: TouchPhase::Down,
            x: 0.25,
            y: 0.75,
        };
        stream.touch(touch).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), touch);
        drop(stream);
        until(|| observer.load(Ordering::Acquire));
    }

    /// 押したまま配信が終わったとき、セッションを落とすことで接点が解放される。
    /// 実際のセッション（Linux の `Capture` や Windows の `MouseDevice`）は落とすときにボタンを離すため、
    /// ワーカーがセッションを手放すことがその前提になる。
    #[test]
    fn dropping_the_stream_drops_the_session_holding_a_contact() {
        struct Holder {
            pressed: Arc<AtomicBool>,
            released: Arc<AtomicBool>,
            down: bool,
        }
        impl Session for Holder {
            fn frame(&mut self) -> Result<Option<Frame>, Error> {
                Ok(Some(Frame::new(1, 1, vec![0; 4])?))
            }
            fn touch(&mut self, touch: Touch) -> Result<(), Error> {
                if touch.phase == TouchPhase::Down {
                    self.down = true;
                    self.pressed.store(true, Ordering::Release);
                }
                Ok(())
            }
        }
        impl Drop for Holder {
            fn drop(&mut self) {
                if self.down {
                    self.released.store(true, Ordering::Release);
                }
            }
        }
        let pressed = Arc::new(AtomicBool::new(false));
        let released = Arc::new(AtomicBool::new(false));
        let seen_pressed = pressed.clone();
        let seen_released = released.clone();
        let stream = Stream::spawn(DEFAULT_FRAME_RATE, move |_, _| {
            Ok(Holder {
                pressed: seen_pressed.clone(),
                released: seen_released.clone(),
                down: false,
            })
        })
        .unwrap();
        until(|| stream.poll().is_some_and(|u| u.frame.is_some()));
        stream
            .touch(Touch {
                id: 1,
                phase: TouchPhase::Down,
                x: 0.5,
                y: 0.5,
            })
            .unwrap();
        until(|| pressed.load(Ordering::Acquire));
        drop(stream);
        until(|| released.load(Ordering::Acquire));
    }

    /// ブロック中のワーカーが返らなくても、破棄は上限で切り離して戻る（呼び出し側を止めない）。
    /// ワーカーは後で戻ったときにセッションを解放する。
    #[test]
    fn dropping_the_stream_detaches_a_blocked_worker_after_the_timeout() {
        struct Blocking {
            gate: Arc<AtomicBool>,
            entered: Arc<AtomicBool>,
            dropped: Arc<AtomicBool>,
        }
        impl Drop for Blocking {
            fn drop(&mut self) {
                self.dropped.store(true, Ordering::Release);
            }
        }
        impl Session for Blocking {
            fn frame(&mut self) -> Result<Option<Frame>, Error> {
                self.entered.store(true, Ordering::Release);
                while !self.gate.load(Ordering::Acquire) {
                    thread::sleep(Duration::from_millis(1));
                }
                Ok(None)
            }
            fn touch(&mut self, _touch: Touch) -> Result<(), Error> {
                Ok(())
            }
        }
        let gate = Arc::new(AtomicBool::new(false));
        let entered = Arc::new(AtomicBool::new(false));
        let dropped = Arc::new(AtomicBool::new(false));
        let stream = Stream::spawn(DEFAULT_FRAME_RATE, {
            let gate = gate.clone();
            let entered = entered.clone();
            let dropped = dropped.clone();
            move |_, _| {
                Ok(Blocking {
                    gate,
                    entered,
                    dropped,
                })
            }
        })
        .unwrap();
        until(|| entered.load(Ordering::Acquire));
        let dropping = thread::spawn(move || drop(stream));
        // 上限を過ぎれば、ブロックされたまま切り離して戻る。
        let deadline = Instant::now() + Duration::from_secs(3);
        while !dropping.is_finished() {
            assert!(Instant::now() < deadline, "drop must not wait forever");
            thread::sleep(Duration::from_millis(1));
        }
        dropping.join().unwrap();
        assert!(!dropped.load(Ordering::Acquire), "worker is still blocked");
        gate.store(true, Ordering::Release);
        until(|| dropped.load(Ordering::Acquire));
    }

    #[test]
    fn worker_does_not_capture_faster_than_the_minimum_interval() {
        let (tx, _rx) = mpsc::sync_channel(4);
        // 上限は 240 FPS。下限の間隔を 100ms にすると、毎秒 10 枚になる。
        let stream = Stream::spawn(MAX_FRAME_RATE, move |_, _| {
            Ok(Fake {
                dropped: Arc::new(AtomicBool::new(false)),
                input: tx,
                frame: 0,
            })
        })
        .unwrap();
        stream.set_min_interval(Duration::from_millis(100));
        thread::sleep(Duration::from_millis(150));
        stream.poll();
        let started = Instant::now();
        let mut frames = 0;
        while started.elapsed() < Duration::from_millis(600) {
            frames += usize::from(stream.poll().is_some_and(|u| u.frame.is_some()));
            thread::sleep(Duration::from_millis(2));
        }
        assert!((2..=8).contains(&frames), "{frames} frames in 600ms");
    }

    /// ランタイムが画像を取り込めなければ、取り込み先を開き直して以後は貸し出さない。開き直しは 1 回だけで、
    /// 前の取り込みは次を開いてから閉じる（portal のセッションを閉じない）。
    #[test]
    fn a_rejected_image_reopens_the_session_without_lending() {
        type Log = Arc<Mutex<Vec<String>>>;
        struct Lender(bool, Log);
        impl Session for Lender {
            fn frame(&mut self) -> Result<Option<Frame>, Error> {
                Ok(Some(Frame::new(1, 1, vec![u8::from(self.0); 4])?))
            }
            fn touch(&mut self, _: Touch) -> Result<(), Error> {
                Ok(())
            }
        }
        impl Drop for Lender {
            fn drop(&mut self) {
                self.1.lock().unwrap().push(format!("close {}", self.0));
            }
        }
        let log = Log::default();
        let opened = log.clone();
        let stream = Stream::spawn_lending(MAX_FRAME_RATE, move |_, _, lend| {
            opened.lock().unwrap().push(format!("open {lend}"));
            Ok(Lender(lend, opened.clone()))
        })
        .unwrap();
        let shows = |pixel: u8| {
            stream
                .poll()
                .is_some_and(|u| u.frame.is_some_and(|f| f.rgba() == Some(&[pixel; 4])))
        };
        until(|| shows(1));
        assert!(stream.reject_external(), "初めての通知");
        assert!(!stream.reject_external());
        until(|| shows(0));
        assert_eq!(
            *log.lock().unwrap(),
            ["open true", "open false", "close true"]
        );
    }

    /// 型を消したセッション（`Box<dyn Session>`）は、すべてのメソッドを中身に転送する。
    #[test]
    fn a_boxed_session_forwards_every_method() {
        #[derive(Default)]
        struct All(Arc<Mutex<Vec<&'static str>>>);
        impl All {
            fn called(&self, name: &'static str) {
                self.0.lock().unwrap().push(name);
            }
        }
        impl Session for All {
            fn frame(&mut self) -> Result<Option<Frame>, Error> {
                self.called("frame");
                Ok(None)
            }
            fn skip(&mut self) -> Result<(), Error> {
                self.called("skip");
                Ok(())
            }
            fn touch(&mut self, _: Touch) -> Result<(), Error> {
                self.called("touch");
                Ok(())
            }
            fn button(&mut self, _: Touch, _: Button) -> Result<(), Error> {
                self.called("button");
                Ok(())
            }
            fn scroll(&mut self, _: f32, _: f32, _: f32, _: f32) -> Result<(), Error> {
                self.called("scroll");
                Ok(())
            }
            fn touch_over(&mut self, _: Touch, _: &Source) -> Result<(), Error> {
                self.called("touch_over");
                Ok(())
            }
            fn drop_into(&mut self, _: Touch, _: u32) -> Result<(), Error> {
                self.called("drop_into");
                Ok(())
            }
            fn heartbeat(&mut self) -> Result<(), Error> {
                self.called("heartbeat");
                Ok(())
            }
            fn focus(&mut self) -> Result<(), Error> {
                self.called("focus");
                Ok(())
            }
            fn minimize(&mut self) -> Result<(), Error> {
                self.called("minimize");
                Ok(())
            }
            fn minimized(&self) -> bool {
                self.called("minimized");
                true
            }
            fn closed(&self) -> bool {
                self.called("closed");
                true
            }
            fn cursor(&mut self) -> Option<Arc<Cursor>> {
                self.called("cursor");
                None
            }
            fn pointer(&mut self) -> Option<(f32, f32)> {
                self.called("pointer");
                None
            }
            fn popups(&mut self) -> Vec<Popup> {
                self.called("popups");
                Vec::new()
            }
        }
        fn drive(mut s: impl Session) {
            let touch = Touch {
                id: 0,
                phase: TouchPhase::Move,
                x: 0.0,
                y: 0.0,
            };
            s.frame().unwrap();
            s.skip().unwrap();
            s.touch(touch).unwrap();
            s.button(touch, Button::Left).unwrap();
            s.scroll(0.0, 0.0, 0.0, 0.0).unwrap();
            let onto = Source {
                name: String::new(),
                kind: SourceKind::Screen,
                icon: None,
                app: None,
                floating: false,
                target: 1,
            };
            s.touch_over(touch, &onto).unwrap();
            s.drop_into(touch, 1).unwrap();
            s.heartbeat().unwrap();
            s.focus().unwrap();
            s.minimize().unwrap();
            assert!(s.minimized() && s.closed());
            s.cursor();
            s.pointer();
            s.popups();
        }
        let all = All::default();
        let calls = all.0.clone();
        let boxed: Box<dyn Session> = Box::new(all);
        drive(boxed);
        assert_eq!(
            *calls.lock().unwrap(),
            [
                "frame",
                "skip",
                "touch",
                "button",
                "scroll",
                "touch_over",
                "drop_into",
                "heartbeat",
                "focus",
                "minimize",
                "minimized",
                "closed",
                "cursor",
                "pointer",
                "popups"
            ]
        );
    }

    #[test]
    fn paused_worker_skips_frames_until_resumed() {
        let (tx, _rx) = mpsc::sync_channel(4);
        let stream = Stream::spawn(DEFAULT_FRAME_RATE, move |_, _| {
            Ok(Fake {
                dropped: Arc::new(AtomicBool::new(false)),
                input: tx,
                frame: 0,
            })
        })
        .unwrap();
        until(|| stream.poll().is_some_and(|u| u.frame.is_some()));
        stream.set_paused(true);
        // 止める直前に取りかかっていた一枚は届いてよい。
        thread::sleep(Duration::from_millis(100));
        stream.poll();
        thread::sleep(Duration::from_millis(100));
        assert!(stream.poll().is_none());
        stream.set_paused(false);
        until(|| stream.poll().is_some_and(|u| u.frame.is_some()));
    }

    #[test]
    fn worker_delivers_button_and_scroll_in_order() {
        struct Recorder(SyncSender<&'static str>);
        impl Session for Recorder {
            fn frame(&mut self) -> Result<Option<Frame>, Error> {
                Ok(None)
            }
            fn touch(&mut self, _: Touch) -> Result<(), Error> {
                Ok(())
            }
            fn button(&mut self, _: Touch, _: Button) -> Result<(), Error> {
                self.0.send("button").unwrap();
                Ok(())
            }
            fn scroll(&mut self, _: f32, _: f32, _: f32, _: f32) -> Result<(), Error> {
                self.0.send("scroll").unwrap();
                Ok(())
            }
        }
        let (tx, rx) = mpsc::sync_channel(2);
        let stream = Stream::spawn(DEFAULT_FRAME_RATE, move |_, _| Ok(Recorder(tx))).unwrap();
        let touch = Touch {
            id: 1,
            phase: TouchPhase::Down,
            x: 0.5,
            y: 0.5,
        };
        stream.button(touch, Button::Right).unwrap();
        stream.scroll(0.5, 0.5, 0.0, 1.0).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), "button");
        assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), "scroll");
    }

    /// 前に出す頼みはワーカーが取得元のセッションに渡す（メインスレッドは待たない）。
    #[test]
    fn worker_delivers_focus() {
        struct Focus(SyncSender<()>);
        impl Session for Focus {
            fn frame(&mut self) -> Result<Option<Frame>, Error> {
                Ok(None)
            }
            fn touch(&mut self, _: Touch) -> Result<(), Error> {
                Ok(())
            }
            fn focus(&mut self) -> Result<(), Error> {
                self.0.send(()).unwrap();
                Err(Error("refused".into()))
            }
        }
        let (tx, rx) = mpsc::sync_channel(2);
        let stream = Stream::spawn(DEFAULT_FRAME_RATE, move |_, _| Ok(Focus(tx))).unwrap();
        stream.focus().unwrap();
        rx.recv_timeout(Duration::from_secs(3)).unwrap();
        // 前に出せなくても配信は続く。
        stream.focus().unwrap();
        rx.recv_timeout(Duration::from_secs(3)).unwrap();
    }

    /// 映像が届かなくてもメニューは伝え、止まったら消す。
    #[test]
    fn worker_publishes_popups_without_frames_and_clears_them_on_stop() {
        struct Menu;
        impl Session for Menu {
            fn frame(&mut self) -> Result<Option<Frame>, Error> {
                Ok(None)
            }
            fn touch(&mut self, _: Touch) -> Result<(), Error> {
                Ok(())
            }
            fn popups(&mut self) -> Vec<Popup> {
                vec![Popup {
                    id: 7,
                    area: [0.5, 0.5, 0.2, 0.4],
                    image: Icon {
                        width: 1,
                        height: 1,
                        rgba: [9; 4].into(),
                    },
                }]
            }
        }
        let stream = Stream::spawn(DEFAULT_FRAME_RATE, move |_, _| Ok(Menu)).unwrap();
        until(|| stream.popups().first().is_some_and(|p| p.id == 7));
        let first = stream.popups();
        thread::sleep(POPUP_INTERVAL * 2);
        assert!(
            Arc::ptr_eq(&first, &stream.popups()),
            "変わらなければ同じ Arc"
        );
        let popups = stream.popups.clone();
        drop(stream);
        until(|| popups.lock().unwrap().is_empty());
    }

    #[test]
    fn worker_reports_minimized_window_separately_from_closed() {
        struct Window(bool);
        impl Session for Window {
            fn frame(&mut self) -> Result<Option<Frame>, Error> {
                Ok(None)
            }
            fn touch(&mut self, _: Touch) -> Result<(), Error> {
                Ok(())
            }
            fn minimize(&mut self) -> Result<(), Error> {
                self.0 = true;
                Ok(())
            }
            fn minimized(&self) -> bool {
                self.0
            }
        }
        let stream = Stream::spawn(DEFAULT_FRAME_RATE, move |_, _| Ok(Window(false))).unwrap();
        stream.minimize().unwrap();
        until(|| stream.poll().is_some_and(|u| u.status == Status::Minimized));
    }

    #[test]
    fn worker_reports_a_closed_window_instead_of_holding_its_last_frame() {
        struct Closed;
        impl Session for Closed {
            fn frame(&mut self) -> Result<Option<Frame>, Error> {
                Ok(None)
            }
            fn touch(&mut self, _: Touch) -> Result<(), Error> {
                Ok(())
            }
            fn closed(&self) -> bool {
                true
            }
        }
        let stream = Stream::spawn(DEFAULT_FRAME_RATE, move |_, _| Ok(Closed)).unwrap();
        until(|| {
            stream
                .poll()
                .is_some_and(|u| u.status == Status::Closed && u.frame.is_none())
        });
    }

    /// 開始前に OS の確認画面を待つ間は許可待ちを知らせ、許可されたら再試行なしで配信を始める。
    #[test]
    fn worker_reports_waiting_for_permission_then_streams_once_allowed() {
        let (allow, allowed) = mpsc::sync_channel::<()>(1);
        let (tx, _rx) = mpsc::sync_channel(4);
        let stream = Stream::spawn(DEFAULT_FRAME_RATE, move |_, wake| {
            wake.ask();
            allowed.recv().unwrap();
            Ok(Fake {
                dropped: Arc::new(AtomicBool::new(false)),
                input: tx,
                frame: 0,
            })
        })
        .unwrap();
        until(|| {
            stream
                .poll()
                .is_some_and(|u| u.status == Status::Permission)
        });
        thread::sleep(Duration::from_millis(50));
        assert!(stream.poll().is_none(), "still waiting");
        allow.send(()).unwrap();
        until(|| {
            stream
                .poll()
                .is_some_and(|u| u.status == Status::Streaming && u.frame.is_some())
        });
    }

    #[test]
    fn worker_reports_open_failure() {
        let stream = Stream::spawn::<Fake>(DEFAULT_FRAME_RATE, |_, _| {
            Err(Error("permission denied".into()))
        })
        .unwrap();
        until(|| {
            stream
                .poll()
                .is_some_and(|u| u.status == Status::Failed(Error("permission denied".into())))
        });
    }

    #[test]
    fn invalid_frame_rates_do_not_open_an_os_session() {
        for rate in [0, MAX_FRAME_RATE + 1, u32::MAX] {
            assert!(
                Stream::spawn::<Fake>(rate, |_, _| panic!("invalid rate must not open a session"))
                    .is_err()
            );
        }
    }

    #[test]
    fn low_frame_rate_limits_capture_without_delaying_touch() {
        let dropped = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::sync_channel(4);
        let stream = Stream::spawn(1, move |_, _| {
            Ok(Fake {
                dropped,
                input: tx,
                frame: 0,
            })
        })
        .unwrap();
        until(|| stream.poll().is_some_and(|u| u.frame.is_some()));
        let touch = Touch {
            id: 0,
            phase: TouchPhase::Down,
            x: 0.5,
            y: 0.5,
        };
        let sent = Instant::now();
        stream.touch(touch).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_millis(250)).unwrap(), touch);
        assert!(sent.elapsed() < Duration::from_millis(250));
        thread::sleep(Duration::from_millis(80));
        assert!(
            stream.poll().is_none(),
            "1 FPS must not capture a second frame immediately"
        );
        until(|| {
            stream
                .poll()
                .is_some_and(|u| u.frame.is_some_and(|f| f.rgba() == Some(&[2; 4])))
        });
    }

    /// 画像の取得中は止まり、その間に届いたタッチが溜まる。
    struct Busy {
        entered: SyncSender<()>,
        gate: Receiver<()>,
        input: SyncSender<Touch>,
    }
    impl Session for Busy {
        fn frame(&mut self) -> Result<Option<Frame>, Error> {
            let _ = self.entered.try_send(());
            self.gate
                .recv_timeout(Duration::from_secs(3))
                .ok()
                .map(|()| Frame::new(1, 1, vec![0; 4]))
                .transpose()
        }
        fn touch(&mut self, touch: Touch) -> Result<(), Error> {
            self.input.send(touch).unwrap();
            Ok(())
        }
    }

    #[test]
    fn touches_queued_during_capture_are_drained_and_moves_coalesced() {
        let (entered, entering) = mpsc::sync_channel(1);
        let (release, gate) = mpsc::sync_channel(1);
        let (tx, rx) = mpsc::sync_channel(64);
        let stream = Stream::spawn(DEFAULT_FRAME_RATE, move |_, _| {
            Ok(Busy {
                entered,
                gate,
                input: tx,
            })
        })
        .unwrap();
        entering.recv_timeout(Duration::from_secs(3)).unwrap();
        let at = |phase, x| Touch {
            id: 0,
            phase,
            x,
            y: 0.5,
        };
        // 取得中に溜まった移動は、最新の一件にまとめて送る。
        stream.touch(at(TouchPhase::Down, 0.0)).unwrap();
        for i in 1..=60 {
            stream
                .touch(at(TouchPhase::Move, i as f32 / 100.0))
                .unwrap();
        }
        stream.touch(at(TouchPhase::Up, 0.6)).unwrap();
        release.send(()).unwrap();
        let got: Vec<_> = (0..3)
            .map(|_| rx.recv_timeout(Duration::from_secs(3)).unwrap())
            .collect();
        assert_eq!(
            got,
            [
                at(TouchPhase::Down, 0.0),
                at(TouchPhase::Move, 0.6),
                at(TouchPhase::Up, 0.6)
            ]
        );
    }

    struct TouchFailure(Arc<AtomicBool>);
    impl Drop for TouchFailure {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
        }
    }
    impl Session for TouchFailure {
        fn frame(&mut self) -> Result<Option<Frame>, Error> {
            Ok(None)
        }
        fn touch(&mut self, _: Touch) -> Result<(), Error> {
            Err(Error("injection denied".into()))
        }
    }

    #[test]
    fn injection_failure_reports_error_and_releases_the_os_session() {
        let dropped = Arc::new(AtomicBool::new(false));
        let observer = dropped.clone();
        let stream =
            Stream::spawn(DEFAULT_FRAME_RATE, move |_, _| Ok(TouchFailure(dropped))).unwrap();
        stream
            .touch(Touch {
                id: 0,
                phase: TouchPhase::Down,
                x: 0.5,
                y: 0.5,
            })
            .unwrap();
        until(|| {
            stream
                .poll()
                .is_some_and(|u| u.status == Status::Failed(Error("injection denied".into())))
        });
        assert!(observer.load(Ordering::Acquire));
    }

    #[test]
    fn replace_windows_keeps_screens_and_swaps_windows() {
        let screen = mock::with_target(mock::source("Display 1", SourceKind::Screen), 1);
        let old_win = mock::with_target(mock::source("Private", SourceKind::Window), 2);
        let sample_win = mock::with_target(mock::source("Notes", SourceKind::Window), 3);
        let result = replace_windows(vec![screen.clone(), old_win], vec![sample_win.clone()]);
        assert_eq!(result, vec![screen, sample_win]);
    }
}
