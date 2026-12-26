//! コンポジターの外へ公開する操作（ウィンドウの一覧、フォーカス、キー送信、1つのウィンドウのミラーリング [`Capture`]）。

use super::*;

/// コンポジターのウィンドウ一覧（起動していなければ空）。
pub fn windows() -> Vec<WindowInfo> {
    let Some(handle) = running() else {
        return Vec::new();
    };
    let windows = handle.shared.windows.lock().unwrap();
    windows
        .iter()
        .map(|w| WindowInfo {
            floating: w.floating,
            id: w.id,
            title: w.title.clone(),
            app_id: w.app_id.clone(),
            process: w.process.clone(),
            dialogs: w.dialogs,
        })
        .collect()
}

/// `window` のアプリが選択している文字（primary selection）。選択が無い・読めなければ `None`。応答を待つため、UI スレッドからは呼ばない。
pub fn primary_selection(window: u64) -> Option<String> {
    let (reply, text) = std::sync::mpsc::channel();
    running()?
        .send(Command::PrimarySelection { window, reply })
        .ok()?;
    text.recv_timeout(Duration::from_secs(2)).ok()?
}

/// ドラッグ＆ドロップ中のアプリが、ポインター付近に表示するために用意した画像。
pub fn drag_icon() -> Option<Image> {
    running()?.shared.drag_icon.lock().unwrap().clone()
}

/// ドラッグ＆ドロップ中のアプリが渡せる形式。ドラッグしていなければ空。
pub fn drag_types() -> Vec<String> {
    running().map_or_else(Vec::new, |h| h.shared.drag_types.lock().unwrap().clone())
}

/// ドラッグ中のアプリから、`mime` の内容を読む。ドラッグの間だけ読める。応答を待つため、UI スレッドからは呼ばない。
pub fn read_drag(mime: &str) -> Option<Vec<u8>> {
    let (reply, bytes) = std::sync::mpsc::channel();
    running()?
        .send(Command::ReadDrag {
            mime: mime.into(),
            reply,
        })
        .ok()?;
    bytes.recv_timeout(Duration::from_secs(5)).ok()?
}

/// `window` を閉じるようアプリに要求する（[`Capture::close`] の、ミラーリングしていないウィンドウ向け）。
pub fn close(window: u64) {
    if let Some(handle) = running() {
        let _ = handle.send(Command::Close { window });
    }
}

/// ウィンドウの一覧（ウィンドウの増減、タイトル）が変わった回数。起動していなければ0。上位層は、これが変わった
/// ときだけ一覧を再取得する。
pub fn generation() -> u64 {
    running().map_or(0, |h| {
        (h.shared.epoch << 32) | (h.shared.generation.load(Ordering::Acquire) & 0xFFFF_FFFF)
    })
}

/// 起動していれば、アプリに渡す `WAYLAND_DISPLAY` と `DISPLAY`（`xwayland-satellite` が無ければ `None`）。
pub fn running_displays() -> Option<(String, Option<String>)> {
    let handle = running()?;
    Some((handle.socket.clone(), handle.x11.clone()))
}

/// キーボードのフォーカスがあるウィンドウ。
pub fn focused() -> Option<u64> {
    let handle = running()?;
    let shared = &handle.shared;
    if shared.pending_blurs.load(Ordering::Acquire) != 0 {
        return None;
    }
    let id = shared.focused.load(Ordering::Acquire);
    (id != 0 && shared.pending_blurs.load(Ordering::Acquire) == 0).then_some(id)
}

/// 内蔵コンポジターの X11 アプリが使う X ディスプレイ（`:10` など）。起動していないか、X11 を使えなければ `None`。
pub fn x11_display() -> Option<String> {
    running()?.x11.clone()
}

