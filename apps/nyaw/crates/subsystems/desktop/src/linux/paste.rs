//! 貼り付けでの入力。クリップボードを一時的に借りて、`Ctrl+V` を送り、元の中身へ戻す。
//!
//! キーボードの配列に無い文字（日本語など）も送れる。借りている間も、クリップボードの履歴（KDE の Klipper、CopyQ など、
//! `x-kde-passwordManagerHint` を見る管理ソフト）には残さない。
//!
//! - **Wayland**（`wl-clipboard-rs`。data-control が要る）: 元の中身を、形式ごと（HTML つきの文字、画像、空を含む）に保存して、
//!   同じ形式で戻す。
//! - **X11**（`arboard`）: 元の中身が文字なら、文字を戻す。文字でなければ、空として扱う（画像などは戻せない）。
//!   Wayland でも、data-control が無い環境（GNOME）ではこちらを使い、Xwayland のウィンドウへ貼り付ける。

use std::{
    collections::HashSet,
    io::{self, Read},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use arboard::{Clipboard, SetExtLinux};
use rustix::event::{PollFd, PollFlags, poll};
use wl_clipboard_rs::{
    copy::{self, MimeSource, MimeType, Options, Source},
    paste::{self, ClipboardType, Seat},
};

use crate::Error;

/// `Ctrl+V` を送ってから、ゲームがクリップボードを読み終えるのを待つ時間。読む前に戻すと、元の中身が貼り付いてしまう。
const WAIT: Duration = Duration::from_millis(500);
/// 保存する中身の合計の上限。超えるときは、戻せなくなるのを避けて、貼り付けない。
const MAX_SAVED: u64 = 64 * 1024 * 1024;
/// 形式を列挙した後、パイプから全形式を読み終えるまでの上限。
const SAVE_WAIT: Duration = Duration::from_secs(2);
/// 履歴に残さないことを、クリップボードの管理ソフトに伝える形式（KDE の Klipper、CopyQ など）。
const HINT_MIME: &str = "x-kde-passwordManagerHint";
const HINT: &[u8] = b"secret";

/// `text` を貼り付ける。`send` は、貼り付けを起こすキー（`Ctrl+V`）を送り、送れたかを返す。送れなかったとき、
/// クリップボードを借りられないときや、Wayland の所有を確認できず復元を見送ったときは、エラーを返す。
pub(super) fn paste(text: &str, send: impl FnOnce() -> SendResult) -> Result<(), Error> {
    // いずれの入力経路も、保存から復元までを一つの操作として扱う。
    static LOAN: Mutex<()> = Mutex::new(());
    let _loan = LOAN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if wayland() && wayland_clipboard()? {
        let saved = save()?;
        static NEXT_LOAN: AtomicUsize = AtomicUsize::new(0);
        let marker = format!(
            "application/x-nyaw-clipboard-loan-{}-{}",
            std::process::id(),
            NEXT_LOAN.fetch_add(1, Ordering::Relaxed)
        );
        wayland_set(text, &marker)?;
        let result = send_and_wait(send);
        // 借りている間に別のアプリがコピーしたか、所有者を確認できないときは上書きしない。
        match still_owning_wayland(&marker) {
            Ok(true) => restore(saved),
            Ok(false) => logger::warn!(
                "the clipboard changed while borrowing the text; keeping the new content"
            ),
            Err(error) => {
                logger::warn!(
                    "cannot verify clipboard ownership; the clipboard was not restored",
                    error = error
                );
                return result.and(Err(Error(format!(
                    "the clipboard could not be restored: {error}"
                ))));
            }
        }
        result
    } else {
        paste_x11(text, send)
    }
}

fn paste_x11(text: &str, send: impl FnOnce() -> SendResult) -> Result<(), Error> {
    let mut clipboard = Clipboard::new().map_err(|e| Error(format!("clipboard: {e}")))?;
    let previous = clipboard.get_text().ok();
    clipboard
        .set()
        .exclude_from_history()
        .text(text)
        .map_err(|e| Error(format!("clipboard: {e}")))?;
    let result = send_and_wait(send);
    // 借りている間に別のアプリがコピーしていたら、その中身を残す。
    if still_ours(clipboard.get_text().ok().as_deref(), text) {
        let restored = match previous {
            Some(previous) => clipboard.set().exclude_from_history().text(previous),
            None => clipboard.clear(),
        };
        if let Err(error) = restored {
            logger::warn!("cannot restore the clipboard", error = error);
        }
    } else {
        logger::warn!("the clipboard changed while borrowing the text; keeping the new content");
    }
    result
}

/// 今の Wayland のクリップボードに、この貸し出し固有の形式があるか。
fn still_owning_wayland(marker: &str) -> Result<bool, paste::Error> {
    owns_loan(
        paste::get_mime_types(ClipboardType::Regular, Seat::Unspecified),
        marker,
    )
}

fn owns_loan(
    result: Result<HashSet<String>, paste::Error>,
    marker: &str,
) -> Result<bool, paste::Error> {
    match result {
        Ok(mimes) => Ok(mimes.contains(marker)),
        Err(paste::Error::ClipboardEmpty | paste::Error::NoMimeType) => Ok(false),
        Err(error) => Err(error),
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

/// `V` の押下が届いた可能性があれば、送信に失敗しても復元を待つ。
#[derive(Debug)]
pub(super) struct SendError {
    error: io::Error,
    possibly_sent: bool,
}

impl From<io::Error> for SendError {
    fn from(error: io::Error) -> Self {
        Self {
            error,
            possibly_sent: false,
        }
    }
}

impl std::fmt::Display for SendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.error.fmt(f)
    }
}

impl SendError {
    pub(super) fn possibly_sent(error: io::Error) -> Self {
        Self {
            error,
            possibly_sent: true,
        }
    }
}

pub(super) type SendResult = Result<bool, SendError>;

fn send_and_wait(send: impl FnOnce() -> SendResult) -> Result<(), Error> {
    let result = send();
    if matches!(
        &result,
        Ok(true)
            | Err(SendError {
                possibly_sent: true,
                ..
            })
    ) {
        thread::sleep(WAIT);
    }
    match result {
        Ok(true) => Ok(()),
        Ok(false) => Err(Error("the keyboard has no Ctrl+V".into())),
        Err(error) => Err(Error(format!("cannot send the paste shortcut: {error}"))),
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
fn save() -> Result<Saved, Error> {
    let mimes: HashSet<String> =
        match paste::get_mime_types(ClipboardType::Regular, Seat::Unspecified) {
            Ok(mimes) => mimes,
            Err(paste::Error::ClipboardEmpty | paste::Error::NoMimeType) => return Ok(Vec::new()),
            Err(error) => return Err(clipboard_error(error)),
        };
    let deadline = Instant::now() + SAVE_WAIT;
    let mut budget = MAX_SAVED;
    let mut saved = Vec::new();
    for mime in mimes.into_iter().filter(|m| m != HINT_MIME) {
        let (pipe, _) = paste::get_contents(
            ClipboardType::Regular,
            Seat::Unspecified,
            paste::MimeType::Specific(&mime),
        )
        .map_err(clipboard_error)?;
        let bytes = read_saved(pipe, deadline, budget)?;
        budget -= bytes.len() as u64;
        saved.push((mime, bytes));
    }
    Ok(saved)
}

fn read_saved(
    mut pipe: impl Read + std::os::fd::AsFd,
    deadline: Instant,
    budget: u64,
) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    let mut chunk = [0; 16 * 1024];
    loop {
        let timeout = || Error("timed out reading the clipboard".into());
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(timeout());
        }
        let wait = remaining.try_into().map_err(clipboard_error)?;
        match poll(&mut [PollFd::new(&pipe, PollFlags::IN)], Some(&wait)) {
            Ok(0) => return Err(timeout()),
            Err(rustix::io::Errno::INTR) => continue,
            Err(error) => return Err(clipboard_error(error)),
            Ok(_) => {}
        }
        let limit = (budget + 1 - bytes.len() as u64).min(chunk.len() as u64) as usize;
        let read = pipe.read(&mut chunk[..limit]).map_err(clipboard_error)?;
        if read == 0 {
            return Ok(bytes);
        }
        bytes.extend_from_slice(&chunk[..read]);
        if bytes.len() as u64 > budget {
            return Err(Error("the clipboard is too large to hold".into()));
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

fn wayland_set(text: &str, marker: &str) -> Result<(), Error> {
    let mut options = Options::new();
    options.clipboard(copy::ClipboardType::Regular);
    options
        .copy_multi(sources(vec![
            (MimeType::Text, text.as_bytes().to_vec()),
            (MimeType::Specific(marker.into()), Vec::new()),
        ]))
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

    #[test]
    fn a_clipboard_writer_that_leaves_the_pipe_open_times_out() {
        use std::{io::Write, os::unix::net::UnixStream};

        let (reader, mut writer) = UnixStream::pair().unwrap();
        writer.write_all(b"partial data").unwrap();
        let result = read_saved(
            reader,
            Instant::now() + Duration::from_millis(20),
            MAX_SAVED,
        );
        assert!(result.unwrap_err().0.contains("timed out"));
    }

    #[test]
    fn a_failed_release_waits_before_returning_the_error() {
        let started = Instant::now();
        let result = send_and_wait(|| Err(SendError::possibly_sent(io::Error::other("release"))));
        assert!(started.elapsed() >= WAIT);
        assert!(result.unwrap_err().0.ends_with("release"));
    }

    #[test]
    fn a_clipboard_loan_is_distinct_from_other_private_copies_and_query_failures() {
        let marker = "application/x-nyaw-clipboard-loan-1-2";
        let mimes = |formats: &[&str]| Ok(formats.iter().map(|mime| (*mime).to_owned()).collect());
        assert!(owns_loan(mimes(&[HINT_MIME, marker]), marker).unwrap());
        assert!(!owns_loan(mimes(&[HINT_MIME]), marker).unwrap());
        assert!(!owns_loan(Err(paste::Error::ClipboardEmpty), marker).unwrap());
        assert!(owns_loan(Err(paste::Error::NoSeats), marker).is_err());
    }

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
}
