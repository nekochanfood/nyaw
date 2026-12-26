//! Linux の画面キャプチャーと入力注入。表示サーバーに応じて X11（XSHM / XTest）、wlroots（`wlr-screencopy` /
//! 仮想ポインター）、その他の Wayland（`xdg-desktop-portal` の `ScreenCast`・`RemoteDesktop` と PipeWire）を使い分ける。
//! キャプチャーした画像は、ランタイムがインポートできる限り CPU で並べ替えずに GPU へ渡す（`pixels::ExternalImage`）。

pub(super) mod apps;
mod eis;
pub(super) mod embedded;
mod focus;
mod keyboard;
mod native;
mod paste;
pub(crate) use paste::hold as hold_paste;
mod pipewire;
mod portal;
pub(super) mod text;
mod wayland;
mod wlr;
mod wlr_drag;
mod x11;
mod xdnd;

use std::{
    os::fd::{AsFd, OwnedFd},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use pixels::{ExternalImage, HostMemory, ImportFormats, Memory, PixelFormat};
use rustix::{fs, mm};

use super::{
    Button, Capabilities, Cursor, Error, Frame, Pixels, Session, Source, Touch, TouchPhase, Wake,
};

pub(super) const CAPABILITIES: Capabilities = Capabilities {
    monitor_capture: false,
    hover: true,
    minimize: false,
    // 映すウィンドウは内蔵コンポジターのものだけなので、閉じる・サイズ変更を要求できる。
    close: true,
    resize: true,
    successor: false,
};

/// キャプチャーに使う表示サーバーの仕組み。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Backend {
    X11,
    Wlr,
    Portal,
}

/// 環境変数 `CAPTURE`（接頭辞は [`os::env`]）の `portal` でポータル（`portal`）を指定したか（KDE と GNOME でもコンポジター自身のキャプチャーを使わない）。
fn forced_portal() -> bool {
    os::env("CAPTURE").as_deref() == Some("portal")
}

/// 環境変数 `CAPTURE`（`x11` / `wlr` / `portal`。接頭辞は [`os::env`]）で選ぶ。指定がなければ Wayland で `wlr-screencopy` を
/// 提供していれば wlroots、そうでなければ `portal`、Wayland でなければ X11 を使う。
fn backend() -> Result<Backend, Error> {
    match os::env("CAPTURE").as_deref() {
        Some("x11") => return Ok(Backend::X11),
        Some("wlr") => return Ok(Backend::Wlr),
        Some("portal") => return Ok(Backend::Portal),
        _ => {}
    }
    let set = |key| std::env::var_os(key).is_some_and(|v| !v.is_empty());
    if set("WAYLAND_DISPLAY") {
        return Ok(if wayland::has_screencopy() {
            Backend::Wlr
        } else {
            Backend::Portal
        });
    }
    if set("DISPLAY") {
        return Ok(Backend::X11);
    }
    Err(Error(super::failure::NO_DISPLAY_SERVER.into()))
}

/// OS キーボードの送信先（[`crate::os_keyboard`]）。
pub(super) fn keyboard() -> keyboard::Keyboard {
    keyboard::Keyboard::new()
}

/// 内蔵コンポジターのウィンドウ（[`crate::embedded_windows`]）。
pub(super) fn embedded_windows() -> Vec<Source> {
    embedded::sources()
}

/// 内蔵コンポジターのウィンドウ一覧が変化した回数（[`crate::embedded_windows_changed`]）。
pub(super) fn embedded_windows_changed() -> u64 {
    embedded::generation()
}

/// 画面と内蔵コンポジターのウィンドウ。表示サーバーがなくてもウィンドウがあれば一覧を返す。
pub(super) fn sources() -> Result<Vec<Source>, Error> {
    let screens = backend().and_then(|backend| match backend {
        Backend::X11 => x11::sources(),
        Backend::Wlr | Backend::Portal => wayland::sources(),
    });
    let windows = embedded::sources();
    match screens {
        Ok(mut screens) => {
            screens.extend(windows);
            Ok(screens)
        }
        Err(_) if !windows.is_empty() => Ok(windows),
        Err(error) => Err(error),
    }
}

