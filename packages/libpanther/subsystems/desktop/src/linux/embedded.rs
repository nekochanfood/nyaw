//! 内蔵コンポジター（`compositor` クレート）を、`desktop` のキャプチャー元およびミラーリングのセッションとして使う。コンポジターの
//! 型を `desktop` の型（[`Frame`]、[`Icon`] など）に変換し、左右の手の接点をマウス1台の操作にまとめる（[`Pointer`]）。
//! アプリのアイコンのように `desktop` が持つ情報もここで補う。

use std::{
    collections::HashMap,
    os::unix::net::UnixStream,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use super::{Inject, Pointer};
use crate::{
    Button, Cursor, EmbeddedApp, Error, Frame, Icon, InstalledApp, Popup, Session, SizeLimits,
    Source, SourceKind, Touch, TouchPhase, Wake,
};

/// コンポジターが `desktop` に依存する処理。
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

/// コンポジター（未起動なら起動する）。
pub(crate) fn shared() -> Result<Arc<compositor::Handle>, Error> {
    compositor::shared(HOST).map_err(error)
}

/// コンポジターをバックグラウンドで起動する。アプリ起動を押した時点で UI スレッドが起動待ちにならないようにする。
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

/// IME をコンポジターに接続するソケット（テストの IME が使用）。
pub(crate) fn connect_input_method() -> Result<UnixStream, Error> {
    compositor::connect_input_method(HOST).map_err(error)
}

/// キャッシュに残すアプリ数の上限。`app_id` はクライアント申告であり、種類が際限なく増えても溜まらないよう、
/// 上限を超えたら一括で破棄する（次に参照したときに再読み込みする）。
const MAX_CACHED_APPS: usize = 128;

/// `app_id` の `.desktop`（アプリ名とアイコン）。ファイル読み込みを避けるため、一度引いた結果をキャッシュする。
fn installed(app_id: &str) -> Option<InstalledApp> {
    static APPS: Mutex<Option<HashMap<String, Option<InstalledApp>>>> = Mutex::new(None);
    if app_id.is_empty() {
        return None;
    }
    let mut cache = APPS.lock().unwrap();
    let cache = cache.get_or_insert_default();
    if !cache.contains_key(app_id) && cache.len() >= MAX_CACHED_APPS {
        cache.clear();
    }
    cache
        .entry(app_id.to_owned())
        .or_insert_with(|| ::apps::installed_app(app_id))
        .clone()
}

fn source(w: compositor::WindowInfo) -> Source {
    Source {
        name: if w.title.is_empty() {
            w.app_id.clone()
        } else {
            w.title
        },
        kind: SourceKind::Window,
        icon: installed(&w.app_id).and_then(|app| app.icon),
        app: (!w.app_id.is_empty()).then_some(w.app_id),
        floating: w.floating,
        target: w.id as isize,
    }
}

/// コンポジターのウィンドウ一覧（未起動なら空）。
pub(super) fn sources() -> Vec<Source> {
    compositor::windows().into_iter().map(source).collect()
}

/// ウィンドウをまとめるアプリの識別子。`app_id` のないウィンドウは1つずつ別のアプリにする。
fn key(w: &compositor::WindowInfo) -> String {
    if w.app_id.is_empty() {
        format!("window-{}", w.id)
    } else {
        w.app_id.to_ascii_lowercase()
    }
}

/// ウィンドウをアプリごとにまとめる（最初のウィンドウが出た順）。`app` はアプリの名前とアイコンを引く。
fn group(
    windows: &[compositor::WindowInfo],
    app: impl Fn(&str) -> Option<InstalledApp>,
) -> Vec<EmbeddedApp> {
    let mut apps: Vec<EmbeddedApp> = Vec::new();
    for w in windows {
        let id = key(w);
        if let Some(known) = apps.iter_mut().find(|a| a.id == id) {
            known.dialogs += w.dialogs;
            continue;
        }
        let installed = app(&w.app_id);
        let name = installed
            .as_ref()
            .map(|a| a.name.clone())
            .or_else(|| {
                [&w.title, &w.app_id]
                    .into_iter()
                    .find(|n| !n.is_empty())
                    .cloned()
            })
            .unwrap_or_default();
        apps.push(EmbeddedApp {
            id,
            name,
            icon: installed.and_then(|a| a.icon),
            dialogs: w.dialogs,
        });
    }
    apps
}

pub(crate) fn apps() -> Vec<EmbeddedApp> {
    group(&compositor::windows(), installed)
}

fn windows_of(id: &str) -> impl Iterator<Item = compositor::WindowInfo> {
    compositor::windows()
        .into_iter()
        .filter(move |w| key(w) == id)
}

pub(crate) fn close_app(id: &str) {
    for w in windows_of(id) {
        compositor::close(w.id);
    }
}

/// アプリ `id` のプロセスを終了させる。X11 のアプリのウィンドウはプロセスを指せないので、起動した `.desktop` が
/// このウィンドウのものであるプロセスを加える。
pub(crate) fn terminate_app(id: &str, force: bool) {
    let windows: Vec<_> = windows_of(id).collect();
    let mut processes: Vec<_> = windows.iter().filter_map(|w| w.process.clone()).collect();
    for (desktop_id, members) in compositor::launched() {
        if let Some(app) = installed(&desktop_id)
            && windows.iter().any(|w| source(w.clone()).owned_by(&app))
        {
            processes.extend(members);
        }
    }
    logger::info!(
        "terminating an app",
        app = id,
        force = force,
        processes = processes.len()
    );
    compositor::terminate(&processes, force);
}

/// このプロセスが終了する前に、アプリが閉じるのを待つ時間と、SIGTERM の後に終了を待つ時間。
const CLOSE_WAIT: Duration = Duration::from_secs(5);
const TERM_WAIT: Duration = Duration::from_secs(3);

pub(crate) fn shutdown() {
    compositor::shutdown(CLOSE_WAIT, TERM_WAIT);
}

static TERMINATION: AtomicBool = AtomicBool::new(false);

extern "C" fn request_termination(_: libc::c_int) {
    TERMINATION.store(true, Ordering::Release);
}

/// `SIGINT`、`SIGTERM`、`SIGHUP` を受けても直ちに終了せず、[`termination_requested`] を `true` にする。呼び出し側は、アプリを
/// 終了させてから終わる。同じシグナルをもう一度受けると既定の動作（終了）になる。
pub(crate) fn handle_termination_signals() {
    for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        // SAFETY: ハンドラーは、シグナルの中で使えるアトミックの書き込みだけをする。
        unsafe {
            let mut previous: libc::sigaction = std::mem::zeroed();
            // 無視されているシグナル（nohup の SIGHUP など）は、そのままにする。
            if libc::sigaction(signal, std::ptr::null(), &mut previous) != 0
                || previous.sa_sigaction == libc::SIG_IGN
            {
                continue;
            }
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = request_termination as extern "C" fn(libc::c_int) as usize;
            action.sa_flags = libc::SA_RESETHAND | libc::SA_RESTART;
            libc::sigemptyset(&mut action.sa_mask);
            libc::sigaction(signal, &action, std::ptr::null_mut());
        }
    }
}

