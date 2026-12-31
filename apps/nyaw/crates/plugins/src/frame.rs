//! `nyaw.frame`: 両手のグリップで出す枠と、その中の画像（`capture` の権限）。枠を出す操作、枠の見た目、音と振動は nyaw が
//! 決め、プラグインには、ユーザーが枠を放して写し取った1枚だけを渡す。
//!
//! 枠を出せるのは、ユーザーがボタンなどを押して始め、そのプラグインの HUD を出している間だけにする。プラグインが両手の操作を
//! 待っていることが、いつも見えるようにするためである。

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use design::cue::Cue;
use gpui::App;
use kernel::audio::Sound;
use kernel::vr::Hand;
use kernel::{Capture, PanelCommand, PanelId};
use mlua::{Function, MetaMethod, Table, UserData, UserDataMethods, Value};
use ui::{PanelControl, commands};

use crate::actions::{Action, tell};
use crate::vm::Vm;
use crate::{Plugins, call, hud};

/// 枠の伸び縮みで刻み音を鳴らす間隔（対角線の長さ。m）と、音の高さを決める対角線の長さの範囲（m）。
const STRETCH_STEP: f32 = 0.06;
const STRETCH_MIN: f32 = 0.07;
const STRETCH_MAX: f32 = 0.8;
/// 枠を確定したときのシャッター音。グリップを放す音より5 dB 大きくした。
const SHUTTER_SOUND: &[u8] = include_bytes!("../assets/shutter.wav");

/// `nyaw.frame.start` に渡された関数。
pub(crate) struct Handlers {
    /// 枠を放して、写し取りが始まった。
    released: Option<Function>,
    /// 写し取った画像（失敗なら理由）。
    image: Function,
}

#[derive(Default)]
pub(crate) struct State {
    /// 枠の中を写し取れるランタイムか（呼ぶ前にホストが渡す）と、変わったら呼ぶ関数。
    available: Cell<bool>,
    changed: RefCell<Option<Function>>,
}

impl State {
    pub(crate) fn set_available(&self, available: bool) {
        self.available.set(available);
    }
}

/// `capture` の権限を宣言したプラグインにだけ、`nyaw.frame` を入れる。
pub(crate) fn install(vm: &Vm, nyaw: &Table, permissions: &[String]) -> mlua::Result<()> {
    if !permissions.iter().any(|p| p == crate::manifest::CAPTURE) {
        return Ok(());
    }
    let lua = &vm.lua;
    let frame = lua.create_table()?;
    let shared = vm.shared.clone();
    let available = lua.create_function(move |_, ()| Ok(shared.frame.available.get()))?;
    frame.set("available", available)?;
    let shared = vm.shared.clone();
    frame.set(
        "on_available",
        lua.create_function(move |_, f: Option<Function>| {
            *shared.frame.changed.borrow_mut() = f;
            Ok(())
        })?,
    )?;
    let shared = vm.shared.clone();
    frame.set(
        "start",
        lua.create_function(move |_, spec: Table| {
            let handlers = Handlers {
                released: spec.get("on_release")?,
                image: spec.get("on_image")?,
            };
            let action = Action::StartFrame(handlers);
            shared
                .actions
                .push(&shared, "nyaw.frame.start", true, action)
        })?,
    )?;
    let shared = vm.shared.clone();
    frame.set(
        "stop",
        lua.create_function(move |_, ()| {
            (shared.actions).push(&shared, "nyaw.frame.stop", false, Action::StopFrame)
        })?,
    )?;
    nyaw.set("frame", frame)
}

/// 写し取った画像。大きいので、メインスレッドの VM には複製せず、`nyaw.worker` に渡すと、計算の VM に
/// `{ width, height, pixels }` として届く（[`crate::worker`]）。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Image {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Arc<Vec<u8>>,
}

impl UserData for Image {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Index, |_, image, key: String| {
            Ok(match key.as_str() {
                "width" => Some(image.width),
                "height" => Some(image.height),
                _ => None,
            })
        });
    }
}

pub(crate) fn available(cx: &App) -> bool {
    (cx.try_global::<PanelControl>()).is_some_and(|c| c.capture_available)
}