/// ミラーリングが使用中の `portal` セッション。画像形式だけを変更して開き直す際に同じセッションを再利用する。
pub(super) type PortalRef = std::sync::Weak<portal::Portal>;

pub(super) fn open(
    source: Source,
    wake: Wake,
    import: Option<ImportFormats>,
    portal: &mut PortalRef,
) -> Result<Box<dyn Session>, Error> {
    // Linux のウィンドウは内蔵コンポジターのもののみ。
    if source.kind == super::SourceKind::Window {
        return Ok(Box::new(embedded::Capture::new(source, wake)?));
    }
    Ok(match backend()? {
        Backend::X11 => Box::new(x11::Capture::new(source, wake, import)?),
        Backend::Wlr => Box::new(wlr::Capture::new(source, wake, import)?),
        // 環境変数での `portal` 指定は必ずその方式を使う。
        Backend::Portal if forced_portal() => {
            Box::new(portal::Capture::new(source, wake, import, portal)?)
        }
        // コンポジター自身のキャプチャー（KDE と GNOME）が使えれば確認画面を出さずにミラーリングする。使えなければ `portal` を使う。
        Backend::Portal => match native::Capture::new(&source, wake.clone(), import.clone()) {
            Some(Ok(capture)) => Box::new(capture),
            outcome => {
                if let Some(Err(error)) = outcome {
                    logger::warn!("cannot cast the screen without the portal", error = error);
                }
                Box::new(portal::Capture::new(source, wake, import, portal)?)
            }
        },
    })
}

/// 内蔵コンポジターのウィンドウからドラッグした `data` を、ホスト画面 `onto` の位置（0〜1）へドロップする。
fn drop_on_screen(onto: &Source, x: f32, y: f32, types: &[&str], data: &[u8]) -> Result<(), Error> {
    match backend()? {
        Backend::X11 => {
            let Some((conn, root, at)) = x11::point_on(onto, x, y)? else {
                return Ok(());
            };
            let target = xdnd::window_at(&conn, root, at)?
                .ok_or_else(|| Error("nothing there accepts drops".into()))?;
            xdnd::drop_data(&conn, root, target, Some(at), types, data)
        }
        // wlroots は仮想ポインターで、KDE と GNOME は `wm` のポインターでホストのドラッグを開始する（`wlr_drag::Roam`）。
        backend @ (Backend::Wlr | Backend::Portal) => {
            if matches!(backend, Backend::Portal) && wm::Pointer::new(os::app().name).is_none() {
                return Err(Error(
                    "dropping onto a portal screen is not supported".into(),
                ));
            }
            let mut roam = wlr_drag::Roam::new()?;
            let Some(at) = roam.point_on(onto.target as u32, x, y) else {
                return Ok(());
            };
            if let Some(dropped) = drop_on_x11_at(at, types, data) {
                return dropped;
            }
            // 画面へのドロップはユーザーが指した場所が宛先のため、宛先の再確認は行わない。
            roam.drop_data(at, types, data, &|| true)
        }
    }
}

/// Wayland デスクトップで、`at`（論理座標）の最前面ウィンドウが Xwayland のものなら XDND で直接渡す。
/// Wayland のドラッグから Xwayland のウィンドウへの受け渡しは、コンポジターによっては届かない（Hyprland で確認）。
/// X11 ウィンドウでなければ `None`。X11 は Wayland のウィンドウを知らないため、X11 で `at` にあるウィンドウが、
/// コンポジターが返す最前面ウィンドウと同じプロセスの場合のみ渡す（手前の Wayland ウィンドウの
/// 後ろにある別アプリの X11 ウィンドウへ誤って渡さない）。
fn drop_on_x11_at(at: (i32, i32), types: &[&str], data: &[u8]) -> Option<Result<(), Error>> {
    let top = wm::window_at(at)?;
    if !text::has_x11_window(top.pid) {
        return None;
    }
    use x11rb::connection::Connection as _;
    let at = (i16::try_from(at.0).ok()?, i16::try_from(at.1).ok()?);
    let (conn, screen) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots[screen].root;
    let target = xdnd::window_at(&conn, root, at).ok()??;
    if xdnd::owner_pid(&conn, root, target) != Some(top.pid) {
        return None;
    }
    Some(xdnd::drop_data(&conn, root, target, Some(at), types, data))
}

