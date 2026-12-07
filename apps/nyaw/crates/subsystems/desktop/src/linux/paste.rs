//! 貼り付けでの入力。クリップボードを一時的に借りて、`Ctrl+V` を送り、元の中身へ戻す。
//!
//! キーボードの配列に無い文字（日本語など）も送れる。借りている間も、クリップボードの履歴（KDE の Klipper、CopyQ など、
//! `x-kde-passwordManagerHint` を見る管理ソフト）には残さない。
//!
//! - **Wayland**（`wl-clipboard-rs`。data-control が要る）: 元の中身を、形式ごと（HTML つきの文字、画像、空を含む）に保存して、
//!   同じ形式で戻す。保存できない形式があるときは、クリップボードに触らずに貼り付けない。
//! - **X11**（`arboard`）: 元の中身が文字なら文字を、画像なら画像を戻す。それ以外（ファイル一覧など）は戻せないので、
//!   空として扱う。
//!   Wayland でも、data-control が無い環境（GNOME）ではこちらを使い、Xwayland のウィンドウへ貼り付ける。
//!
//! 貼り付けは直列化する。借用と復元が重なると、戻す内容を取り違える。
//! 借用中にほかのアプリがクリップボードを差し替えていたら、元の中身を戻して上書きしない（Windows の貼り付けと同じ）。