/// ホストの画面を操作したため、コンポジターのウィンドウからフォーカスを外す（キー入力がホストに配送されるようにする）。
pub fn blur() {
    if let Some(handle) = running() {
        // キューに残っている `Focus` / `Press` の後にも解除を適用する。適用を待つ間、キー入力はホストに送信する。
        handle.shared.pending_blurs.fetch_add(1, Ordering::AcqRel);
        if handle.send(Command::Blur).is_err() {
            handle.shared.pending_blurs.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

/// フォーカスのあるウィンドウへキーか文字列を送る。
pub fn send_keys(output: KeyOutput) -> Result<(), Error> {
    let handle =
        running().ok_or_else(|| Error::Failed("no embedded window has the focus".into()))?;
    handle.send(match output {
        KeyOutput::Keys(keys) => Command::Keys(keys),
        KeyOutput::Text(text) => Command::Text(text),
    })
}

/// 1つのウィンドウのミラーリング。ポインターの規則（左右の手の接点をマウス1台にまとめる）は持たず、押下と移動をそのまま送信する。
pub struct Capture {
    window: u64,
    id: u64,
    view: Arc<View>,
    handle: Arc<Handle>,
}

impl Capture {
    /// `window` のミラーリングを始める。画像が更新されるたびに `wake` を呼ぶ。
    pub fn new(host: Host, window: u64, wake: Wake) -> Result<Self, Error> {
        let handle = shared(host)?;
        let view = handle
            .shared
            .windows
            .lock()
            .unwrap()
            .iter()
            .find(|w| w.id == window)
            .map(|w| w.view.clone())
            .ok_or(Error::NoWindow)?;
        // 最小化したウィンドウは、ミラーリングを再開すると戻す（[`Self::minimized`]）。フラグはここで下ろし、ワーカーが
        // 開始直後に最小化を報告しないようにする。
        if view.minimized.swap(false, Ordering::AcqRel) {
            handle.send(Command::Restore { window })?;
        }
        let id = handle.subscribers.fetch_add(1, Ordering::Relaxed);
        handle.send(Command::Subscribe { window, id, wake })?;
        Ok(Self {
            window,
            id,
            view,
            handle,
        })
    }

    /// まだ取得されていない最新のフレームを取り出す。取り出すと、アプリに次の描画を許可する。
    pub fn frame(&mut self) -> Result<Option<Frame>, Error> {
        let frame = self.view.frame.lock().unwrap().take();
        if frame.is_some() {
            self.handle.send(Command::Presented {
                window: self.window,
            })?;
        }
        Ok(frame)
    }

    /// ミラーリングしているウィンドウ。
    pub fn window(&self) -> u64 {
        self.window
    }

    /// `window`（ドラッグ中は、ミラーリングしているウィンドウと別でもよい）の上でポインターを動かす。座標は、ウィンドウの左上を
    /// 原点、幅・高さを1とする。
    pub fn motion(&self, window: u64, x: f32, y: f32) -> Result<(), Error> {
        self.handle.send(Command::Pointer {
            window,
            event: PointerEvent::Motion(x, y),
        })
    }

    pub fn press(&self, window: u64, button: Button, down: bool) -> Result<(), Error> {
        self.handle.send(Command::Pointer {
            window,
            event: PointerEvent::Press(button, down),
        })
    }

    /// ホイールのノッチ数（上・右が正）。
    pub fn wheel(&self, vertical: i32, horizontal: i32) -> Result<(), Error> {
        self.pointer(PointerEvent::Wheel(vertical, horizontal))
    }

    fn pointer(&self, event: PointerEvent) -> Result<(), Error> {
        self.handle.send(Command::Pointer {
            window: self.window,
            event,
        })
    }

    pub fn focus(&self) -> Result<(), Error> {
        self.handle.send(Command::Focus {
            window: self.window,
        })
    }

    /// ウィンドウを閉じるようアプリに要求する。保存の確認などで閉じないこともある。
    pub fn close(&self) -> Result<(), Error> {
        self.handle.send(Command::Close {
            window: self.window,
        })
    }

    /// ウィンドウの大きさ（論理ピクセル）を変えるようアプリに要求する。
    pub fn resize(&self, width: u32, height: u32) -> Result<(), Error> {
        let size = |v: u32| i32::try_from(v.clamp(1, 16384)).unwrap_or(1);
        self.handle.send(Command::Resize {
            window: self.window,
            width: size(width),
            height: size(height),
        })
    }

    pub fn minimized(&self) -> bool {
        self.view.minimized.load(Ordering::Acquire)
    }

    pub fn closed(&self) -> bool {
        self.view.closed.load(Ordering::Acquire)
    }

    pub fn size_limits(&self) -> SizeLimits {
        *self.view.limits.lock().unwrap()
    }

    /// アプリが指定したマウスカーソル（隠していれば `None`）。ポインターがこのウィンドウを指しているときだけ返す。
    pub fn cursor(&self) -> Option<Arc<Cursor>> {
        let shared = &self.handle.shared;
        (shared.pointed.load(Ordering::Acquire) == self.window)
            .then(|| shared.cursor.lock().unwrap().clone())
            .flatten()
    }

    /// 手前に出ているメニュー（手前のものから順に）。
    pub fn popups(&self) -> Vec<Popup> {
        self.view.popups.lock().unwrap().clone()
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.handle.send(Command::Unsubscribe {
            window: self.window,
            id: self.id,
        });
    }
}