/// 内蔵コンポジターのウィンドウからドラッグしたファイルを、プロセス `pid` のウィンドウへドロップする。X11（Xwayland を含む）の
/// ウィンドウには XDND で、Wayland ウィンドウには sway 上でホストのドラッグとして渡す。
fn drop_on_window(pid: u32, uris: &[String]) -> Result<(), Error> {
    let x11 = text::drop_uris(pid, uris);
    if x11.is_ok() {
        return x11;
    }
    // Wayland の送信元には受信先が通知されないため、`wm` がウィンドウの重なりを知っている環境でのみ座標で配送する。
    match wm::drop_point(pid) {
        // 照会と解放の間に別ウィンドウが中心を覆っていないか、離す直前にも確認する。
        Some(at) => wlr_drag::Roam::new()?.drop_data(
            at,
            &[xdnd::URI_LIST],
            &text::uri_list(uris),
            &move || wm::drop_point(pid) == Some(at),
        ),
        None => x11,
    }
}

/// 画面を表示名で区別する。製品名（取れなければコネクタ名）を使い、同じ名前が複数あればコネクタ名を添える。
fn label(screens: &[(String, Option<String>)]) -> Vec<String> {
    screens
        .iter()
        .map(|(connector, product)| match product {
            Some(p)
                if screens
                    .iter()
                    .filter(|(_, q)| q.as_ref() == Some(p))
                    .count()
                    > 1 =>
            {
                format!("{p} ({connector})")
            }
            Some(p) => p.clone(),
            None => connector.clone(),
        })
        .collect()
}

/// EDID の表示名（記述子 0xFC）。
fn edid_name(edid: &[u8]) -> Option<String> {
    if edid.len() < 128 || edid[..8] != [0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0] {
        return None;
    }
    (0..4)
        .map(|i| &edid[54 + i * 18..72 + i * 18])
        .find(|d| d[..3] == [0, 0, 0] && d[3] == 0xfc)
        .map(|d| {
            String::from_utf8_lossy(&d[5..])
                .split('\n')
                .next()
                .unwrap_or("")
                .trim()
                .to_owned()
        })
        .filter(|s| !s.is_empty())
}

/// 書き込み元（表示サーバー）と共有するメモリー。ランタイムがこの領域を読み終えるまで（[`ExternalImage`] の破棄まで）
/// 次の書き込みに使わない。
struct Shm {
    fd: OwnedFd,
    ptr: *mut u8,
    len: usize,
    free: AtomicBool,
}

// 書き込みは `free` の間だけ、読み出しは取り込みの間だけ行い、同時には起きない。
unsafe impl Send for Shm {}
unsafe impl Sync for Shm {}

impl Shm {
    /// `size` バイト以上を、ページ（とランタイムの取り込みの境界）に揃えて確保する。
    fn new(size: usize, import: Option<&ImportFormats>) -> Result<Arc<Self>, Error> {
        let align = import
            .and_then(|i| i.host_alignment)
            .unwrap_or(1)
            .max(rustix::param::page_size());
        let len = size.div_ceil(align) * align;
        let err = |what: &'static str| move |e: rustix::io::Errno| Error(format!("{what}: {e}"));
        let fd = fs::memfd_create(c"desktop-frame", fs::MemfdFlags::CLOEXEC)
            .map_err(err("memfd_create"))?;
        fs::ftruncate(&fd, len as u64).map_err(err("ftruncate"))?;
        let ptr = unsafe {
            mm::mmap(
                std::ptr::null_mut(),
                len,
                mm::ProtFlags::READ | mm::ProtFlags::WRITE,
                mm::MapFlags::SHARED,
                &fd,
                0,
            )
        }
        .map_err(err("mmap"))? as *mut u8;
        Ok(Arc::new(Self {
            fd,
            ptr,
            len,
            free: AtomicBool::new(true),
        }))
    }