/// 枠を使っているプラグイン。同時には1つだけで、後から始めたものに替わる。
pub(crate) struct Running {
    pub(crate) key: String,
    generation: u64,
    handlers: Handlers,
    /// 枠を出せるようにしたか（HUD が開いてから）。
    on: bool,
    /// 出している枠の伸び縮みの段（音を鳴らした段。枠を出していなければ `None`）。
    stretch: Option<i32>,
    /// 写し取りが始まったことを伝えたか。
    released: bool,
}

/// 枠を始める。HUD が無ければ始めない（[`tick`] が、開いたのを見て枠を出せるようにする）。
pub(crate) fn start(key: &str, generation: u64, handlers: Handlers, cx: &mut App) {
    if !hud::exists(key, cx) {
        logger::warn!("nyaw.frame.start needs an open HUD", plugin = key);
        return;
    }
    end(cx);
    cx.global_mut::<Plugins>().frame = Some(Running {
        key: key.to_string(),
        generation,
        handlers,
        on: false,
        stretch: None,
        released: false,
    });
    tick(cx);
}

/// プラグイン `key` が使っている枠を終える。
pub(crate) fn stop(key: &str, cx: &mut App) {
    let running = cx.try_global::<Plugins>().and_then(|p| p.frame.as_ref());
    if running.is_some_and(|r| r.key == key) {
        end(cx);
    }
}

/// 枠を出させず、残った写し取りを捨てる（やめた後に届いた写し取りは渡さない）。
fn end(cx: &mut App) -> Option<Running> {
    let running = cx.global_mut::<Plugins>().frame.take()?;
    cx.default_global::<ui::FrameGesture>().on = false;
    cx.default_global::<PanelControl>().captures.clear();
    Some(running)
}

/// プラグイン `key` を読み込んだ: 写し取れるかを伝える。ランタイムの状態は起動してすぐに決まり、その後は変わらないことが多い
/// ので、変わったときに伝えるだけでは、後から読み込んだプラグインに届かない。
pub(crate) fn loaded(key: &str, cx: &mut App) {
    let found = cx.try_global::<Plugins>().and_then(|plugins| {
        let plugin = plugins.list.iter().find(|p| p.key() == key)?;
        let f = plugin.vm.as_ref()?.shared.frame.changed.borrow().clone()?;
        Some((f, plugin.generation))
    });
    if let Some((f, generation)) = found {
        let now = Value::Boolean(available(cx));
        call(key, generation, &f, now, None, cx);
    }
}

/// 最後に伝えた、写し取れるか。
struct Told(bool);

impl gpui::Global for Told {}

/// フレームループが状態を書き戻すたびに呼ぶ: 写し取れるかの変化、枠の音、写し取りの始まりと結果。
pub(crate) fn tick(cx: &mut App) {
    let now = available(cx);
    let before = cx.try_global::<Told>().map(|t| t.0);
    if before != Some(now) {
        cx.set_global(Told(now));
        if before.is_some() || now {
            tell(|vm| vm.shared.frame.changed.borrow().clone(), now, cx);
        }
    }
    let Some(running) = cx.try_global::<Plugins>().and_then(|p| p.frame.as_ref()) else {
        return;
    };
    let key = running.key.clone();
    let Some(panel) = hud::panel(&key, cx) else {
        // まだ開いていないか、閉じた。
        if !hud::exists(&key, cx) {
            end(cx);
        }
        return;
    };
    if !cx.global::<Plugins>().frame.as_ref().is_some_and(|r| r.on) {
        cx.default_global::<PanelControl>().captures.clear();
        cx.default_global::<ui::FrameGesture>().on = true;
        if let Some(running) = &mut cx.global_mut::<Plugins>().frame {
            running.on = true;
        }
    }
    sound(panel, cx);
    let control = cx.global::<PanelControl>();
    let captured = control.capture_pending || !control.captures.is_empty();
    let Some(running) = &mut cx.global_mut::<Plugins>().frame else {
        return;
    };
    if captured && !std::mem::replace(&mut running.released, true) {
        let (f, generation) = (running.handlers.released.clone(), running.generation);
        let center = cx.default_global::<ui::FrameGesture>().center;
        let shutter = PanelCommand::PlayAtPoint {
            sound: Sound::Wav(SHUTTER_SOUND),
            position: center.unwrap_or_default(),
            pitch: 1.0,
            volume: 1.0,
        };
        commands(panel, [shutter], cx);
        vibrate_both(panel, Cue::Click, 1.0, cx);
        if let Some(f) = f {
            call(&key, generation, &f, Value::Nil, None, cx);
        }
    }
    // 書き込みで取り出すと、この監視がまた呼ばれる。結果があるときだけ取り出す。
    if cx.global::<PanelControl>().captures.is_empty() {
        return;
    }
    let captures = &mut cx.global_mut::<PanelControl>().captures;
    let Some(capture) = std::mem::take(captures).into_iter().next_back() else {
        return;
    };
    if let Some(running) = end(cx) {
        deliver(running, capture, cx);
    }
}

