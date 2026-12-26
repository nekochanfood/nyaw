//! 選択した文字の読み取り（primary selection）と、プロセスのウィンドウへの文字の入力とファイルのドロップ（X11。
//! SteamVR のゲームは、Wayland のセッションでも Xwayland のウィンドウを持つ）。

use std::{
    path::Path,
    sync::{
        Mutex, Once,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use arboard::{Clipboard, GetExtLinux, LinuxClipboardKind};
use os::keyboard::{KeyEvent, Output};
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xfixes::{ConnectionExt as _, SelectionEventMask},
        xproto::{
            AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask, InputFocus, MapState,
            Window,
        },
    },
    rust_connection::RustConnection,
};

use super::keyboard::{CONTROL_L, X11};
use crate::{Error, Icon, Selection, Source, SourceKind};

/// 前面化を待つ時間。
const FOREGROUND_WAIT: Duration = Duration::from_secs(1);
/// `Ctrl+V` キーを押したままにする時間。押してすぐ離すと、フレームごとにキーを読むゲーム（VRChat など）は押下に
/// 気づかない。60ms で VRChat（Proton）の入力欄に貼り付くことを確認した。
const KEY_HOLD: Duration = Duration::from_millis(60);

/// 選択中の文字列。内蔵コンポジターのウィンドウはそのウィンドウの選択を読み、ホスト画面は画面の選択を
/// 読む。押した箇所が選択内かは分からず、ホストの選択はアプリが解除しても残ることがある。
pub(crate) fn selected(source: &Source) -> Selection {
    if source.kind == SourceKind::Screen {
        watch_host_drags();
        *PRESSED.lock().unwrap() = Some(Instant::now());
    }
    let text = if source.kind == SourceKind::Window {
        compositor::primary_selection(source.target as u64)
    } else {
        Clipboard::new()
            .ok()
            .and_then(|mut c| c.get().clipboard(LinuxClipboardKind::Primary).text().ok())
    };
    Selection {
        text,
        ..Selection::default()
    }
}

/// 内蔵コンポジターでドラッグ中のアプリが指先に表示している画像。
pub(crate) fn drag_image() -> Option<Icon> {
    compositor::drag_icon().map(|i| Icon {
        width: i.width,
        height: i.height,
        rgba: i.rgba,
    })
}

use super::wlr_drag;
use super::xdnd::{TEXT, TEXT_SEND, URI_LIST};

/// 内容を持つ形式の名前（ブラウザーがドラッグした画像などに付ける）。
fn file_name(mime: &str) -> Option<&str> {
    mime.strip_prefix("application/octet-stream;name=")
        .map(|name| name.trim_matches('"'))
}

/// ブラウザーが、リンクの URL を渡す形式。
const MOZ_URL: &str = "text/x-moz-url";

fn is_item(mime: &str) -> bool {
    mime == URI_LIST || mime == MOZ_URL || file_name(mime).is_some() || mime.starts_with("image/")
}

/// ドラッグ中の内容がファイルや画像か。内蔵コンポジターのウィンドウはコンポジターに、X11 の画面は `XdndSelection` に問い合わせる。
pub(crate) fn drag_is_item(source: &Source) -> bool {
    if source.kind == SourceKind::Window {
        return compositor::drag_types().iter().any(|t| is_item(t));
    }
    let Some(pressed) = *PRESSED.lock().unwrap() else {
        return false;
    };
    // 押した後に始まったドラッグだけ（前のドラッグの所有は残る）。
    let found = host_types(pressed).is_some_and(|types| types.iter().any(|t| is_item(t)));
    if !found {
        probe_wayland_drag(pressed);
    }
    found
}

/// この押下に対応するホストのドラッグ形式（前のドラッグの所有は残る）。
fn host_types(pressed: Instant) -> Option<Vec<String>> {
    let drag = HOST_DRAG.lock().unwrap();
    let (at, types) = drag.as_ref()?;
    (*at == pressed).then(|| types.clone())
}

/// 押下後にホストの X11 アプリ（Xwayland を含む）が開始したドラッグの内容を `XdndSelection` から読んで `read` に
/// 渡す。Wayland セッションでも、コンポジターが Wayland のドラッグへ移すのを待たずに読める（KWin は移行途中で
/// 内容を落とすことがある）。X11 のドラッグでなければ `None`。
pub(super) fn host_x11_dragged<T>(
    read: impl FnOnce(&[String], &dyn Fn(&str) -> Option<Vec<u8>>) -> T,
) -> Option<T> {
    let pressed = (*PRESSED.lock().unwrap())?;
    if *X11_DRAG.lock().unwrap() != Some(pressed) {
        return None;
    }
    let (conn, screen) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots[screen].root;
    let types = super::xdnd::offered(&conn, root)
        .ok()
        .filter(|t| !t.is_empty())?;
    Some(read(&types, &|mime| {
        super::xdnd::read(&conn, root, mime).ok().flatten()
    }))
}

/// ホストの X11 のアプリが運んでいるドラッグが、リンクの URL か。
pub(super) fn host_link() -> Option<String> {
    let pressed = (*PRESSED.lock().unwrap())?;
    let types = host_types(pressed)?;
    let (conn, screen) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots[screen].root;
    link_of(&types, |mime| {
        super::xdnd::read(&conn, root, mime).ok().flatten()
    })
}

/// wlroots の画面で最後にポインターを置いた位置（出力, x, y）。
static POINTER: Mutex<Option<(u32, f32, f32)>> = Mutex::new(None);

pub(super) fn pointed_at(output: u32, x: f32, y: f32) {
    *POINTER.lock().unwrap() = Some((output, x, y));
}