    fn bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }

    fn fd(&self) -> std::os::fd::BorrowedFd<'_> {
        self.fd.as_fd()
    }

    fn free(&self) -> bool {
        self.free.load(Ordering::Acquire)
    }

    /// `width`×`height`（`stride` バイト/行）の `format` の画像をフレームにする。ランタイムが共有メモリーを取り込めれば
    /// そのまま渡し（読み終えるまで書き込みに使わない）、取り込めなければ RGBA へ並べ替える。
    fn frame(
        self: &Arc<Self>,
        width: u32,
        height: u32,
        stride: u32,
        format: PixelFormat,
        flipped: bool,
        import: Option<&ImportFormats>,
    ) -> Result<Frame, Error> {
        if !flipped && import.is_some_and(|i| i.host(self.ptr, self.len)) {
            self.free.store(false, Ordering::Release);
            let held = self.clone();
            // SAFETY: 写像は `held` が返却まで保ち、`free` を下ろしている間は次の書き込みに使わない。
            let memory = unsafe { HostMemory::new(self.ptr, self.len, 0, stride) };
            return ExternalImage::new(width, height, format, Memory::Host(memory), move || {
                held.free.store(true, Ordering::Release)
            })
            .map(Frame::external)
            .ok_or_else(|| Error("the shared memory is smaller than the screen image".into()));
        }
        let mut frame = Frame::from_pixels(width, height, stride as usize, self.bytes(), format)?;
        if flipped && let Pixels::Rgba(rgba) = &mut frame.pixels {
            let row = width as usize * 4;
            let rows: Vec<&[u8]> = rgba.chunks_exact(row).rev().collect();
            *rgba = rows.concat();
        }
        Ok(frame)
    }
}

impl Drop for Shm {
    fn drop(&mut self) {
        let _ = unsafe { mm::munmap(self.ptr.cast(), self.len) };
    }
}

/// OS へポインター操作を送る手段（表示サーバーごと）。座標はキャプチャー元の左上原点、0〜1。
trait Inject {
    fn motion(&mut self, x: f32, y: f32) -> Result<(), Error>;
    fn press(&mut self, button: Button, down: bool) -> Result<(), Error>;
    /// ホイールのノッチ数（上・右が正）。
    fn wheel(&mut self, vertical: i32, horizontal: i32) -> Result<(), Error>;
    /// ホスト画面への操作（既定）。内蔵コンポジターのウィンドウへの操作は `false` にする（[`focus`]）。
    fn host(&self) -> bool {
        true
    }
}

/// 左右の手の接点を OS のマウス1台の操作に変換する（Windows の `MouseDevice` と同じ規則）。先に押した手だけが
/// ボタンを持ち、離すまでもう片方の手の押下は送らない。
#[derive(Debug, Default)]
struct Pointer {
    pressed_by: Option<u32>,
    button: Option<Button>,
    /// 押した位置（0〜1）。
    pressed_at: Option<(f32, f32)>,
    cancel_pending: bool,
    /// 1ノッチ未満のホイール量の蓄積値（縦, 横）。
    wheel: [f32; 2],
}

impl Pointer {
    fn send(&mut self, out: &mut dyn Inject, touch: Touch, button: Button) -> Result<(), Error> {
        let id = touch.id;
        match touch.phase {
            TouchPhase::Move if self.pressed_by.is_none() || self.pressed_by == Some(id) => {
                out.motion(touch.x, touch.y)?;
            }
            TouchPhase::Down if self.pressed_by.is_none() => {
                if out.host() {
                    focus::host_pressed();
                }
                out.motion(touch.x, touch.y)?;
                out.press(button, true)?;
                self.pressed_by = Some(id);
                self.button = Some(button);
                self.pressed_at = Some((touch.x, touch.y));
            }
            TouchPhase::Up | TouchPhase::Cancel if self.pressed_by == Some(id) => {
                if touch.phase == TouchPhase::Up {
                    out.motion(touch.x, touch.y)?;
                }
                out.press(self.button.unwrap_or(Button::Left), false)?;
                self.pressed_by = None;
                self.button = None;
                self.pressed_at = None;
            }
            _ => {}
        }
        Ok(())
    }

