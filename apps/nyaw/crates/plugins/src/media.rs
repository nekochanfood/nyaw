//! 再生中のメディアの API（`nyaw.media`。`media` 権限）と、`ui.image` に表示する画像。
//! プラグインは描画とハンドラーの中で読み込み、操作を要求する。ホストは呼び出し前に現在の状態を渡し（[`Snapshot`]）、呼び出し後に
//! 要求された操作を実行する（[`Call`]）。VM 内からは `App` に触れられないため。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{App, Global, RenderImage};
use kernel::subsystems::media;
use kernel::{PanelId, Request};
use mlua::{Function, Table, Value};

use crate::tree::Images;
use crate::vm::{Shared, Vm};
use crate::{Origin, Plugins};

/// 1回の呼び出しで要求できる `nyaw.media` の操作数。
const MEDIA_CALLS: usize = 8;

/// プラグインに見せる、呼んだ時点の再生中のメディア。
#[derive(Clone)]
pub struct Snapshot {
    pub now: Arc<media::NowPlaying>,
    /// 呼んだ時点の再生位置（[`media::NowPlaying::position_now`]）。
    pub position: Duration,
    /// アプリのウィンドウを開けるか（ウィンドウがあるか、プレイヤーに前面化を要求できる）。
    pub can_open: bool,
}

/// プラグインが要求した操作。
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
    /// 再生中のメディアが変わったら呼ぶ関数（`nyaw.media.on_change`）。
    changed: RefCell<Option<Function>>,
}

/// `media` の権限を宣言したプラグインにだけ、`nyaw.media` を入れる。
pub(crate) fn install(vm: &Vm, nyaw: &Table, permissions: &[String]) -> mlua::Result<()> {
    if !permissions.iter().any(|p| p == crate::manifest::MEDIA) {
        return Ok(());
    }
    nyaw.set("media", vm.media()?)
}

impl Vm {
    /// `nyaw.media`: 再生中のメディアを読み、操作を要求する（操作は呼び出し終了後にホストが実行する）。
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
        // 1回の呼び出しで要求できる操作は `MEDIA_CALLS` 件まで（超過するとエラー）。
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
        let shared = self.shared.clone();
        media.set(
            "on_change",
            lua.create_function(move |_, f: Option<Function>| {
                *shared.media.changed.borrow_mut() = f;
                Ok(())
            })?,
        )?;
        Ok(media)
    }

    /// 再生中のメディアが変わったら呼ぶ関数。
    fn media_changed(&self) -> Option<Function> {
        self.shared.media.changed.borrow().clone()
    }

    /// 次の呼び出しで `nyaw.media.current` が返す再生中のメディア。呼び出し前に設定し、前の呼び出し（読み込みを含む）で
    /// 要求されて残った操作を破棄する。操作は要求元の呼び出しのものとして扱うためである。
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