/// ホストの Wayland ドラッグの形式を別スレッドで調べる。押下直後はまだドラッグが始まっていないことがあるため、
/// 見つかるまで `PROBE_EVERY` ごとに再調査する（調査中はポインターの下に覆う面を出すため間隔を空ける）。
fn probe_wayland_drag(pressed: Instant) {
    /// 最後に調べ始めた時刻と、その押下。
    static PROBED: Mutex<Option<(Instant, Instant)>> = Mutex::new(None);
    static RUNNING: AtomicBool = AtomicBool::new(false);
    const PROBE_EVERY: Duration = Duration::from_millis(300);
    let Some((output, x, y)) = *POINTER.lock().unwrap() else {
        return;
    };
    {
        let mut probed = PROBED.lock().unwrap();
        if probed.is_some_and(|(at, press)| press == pressed && at.elapsed() < PROBE_EVERY)
            || RUNNING.swap(true, Ordering::AcqRel)
        {
            return;
        }
        *probed = Some((Instant::now(), pressed));
    }
    let spawned = thread::Builder::new()
        .name("drag-probe".into())
        .spawn(move || {
            let offered =
                wlr_drag::Roam::new().and_then(|mut roam| match roam.point_on(output, x, y) {
                    Some(at) => roam.offered(at),
                    None => Ok(Vec::new()),
                });
            match offered {
                Ok(types) if !types.is_empty() => host_drag(pressed, types),
                Ok(_) => {}
                Err(error) => logger::debug!("cannot probe the drag", error = error),
            }
            RUNNING.store(false, Ordering::Release);
        });
    if spawned.is_err() {
        RUNNING.store(false, Ordering::Release);
    }
}

/// ホストのアプリのドラッグの形式を記録する。
fn host_drag(pressed: Instant, types: Vec<String>) {
    let current = PRESSED.lock().unwrap();
    if *current == Some(pressed) {
        *HOST_DRAG.lock().unwrap() = Some((pressed, types));
    }
}

/// 画面ミラーリングで最後に押下した時刻と、ホストのアプリが最後に開始したドラッグの時刻と形式。
static PRESSED: Mutex<Option<Instant>> = Mutex::new(None);
static HOST_DRAG: Mutex<Option<(Instant, Vec<String>)>> = Mutex::new(None);
/// X11 アプリがドラッグを開始した（`XdndSelection` を所有した）押下。
static X11_DRAG: Mutex<Option<Instant>> = Mutex::new(None);

/// ホストの X11 アプリ（Wayland セッションでは Xwayland アプリ）がドラッグを開始する（`XdndSelection` を所有する）
/// のを監視する。X11 がなければ何もしない。Wayland アプリのドラッグは `probe_wayland_drag` で判別する。
fn watch_host_drags() {
    static WATCH: Once = Once::new();
    if std::env::var_os("DISPLAY").is_none_or(|v| v.is_empty()) {
        return;
    }
    WATCH.call_once(|| {
        let _ = thread::Builder::new()
            .name("host-drag-watch".into())
            .spawn(|| {
                // 一時的なエラーで終了させず、少し待って監視を再開する。
                loop {
                    if let Err(error) = host_drags() {
                        logger::info!("cannot watch host drags", error = error);
                    }
                    thread::sleep(Duration::from_secs(5));
                }
            });
    });
}

fn host_drags() -> Result<(), Error> {
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    conn.xfixes_query_version(5, 0)?.reply()?;
    let selection = atom(&conn, "XdndSelection")?;
    conn.xfixes_select_selection_input(root, selection, SelectionEventMask::SET_SELECTION_OWNER)?;
    conn.flush()?;
    // 内容を調べる接続は分ける（応答を待つ間に通知を読み捨てないようにするため）。
    let (asking, _) = x11rb::connect(None)?;
    loop {
        if let Event::XfixesSelectionNotify(_) = conn.wait_for_event()? {
            let pressed = *PRESSED.lock().unwrap();
            if let Some(pressed) = pressed {
                *X11_DRAG.lock().unwrap() = Some(pressed);
                host_drag(pressed, super::xdnd::offered(&asking, root)?);
            }
        }
    }
}

/// ドラッグ中の内容。ファイルがあればその URI 一覧、なければ文字列。
pub(crate) fn dragged_data() -> Option<(&'static [&'static str], Vec<u8>)> {
    let types = compositor::drag_types();
    if types.iter().any(|t| is_item(t)) {
        let uris = dragged_uris();
        if !uris.is_empty() {
            return Some((&[URI_LIST][..], uri_list(&uris)));
        }
    }
    let text = TEXT.iter().find(|t| types.iter().any(|o| o == *t))?;
    let bytes = compositor::read_drag(text)?;
    // 提示する形式は [`TEXT_SEND`]（UTF-8 の形式だけ）のため、バイト列を UTF-8 にそろえる。
    // `STRING` は Latin-1 なので変換し、`TEXT`（複合テキスト）は変換できないものとして送らない。
    let bytes = match *text {
        "STRING" => bytes
            .iter()
            .map(|&b| b as char)
            .collect::<String>()
            .into_bytes(),
        "TEXT" if bytes.contains(&0x1b) => return None,
        _ => bytes,
    };
    Some((&TEXT_SEND[..], bytes))
}

/// 内蔵コンポジターでドラッグ中のアプリが運んでいるリンクの URL。ドラッグ中に呼ぶ。
pub(crate) fn dragged_link() -> Option<String> {
    link_of(&compositor::drag_types(), compositor::read_drag)
}

/// X11 のブラウザーは、HTML や URL を UTF-16 で渡すことがある。
fn decode(bytes: &[u8]) -> String {
    let (bytes, big_endian) = match bytes {
        [0xff, 0xfe, rest @ ..] => (rest, false),
        [0xfe, 0xff, rest @ ..] => (rest, true),
        _ if bytes.get(1) == Some(&0) => (bytes, false),
        _ => return String::from_utf8_lossy(bytes).into_owned(),
    };
    let unit: fn([u8; 2]) -> u16 = if big_endian {
        u16::from_be_bytes
    } else {
        u16::from_le_bytes
    };
    let units: Vec<_> = bytes.as_chunks::<2>().0.iter().copied().map(unit).collect();
    String::from_utf16_lossy(&units)
}