    fn scroll(
        &mut self,
        out: &mut dyn Inject,
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
    ) -> Result<(), Error> {
        out.motion(x, y)?;
        let vertical = wheel_notches(&mut self.wheel[0], dy);
        let horizontal = wheel_notches(&mut self.wheel[1], dx);
        if vertical != 0 || horizontal != 0 {
            out.wheel(vertical, horizontal)?;
        }
        Ok(())
    }

    /// 押したまま終わる場合に離す。
    fn release(&mut self, out: &mut dyn Inject) {
        if self.cancel_pending {
            return;
        }
        if let Some(button) = self.button.take() {
            let _ = out.press(button, false);
        }
        self.pressed_by = None;
        self.pressed_at = None;
    }

    fn abandon(&mut self, out: &mut dyn Inject, output: u32) {
        let Some((x, y)) = self.pressed_at else {
            return;
        };
        self.cancel_pending = true;
        if let Err(error) =
            wlr_drag::Roam::discard(output, x, y, |confirmed| self.discard(out, confirmed))
        {
            logger::warn!("drag cancellation deferred", error = error);
        }
    }

    /// 中止用の面へ移動し、ドラッグの受信か通常のポインター入力がその面に届いた後にだけ離す。
    fn discard(&mut self, out: &mut dyn Inject, confirmed: bool) -> Result<(), Error> {
        if confirmed {
            if let Some(button) = self.button {
                out.press(button, false)?;
            }
            self.button = None;
            self.pressed_at = None;
            self.pressed_by = None;
            self.cancel_pending = false;
        } else if let Some((x, y)) = self.pressed_at {
            out.motion(x, y)?;
        }
        Ok(())
    }
}

/// スティックの入力量を蓄積し、送信するノッチ数を返す（3で1ノッチ。Windows の `wheel_notches` と同じ量）。
fn wheel_notches(acc: &mut f32, delta: f32) -> i32 {
    let amount = delta / 3.0;
    // 方向が反転した場合、逆方向の蓄積値を即座に破棄する
    if *acc * amount < 0.0 {
        *acc = 0.0;
    }
    *acc += amount;
    let notches = acc.trunc();
    *acc -= notches;
    notches as i32
}

/// 0〜1の座標を `size` ピクセルの範囲のピクセル位置に変換する（右端・下端は最後のピクセル）。
fn pixel(v: f32, size: u32) -> i32 {
    (size.saturating_sub(1) as f32 * v.clamp(0.0, 1.0)).round() as i32
}

/// キャプチャー元のピクセル位置 (`x`, `y`) を0〜1に正規化する（[`pixel`] の逆）。範囲外なら `None`。
fn normalized(x: i32, y: i32, width: u32, height: u32) -> Option<(f32, f32)> {
    let inside = |v: i32, size: u32| v >= 0 && (v as u32) < size;
    if !inside(x, width) || !inside(y, height) {
        return None;
    }
    let scale = |v: i32, size: u32| v as f32 / size.saturating_sub(1).max(1) as f32;
    Some((scale(x, width), scale(y, height)))
}

