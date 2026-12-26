//! コンポジター自身のキャプチャー機能（KDE の `zkde_screencast`、GNOME の Mutter の `ScreenCast`）による画面ミラーリング。`portal` と異なり、
//! 確認画面を出さない。方式は `wm` が選択し、ここでは PipeWire ストリームを受け取って入力を `wm` へ渡す。

use std::{os::unix::net::UnixStream, path::PathBuf, sync::Arc};

use crate::SourceKind;

use super::{
    Button, Error, Frame, ImportFormats, Inject, Pointer, Source, Touch, TouchPhase, Wake,
    pipewire, wayland, wlr_drag,
};

/// 欄は宣言の順に落ちるので、ストリームを先に閉じてから取り込みを終える。
pub(super) struct Capture {
    stream: pipewire::Stream,
    cast: wm::Cast,
    /// 出力の Wayland のグローバルの名前と、論理座標の位置と大きさ。
    output: u32,
    logical: (i32, i32, i32, i32),
    pointer: Pointer,
    /// 他の画面へドラッグするときと、ホストのドラッグを受け取るときに使用する（`wm` のポインターで移動する）。
    roam: Option<wlr_drag::Roam>,
}

/// ユーザーの PipeWire デーモンのソケット。
fn pipewire_socket() -> PathBuf {
    let dir = std::env::var_os("PIPEWIRE_RUNTIME_DIR")
        .or_else(|| std::env::var_os("XDG_RUNTIME_DIR"))
        .map(PathBuf::from)
        .unwrap_or_else(|| "/run/user".into());
    let name = std::env::var_os("PIPEWIRE_REMOTE").unwrap_or_else(|| "pipewire-0".into());
    dir.join(name)
}

impl Capture {
    /// 手段が無ければ `None`。
    pub fn new(
        source: &Source,
        wake: Wake,
        import: Option<ImportFormats>,
    ) -> Option<Result<Self, Error>> {
        if !wm::Cast::available() {
            return None;
        }
        let open = || -> Option<Result<Self, Error>> {
            let outputs = match wayland::outputs() {
                Ok((outputs, _)) => outputs,
                Err(error) => return Some(Err(error)),
            };
            let output = outputs
                .iter()
                .find(|o| o.global as isize == source.target)?;
            let (x, y, w, h) = output.logical;
            let cast =
                match wm::Cast::new(os::app().name, output.global, &output.connector, (x, y))? {
                    Ok(cast) => cast,
                    Err(error) => return Some(Err(Error(format!("screen cast: {error}")))),
                };
            let result = UnixStream::connect(pipewire_socket())
                .map_err(|e| Error(format!("PipeWire: {e}")))
                .and_then(|socket| pipewire::Stream::open(socket.into(), cast.node(), wake, import))
                .map(|stream| Self {
                    cast,
                    stream,
                    output: output.global,
                    logical: (x, y, w, h),
                    pointer: Pointer::default(),
                    roam: None,
                });
            Some(result)
        };
        open()
    }
}

/// 0〜1の座標を出力の論理座標に変換して `wm` へ送る。
struct Out<'a> {
    cast: &'a mut wm::Cast,
    size: (i32, i32),
}

fn io(e: std::io::Error) -> Error {
    Error(format!("screen cast input: {e}"))
}

impl Inject for Out<'_> {
    fn motion(&mut self, x: f32, y: f32) -> Result<(), Error> {
        let (px, py) = super::portal::logical_pixel(x, y, self.size);
        self.cast.motion(px.into(), py.into()).map_err(io)
    }

    fn press(&mut self, button: Button, down: bool) -> Result<(), Error> {
        self.cast
            .button(super::portal::evdev_button(button) as u32, down)
            .map_err(io)
    }

    fn wheel(&mut self, vertical: i32, horizontal: i32) -> Result<(), Error> {
        self.cast.scroll(vertical, horizontal).map_err(io)
    }
}

impl Capture {
    /// 入力を送る。`pointer` を一時的に取り出し、`Out` と同時に借りられるようにする。
    fn with_pointer(
        &mut self,
        f: impl FnOnce(&mut Pointer, &mut dyn Inject) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut pointer = std::mem::take(&mut self.pointer);
        let mut out = Out {
            cast: &mut self.cast,
            size: (self.logical.2, self.logical.3),
        };
        let result = f(&mut pointer, &mut out);
        self.pointer = pointer;
        result
    }

    /// 動かさずに、押しているボタンを離す。
    fn lift(&mut self) {
        let _ = self.with_pointer(|pointer, out| {
            pointer.release(out);
            Ok(())
        });
    }