/// ブラウザーのドラッグが運んでいる、リンクの URL（リンクで囲んだ画像も含む）。画像そのもののドラッグは、画像の
/// アドレスを URL として渡すので、HTML の画像のアドレスと同じなら画像として扱う。
pub(super) fn link_of(types: &[String], read: impl Fn(&str) -> Option<Vec<u8>>) -> Option<String> {
    let text = |mime: &str| {
        types
            .iter()
            .any(|t| t == mime)
            .then(|| read(mime))
            .flatten()
            .map(|bytes| decode(&bytes))
    };
    // 先頭の行が URL の形式のもの。
    let url = [URI_LIST, MOZ_URL, "text/plain"].iter().find_map(|mime| {
        let line = text(mime)?
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with('#'))?
            .to_owned();
        let (scheme, _) = line.split_once("://")?;
        let web = !scheme.is_empty()
            && scheme != "file"
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c));
        web.then_some(line)
    })?;
    let html = text("text/html").unwrap_or_default();
    let image = html.split("src=").nth(1).and_then(|rest| {
        let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        rest[1..]
            .split(quote)
            .next()
            .map(html_escape::decode_html_entities)
    });
    (image.as_deref() != Some(&url)).then_some(url)
}

pub(super) fn uri_list(uris: &[String]) -> Vec<u8> {
    uris.iter()
        .map(|u| format!("{u}\r\n"))
        .collect::<String>()
        .into_bytes()
}

/// 内蔵コンポジターでドラッグ中の内容を渡せる URI に変換する。ドラッグ中に呼ぶ。
pub(crate) fn dragged_uris() -> Vec<String> {
    uris_of(&compositor::drag_types(), compositor::read_drag)
}

/// 実ファイルがあればその URI。なければ内容を一時ファイルに書き出した URI。どちらもなければ他の URI（Web の
/// アドレスなど）をそのまま渡す。
pub(super) fn uris_of(types: &[String], read: impl Fn(&str) -> Option<Vec<u8>>) -> Vec<String> {
    let list: Vec<String> = types
        .iter()
        .any(|t| t == URI_LIST)
        .then(|| read(URI_LIST))
        .flatten()
        .map(|bytes| {
            String::from_utf8_lossy(&bytes)
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty() && !line.starts_with('#'))
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    let files: Vec<String> = list
        .iter()
        .filter(|u| u.starts_with("file:"))
        .cloned()
        .collect();
    if !files.is_empty() {
        return files;
    }
    let named = types
        .iter()
        .find_map(|t| Some((t, file_name(t)?.to_owned())));
    let image = || {
        let mime = types
            .iter()
            .find(|t| *t == "image/png")
            .or_else(|| types.iter().find(|t| t.starts_with("image/")))?;
        let extension = mime["image/".len()..].split(['+', ';']).next()?;
        Some((mime, format!("image.{extension}")))
    };
    let written = named.or_else(image).and_then(|(mime, name)| {
        let bytes = read(mime).filter(|b| !b.is_empty())?;
        // 名前はキャプチャー元（Web ページなど）が決めるため、ディレクトリー指定を落とす。
        let path = crate::drop_folder()?.join(Path::new(&name).file_name()?);
        // 既存エントリー（リンクを含む）は追跡せず、新規作成したファイルのみに書く。
        write_new(&path, &bytes).then(|| file_uri(&path))
    });
    written.map_or(list, |uri| vec![uri])
}

/// `path` を新規に作成して `bytes` を書く。既存のエントリーは上書きも追跡もせず失敗する。
fn write_new(path: &Path, bytes: &[u8]) -> bool {
    use std::io::Write as _;
    let Ok(mut file) = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    else {
        return false;
    };
    if file.write_all(bytes).is_err() {
        // 自分で作ったファイルだけを消す。
        drop(file);
        let _ = std::fs::remove_file(path);
        return false;
    }
    true
}

fn file_uri(path: &Path) -> String {
    let mut uri = String::from("file://");
    for &byte in path.as_os_str().as_encoded_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            uri.push(byte.into());
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

/// プロセス `pid` に、X11（Xwayland を含む）のウィンドウがあるか。
pub(crate) fn has_x11_window(pid: u32) -> bool {
    x11rb::connect(None).is_ok_and(|(conn, screen)| {
        window_of(&conn, conn.setup().roots[screen].root, pid).is_ok_and(|w| w.is_some())
    })
}

/// プロセス `pid` が文字や項目を送れるウィンドウを持つか。X11 のウィンドウに加えて、
/// コンポジター（[`wm`]）が把握している Wayland のウィンドウもカウントする（`type_text` がそちらへも送れるため）。
/// カウントしなければ、候補が複数あるときに送れない候補（X11 ウィンドウを持つ別プロセス）を選びかねない。
/// コンポジターへの照会は最大数秒かかるため、呼び出し元スレッド（フレームループ）で
/// 待たず、ワーカーが調べた結果を返す。照会が終わっていないときは `None` を返し、「ウィンドウなし」と
/// 区別する（呼び出し側は未確認の候補がある間は候補を確定しない）。
pub(crate) fn window_presence(pid: u32) -> Option<bool> {
    if has_x11_window(pid) {
        return Some(true);
    }
    wayland_window(pid)
}

/// 各表示サーバーの一覧を一度だけ取り、候補全体を同じ結果から絞る。
pub(crate) fn unique_window_pid(candidates: &[u32]) -> Option<u32> {
    let mut pids = std::collections::HashSet::new();
    if let Ok((conn, screen)) = x11rb::connect(None) {
        visit_windows(
            &conn,
            conn.setup().roots[screen].root,
            |pid| candidates.contains(&pid),
            |pid, _, _| {
                pids.insert(pid);
            },
        )
        .ok()?;
    } else if std::env::var_os("DISPLAY").is_some_and(|display| !display.is_empty()) {
        return None;
    }
    pids.extend(wm::window_pids()?);
    let mut matches = candidates.iter().copied().filter(|pid| pids.contains(pid));
    let pid = matches.next()?;
    matches.next().is_none().then_some(pid)
}

/// コンポジターの照会結果キャッシュ。問い合わせ中のプロセスも保持し、同じ照会を重ねない。
/// 値の `None` は前回の照会失敗（時刻のみ保持し、再照会の間隔を空ける）。
#[derive(Default)]
struct WindowCache {
    entries: std::collections::HashMap<u32, (Option<bool>, Instant)>,
    pending: std::collections::HashSet<u32>,
}

/// 照会結果を保つ時間。これを過ぎた「持たない」結果は未確認として返し、調べ直す。
const WAYLAND_WINDOW_TTL: Duration = Duration::from_secs(5);

impl WindowCache {
    /// `pid` の結果（照会前・照会中・失敗直後は `None`）と、ワーカーへ照会を要求する必要があるか。
    /// 期限を過ぎた「持つ」結果は前回の結果を返しながら調べ直すが、「持たない」結果は古いと
    /// 未確認として返し、誤って別の候補を唯一の候補にしない。
    fn lookup(&mut self, pid: u32, now: Instant) -> (Option<bool>, bool) {
        let entry = self.entries.get(&pid).copied();
        let fresh = |at: Instant| now.duration_since(at) < WAYLAND_WINDOW_TTL;
        if self.pending.contains(&pid) {
            let cached = entry.and_then(|(window, at)| match window {
                Some(true) => Some(true),
                Some(false) if fresh(at) => Some(false),
                _ => None,
            });
            return (cached, false);
        }
        match entry {
            Some((Some(true), at)) if fresh(at) => (Some(true), false),
            Some((Some(true), _)) => {
                self.pending.insert(pid);
                (Some(true), true)
            }
            Some((Some(false), at)) if fresh(at) => (Some(false), false),
            Some((_, at)) if fresh(at) => (None, false),
            _ => {
                self.pending.insert(pid);
                (None, true)
            }
        }
    }

    fn store(&mut self, pid: u32, window: Option<bool>, now: Instant) {
        self.entries.insert(pid, (window, now));
        self.pending.remove(&pid);
    }

    fn cancel(&mut self, pid: u32) {
        self.pending.remove(&pid);
    }
}

static WAYLAND_WINDOWS: std::sync::LazyLock<Mutex<WindowCache>> =
    std::sync::LazyLock::new(|| Mutex::new(WindowCache::default()));

/// コンポジターが把握している Wayland のウィンドウを持つか。照会はワーカーへ要求し、前回の結果を即座に返す（未照会は `None`）。
fn wayland_window(pid: u32) -> Option<bool> {
    let (cached, ask) = WAYLAND_WINDOWS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .lookup(pid, Instant::now());
    if ask {
        ask_wayland_window(pid);
    }
    cached
}

/// ワーカーに `pid` の照会を要求する。ワーカーはチャンネルで受け取り、結果をキャッシュへ戻す。
fn ask_wayland_window(pid: u32) {
    static SENDER: std::sync::OnceLock<std::sync::mpsc::Sender<u32>> = std::sync::OnceLock::new();
    let sender = SENDER.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel();
        let _ = thread::Builder::new()
            .name("game-window-check".into())
            .spawn(move || {
                while let Ok(pid) = rx.recv() {
                    // 照会に失敗したときは「持たない」とせず、未確認（`None`）のまま残す。
                    let window = wm::window_presence(pid);
                    WAYLAND_WINDOWS
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .store(pid, window, Instant::now());
                }
            });
        tx
    });
    if sender.send(pid).is_err() {
        WAYLAND_WINDOWS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .cancel(pid);
    }
}