/// 事前乗算済みの ARGB（XFixes・PipeWire のカーソル）を、ストレートアルファの RGBA にする。
fn unpremultiply_argb(width: u32, height: u32, argb: impl Iterator<Item = u32>) -> super::Icon {
    let rgba: Vec<u8> = argb
        .flat_map(|p| {
            let a = p >> 24;
            let c = |shift: u32| {
                let v = (p >> shift) & 0xff;
                (v * 255).checked_div(a).map_or(0, |v| v.min(255) as u8)
            };
            [c(16), c(8), c(0), a as u8]
        })
        .collect();
    super::Icon {
        width,
        height,
        rgba: rgba.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Recorder(Vec<String>);
    impl Inject for Recorder {
        fn motion(&mut self, x: f32, y: f32) -> Result<(), Error> {
            self.0.push(format!("move {x} {y}"));
            Ok(())
        }
        fn press(&mut self, button: Button, down: bool) -> Result<(), Error> {
            self.0.push(format!("{button:?} {down}"));
            Ok(())
        }
        fn wheel(&mut self, vertical: i32, horizontal: i32) -> Result<(), Error> {
            self.0.push(format!("wheel {vertical} {horizontal}"));
            Ok(())
        }
    }

    fn touch(id: u32, phase: TouchPhase, x: f32) -> Touch {
        Touch {
            id,
            phase,
            x,
            y: 0.5,
        }
    }

    /// 先に押した手だけがボタンを持ち、もう片方の手は離すまで押せず動かせない。
    #[test]
    fn the_first_hand_to_press_owns_the_button() {
        let (mut p, mut out) = (Pointer::default(), Recorder::default());
        p.send(&mut out, touch(0, TouchPhase::Down, 0.1), Button::Right)
            .unwrap();
        p.send(&mut out, touch(1, TouchPhase::Down, 0.9), Button::Left)
            .unwrap();
        p.send(&mut out, touch(1, TouchPhase::Move, 0.8), Button::Left)
            .unwrap();
        p.send(&mut out, touch(0, TouchPhase::Up, 0.2), Button::Left)
            .unwrap();
        p.send(&mut out, touch(1, TouchPhase::Move, 0.7), Button::Left)
            .unwrap();
        assert_eq!(
            out.0,
            [
                "move 0.1 0.5",
                "Right true",
                "move 0.2 0.5",
                "Right false",
                "move 0.7 0.5"
            ]
        );
    }

    /// 中止用の面が確認されるまで、通常の解放でもボタンを離さない。
    #[test]
    fn an_abandoned_drag_waits_for_receiver_confirmation() {
        let (mut p, mut out) = (Pointer::default(), Recorder::default());
        p.send(&mut out, touch(0, TouchPhase::Down, 0.25), Button::Left)
            .unwrap();
        p.send(&mut out, touch(0, TouchPhase::Move, 0.75), Button::Left)
            .unwrap();
        p.cancel_pending = true;
        p.discard(&mut out, false).unwrap();
        p.release(&mut out);
        assert!(p.button.is_some());
        p.discard(&mut out, true).unwrap();
        assert_eq!(
            out.0,
            [
                "move 0.25 0.5",
                "Left true",
                "move 0.75 0.5",
                "move 0.25 0.5",
                "Left false"
            ]
        );
    }

    #[test]
    fn cancel_releases_without_moving_and_drop_releases_a_held_button() {
        let (mut p, mut out) = (Pointer::default(), Recorder::default());
        p.send(&mut out, touch(0, TouchPhase::Down, 0.1), Button::Left)
            .unwrap();
        p.send(&mut out, touch(0, TouchPhase::Cancel, 0.9), Button::Left)
            .unwrap();
        p.send(&mut out, touch(1, TouchPhase::Down, 0.3), Button::Middle)
            .unwrap();
        p.release(&mut out);
        p.release(&mut out);
        assert_eq!(
            out.0,
            [
                "move 0.1 0.5",
                "Left true",
                "Left false",
                "move 0.3 0.5",
                "Middle true",
                "Middle false"
            ]
        );
    }

    #[test]
    fn wheel_sends_whole_notches_and_drops_the_other_direction() {
        let mut acc = 0.0;
        let sent: Vec<_> = (0..6).map(|_| wheel_notches(&mut acc, 1.0)).collect();
        assert_eq!(sent, [0, 0, 1, 0, 0, 1]);
        let mut acc = 0.0;
        wheel_notches(&mut acc, 2.0);
        assert_eq!(wheel_notches(&mut acc, -3.0), -1);
        let (mut p, mut out) = (Pointer::default(), Recorder::default());
        p.scroll(&mut out, 0.5, 0.5, -6.0, 3.0).unwrap();
        assert_eq!(out.0, ["move 0.5 0.5", "wheel 1 -2"]);
    }

    #[test]
    fn pixels_reach_the_last_row_and_column() {
        assert_eq!(pixel(0.0, 1920), 0);
        assert_eq!(pixel(1.0, 1920), 1919);
        assert_eq!(pixel(2.0, 1080), 1079);
        // 位置へ戻すと同じピクセルを指す。範囲外は `None`。
        let (x, y) = normalized(1919, 540, 1920, 1080).unwrap();
        assert_eq!((pixel(x, 1920), pixel(y, 1080)), (1919, 540));
        assert_eq!(normalized(-1, 0, 1920, 1080), None);
        assert_eq!(normalized(0, 1080, 1920, 1080), None);
    }

    #[test]
    fn screens_are_named_after_their_products() {
        let screens = [
            ("DP-1".to_owned(), Some("DELL U2720Q".to_owned())),
            ("DP-2".to_owned(), Some("DELL U2720Q".to_owned())),
            ("HDMI-A-1".to_owned(), Some("LG HDR 4K".to_owned())),
            ("eDP-1".to_owned(), None),
        ];
        assert_eq!(
            label(&screens),
            [
                "DELL U2720Q (DP-1)",
                "DELL U2720Q (DP-2)",
                "LG HDR 4K",
                "eDP-1"
            ]
        );
    }

    #[test]
    fn reads_the_monitor_name_from_edid() {
        let mut edid = vec![0u8; 128];
        edid[..8].copy_from_slice(&[0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0]);
        let d = 54 + 18;
        edid[d + 3] = 0xfc;
        edid[d + 5..d + 18].copy_from_slice(b"DELL U2720Q\n ");
        assert_eq!(edid_name(&edid).as_deref(), Some("DELL U2720Q"));
        edid[d + 3] = 0xff;
        assert_eq!(edid_name(&edid), None);
        assert_eq!(edid_name(&[0; 10]), None);
    }

    #[test]
    fn cursor_pixels_become_straight_alpha() {
        let icon = unpremultiply_argb(2, 1, [0x80402010, 0].into_iter());
        assert_eq!(&*icon.rgba, [127, 63, 31, 128, 0, 0, 0, 0]);
    }

    /// 取り込めない共有メモリーは RGBA に並べ替え、透明度なし形式は不透明に、上下反転は戻す。
    #[test]
    fn shared_memory_becomes_rgba_without_an_importer() {
        let shm = Shm::new(16, None).unwrap();
        unsafe {
            std::ptr::copy_nonoverlapping([1u8, 2, 3, 0, 5, 6, 7, 0].as_ptr(), shm.ptr, 8);
        }
        let frame = shm.frame(1, 2, 4, PixelFormat::Bgrx, true, None).unwrap();
        assert_eq!(frame.rgba().unwrap(), [7, 6, 5, 255, 3, 2, 1, 255]);
        assert!(shm.free());
    }

    /// 取り込める共有メモリーはそのまま渡し、ランタイムが解放するまで次の書き込みに使わない。
    #[test]
    fn shared_memory_is_lent_to_the_runtime_until_it_is_dropped() {
        let import = ImportFormats {
            host_alignment: Some(4096),
            ..Default::default()
        };
        let shm = Shm::new(100, Some(&import)).unwrap();
        assert_eq!(shm.len, 4096);
        let frame = shm
            .frame(5, 5, 20, PixelFormat::Bgra, false, Some(&import))
            .unwrap();
        assert!(frame.rgba().is_none());
        assert!(!shm.free());
        drop(frame);
        assert!(shm.free());
        // 上下反転した画像は GPU へ渡さず、並べ替えで戻す。
        let frame = shm
            .frame(5, 5, 20, PixelFormat::Bgra, true, Some(&import))
            .unwrap();
        assert!(frame.rgba().is_some() && shm.free());
    }
}