use std::{
    collections::HashSet,
    io::{self, Read},
    os::fd::AsFd,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

use arboard::{Clipboard, ImageData, SetExtLinux};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use wl_clipboard_rs::{
    copy::{self, MimeSource, MimeType, Options, Source},
    paste::{self, ClipboardType, Seat},
};

use crate::Error;

/// `Ctrl+V` を送ってから、ゲームがクリップボードを読み終えるのを待つ時間。読む前に戻すと、元の中身が貼り付いてしまう。
const WAIT: Duration = Duration::from_millis(500);
/// 保存する中身の合計の上限。超えるときは、戻せなくなるのを避けて、貼り付けない。
const MAX_SAVED: u64 = 64 * 1024 * 1024;
/// 履歴に残さないことを、クリップボードの管理ソフトに伝える形式（KDE の Klipper、CopyQ など）。
const HINT_MIME: &str = "x-kde-passwordManagerHint";
const HINT: &[u8] = b"secret";
/// クリップボードの形式を読む上限時間。所有者が応答しなければ、滞留させずに諦める。
const READ_WAIT: Duration = Duration::from_secs(5);

/// 貼り付けの直列化。借用・送信・復元はこのロックを持ったまま行う。
static SERIAL: Mutex<()> = Mutex::new(());

/// `text` を貼り付ける。`send` は、貼り付けを起こすキー（`Ctrl+V`）を送り、送れたかを返す。送れなかったとき、
/// クリップボードを借りられなかったときは、エラーを返す（クリップボードは、元の中身に戻してある）。
pub(super) fn paste(text: &str, send: impl FnOnce() -> io::Result<bool>) -> Result<(), Error> {
    let _held = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    if wayland() && wayland_clipboard()? {
        paste_wayland(text, send)
    } else {
        paste_x11(text, send)
    }
}

/// 今の文字が借りた文字か。
fn still_ours(current: Option<&str>, borrowed: &str) -> bool {
    current == Some(borrowed)
}

/// Wayland のクリップボードを借りられるか（data-control があるか）。結果は一度だけ覚える。
/// 確認が通信エラーで失敗したときは覚えずにエラーを返し、次回に調べ直す。
/// 無い環境（GNOME）では Wayland のクリップボードは借りられず、X11 側（Xwayland）を使う。
/// 確認画面を出す portal と違い、借りるだけなので利用者の操作は要らない。
pub(super) fn wayland_clipboard() -> Result<bool, Error> {
    static AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if let Some(available) = AVAILABLE.get() {
        return Ok(*available);
    }
    let available = clipboard_available(paste::get_mime_types(
        ClipboardType::Regular,
        Seat::Unspecified,
    ))
    .map_err(clipboard_error)?;
    let _ = AVAILABLE.set(available);
    Ok(available)
}

/// 貼り付けのキーを portal で送る環境か。Wayland だが data-control が無い環境（GNOME）に限る。
/// X11 の環境では従来どおり XTest で送る。確認に失敗したときはそのエラーを返し、
/// 経路を選ぶ前に貼り付けを中止する (確認のやり直しで経路が入れ替わらないように)。
pub(super) fn portal_keys() -> Result<bool, Error> {
    Ok(wayland() && !wayland_clipboard()?)
}

fn clipboard_available(
    result: Result<HashSet<String>, paste::Error>,
) -> Result<bool, paste::Error> {
    match result {
        Ok(_) => Ok(true),
        Err(paste::Error::ClipboardEmpty | paste::Error::NoMimeType | paste::Error::NoSeats) => {
            Ok(true)
        }
        Err(paste::Error::MissingProtocol { .. }) => Ok(false),
        Err(error) => Err(error),
    }
}

fn paste_wayland(text: &str, send: impl FnOnce() -> io::Result<bool>) -> Result<(), Error> {
    let saved = save()?;
    let result = catch_unwind(AssertUnwindSafe(|| {
        wayland_set(text).and_then(|()| send_and_wait(send))
    }));
    // 送信側が panic しても、借用したまま終わらせない。
    if still_borrowed(text) {
        restore(saved);
    } else {
        logger::warn!("the clipboard text changed during paste, so it was not restored");
    }
    finish(result)
}

fn paste_x11(text: &str, send: impl FnOnce() -> io::Result<bool>) -> Result<(), Error> {
    let mut clipboard = Clipboard::new().map_err(|e| Error(format!("clipboard: {e}")))?;
    // 保存できない大きさの画像は、借りる前に中止する（借りたあとに消すことはしない）。
    let previous = Previous::read(&mut clipboard)?;
    let mut clipboard = Some(clipboard);
    let result = catch_unwind(AssertUnwindSafe(|| {
        let clipboard = clipboard
            .as_mut()
            .expect("clipboard is taken by this closure");
        clipboard
            .set()
            .exclude_from_history()
            .text(text)
            .map_err(|e| Error(format!("clipboard: {e}")))?;
        send_and_wait(send)
    }));
    let Some(mut clipboard) = clipboard else {
        return finish(result);
    };
    if still_ours(clipboard.get_text().ok().as_deref(), text) {
        if let Err(error) = previous.restore(&mut clipboard) {
            logger::warn!("cannot restore the clipboard", error = error);
        }
    } else {
        logger::warn!("the clipboard text changed during paste, so it was not restored");
    }
    finish(result)
}

/// 借用前のクリップボード（X11）。文字・画像・それ以外を分ける。
enum Previous {
    Text(String),
    Image(ImageData<'static>),
    Empty,
}

impl Previous {
    fn read(clipboard: &mut Clipboard) -> Result<Self, Error> {
        if let Ok(text) = clipboard.get_text() {
            return Ok(Self::Text(text));
        }
        // 画像は、大きさを確認してから読む。大きすぎる画像を読み込むと、所有者が渡す分だけメモリを使うため。
        match clipboard_png_size() {
            PngSize::Has(size) if size as u64 <= MAX_SAVED => {
                Ok(clipboard.get_image().map_or(Self::Empty, Self::Image))
            }
            PngSize::Has(_) => Err(Error("the clipboard image is too large to hold".into())),
            PngSize::None => Ok(Self::Empty),
            PngSize::Unknown => Err(Error("cannot check the clipboard contents".into())),
        }
    }

    fn restore(self, clipboard: &mut Clipboard) -> Result<(), arboard::Error> {
        match self {
            Self::Text(text) => clipboard.set().exclude_from_history().text(text),
            Self::Image(image) => clipboard.set().exclude_from_history().image(image),
            Self::Empty => clipboard.clear(),
        }
    }
}

/// CLIPBOARD の PNG の大きさの確認結果。
enum PngSize {
    /// PNG がある（バイト数）。
    Has(usize),
    /// PNG が無い。
    None,
    /// 確かめられなかった（接続できない・応答が無いなど）。
    Unknown,
}

/// CLIPBOARD の PNG の大きさを、データを読み取る前に確かめる。属性の長さだけを読み、本文は読まない。
fn clipboard_png_size() -> PngSize {
    use x11rb::{
        connection::Connection as _,
        protocol::{
            Event,
            xproto::{AtomEnum, ConnectionExt as _, CreateWindowAux, WindowClass},
        },
    };
    let Ok((conn, screen)) = x11rb::connect(None) else {
        return PngSize::Unknown;
    };
    let root = conn.setup().roots[screen].root;
    let Ok(requestor) = conn.generate_id() else {
        return PngSize::Unknown;
    };
    let created = conn.create_window(
        0,
        requestor,
        root,
        0,
        0,
        1,
        1,
        0,
        WindowClass::INPUT_ONLY,
        0,
        &CreateWindowAux::new(),
    );
    if created.is_err() {
        return PngSize::Unknown;
    }
    // 途中で失敗しても、要求元の窓は必ず破棄する。
    let result = (|| {
        let clipboard = conn
            .intern_atom(false, b"CLIPBOARD")
            .ok()?
            .reply()
            .ok()?
            .atom;
        let png = conn
            .intern_atom(false, b"image/png")
            .ok()?
            .reply()
            .ok()?
            .atom;
        let property = conn
            .intern_atom(false, b"NYAW_PASTE_PNG_SIZE")
            .ok()?
            .reply()
            .ok()?
            .atom;
        conn.convert_selection(requestor, clipboard, png, property, x11rb::CURRENT_TIME)
            .ok()?;
        conn.flush().ok()?;
        let deadline = Instant::now() + READ_WAIT;
        while Instant::now() < deadline {
            match conn.poll_for_event().ok()? {
                Some(Event::SelectionNotify(notify)) if notify.requestor == requestor => {
                    if notify.property == x11rb::NONE {
                        return Some(PngSize::None);
                    }
                    let reply = conn
                        .get_property(true, requestor, property, AtomEnum::ANY, 0, 0)
                        .ok()?
                        .reply()
                        .ok()?;
                    return Some(PngSize::Has(reply.value.len() + reply.bytes_after as usize));
                }
                Some(_) => {}
                None => thread::sleep(Duration::from_millis(2)),
            }
        }
        Some(PngSize::Unknown)
    })();
    let _ = conn.destroy_window(requestor);
    let _ = conn.flush();
    result.unwrap_or(PngSize::Unknown)
}

/// 送信の結果を返す。panic していたら、復元の後にそのまま伝播させる。
fn finish<T>(result: Result<Result<T, Error>, Box<dyn std::any::Any + Send>>) -> Result<T, Error> {
    match result {
        Ok(result) => result,
        Err(panic) => resume_unwind(panic),
    }
}

fn send_and_wait(send: impl FnOnce() -> io::Result<bool>) -> Result<(), Error> {
    match send() {
        Ok(true) => {
            thread::sleep(WAIT);
            Ok(())
        }
        Ok(false) => Err(Error("the keyboard has no Ctrl+V".into())),
        Err(error) => Err(Error(format!("XTest: {error}"))),
    }
}

fn wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
}

fn clipboard_error(error: impl std::fmt::Display) -> Error {
    Error(format!("clipboard: {error}"))
}

/// 形式（MIME タイプ）と、その中身。履歴に残さない指定は含めない。
type Saved = Vec<(String, Vec<u8>)>;

/// 今のクリップボードの中身を、すべて保存する。空なら空の一覧。
/// 1 つでも読めなければエラーにする（読めない形式を借用のあとに失わせないため）。
fn save() -> Result<Saved, Error> {
    let mimes: HashSet<String> =
        match paste::get_mime_types(ClipboardType::Regular, Seat::Unspecified) {
            Ok(mimes) => mimes,
            Err(paste::Error::ClipboardEmpty | paste::Error::NoMimeType) => return Ok(Vec::new()),
            Err(error) => return Err(clipboard_error(error)),
        };
    let mut budget = MAX_SAVED;
    let mut saved = Vec::new();
    for mime in mimes.into_iter().filter(|m| m != HINT_MIME) {
        let (mut pipe, _) = paste::get_contents(
            ClipboardType::Regular,
            Seat::Unspecified,
            paste::MimeType::Specific(&mime),
        )
        .map_err(|error| {
            Error(format!(
                "clipboard: cannot save the {mime} contents: {error}"
            ))
        })?;
        let bytes =
            read_within(&mut pipe, budget as usize + 1, READ_WAIT).map_err(clipboard_error)?;
        if bytes.len() as u64 > budget {
            return Err(Error("the clipboard is too large to hold".into()));
        }
        budget -= bytes.len() as u64;
        saved.push((mime, bytes));
    }
    Ok(saved)
}

/// 借りている間の文字が、そのまま残っているか。ほかのアプリが差し替えていたら偽。
fn still_borrowed(text: &str) -> bool {
    let Ok(mimes) = paste::get_mime_types(ClipboardType::Regular, Seat::Unspecified) else {
        return false;
    };
    if !mimes.contains(HINT_MIME) {
        return false;
    }
    let Some(mime) = mimes
        .iter()
        .find(|m| m.starts_with("text/plain") || m.as_str() == "UTF8_STRING")
    else {
        return false;
    };
    let Ok((mut pipe, _)) = paste::get_contents(
        ClipboardType::Regular,
        Seat::Unspecified,
        paste::MimeType::Specific(mime),
    ) else {
        return false;
    };
    read_within(&mut pipe, text.len() + 1, READ_WAIT).is_ok_and(|bytes| bytes == text.as_bytes())
}

/// `reader` を `limit` バイトまで、`wait` のあいだに読む。時間内に読み切れなければエラー。
fn read_within<R: Read + AsFd>(
    reader: &mut R,
    limit: usize,
    wait: Duration,
) -> io::Result<Vec<u8>> {
    let deadline = Instant::now() + wait;
    let step = Timespec {
        tv_sec: 0,
        tv_nsec: 10_000_000,
    };
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        if bytes.len() >= limit {
            return Ok(bytes);
        }
        let remain = deadline.saturating_duration_since(Instant::now());
        if remain.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "clipboard owner did not answer",
            ));
        }
        if poll(
            &mut [PollFd::new(&reader.as_fd(), PollFlags::IN)],
            Some(&step),
        )
        .unwrap_or(0)
            == 0
        {
            continue;
        }
        let take = chunk.len().min(limit - bytes.len());
        match reader.read(&mut chunk[..take])? {
            0 => return Ok(bytes),
            read => bytes.extend_from_slice(&chunk[..read]),
        }
    }
}