/// プロセス `pid` のウィンドウへ、`uris` をドロップする。
pub(crate) fn drop_uris(pid: u32, uris: &[String]) -> Result<(), Error> {
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let window =
        window_of(&conn, root, pid)?.ok_or_else(|| Error("the game has no X11 window".into()))?;
    super::xdnd::drop_data(&conn, root, window, None, &[URI_LIST], &uri_list(uris))
}

/// 文字入力を直列化する排他制御。フォーカス移動とクリップボード借用が要求同士で重ならないようにする。
/// 内部の `X11` は XTest の送信先。文字を割り当てたキーはアプリが後から読むため、入力後も割り当てを残す。
static TYPE_LOCK: Mutex<Option<X11>> = Mutex::new(None);

/// 左 Shift の evdev のキー番号と keysym。
const SHIFT: u16 = 42;
const SHIFT_L: u32 = 0xffe1;

/// プロセス `pid` のウィンドウを前に出して、`text` を入力する。ウィンドウが見つからないか前に出せない、または途中で
/// フォーカスが移ったら、ほかのアプリに入力しないようにやめる。
pub(crate) fn type_text(pid: u32, text: &str) -> Result<(), Error> {
    // ドラッグのリンクの入力は、共通の入口（`Stream::type_into`）を通らないため、ここでも整形する
    // （共通側でも同じ整形をする。二重に通しても結果は変わらない）。
    let text = &crate::text::one_line(text);
    let x11 = x11rb::connect(None)
        .map_err(Error::from)
        .and_then(|(conn, screen)| {
            let root = conn.setup().roots[screen].root;
            let window = window_of(&conn, root, pid)?;
            Ok(window.map(|window| (conn, root, window)))
        });
    // フォーカスの移動から貼り付けと復元の終わりまで、ほかの要求と重ねない。
    let mut typing = TYPE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // Wayland ではコンポジターのフォーカスも移す（Xwayland はコンポジターのフォーカスがないウィンドウに入力を渡さない）。
    // 手段はコンポジターごとに異なる（sway と Hyprland は IPC、KWin はスクリプト、GNOME は拡張）ため `wm` に要求する。
    let moved = wm::focus(pid, FOREGROUND_WAIT);
    if moved {
        thread::sleep(Duration::from_millis(100));
        // ホスト側へフォーカスを移したら、内蔵コンポジター側のフォーカス調停も外す。
        super::focus::host_pressed();
    }
    let Ok(Some((conn, root, window))) = x11 else {
        // Wayland のウィンドウは、コンポジターに `Ctrl+V` を送らせて貼り付ける。
        // 送る直前に、目的のウィンドウがフォーカスを持っているか確認する（クリップボードの保存中に移ることがある）。
        if !moved {
            return Err(Error("cannot find the game window".into()));
        }
        return super::paste::paste(text, || {
            super::keyboard::host_ctrl_v(KEY_HOLD, || wm::focused(pid)).unwrap_or_else(|| {
                Err(std::io::Error::other("the compositor cannot send keys").into())
            })
        });
    };
    activate(&conn, root, window)?;
    super::focus::host_pressed();
    // コンポジターが許可の確認なしでキーを送れる（GNOME の拡張、KWin の `fake_input`）なら、XTest を使わずそれで送る。
    // XTest のキーは GNOME の Xwayland のウィンドウに届かず、KDE では「リモートコントロール」の確認画面が出る。
    if moved && wm::chord_available() {
        // Xwayland は、フォーカスが移った後の最初の入力を落とす。害の無いキーを先に打つ。
        let shift = || Some(vec![SHIFT]);
        wm::chord(
            os::app().name,
            wm::Chord {
                keysyms: &[SHIFT_L],
                codes: &shift,
            },
            Duration::ZERO,
        )
        .transpose()
        .map_err(|e| Error(format!("compositor keys: {e}")))?;
        thread::sleep(Duration::from_millis(100));
        if !focused(&conn, root, window)? {
            return Err(Error("the game window lost the focus".into()));
        }
        return super::paste::paste(text, || {
            super::keyboard::host_ctrl_v(KEY_HOLD, || {
                focused(&conn, root, window).unwrap_or(false) && wm::focused(pid)
            })
            .unwrap_or_else(|| Err(std::io::Error::other("the compositor cannot send keys").into()))
        });
    }
    if typing.is_none() {
        *typing = Some(X11::new().map_err(Error)?);
    }
    let Some(keyboard) = typing.as_mut() else {
        return Ok(());
    };
    // Xwayland は、フォーカスが移った後の最初の入力を落とす。害の無いキーを先に打つ。
    if moved {
        keyboard
            .send(Output::Keys(
                [true, false]
                    .map(|down| KeyEvent { code: SHIFT, down })
                    .into(),
            ))
            .map_err(|e| Error(format!("XTest: {e}")))?;
        thread::sleep(Duration::from_millis(100));
    }
    // クリップボードを借りて貼り付ける。キーボードの配列に無い文字（日本語など）も送れる。
    if !focused(&conn, root, window)? {
        return Err(Error("the game window lost the focus".into()));
    }
    // data-control が無い Wayland の環境（GNOME）では、XTest のキーが Xwayland のウィンドウに届かない。
    // クリップボードも X11 側を借り（paste.rs）、`Ctrl+V` は portal の仮想キーボードで送る。
    if !super::paste::portal_keys()? {
        super::paste::paste(text, || {
            keyboard.chord(CONTROL_L, u32::from('v'), KEY_HOLD, || {
                input_focused(&conn, root, window).map_err(std::io::Error::other)
            })
        })
    } else {
        // クリップボードを借りる前に `portal` の許可を確認する（確認画面が出る間はまだ借りない）。
        // セッションとキーコードは貼り付けの間保持する（閉じると許可確認から再試行になる）。
        let (portal, codes) =
            super::portal::prepare_keys().map_err(|e| Error(format!("portal: {e}")))?;
        // `portal` のキーは Wayland のフォーカス先へ届く。X のフォーカスが合っていても、
        // コンポジター側で前面になる前に送ると別アプリに入力してしまうため、状態が付くのを待つ。
        let since = Instant::now();
        while !wm_focused(&conn, window)? {
            if since.elapsed() > FOREGROUND_WAIT {
                return Err(Error("the game window did not get the focus".into()));
            }
            thread::sleep(Duration::from_millis(10));
        }
        super::paste::paste(text, || {
            // 借りている間にフォーカスが移っていたら、送らない。
            let on_x =
                focused(&conn, root, window).map_err(|e| std::io::Error::other(e.to_string()))?;
            let on_wm =
                wm_focused(&conn, window).map_err(|e| std::io::Error::other(e.to_string()))?;
            if !on_x || !on_wm {
                return Err(std::io::Error::other("the game window lost the focus").into());
            }
            portal.ctrl_v_with(codes, KEY_HOLD)
        })
    }
}