    fn abandon(&mut self) {
        let output = self.output;
        let _ = self.with_pointer(|pointer, out| {
            pointer.abandon(out, output);
            Ok(())
        });
    }

    fn roam(&mut self) -> Result<&mut wlr_drag::Roam, Error> {
        if self.roam.is_none() {
            self.roam = Some(wlr_drag::Roam::new()?);
        }
        Ok(self.roam.as_mut().expect("just set"))
    }

    /// 配置の論理座標 `at` へ移動する。この出力内ならキャプチャーセッション、外なら `wm` のポインターで移動する
    /// （Mutter はセッション外の位置へは動かさない）。
    fn move_to(&mut self, (x, y): (i32, i32)) -> Result<(), Error> {
        let (left, top, w, h) = self.logical;
        if (left..left + w).contains(&x) && (top..top + h).contains(&y) {
            return self
                .cast
                .motion(f64::from(x - left), f64::from(y - top))
                .map_err(io);
        }
        self.roam()?.motion((x, y))
    }
}

impl super::Session for Capture {
    fn frame(&mut self) -> Result<Option<Frame>, Error> {
        self.stream.frame()
    }

    fn closed(&self) -> bool {
        self.stream.closed()
    }

    fn cursor(&mut self) -> Option<Arc<crate::Cursor>> {
        self.stream.cursor()
    }

    fn pointer(&mut self) -> Option<(f32, f32)> {
        self.stream.pointer()
    }

    fn touch(&mut self, touch: Touch) -> Result<(), Error> {
        self.button(touch, Button::Left)
    }

    fn button(&mut self, touch: Touch, button: Button) -> Result<(), Error> {
        if self.pointer.cancel_pending && touch.phase == TouchPhase::Down {
            self.abandon();
        }
        if self.pointer.cancel_pending {
            return Ok(());
        }
        super::text::pointed_at(self.output, touch.x, touch.y);
        self.with_pointer(|pointer, out| pointer.send(out, touch, button))
    }

    // ボタンはシート（`wl_seat`）で1つなので、押したまま別の画面へ移動すればドラッグ＆ドロップはコンポジターとアプリがそのまま処理する。
    fn touch_over(&mut self, touch: Touch, onto: &Source) -> Result<(), Error> {
        if self.pointer.cancel_pending {
            return Ok(());
        }
        let result = if onto.kind == SourceKind::Screen {
            wayland::outputs().and_then(|(outputs, _)| {
                let Some(target) = outputs.iter().find(|o| o.global as isize == onto.target) else {
                    return Err(Error("drag output disappeared".into()));
                };
                let (left, top, w, h) = target.logical;
                let at = (
                    left + super::pixel(touch.x, w as u32),
                    top + super::pixel(touch.y, h as u32),
                );
                self.move_to(at)
            })
        } else {
            Ok(())
        };
        if let Err(error) = result {
            logger::warn!("cannot move drag to target output", error = error);
            self.abandon();
        } else if touch.phase == TouchPhase::Up {
            self.lift();
        }
        Ok(())
    }

    // ホストのアプリが始めたドラッグは、受け取ってからゲームのウィンドウへ渡す（`wlr_drag::take_into`）。
    fn drop_into(&mut self, _: Touch, pid: u32) -> Result<(), Error> {
        if self.pointer.cancel_pending {
            return Ok(());
        }
        let Some(at) = wm::window_center(pid) else {
            logger::warn!("cannot find the game window", pid = pid);
            self.abandon();
            return Ok(());
        };
        let mut roam = match self.roam.take().map_or_else(wlr_drag::Roam::new, Ok) {
            Ok(roam) => roam,
            Err(error) => {
                self.abandon();
                logger::warn!("cannot drop onto the game window", pid = pid, error = error);
                return Ok(());
            }
        };
        let result = wlr_drag::take_into(&mut roam, pid, at, &mut |done| {
            if done { self.lift() } else { self.abandon() }
        });
        self.roam = Some(roam);
        // 渡せなくてもミラーリングは続ける。
        if let Err(error) = result {
            logger::warn!("cannot drop onto the game window", pid = pid, error = error);
        }
        Ok(())
    }

    fn scroll(&mut self, x: f32, y: f32, dx: f32, dy: f32) -> Result<(), Error> {
        if self.pointer.cancel_pending {
            return Ok(());
        }
        self.with_pointer(|pointer, out| pointer.scroll(out, x, y, dx, dy))
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.lift();
    }
}
