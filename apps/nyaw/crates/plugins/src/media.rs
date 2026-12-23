//! 再生中のメディアの API（`nyaw.media`。`media` の権限）と、`ui.image` に出す画像。
//! プラグインは描画とハンドラの中で読み、操作を頼む。ホストは呼ぶ前に今の状態を渡し（[`Snapshot`]）、呼んだ後に頼まれた
//! 操作を行う（[`Call`]）。VM の中からは `App` に触れないため。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{App, Global, RenderImage};
use kernel::subsystems::media;
use kernel::{PanelId, Request};
use mlua::{Table, Value};

use crate::Plugins;
use crate::tree::Images;
use crate::vm::{Shared, Vm};

/// `nyaw.media` を使う権限。
pub const PERMISSION: &str = "media";
/// 1 回の呼び出しで頼める `nyaw.media` の操作の数。
const MEDIA_CALLS: usize = 8;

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

#[derive(Default)]
pub(crate) struct State {
    /// 呼んだ時点の再生中のメディアと、頼まれた操作。
    now: RefCell<Option<Snapshot>>,
    calls: RefCell<Vec<Call>>,
}

/// `media` の権限を宣言したプラグインにだけ、`nyaw.media` を入れる。
pub(crate) fn install(vm: &Vm, nyaw: &Table, permissions: &[String]) -> mlua::Result<()> {
    if !permissions.iter().any(|p| p == PERMISSION) {
        return Ok(());
    }
    nyaw.set("media", vm.media()?)
}

impl Vm {
    /// `nyaw.media`: 再生中のメディアを読み、操作を頼む（操作は呼び終えてからホストが行う）。
    fn media(&self) -> mlua::Result<Table> {
        use media::Command;
        let lua = &self.lua;
        let media = lua.create_table()?;
        let shared = self.shared.clone();
        media.set(
            "current",
            lua.create_function(move |lua, ()| {
                let Some(m) = shared.media.now.borrow().clone() else {
                    return Ok(Value::Nil);
                };
                let now = &m.now;
                let app = lua.create_table()?;
                app.set("name", now.app.name.as_str())?;
                app.set("can_open", m.can_open)?;
                let controls = lua.create_table()?;
                controls.set("play_pause", now.controls.play_pause)?;
                controls.set("next", now.controls.next)?;
                controls.set("previous", now.controls.previous)?;
                controls.set("seek", now.controls.seek && now.duration.is_some())?;
                let t = lua.create_table()?;
                t.set("title", now.title.as_str())?;
                t.set("artist", now.artist.as_str())?;
                t.set("album", now.album.as_str())?;
                t.set("playing", now.playing)?;
                t.set("position", m.position.as_secs_f64())?;
                t.set("duration", now.duration.map(|d| d.as_secs_f64()))?;
                t.set("light", now.light)?;
                t.set("sessions", now.sessions)?;
                t.set("app", app)?;
                t.set("controls", controls)?;
                Ok(Value::Table(t))
            })?,
        )?;
        // 1 回の呼び出しで頼める操作は MEDIA_CALLS 件まで（超えるとエラー）。
        let push = |shared: &Rc<Shared>, call: Call| {
            let mut calls = shared.media.calls.borrow_mut();
            if calls.len() >= MEDIA_CALLS {
                return Err(mlua::Error::runtime(format!(
                    "more than {MEDIA_CALLS} nyaw.media actions in one call"
                )));
            }
            calls.push(call);
            Ok(())
        };
        let simple = [
            ("play_pause", Command::PlayPause),
            ("next", Command::Next),
            ("previous", Command::Previous),
        ];
        for (name, command) in simple {
            let shared = self.shared.clone();
            media.set(
                name,
                lua.create_function(move |_, ()| push(&shared, Call::Command(command)))?,
            )?;
        }
        let shared = self.shared.clone();
        media.set(
            "seek",
            lua.create_function(move |_, seconds: f64| {
                let to = Duration::try_from_secs_f64(seconds)
                    .map_err(|_| mlua::Error::runtime("seconds must be a finite number >= 0"))?;
                push(&shared, Call::Command(Command::Seek(to)))
            })?,
        )?;
        let shared = self.shared.clone();
        media.set(
            "switch",
            lua.create_function(move |_, forward: bool| {
                push(&shared, Call::Command(Command::Switch(forward)))
            })?,
        )?;
        let shared = self.shared.clone();
        media.set(
            "open_app",
            lua.create_function(move |_, ()| push(&shared, Call::OpenApp))?,
        )?;
        Ok(media)
    }

    /// 次の呼び出しで `nyaw.media.current` が返す、再生中のメディア。呼び出しの前に呼び、前の呼び出し（読み込みを含む）で
    /// 頼まれて残った操作を捨てる。操作は、頼んだ呼び出しのものとして扱うためである。
    pub fn set_media(&self, media: Option<Snapshot>) {
        *self.shared.media.now.borrow_mut() = media;
        self.shared.media.calls.borrow_mut().clear();
    }

    /// この呼び出しで頼まれた `nyaw.media` の操作。
    pub fn take_media_calls(&self) -> Vec<Call> {
        std::mem::take(&mut *self.shared.media.calls.borrow_mut())
    }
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

/// プラグイン `key` が `media` の権限を宣言していれば、今の再生中のメディア（呼ぶ前に VM へ渡す）。
pub(crate) fn snapshot_for(key: &str, cx: &mut App) -> Option<Snapshot> {
    uses(key, cx).then(|| snapshot(cx)).flatten()
}

fn uses(key: &str, cx: &App) -> bool {
    cx.try_global::<Plugins>().is_some_and(|plugins| {
        (plugins.list.iter()).any(|p| {
            p.key() == key
                && (p.manifest.as_ref())
                    .is_some_and(|m| m.permissions.iter().any(|p| p == PERMISSION))
        })
    })
}

/// プラグイン `key` が `media` の権限を宣言していれば、`ui.image` に出す画像。
pub(crate) fn images_for(key: &str, cx: &mut App) -> Images {
    if uses(key, cx) {
        images(cx)
    } else {
        Images::default()
    }
}

/// 今の再生中のメディア（何も再生していなければ `None`）。
fn snapshot(cx: &mut App) -> Option<Snapshot> {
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
fn images(cx: &mut App) -> Images {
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