/// 再生中のアプリのウィンドウを探して開く処理。ウィンドウのミラーリングはダッシュボードが持つため、ダッシュボードが登録する
/// （[`set_apps`]）。未登録ならウィンドウは無いものとし、開くときはプレイヤーに前面化を要求する。
pub trait MediaApps {
    /// `app` のウィンドウ。`refresh` なら、古くなった一覧の再取得を要求する（画面に出すときだけ。タイマーなどから呼ぶたびに
    /// 再取得すると、画面を閉じていても一覧を取り続ける）。
    fn window(&self, app: &media::App, refresh: bool, cx: &mut App) -> Option<AppWindow>;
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

/// プラグイン `key` が `media` の権限を宣言していれば、今の再生中のメディア（呼ぶ前に VM へ渡す）。`drawing` は、画面を
/// 描くために呼ぶか。
pub(crate) fn snapshot_for(key: &str, drawing: bool, cx: &mut App) -> Option<Snapshot> {
    uses(key, cx).then(|| snapshot(drawing, cx)).flatten()
}

/// 最後に [`Vm::media_changed`] で伝えた、再生中のメディア。
#[derive(Default)]
struct Told(Option<Arc<media::NowPlaying>>);

impl Global for Told {}

/// 再生中のメディアの変化の監視を始める（2回目以降は何もしない）。
pub(crate) fn follow(cx: &mut App) {
    if cx.has_global::<Told>() {
        return;
    }
    cx.set_global(Told(now(cx)));
    cx.observe_global::<ui::PanelControl>(|cx| {
        let now = now(cx);
        let told = &cx.global::<Told>().0;
        let same = match (told, &now) {
            (Some(a), Some(b)) if Arc::ptr_eq(a, b) => return,
            (Some(a), Some(b)) => {
                a.session == b.session && ui::same_media(told, &now) && !jumped(a, b)
            }
            (a, b) => a.is_none() && b.is_none(),
        };
        cx.global_mut::<Told>().0 = now;
        if !same {
            let keys: Vec<String> = (cx.try_global::<Plugins>().into_iter())
                .flat_map(|plugins| plugins.list.iter().map(|p| p.key()))
                .collect();
            for key in keys {
                changed(&key, cx);
            }
        }
    })
    .detach();
}

/// 再生位置が、そのまま再生を続けた位置から離れたか（シークした）。
fn jumped(before: &media::NowPlaying, after: &media::NowPlaying) -> bool {
    const LEEWAY: Duration = Duration::from_secs(1);
    before.position_now().abs_diff(after.position_now()) > LEEWAY
}

/// プラグイン `key` の `nyaw.media.on_change` の関数を呼ぶ（読み込んだ直後と、再生中のメディアが変わったとき）。
pub(crate) fn changed(key: &str, cx: &mut App) {
    let found = cx.try_global::<Plugins>().and_then(|plugins| {
        let plugin = plugins.list.iter().find(|p| p.key() == key)?;
        Some((plugin.vm.as_ref()?.media_changed()?, plugin.generation))
    });
    if let Some((f, generation)) = found {
        crate::call(key, generation, &f, Value::Nil, None, cx);
    }
}

fn uses(key: &str, cx: &App) -> bool {
    cx.try_global::<Plugins>().is_some_and(|plugins| {
        (plugins.list.iter()).any(|p| {
            p.key() == key
                && (p.manifest.as_ref())
                    .is_some_and(|m| m.permissions.iter().any(|p| p == crate::manifest::MEDIA))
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
fn snapshot(drawing: bool, cx: &mut App) -> Option<Snapshot> {
    let now = now(cx)?;
    let window = host(cx).is_some_and(|h| h.window(&now.app, drawing, cx).is_some());
    Some(Snapshot {
        position: now.position_now(),
        can_open: window || now.controls.raise,
        now,
    })
}

/// プレイヤーが受け付けると示した操作のみを通す（ダッシュボードの画面が表示するのと同じ範囲）。シークは曲の再生時間に収める。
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

/// メディアの操作を、今の再生中のメディアで確認してから送る。描いた後に受け付ける操作や曲が替わっていれば、今の状態に
/// 合わせる（できない操作は送らず、シークは今の曲の長さに収める）。`session` は操作を見せたときの再生元で、替わっていれば
/// 送らない。
fn send(session: &media::Session, command: media::Command, cx: &mut App) {
    if let Some(m) = now(cx).filter(|m| m.session == *session)
        && let Some(command) = allowed(command, &m)
    {
        ui::request(Request::Media(m.session.clone(), command), cx)
    }
}

/// 要求された操作を実行する。`from` は操作した画面（タイマーなどからなら `None` で、操作は無い）。操作は、その画面を描いた
/// ときの再生元に送る。描いた後に替わっていれば、見せていない再生元を操作しないよう、送らない。
pub(crate) fn dispatch(calls: Vec<Call>, from: Option<&Origin>, cx: &mut App) {
    let Some(Origin {
        panel,
        media: Some(session),
    }) = from
    else {
        return;
    };
    for call in calls {
        match call {
            Call::Command(command) => send(session, command, cx),
            Call::OpenApp if now(cx).is_none_or(|m| m.session != *session) => {}
            Call::OpenApp => match host(cx) {
                Some(host) => host.open(Some(*panel), cx),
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

/// 画像を GPUI の画像に変換したもの。元画像が変わったときのみ再生成する。元画像を保持しておき、同一性を `Arc` で比較する
/// （アドレスのみを保持すると、元画像が解放された後に同じ領域に配置された別画像を同一と誤認してしまう）。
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
            .and_then(|h| h.window(&m.app, true, cx))
            .and_then(|w| w.icon);
    }
    images
}