fn atom(conn: &RustConnection, name: &str) -> Result<u32, Error> {
    Ok(conn.intern_atom(false, name.as_bytes())?.reply()?.atom)
}

/// `_NET_WM_PID` が `pid` の、画面に出ているウィンドウのうち、最も大きいもの。ウィンドウマネージャーが一覧
/// （`_NET_CLIENT_LIST`）を出さなければ、ルートの子と孫を調べる。
pub(super) fn window_of(
    conn: &RustConnection,
    root: Window,
    pid: u32,
) -> Result<Option<Window>, Error> {
    let mut best: Option<(u32, Window)> = None;
    visit_windows(
        conn,
        root,
        |owner| owner == pid,
        |_, window, area| {
            if best.is_none_or(|(a, _)| area > a) {
                best = Some((area, window));
            }
        },
    )?;
    Ok(best.map(|(_, window)| window))
}

fn visit_windows(
    conn: &RustConnection,
    root: Window,
    matches: impl Fn(u32) -> bool,
    mut visit: impl FnMut(u32, Window, u32),
) -> Result<(), Error> {
    let list = atom(conn, "_NET_CLIENT_LIST")?;
    let mut windows: Vec<Window> = conn
        .get_property(false, root, list, AtomEnum::WINDOW, 0, u32::MAX)?
        .reply()?
        .value32()
        .map(Iterator::collect)
        .unwrap_or_default();
    if windows.is_empty() {
        for child in conn.query_tree(root)?.reply()?.children {
            windows.push(child);
            if let Ok(tree) = conn.query_tree(child)?.reply() {
                windows.extend(tree.children);
            }
        }
    }
    let wm_pid = atom(conn, "_NET_WM_PID")?;
    for window in windows {
        // 調べる間に閉じたウィンドウは飛ばす。
        let Ok(property) = conn
            .get_property(false, window, wm_pid, AtomEnum::CARDINAL, 0, 1)?
            .reply()
        else {
            continue;
        };
        let Some(pid) = property
            .value32()
            .and_then(|mut v| v.next())
            .filter(|&pid| matches(pid))
        else {
            continue;
        };
        let (Ok(attributes), Ok(geometry)) = (
            conn.get_window_attributes(window)?.reply(),
            conn.get_geometry(window)?.reply(),
        ) else {
            continue;
        };
        let area = u32::from(geometry.width) * u32::from(geometry.height);
        if attributes.map_state == MapState::VIEWABLE {
            visit(pid, window, area);
        }
    }
    Ok(())
}

