//! 再生中のメディアの API（`nyaw.media`。`media` の権限）と、`ui.image` に出す画像。
//! プラグインは描画とハンドラの中で読み、操作を頼む。ホストは呼ぶ前に今の状態を渡し（[`Snapshot`]）、呼んだ後に頼まれた
//! 操作を行う（[`Call`]）。VM の中からは `App` に触れないため。

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{App, Global, RenderImage};
use kernel::subsystems::media;
use kernel::{PanelId, Request};

use crate::tree::Images;

/// `nyaw.media` を使う権限。
pub const PERMISSION: &str = "media";

/// プラグインに見せる、呼んだ時点の再生中のメディア。
#[derive(Clone)]
pub struct Snapshot {
    pub now: Arc<media::NowPlaying>,
    /// 呼んだ時点の再生位置（[`media::NowPlaying::position_now`]）。
    pub position: Duration,
    /// アプリのウィンドウを開けるか（ウィンドウがあるか、プレイヤーに前面化を頼める）。
    pub can_open: bool,
}

/// プラグインが頼んだ操作。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Call {
    Command(media::Command),
    /// 再生中のアプリのウィンドウを開く。
    OpenApp,
}

/// 再生中のアプリのウィンドウ（ダッシュボードが探す）。
pub struct AppWindow {
    pub icon: Option<Arc<RenderImage>>,
}

/// 再生中のアプリのウィンドウを探して開く処理。ウィンドウの配信はダッシュボードが持つので、ダッシュボードが入れる
/// （[`set_apps`]）。入っていなければ、ウィンドウは無いものとし、開くときはプレイヤーに前面化を頼む。
pub trait MediaApps {
    /// `app` のウィンドウ。
    fn window(&self, app: &media::App, cx: &mut App) -> Option<AppWindow>;
    /// 再生中のアプリのウィンドウを、パネル `from`（無ければダッシュボード）の隣に開く。
    fn open(&self, from: Option<PanelId>, cx: &mut App);
}

struct Host(Rc<dyn MediaApps>);

impl Global for Host {}

/// 再生中のアプリのウィンドウを探して開く処理を入れる。
pub fn set_apps(apps: impl MediaApps + 'static, cx: &mut App) {
    cx.set_global(Host(Rc::new(apps)));
}

fn host(cx: &App) -> Option<Rc<dyn MediaApps>> {
    cx.try_global::<Host>().map(|h| h.0.clone())
}

fn now(cx: &App) -> Option<Arc<media::NowPlaying>> {
    cx.try_global::<ui::PanelControl>()?.media.clone()
}

/// 今の再生中のメディア（何も再生していなければ `None`）。
pub(crate) fn snapshot(cx: &mut App) -> Option<Snapshot> {
    let now = now(cx)?;
    let window = host(cx).is_some_and(|h| h.window(&now.app, cx).is_some());
    Some(Snapshot {
        position: now.position_now(),
        can_open: window || now.controls.raise,
        now,
    })
}

/// プレイヤーが受け付けると示した操作だけを通す（ダッシュボードの画面が出すのと同じ範囲）。シークは曲の長さに収める。
fn allowed(command: media::Command, m: &media::NowPlaying) -> Option<media::Command> {
    use media::Command::*;
    let c = &m.controls;
    match command {
        PlayPause if c.play_pause => Some(command),
        Next if c.next => Some(command),
        Previous if c.previous => Some(command),
        Seek(to) if c.seek => m.duration.map(|d| Seek(to.min(d))),
        Switch(_) if m.sessions > 1 => Some(command),
        _ => None,
    }
}

/// メディアの操作を、今の再生中のメディアで確かめてから送る。押した後に曲や受け付ける操作が替わっていれば、
/// 今の状態に合わせる（できない操作は送らず、シークは今の曲の長さに収める）。`session` は操作を見せたときのセッションで、
/// 替わっていれば送らない。ダッシュボードの再生中の画面も使う。
pub fn send(session: &media::Session, command: media::Command, cx: &mut App) {
    if let Some(m) = now(cx).filter(|m| m.session == *session)
        && let Some(command) = allowed(command, &m)
    {
        ui::request(Request::Media(m.session.clone(), command), cx)
    }
}

/// 頼まれた操作を行う。`from` は操作したページのパネル（タイマーからなら `None`）。
pub(crate) fn dispatch(calls: Vec<Call>, from: Option<PanelId>, cx: &mut App) {
    for call in calls {
        match call {
            Call::Command(command) => {
                if let Some(m) = now(cx) {
                    send(&m.session, command, cx)
                }
            }
            Call::OpenApp => match host(cx) {
                Some(host) => host.open(from, cx),
                None => {
                    if let Some(m) = now(cx).filter(|m| m.controls.raise) {
                        let raise = Request::Media(m.session.clone(), media::Command::Raise);
                        ui::request(raise, cx)
                    }
                }
            },
        }
    }
}

/// 画像を GPUI の画像にしたもの。元の画像が替わったときだけ作り直す。元の画像を持っておき、同じものかを `Arc` で比べる
/// （位置だけを覚えると、元の画像が解放された後に同じ位置に置かれた別の画像を、同じものと見なしてしまう）。
#[derive(Default)]
struct Cache {
    sources: [Option<Arc<[u8]>>; 3],
    images: Images,
}

impl Global for Cache {}

/// `ui.image` に出す画像。アプリのアイコンが無ければ、ウィンドウのアイコンで代える（デスクトップのアプリ）。
pub(crate) fn images(cx: &mut App) -> Images {
    let Some(m) = now(cx) else {
        return Images::default();
    };
    let source = |i: &Option<media::Image>| i.as_ref().map(|i| i.rgba.clone());
    let sources = [source(&m.art), source(&m.backdrop), source(&m.app.icon)];
    let cache = cx.default_global::<Cache>();
    let same = |a: &Option<Arc<[u8]>>, b: &Option<Arc<[u8]>>| match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    };
    if !(cache.sources.iter().zip(&sources)).all(|(a, b)| same(a, b)) {
        let convert = |i: &Option<media::Image>| {
            i.as_ref()
                .and_then(|i| ui::render_image(i.width, i.height, i.rgba.to_vec()))
        };
        *cache = Cache {
            sources,
            images: Images {
                art: convert(&m.art),
                backdrop: convert(&m.backdrop),
                app_icon: convert(&m.app.icon),
            },
        };
    }
    let mut images = cx.global::<Cache>().images.clone();
    if images.app_icon.is_none() {
        images.app_icon = host(cx)
            .and_then(|h| h.window(&m.app, cx))
            .and_then(|w| w.icon);
    }
    images
}