fn sources(contents: Vec<(MimeType, Vec<u8>)>) -> Vec<MimeSource> {
    contents
        .into_iter()
        .chain([(MimeType::Specific(HINT_MIME.into()), HINT.to_vec())])
        .map(|(mime_type, bytes)| MimeSource {
            source: Source::Bytes(bytes.into_boxed_slice()),
            mime_type,
        })
        .collect()
}

fn wayland_set(text: &str) -> Result<(), Error> {
    let mut options = Options::new();
    options.clipboard(copy::ClipboardType::Regular);
    options
        .copy_multi(sources(vec![(MimeType::Text, text.as_bytes().to_vec())]))
        .map_err(clipboard_error)
}

/// 保存した中身を、同じ形式で戻す。戻せなくても、貼り付けた結果は変わらないので、記録だけする。
/// 空だった場合は、空の文字にする。クリップボードを消しても、Xwayland が、送った文字を提示し続けることがあるため。
fn restore(saved: Saved) {
    let contents = if saved.is_empty() {
        vec![(MimeType::Text, Vec::new())]
    } else {
        saved
            .into_iter()
            .map(|(mime, bytes)| (MimeType::Specific(mime), bytes))
            .collect()
    };
    let mut options = Options::new();
    options.clipboard(copy::ClipboardType::Regular);
    if let Err(error) = options.copy_multi(sources(contents)) {
        logger::warn!("cannot restore the clipboard", error = error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// data-control が無いときだけ、Wayland のクリップボードを使えないと判定する。
    /// それ以外の確認エラーは、使えるかどうかを決めずにエラーとして返す。
    #[test]
    fn only_a_missing_data_control_protocol_is_unavailable() {
        let missing = Err(paste::Error::MissingProtocol {
            name: "ext_data_control_manager_v1",
            version: 1,
        });
        assert!(!clipboard_available(missing).unwrap());
        assert!(clipboard_available(Err(paste::Error::ClipboardEmpty)).unwrap());
        assert!(clipboard_available(Err(paste::Error::NoMimeType)).unwrap());
        assert!(clipboard_available(Ok(HashSet::new())).unwrap());
        assert!(
            clipboard_available(Err(paste::Error::SocketOpenError(std::io::Error::other(
                "x"
            ))))
            .is_err()
        );
    }

    /// 借りている間に中身が変わっていたら、元へは戻さない。
    #[test]
    fn only_our_text_is_restored_over() {
        assert!(still_ours(Some("ab語"), "ab語"));
        assert!(!still_ours(Some("other"), "ab語"));
        assert!(!still_ours(None, "ab語"));
    }

    /// X11 の貼り付け: 元の文字に戻り、借りた文字は残らない。
    #[test]
    #[ignore = "manual: needs an X11 display (Xvfb is enough)"]
    fn x11_paste_restores_the_previous_text() {
        let mut clipboard = Clipboard::new().unwrap();
        clipboard.set_text("before").unwrap();
        paste("borrowed", || Ok(true)).unwrap();
        assert_eq!(clipboard.get_text().unwrap(), "before");
    }

    /// X11 の貼り付け: 元の内容が画像なら、画像ごと戻る（文字でなければ消す、にはしない）。
    #[test]
    #[ignore = "manual: needs an X11 display (Xvfb is enough)"]
    fn x11_paste_restores_the_previous_image() {
        let image = ImageData {
            width: 2,
            height: 1,
            bytes: [255, 0, 0, 255, 0, 255, 0, 128].as_slice().into(),
        };
        let mut clipboard = Clipboard::new().unwrap();
        clipboard.set_image(image.clone()).unwrap();
        paste("borrowed", || Ok(true)).unwrap();
        let restored = clipboard.get_image().unwrap();
        assert_eq!(restored.width, image.width);
        assert_eq!(restored.height, image.height);
        assert_eq!(&restored.bytes[..], &image.bytes[..]);
    }

    /// 借用中にほかのアプリがコピーしたら、その内容を元の中身で上書きしない。
    #[test]
    #[ignore = "manual: needs an X11 display (Xvfb is enough)"]
    fn x11_paste_keeps_a_newer_copy() {
        let mut clipboard = Clipboard::new().unwrap();
        clipboard.set_text("before").unwrap();
        paste("borrowed", || {
            Clipboard::new()
                .and_then(|mut other| other.set_text("user-new"))
                .map_err(io::Error::other)?;
            Ok(true)
        })
        .unwrap();
        assert_eq!(clipboard.get_text().unwrap(), "user-new");
    }
}
