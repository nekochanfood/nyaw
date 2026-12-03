//! nyaw の中のコンポジタ（`compositor` クレート）を、`desktop` の取得元と配信のセッションとして使う。コンポジタの
//! 型を `desktop` の型（[`Frame`]、[`Icon`] など）に変換し、左右の手の接点をマウス 1 台の操作にまとめる（[`Pointer`]）。
//! アプリのアイコンのように `desktop` が持つ情報も、ここで補う。

use std::{
    collections::HashMap,
    os::unix::net::UnixStream,
    sync::{Arc, Mutex},
};

use super::{Inject, Pointer};
use crate::{
    Button, Cursor, Error, Frame, Icon, Popup, Session, SizeLimits, Source, SourceKind, Touch, Wake,
};

/// コンポジタが `desktop` に頼る処理。
const HOST: compositor::Host = compositor::Host {
    system_layout: super::keyboard::system_layout,
};

fn error(e: compositor::Error) -> Error {
    match e {
        compositor::Error::NoWindow => Error(crate::failure::WINDOW_HIDDEN.into()),
        compositor::Error::Failed(message) => Error(message),
    }
}

fn icon(image: compositor::Image) -> Icon {
    Icon {
        width: image.width,
        height: image.height,
        rgba: image.rgba,
    }
}

/// コンポジタ（無ければ始める）。
pub(crate) fn shared() -> Result<&'static compositor::Handle, Error> {
    compositor::shared(HOST).map_err(error)
}

/// コンポジタをバックグラウンドで始める。アプリの起動を押した時点で UI のスレッドが起動を待たないようにする。
pub(crate) fn warm_up() {
    let _ = std::thread::Builder::new()
        .name("compositor-warm-up".into())
        .spawn(|| {
            if let Err(error) = shared() {
                logger::info!(
                    "the embedded Wayland compositor did not start in advance",
                    error = error.to_string()
                );
            }
        });
}

/// IME をコンポジタにつなぐ接続（テストの IME が使う）。
pub(crate) fn connect_input_method() -> Result<UnixStream, Error> {
    compositor::connect_input_method(HOST).map_err(error)
}

/// コンポジタのウィンドウ（始まっていなければ無い）。
pub(super) fn sources() -> Vec<Source> {
    static ICONS: Mutex<Option<HashMap<String, Option<Icon>>>> = Mutex::new(None);
    compositor::windows()
        .into_iter()
        .map(|w| {
            let icon = (!w.app_id.is_empty())
                .then(|| {
                    ICONS
                        .lock()
                        .unwrap()
                        .get_or_insert_default()
                        .entry(w.app_id.clone())
                        .or_insert_with(|| super::apps::installed_app(&w.app_id)?.icon)
                        .clone()
                })
                .flatten();
            Source {
                name: if w.title.is_empty() {
                    w.app_id.clone()
                } else {
                    w.title
                },
                kind: SourceKind::Window,
                icon,
                app: (!w.app_id.is_empty()).then_some(w.app_id),
                target: w.id as isize,
            }
        })
        .collect()
}

/// ウィンドウの一覧が変わった回数。
pub(super) fn generation() -> u64 {
    compositor::generation()
}

/// 1 つのウィンドウの配信。
pub(super) struct Capture {
    inner: compositor::Capture,
    pointer: Pointer,
}

impl Capture {
    pub(super) fn new(source: Source, wake: Wake) -> Result<Self, Error> {
        let wake: compositor::Wake = Arc::new(move || wake.wake());
        let inner = compositor::Capture::new(HOST, source.target as u64, wake).map_err(error)?;
        Ok(Self {
            inner,
            pointer: Pointer::default(),
        })
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        // 押したまま終わる場合に離す（`inner` の解放より前に送る）。
        self.pointer.release(&mut Injector(&self.inner));
    }
}

/// 左右の手の接点をまとめた操作を、コンポジタのポインタへ送る。
struct Injector<'a>(&'a compositor::Capture);

impl Inject for Injector<'_> {
    fn motion(&mut self, x: f32, y: f32) -> Result<(), Error> {
        self.0.motion(x, y).map_err(error)
    }
    fn press(&mut self, button: Button, down: bool) -> Result<(), Error> {
        let button = match button {
            Button::Left => compositor::Button::Left,
            Button::Middle => compositor::Button::Middle,
            Button::Right => compositor::Button::Right,
        };
        self.0.press(button, down).map_err(error)
    }
    fn wheel(&mut self, vertical: i32, horizontal: i32) -> Result<(), Error> {
        self.0.wheel(vertical, horizontal).map_err(error)
    }
    fn host(&self) -> bool {
        false
    }
}

impl Session for Capture {
    fn frame(&mut self) -> Result<Option<Frame>, Error> {
        let Some(frame) = self.inner.frame().map_err(error)? else {
            return Ok(None);
        };
        Frame::new(frame.width, frame.height, frame.rgba).map(Some)
    }

    fn touch(&mut self, touch: Touch) -> Result<(), Error> {
        self.button(touch, Button::Left)
    }

    fn button(&mut self, touch: Touch, button: Button) -> Result<(), Error> {
        self.pointer.send(&mut Injector(&self.inner), touch, button)
    }

    fn scroll(&mut self, x: f32, y: f32, dx: f32, dy: f32) -> Result<(), Error> {
        self.pointer
            .scroll(&mut Injector(&self.inner), x, y, dx, dy)
    }

    fn focus(&mut self) -> Result<(), Error> {
        self.inner.focus().map_err(error)
    }

    fn close(&mut self) -> Result<(), Error> {
        self.inner.close().map_err(error)
    }

    fn resize(&mut self, width: u32, height: u32) -> Result<(), Error> {
        self.inner.resize(width, height).map_err(error)
    }

    fn minimized(&self) -> bool {
        self.inner.minimized()
    }

    fn closed(&self) -> bool {
        self.inner.closed()
    }

    fn typing(&self) -> bool {
        self.inner.typing()
    }

    fn size_limits(&self) -> Option<SizeLimits> {
        let limits = self.inner.size_limits();
        Some(SizeLimits {
            min: limits.min,
            max: limits.max,
        })
    }

    fn cursor(&mut self) -> Option<Arc<Cursor>> {
        // 配信は値の比較（`PartialEq`）でカーソルの変化を判定するので、毎回包み直してよい。
        let cursor = self.inner.cursor()?;
        Some(Arc::new(Cursor {
            image: icon(cursor.image.clone()),
            hotspot: cursor.hotspot,
        }))
    }

    fn popups(&mut self) -> Vec<Popup> {
        self.inner
            .popups()
            .into_iter()
            .map(|p| Popup {
                id: p.id,
                area: p.area,
                image: icon(p.image),
            })
            .collect()
    }
}