pub(crate) fn termination_requested() -> bool {
    TERMINATION.load(Ordering::Acquire)
}

/// ウィンドウの一覧が変わった回数。
pub(super) fn generation() -> u64 {
    compositor::generation()
}

/// 1つのウィンドウのミラーリング。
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
        self.pointer
            .release(&mut Injector(&self.inner, self.inner.window()));
    }
}

/// 左右の手の接点をまとめた操作を、コンポジターのポインターへ送る。
struct Injector<'a>(&'a compositor::Capture, u64);

impl Inject for Injector<'_> {
    fn motion(&mut self, x: f32, y: f32) -> Result<(), Error> {
        self.0.motion(self.1, x, y).map_err(error)
    }
    fn press(&mut self, button: Button, down: bool) -> Result<(), Error> {
        let button = match button {
            Button::Left => compositor::Button::Left,
            Button::Middle => compositor::Button::Middle,
            Button::Right => compositor::Button::Right,
        };
        self.0.press(self.1, button, down).map_err(error)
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
        let window = self.inner.window();
        self.pointer
            .send(&mut Injector(&self.inner, window), touch, button)
    }

    // コンポジターのウィンドウ同士は、押したまま別ウィンドウの座標へ送れば Wayland のドラッグ＆ドロップになる。
    // ホストの画面へは、離すときにドラッグの内容を読んで渡す（X11 と wlroots の画面）。
    // ponytail: ホストの画面からは受け取れない。必要になったらホストのドラッグをコンポジターのドラッグに橋渡しする。
    fn touch_over(&mut self, touch: Touch, onto: &Source) -> Result<(), Error> {
        if onto.kind != SourceKind::Window {
            if touch.phase != TouchPhase::Up {
                return Ok(());
            }
            let data = super::text::dragged_data();
            self.touch(Touch {
                phase: TouchPhase::Cancel,
                ..touch
            })?;
            // 渡せなくてもミラーリングは続ける。
            if let Some((types, data)) = data
                && let Err(error) = super::drop_on_screen(onto, touch.x, touch.y, types, &data)
            {
                logger::warn!("cannot drop onto the screen", error = error);
            }
            return Ok(());
        }
        // 解放時に移動先が閉じていても、コンポジターは移動先なしでシート（`wl_seat`）の押下を解放する。
        self.pointer.send(
            &mut Injector(&self.inner, onto.target as u64),
            touch,
            Button::Left,
        )
    }

    // アプリのドラッグは内蔵コンポジター内限定で、ゲームのウィンドウへは持ち出せない。内容を読んで取り消し、XDND で渡す。
    fn drop_into(&mut self, touch: Touch, pid: u32) -> Result<(), Error> {
        // 離すとドラッグが終わるので、先に読む。
        let link = super::text::dragged_link();
        let uris = if link.is_some() {
            Vec::new()
        } else {
            super::text::dragged_uris()
        };
        for phase in [TouchPhase::Move, TouchPhase::Cancel] {
            self.touch(Touch { phase, ..touch })?;
        }
        // 渡せなくてもミラーリングは続ける。
        if let Some(url) = link {
            if let Err(error) = super::text::type_text(pid, &crate::text::one_line(&url)) {
                logger::warn!("cannot type into the game", pid = pid, error = error);
            }
        } else if uris.is_empty() {
            logger::warn!("the dragged item has no file to hand over", pid = pid);
        } else if let Err(error) = super::drop_on_window(pid, &uris) {
            logger::warn!("cannot drop onto the game window", pid = pid, error = error);
        }
        Ok(())
    }

    fn scroll(&mut self, x: f32, y: f32, dx: f32, dy: f32) -> Result<(), Error> {
        self.pointer.scroll(
            &mut Injector(&self.inner, self.inner.window()),
            x,
            y,
            dx,
            dy,
        )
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

    fn size_limits(&self) -> Option<SizeLimits> {
        let limits = self.inner.size_limits();
        Some(SizeLimits {
            min: limits.min,
            max: limits.max,
        })
    }

    fn cursor(&mut self) -> Option<Arc<Cursor>> {
        // ミラーリング側は値比較（`PartialEq`）でカーソル変化を判定するため、毎回ラップし直してよい。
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

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: u64, app_id: &str, title: &str, dialogs: usize) -> compositor::WindowInfo {
        compositor::WindowInfo {
            floating: false,
            id,
            title: title.into(),
            app_id: app_id.into(),
            process: None,
            dialogs,
        }
    }

    /// 同じアプリのウィンドウは1件にまとめ、ダイアログ数を合算する。`app_id` のないウィンドウは別々に扱う。
    #[test]
    fn windows_are_grouped_by_app() {
        let windows = [
            window(1, "org.kde.Kate", "a.txt", 0),
            window(2, "", "untitled", 0),
            window(3, "org.kde.kate", "b.txt", 2),
            window(4, "", "", 0),
        ];
        let apps = group(&windows, |id| {
            (id == "org.kde.Kate").then(|| InstalledApp {
                name: "Kate".into(),
                id: id.into(),
                exe: None,
                icon: None,
            })
        });
        let found: Vec<_> = apps
            .iter()
            .map(|a| (a.id.as_str(), a.name.as_str(), a.dialogs))
            .collect();
        assert_eq!(
            found,
            [
                ("org.kde.kate", "Kate", 2),
                ("window-2", "untitled", 0),
                ("window-4", "", 0)
            ]
        );
    }
}