/// 写し取りの結果を渡す。
fn deliver(running: Running, capture: Capture, cx: &mut App) {
    let result = match capture {
        Capture::Image(image) => Ok(Image {
            width: image.width,
            height: image.height,
            pixels: Arc::new(image.rgba),
        }),
        Capture::Unavailable => Err("the runtime cannot capture the frame".to_string()),
        Capture::Failed(e) => Err(e),
    };
    if let Err(e) = &result {
        logger::warn!("cannot capture the frame", plugin = running.key, error = e);
    }
    let f = running.handlers.image;
    let event = move |vm: &Vm| {
        let t = vm.lua.create_table()?;
        match result {
            Ok(image) => t.set("image", image)?,
            Err(e) => t.set("error", e)?,
        }
        Ok(Some((f, Value::Table(t))))
    };
    crate::deliver(&running.key, running.generation, event, cx);
}

/// 枠の伸縮と撮影の音は両手の間から鳴らす: 出したらパネルを掴む音、伸び縮みでスライダーの刻み音（大きいほど高い）、写し
/// 取らずに消えたらパネルを放す音（写し取るときはシャッター音を鳴らす）。段が変わったときだけ鳴らす（鳴らすと
/// `PanelControl` が変わり、この監視がまた呼ばれる）。枠は両手で持つので、音に合わせて両手を振動させる。
fn sound(panel: PanelId, cx: &mut App) {
    let control = cx.global::<PanelControl>();
    let captured = control.capture_pending || !control.captures.is_empty();
    let frame = cx.default_global::<ui::FrameGesture>();
    let size = frame.area.map(|a| a.size);
    let center = frame.center.unwrap_or_default();
    let Some(running) = &mut cx.global_mut::<Plugins>().frame else {
        return;
    };
    let step = size.map(|s| (s.length() / STRETCH_STEP) as i32);
    let sound = match (running.stretch, step) {
        (None, Some(_)) => {
            let hold = PanelCommand::Play(Sound::Wav(ui::HOLD_SOUND), false);
            Some((hold, Cue::Grab, 1.0))
        }
        (Some(before), Some(now)) if before != now => {
            let t = size.map_or(0.0, |s| {
                (s.length() - STRETCH_MIN) / (STRETCH_MAX - STRETCH_MIN)
            });
            // スライダーと同じく、真ん中が等速で、両端で半オクターブずつ。
            let pitch = (t.clamp(0.0, 1.0) - 0.5).exp2();
            let tick = PanelCommand::PlayAtPoint {
                sound: Sound::Wav(ui::TICK_SOUND),
                position: center,
                pitch,
                volume: ui::TICK_VOLUME,
            };
            Some((tick, Cue::Tick(0), pitch))
        }
        (Some(_), None) if !captured => {
            let release = PanelCommand::Play(Sound::Wav(ui::RELEASE_SOUND), false);
            Some((release, Cue::Release, 1.0))
        }
        _ => None,
    };
    running.stretch = step;
    if let Some((sound, cue, pitch)) = sound {
        commands(panel, [sound], cx);
        vibrate_both(panel, cue, pitch, cx);
    }
}

/// 枠を持つ両手を、音 `cue` に合わせて振動させる。`pitch` は音の再生速度。
fn vibrate_both(panel: PanelId, cue: Cue, pitch: f32, cx: &mut App) {
    let both = [Hand::Left, Hand::Right].map(|hand| ui::vibrate(cue, pitch, hand, cx));
    commands(panel, both.into_iter().flatten(), cx);
}