/// `window` を前面に出してフォーカスする。ウィンドウマネージャーには `_NET_ACTIVE_WINDOW` で要求し、なければ入力
/// フォーカスを直接移す。
fn activate(conn: &RustConnection, root: Window, window: Window) -> Result<(), Error> {
    let active = atom(conn, "_NET_ACTIVE_WINDOW")?;
    // `data[0] = 2` は、ページャーなどユーザーの操作を代行するプログラムからの要求。
    let message = ClientMessageEvent::new(32, window, active, [2, 0, 0, 0, 0]);
    conn.send_event(
        false,
        root,
        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
        message,
    )?;
    conn.set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME)?;
    conn.flush()?;
    let since = Instant::now();
    while !focused(conn, root, window)? {
        if since.elapsed() > FOREGROUND_WAIT {
            return Err(Error("the game window did not get the focus".into()));
        }
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

/// `window` の `_NET_WM_STATE` に `FOCUSED` が付いているか（コンポジター側で前面か）。
fn wm_focused(conn: &RustConnection, window: Window) -> Result<bool, Error> {
    let state = atom(conn, "_NET_WM_STATE")?;
    let focused = atom(conn, "_NET_WM_STATE_FOCUSED")?;
    Ok(conn
        .get_property(false, window, state, AtomEnum::ATOM, 0, 16)?
        .reply()?
        .value32()
        .is_some_and(|atoms| atoms.into_iter().any(|atom| atom == focused)))
}

/// `window` が入力を受ける状態か。
fn input_focused(conn: &RustConnection, root: Window, window: Window) -> Result<bool, Error> {
    let mut focus = conn.get_input_focus()?.reply()?.focus;
    // None と PointerRoot（X11 の特殊値）は入力先のウィンドウではない。
    while focus > 1 && focus != root {
        if focus == window {
            return Ok(true);
        }
        focus = conn.query_tree(focus)?.reply()?.parent;
    }
    Ok(false)
}

fn focused(conn: &RustConnection, root: Window, window: Window) -> Result<bool, Error> {
    let active = atom(conn, "_NET_ACTIVE_WINDOW")?;
    let focus = conn.get_input_focus()?.reply()?.focus;
    let named = conn
        .get_property(false, root, active, AtomEnum::WINDOW, 0, 1)?
        .reply()?
        .value32()
        .and_then(|mut v| v.next());
    Ok(focus == window || named == Some(window))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires an isolated X11 server (Xvfb)"]
    fn fresh_window_query_rejects_a_new_second_candidate() {
        use x11rb::{
            COPY_DEPTH_FROM_PARENT,
            protocol::xproto::{CreateWindowAux, WindowClass},
            wrapper::ConnectionExt as _,
        };

        let (conn, screen) = x11rb::connect(None).unwrap();
        let root = conn.setup().roots[screen].root;
        let wm_pid = atom(&conn, "_NET_WM_PID").unwrap();
        let show_window = |pid| {
            let window = conn.generate_id().unwrap();
            conn.create_window(
                COPY_DEPTH_FROM_PARENT,
                window,
                root,
                0,
                0,
                50,
                50,
                0,
                WindowClass::INPUT_OUTPUT,
                0,
                &CreateWindowAux::new(),
            )
            .unwrap()
            .check()
            .unwrap();
            conn.change_property32(
                x11rb::protocol::xproto::PropMode::REPLACE,
                window,
                wm_pid,
                AtomEnum::CARDINAL,
                &[pid],
            )
            .unwrap()
            .check()
            .unwrap();
            conn.map_window(window).unwrap().check().unwrap();
            window
        };
        let first = show_window(101);
        assert_eq!(unique_window_pid(&[101, 102]), Some(101));
        show_window(102);
        assert_eq!(unique_window_pid(&[101, 102]), None);
        conn.destroy_window(first).unwrap().check().unwrap();
        assert_eq!(unique_window_pid(&[101, 102]), Some(102));
    }

    #[test]
    fn a_drag_becomes_file_uris_or_a_temporary_file() {
        let types = |t: &[&str]| t.iter().map(|t| t.to_string()).collect::<Vec<_>>();
        // 実ファイルがあれば内容を読まずにそのまま渡す。
        let uris = uris_of(&types(&["text/uri-list", "image/png"]), |mime| {
            assert_eq!(mime, "text/uri-list");
            Some(b"# comment\r\nfile:///tmp/a%20b.png\r\n".to_vec())
        });
        assert_eq!(uris, ["file:///tmp/a%20b.png"]);
        // ブラウザーの画像は Web のアドレスと内容を渡すため、内容を書き出す。名前のディレクトリー指定は落とす。
        let offered = types(&[
            "text/uri-list",
            "application/octet-stream;name=\"../絵.png\"",
        ]);
        let uris = uris_of(&offered, |mime| {
            Some(match mime {
                "text/uri-list" => b"http://example.com/x.png".to_vec(),
                _ => b"png".to_vec(),
            })
        });
        let [uri] = uris.as_slice() else {
            panic!("{uris:?}");
        };
        assert!(
            uri.starts_with("file://") && uri.ends_with("/%E7%B5%B5.png"),
            "{uri}"
        );
        // 内容がなければアドレスを渡す。
        let uris = uris_of(&types(&["text/uri-list"]), |_| {
            Some(b"http://example.com/".to_vec())
        });
        assert_eq!(uris, ["http://example.com/"]);
        assert!(!is_item("text/plain;charset=utf-8"));
    }

    /// 照会は一度だけ要求し、「持つ」結果は期限後も返しつつ再照会する。
    /// 照会前・照会中と期限切れの「持たない」結果は未確認（`None`）として返す。
    /// 照会に失敗した結果は「持たない」として保持せず、期限内は再照会も要求しない。
    #[test]
    fn a_wayland_window_check_is_asked_for_once_and_reused_until_it_expires() {
        let mut cache = WindowCache::default();
        let start = Instant::now();
        assert_eq!(cache.lookup(7, start), (None, true));
        assert_eq!(cache.lookup(7, start), (None, false));
        cache.store(7, Some(true), start);
        assert_eq!(
            cache.lookup(7, start + Duration::from_secs(1)),
            (Some(true), false)
        );
        let expired = start + WAYLAND_WINDOW_TTL + Duration::from_secs(1);
        assert_eq!(cache.lookup(7, expired), (Some(true), true));
        assert_eq!(cache.lookup(7, expired), (Some(true), false));
        cache.store(7, Some(false), expired);
        assert_eq!(cache.lookup(7, expired), (Some(false), false));
        // 期限切れの「持たない」は未確認として返し、再照会を要求する。
        let stale = expired + WAYLAND_WINDOW_TTL + Duration::from_secs(1);
        assert_eq!(cache.lookup(7, stale), (None, true));
        assert_eq!(cache.lookup(7, stale), (None, false));
        // 照会失敗は「持たない」ではない。期限内は再要求せず、過ぎたら要求する。
        cache.store(7, None, stale);
        assert_eq!(cache.lookup(7, stale), (None, false));
        let retry = stale + WAYLAND_WINDOW_TTL + Duration::from_secs(1);
        assert_eq!(cache.lookup(7, retry), (None, true));
        assert_eq!(cache.lookup(8, retry), (None, true));
    }

    /// 既存のエントリー（リンクを含む）は追跡せず、新規ファイルのみに書く。
    #[cfg(unix)]
    #[test]
    fn write_new_never_follows_an_existing_entry() {
        let dir = std::env::temp_dir().join(format!("test-write-new-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("target.txt");
        std::fs::write(&target, b"keep").unwrap();
        let link = dir.join("link.txt");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(!write_new(&link, b"evil"));
        assert_eq!(std::fs::read(&target).unwrap(), b"keep");
        assert!(!write_new(&target, b"evil"));
        assert_eq!(std::fs::read(&target).unwrap(), b"keep");
        let fresh = dir.join("fresh.txt");
        assert!(write_new(&fresh, b"new"));
        assert_eq!(std::fs::read(&fresh).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_link_is_told_from_an_image_by_its_address() {
        let types: Vec<String> = ["text/x-moz-url", "text/html", "text/plain"]
            .map(String::from)
            .into();
        let drag = |html: &'static str, url: &'static str| {
            link_of(&types, move |mime| {
                Some(
                    match mime {
                        "text/html" => html,
                        _ => url,
                    }
                    .as_bytes()
                    .to_vec(),
                )
            })
        };
        // 画像そのもの。アドレスは、HTML の画像のアドレスと同じ。
        assert_eq!(drag("<img src=\"http://a/p.png\">", "http://a/p.png"), None);
        // リンクで囲んだ画像と、文字のリンク。
        assert_eq!(
            drag("<img src=\"http://a/p.png\">", "http://a/x.html").as_deref(),
            Some("http://a/x.html")
        );
        assert_eq!(
            drag(
                "<a href=\"http://a/x.html\">x</a>",
                "http://a/x.html
x"
            )
            .as_deref(),
            Some("http://a/x.html")
        );
        // X11 の Chromium は、HTML を UTF-16 で渡す。
        let utf16 = |text: &str| {
            text.encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<u8>>()
        };
        let html = utf16("<img src=\"http://a/p.png\">");
        assert_eq!(
            link_of(&types, |mime| Some(match mime {
                "text/html" => html.clone(),
                _ => b"http://a/p.png".to_vec(),
            })),
            None
        );
        // ファイルのアドレスは、リンクではない。
        assert_eq!(drag("", "file:///tmp/a.png"), None);
    }

    /// 実機のセッションでゲームウィンドウへ文字列を貼り付けられるか確認する。
    /// `PANTHER_TEXT_TARGET=x11|wayland` で受け手の種類を選び、`tests/linux_drag.sh gnome|hyprland`
    /// から実行する。GNOME では X11 の受け手のみ確認する（Wayland の受け手への送信は未対応）。
    #[test]
    #[ignore = "manual: needs a real GNOME or Hyprland session"]
    fn manual_text_forward_to_a_game_window() {
        use std::{process::Command, time::Instant};

        let target = std::env::var("PANTHER_TEXT_TARGET").unwrap_or_else(|_| "x11".to_owned());
        let backend = if target == "wayland" {
            "wayland"
        } else {
            "x11"
        };
        // 受け手のログは自分のみがアクセスできるディレクトリーに置く（共有 `/tmp` でのすり替えを防ぐ）。
        let dir = std::env::temp_dir().join(format!(
            "test-text-forward-{backend}-{}",
            std::process::id()
        ));
        {
            use std::os::unix::{fs::DirBuilderExt, fs::MetadataExt};
            match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let uid = std::fs::metadata(&dir).unwrap().uid();
                    assert_eq!(
                        uid,
                        unsafe { libc::geteuid() },
                        "the test directory is owned by another user: {}",
                        dir.display()
                    );
                }
                Err(e) => panic!("cannot create {}: {e}", dir.display()),
            }
        }
        let log = dir.join("game.log");
        let mut game = Command::new("python3")
            .env("GDK_BACKEND", backend)
            .args(["app.py", "target", "test-game", "100", "100"])
            .arg(&log)
            .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/linux_drag"))
            .spawn()
            .expect("the receiver app");
        let pid = game.id();
        let read = |log: &std::path::Path| std::fs::read_to_string(log).unwrap_or_default();
        let deadline = Instant::now() + Duration::from_secs(15);
        while !read(&log).contains("ready") && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
        let typed = type_text(pid, "ab語").and_then(|()| {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                let text = read(&log);
                if text.lines().any(|line| line.starts_with("text ")) {
                    break;
                }
                if Instant::now() >= deadline {
                    return Err(Error(format!("the game log is: {text}")));
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            // 追加入力が届くのを待ってから、キーの記録を除いた最後の入力を比べる。
            std::thread::sleep(Duration::from_millis(500));
            let text = read(&log);
            if text.lines().rfind(|line| line.starts_with("text ")) == Some("text ab語") {
                Ok(())
            } else {
                Err(Error(format!("the game log is: {text}")))
            }
        });
        let _ = game.kill();
        let _ = game.wait();
        typed.expect("the text to be pasted into the game window");
    }

    #[test]
    fn bom_marked_mozilla_urls_preserve_byte_order() {
        let url = "https://example.com/猫";
        for (bom, encode) in [
            ([0xff, 0xfe], u16::to_le_bytes as fn(u16) -> [u8; 2]),
            ([0xfe, 0xff], u16::to_be_bytes),
        ] {
            let bytes: Vec<_> = bom
                .into_iter()
                .chain(url.encode_utf16().flat_map(encode))
                .collect();
            assert_eq!(
                link_of(&[MOZ_URL.into()], |_| Some(bytes.clone())).as_deref(),
                Some(url)
            );
        }
    }

    #[test]
    fn html_entities_in_the_image_url_do_not_turn_an_image_into_a_link() {
        let types = [URI_LIST.into(), "text/html".into()];
        let image = "https://example.com/image?a=1&b=2";
        let link = "https://example.com/page";
        for (url, expected) in [(image, None), (link, Some(link))] {
            let found = link_of(&types, |mime| match mime {
                URI_LIST => Some(url.as_bytes().to_vec()),
                "text/html" => Some(b"<img src='https://example.com/image?a=1&amp;b=2'>".to_vec()),
                _ => None,
            });
            assert_eq!(found.as_deref(), expected);
        }
    }

    #[test]
    fn a_web_uri_in_the_uri_list_takes_priority_over_other_representations() {
        let types = ["text/plain", "text/x-moz-url", "text/uri-list"].map(String::from);
        let link = link_of(&types, |mime| {
            let data: &[u8] = match mime {
                "text/uri-list" => b"# browser\r\n\r\n https://example.com/target \r\n",
                "text/x-moz-url" => b"https://example.com/mozilla",
                "text/plain" => b"https://example.com/plain",
                _ => panic!("read of unoffered MIME type: {mime}"),
            };
            Some(data.to_vec())
        });
        assert_eq!(link.as_deref(), Some("https://example.com/target"));
    }

    #[test]
    fn an_unusable_uri_list_falls_back_to_a_utf16_browser_link() {
        let types = ["text/uri-list", "text/x-moz-url", "text/plain"].map(String::from);
        let link = link_of(&types, |mime| match mime {
            "text/uri-list" => Some(b"# local file\r\nfile:///tmp/a.png\r\n".to_vec()),
            "text/x-moz-url" => Some(
                "https://example.com/絵\r\nPage title"
                    .encode_utf16()
                    .flat_map(u16::to_le_bytes)
                    .collect(),
            ),
            "text/plain" => Some(b"https://example.com/plain".to_vec()),
            _ => panic!("read of unoffered MIME type: {mime}"),
        });
        assert_eq!(link.as_deref(), Some("https://example.com/絵"));
    }

    #[test]
    fn a_utf16_image_address_is_not_mistaken_for_a_browser_link() {
        let url = "https://example.com/猫.png";
        let types = [URI_LIST, "text/html"].map(String::from);
        for (offered, expected) in [
            (url, None),
            ("https://example.com/page", Some("https://example.com/page")),
        ] {
            let link = link_of(&types, |mime| match mime {
                URI_LIST => Some(offered.as_bytes().to_vec()),
                "text/html" => Some(
                    format!(r#"<img src="{url}">"#)
                        .encode_utf16()
                        .flat_map(u16::to_le_bytes)
                        .collect(),
                ),
                _ => panic!("read of unoffered MIME type: {mime}"),
            });
            assert_eq!(link.as_deref(), expected);
        }
    }

    #[test]
    fn a_local_file_offer_takes_precedence_over_image_data_and_web_uris() {
        let types = [URI_LIST, "image/png"].map(String::from);
        let uris = uris_of(&types, |mime| {
            match mime {
            URI_LIST => Some(
                b"# copied files\r\nfile:///tmp/a%20b.png\r\nhttps://example.com/a.png\r\nfile:///tmp/c.png\r\n"
                    .to_vec(),
            ),
            _ => panic!("a local file offer should not read {mime}"),
        }
        });
        assert_eq!(uris, ["file:///tmp/a%20b.png", "file:///tmp/c.png"]);
    }

    #[test]
    fn local_files_and_plain_selection_text_are_not_links() {
        let types = [URI_LIST, "text/plain"].map(String::from);
        let link = link_of(&types, |mime| match mime {
            URI_LIST => Some(b"file:///tmp/local.png".to_vec()),
            "text/plain" => Some(b"see https://example.com/page".to_vec()),
            _ => panic!("read of unoffered MIME type: {mime}"),
        });
        assert!(link.is_none());
    }

    #[test]
    fn an_empty_image_offer_keeps_the_original_uri_list() {
        let types = ["text/uri-list", "image/png"].map(String::from);
        let uris = uris_of(&types, |mime| match mime {
            "text/uri-list" => Some(
                b"# comment\r\nhttps://example.com/a.png\r\n\r\nhttps://example.com/b.png\n"
                    .to_vec(),
            ),
            "image/png" => Some(Vec::new()),
            _ => panic!("read of unoffered MIME type: {mime}"),
        });
        assert_eq!(
            uris,
            ["https://example.com/a.png", "https://example.com/b.png"]
        );
        assert_eq!(
            uri_list(&uris),
            b"https://example.com/a.png\r\nhttps://example.com/b.png\r\n"
        );
    }
}
