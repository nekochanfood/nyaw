//! 貼り付けでの入力。クリップボードを一時的に借りて、`Ctrl+V` を送り、元の中身へ戻す。
//!
//! 借りている間と戻した後は、履歴・クラウド同期・監視の対象外にする形式を付ける
//! （`ExcludeClipboardContentFromMonitorProcessing`、`CanIncludeInClipboardHistory` の 0、
//! `CanUploadToCloudClipboard` の 0）。これにより、借りた文字は Windows のクリップボード履歴に
//! 残らず、元の文字も履歴に重複して残らない。
//!
//! 元の中身は形式ごとに保存する。合計 64MiB を超えるときと、保存できる形式が無いときは、
//! クリップボードに触らずに貼り付けない。`CF_BITMAP` などハンドル形式は、変換元の
//! `CF_DIB` などで保存して戻す。借りている間にほかのアプリがクリップボードの文字を
//! 差し替えたら、元の中身を戻して上書きしない。

use std::{
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

use ::windows::{
    Win32::{
        Foundation::{GlobalFree, HANDLE, HGLOBAL},
        System::{
            Com::CoCreateGuid,
            DataExchange::{
                CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData,
                GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
                RegisterClipboardFormatW, SetClipboardData,
            },
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
            Ole::CF_UNICODETEXT,
        },
    },
    core::PCWSTR,
};

use crate::Error;

/// `Ctrl+V` を送ってから、ゲームがクリップボードを読み終えるのを待つ時間。読む前に戻すと、元の中身が貼り付いてしまう。
const WAIT: Duration = Duration::from_millis(500);
/// 保存する中身の合計の上限。超えるときは、戻せなくなるのを避けて、貼り付けない。
const MAX_SAVED: usize = 64 * 1024 * 1024;
/// ほかのアプリがクリップボードを開いている間、開けるようになるのを待つ時間。
const OPEN_WAIT: Duration = Duration::from_secs(1);

/// 形式番号と、その中身。
type Saved = Vec<(u32, Vec<u8>)>;

/// 貼り付けの直列化。借用と復元が重なると、戻す内容を取り違える。
static SERIAL: Mutex<Option<Borrowed>> = Mutex::new(None);

/// 復元に失敗しても、次の貼り付けで再試行できるよう元の中身を保持する。
struct Borrowed {
    saved: Saved,
    excluded: [(u32, u32); 3],
    marker: (u32, u128),
    text: Vec<u8>,
    partial: Option<u32>,
}

impl Borrowed {
    fn restore(pending: &mut Option<Self>) -> Result<(), Error> {
        let Some(borrowed) = pending.as_mut() else {
            return Ok(());
        };
        let _open = open().or_else(|_| open())?;
        // SAFETY: 確認と復元は同じオープンで行う。
        unsafe {
            let ours = if let Some(sequence) = borrowed.partial {
                let current = GetClipboardSequenceNumber();
                if sequence == 0 || current == 0 {
                    return Err(clipboard_error("cannot check the partial restore"));
                }
                sequence == current
            } else {
                still_borrowed_open(borrowed.marker, &borrowed.text)?
            };
            if ours {
                borrowed.restore_open()?;
            }
        }
        *pending = None;
        Ok(())
    }

    /// # Safety
    /// 呼び出し側はクリップボードを開き、復元してよいことを確認しておくこと。
    unsafe fn restore_open(&mut self) -> Result<(), Error> {
        // SAFETY: クリップボードを開いたまま復元する。
        match unsafe { set(&self.saved, &self.excluded) } {
            Ok(()) => Ok(()),
            Err(failure) => {
                if failure.changed {
                    // SAFETY: 自分が変更した後の番号を、開いたまま記録する。
                    self.partial = Some(unsafe { GetClipboardSequenceNumber() });
                }
                Err(failure.error)
            }
        }
    }
}

/// `text` を貼り付ける。`send` は貼り付けを起こすキー（`Ctrl+V`）を送る。クリップボードを借りられないときは、
/// クリップボードに触らずにエラーを返す。借りた後は、失敗しても元の中身へ戻す。
pub(super) fn paste(text: &str, send: impl FnOnce() -> Result<(), Error>) -> Result<(), Error> {
    let mut pending = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    Borrowed::restore(&mut pending)?;
    let excluded = excluded_formats()?;
    let excluded_ids: Vec<u32> = excluded.iter().map(|(format, _)| *format).collect();
    let format = registered(::windows::core::w!("nyaw.ClipboardBorrow"))?;
    // SAFETY: 新しい借用の識別子を作るだけ。
    let token = unsafe { CoCreateGuid() }
        .map_err(clipboard_error)?
        .to_u128();
    let borrowed = [
        (format, token.to_le_bytes().to_vec()),
        (
            u32::from(CF_UNICODETEXT.0),
            text.encode_utf16()
                .chain([0])
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<u8>>(),
        ),
    ];
    // 保存と借用は、クリップボードを 1 回だけ開く間に行う（開き直しの間に別のコピーを取り込まない）。
    {
        let _open = open()?;
        // SAFETY: 開いたクリップボードの中身を保存する。
        let saved = unsafe { save(&excluded_ids) }?;
        // SAFETY: クリップボードを開いている間だけ `set` を呼ぶ。
        let result = unsafe { set(&borrowed, &excluded) };
        if result.as_ref().is_err_and(|failure| !failure.changed) {
            return result.map_err(|failure| failure.error);
        }
        let [_, (_, text)] = borrowed;
        let mut state = Borrowed {
            saved,
            excluded,
            marker: (format, token),
            text,
            partial: None,
        };
        if let Err(failure) = result {
            // SAFETY: 自分が変更したクリップボードを開いたまま元の中身へ戻す。
            if let Err(restore) = unsafe { state.restore_open() } {
                // SAFETY: 開いたままなので、元に戻せなかった中身は自分が置いたもの。
                state.partial = Some(unsafe { GetClipboardSequenceNumber() });
                *pending = Some(state);
                return Err(Error(format!(
                    "{}; cannot restore the clipboard: {restore}",
                    failure.error
                )));
            }
            return Err(failure.error);
        }
        *pending = Some(state);
    }
    let result = catch_unwind(AssertUnwindSafe(|| {
        send().map(|()| {
            thread::sleep(WAIT);
        })
    }));
    let restored = Borrowed::restore(&mut pending).or_else(|_| Borrowed::restore(&mut pending));
    match (result, restored) {
        (Ok(Ok(())), restored) => restored,
        (Ok(Err(error)), Ok(())) => Err(error),
        (Ok(Err(error)), Err(restore)) => Err(Error(format!(
            "{error}; cannot restore the clipboard: {restore}"
        ))),
        (Err(panic), restored) => {
            if let Err(error) = restored {
                logger::warn!("cannot restore the clipboard", error = error);
            }
            resume_unwind(panic);
        }
    }
}

fn clipboard_error(error: impl std::fmt::Display) -> Error {
    Error(format!("clipboard: {error}"))
}

/// 履歴・クラウド同期・監視の対象外にする形式と値の組み合わせ。
fn excluded_formats() -> Result<[(u32, u32); 3], Error> {
    Ok([
        (
            registered(::windows::core::w!(
                "ExcludeClipboardContentFromMonitorProcessing"
            ))?,
            1,
        ),
        (
            registered(::windows::core::w!("CanIncludeInClipboardHistory"))?,
            0,
        ),
        (
            registered(::windows::core::w!("CanUploadToCloudClipboard"))?,
            0,
        ),
    ])
}

fn registered(name: PCWSTR) -> Result<u32, Error> {
    // SAFETY: 名前から形式番号を得るだけで、クリップボードの中身には触れない。
    let format = unsafe { RegisterClipboardFormatW(name) };
    (format != 0)
        .then_some(format)
        .ok_or_else(|| Error("clipboard: cannot register a clipboard format".into()))
}

struct Open;
impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: `open` が開いたクリップボードを閉じる。
        let _ = unsafe { CloseClipboard() };
    }
}

/// クリップボードを開く。ほかのアプリが開いている間は、時間の間隔を空けて開き直す。
fn open() -> Result<Open, Error> {
    let since = Instant::now();
    loop {
        // SAFETY: 所有者のウィンドウは指定せず、このスレッドで開いて閉じる。
        match unsafe { OpenClipboard(None) } {
            Ok(()) => return Ok(Open),
            Err(error) if since.elapsed() < OPEN_WAIT => {
                let _ = error;
                thread::sleep(Duration::from_millis(10));
            }
            Err(error) => return Err(clipboard_error(error)),
        }
    }
}

/// 開いているクリップボードの中身を、対象外にする形式を除いてすべて保存する。
///
/// # Safety
/// 呼び出し側はクリップボードを開いておくこと。
unsafe fn save(excluded: &[u32]) -> Result<Saved, Error> {
    let mut budget = MAX_SAVED;
    let mut saved = Vec::new();
    let mut formats = 0;
    let mut format = 0;
    loop {
        // SAFETY: 開いているクリップボードの形式を順に列挙する。
        format = unsafe { EnumClipboardFormats(format) };
        if format == 0 {
            break;
        }
        if excluded.contains(&format) {
            continue;
        }
        // ハンドル形式（`CF_BITMAP` など）は HGLOBAL ではない。合成されて列挙されることもあるため、数えずに省く
        // （変換元の `CF_DIB` などを保存し、戻すときに Windows が作り直す）。
        if [2, 9, 14].contains(&format) {
            continue;
        }
        formats += 1;
        // SAFETY: 開いているクリップボードから形式のデータを得る。遅延描画の形式は、この呼び出しで描画される。
        // 標準形式（`CF_DIBV5` など）は変換元から合成されるため、読めなくても省く（変換元を保存していれば戻るときに作り直される）。
        // アプリケーション形式が読めないときは、借用せずにやめる（その形式だけが復元時に失われるため）。
        let handle = match unsafe { GetClipboardData(format) } {
            Ok(handle) => handle,
            Err(_) if format < 0xC000 => continue,
            Err(_) => return Err(Error("the clipboard cannot be saved".into())),
        };
        let memory = HGLOBAL(handle.0);
        // SAFETY: `handle` はクリップボードのデータである。ハンドル形式は大きさ 0 になり、この判定で省く。
        let size = unsafe { GlobalSize(memory) };
        if size == 0 {
            continue;
        }
        if size > budget {
            return Err(Error("the clipboard is too large to hold".into()));
        }
        // SAFETY: 得た `HGLOBAL` を、大きさの範囲で読む。
        let locked = unsafe { GlobalLock(memory) };
        if locked.is_null() {
            return Err(Error("the clipboard cannot be saved".into()));
        }
        let bytes =
            // SAFETY: ロックの間、`size` バイトが有効である。
            unsafe { std::slice::from_raw_parts(locked.cast::<u8>(), size) }.to_vec();
        // SAFETY: ロックを解く。
        let _ = unsafe { GlobalUnlock(memory) };
        budget -= size;
        saved.push((format, bytes));
    }
    if formats > 0 && saved.is_empty() {
        return Err(Error("the clipboard cannot be saved".into()));
    }
    Ok(saved)
}

#[derive(Debug)]
struct SetFailure {
    error: Error,
    changed: bool,
}

/// 開いているクリップボードを空にして、`contents` と対象外にする形式を置く。
/// 置く分のメモリは先にすべて確保する。確保に失敗したときは、クリップボードに触らない。
///
/// # Safety
/// 呼び出し側はクリップボードを開いておくこと。
unsafe fn set(contents: &[(u32, Vec<u8>)], excluded: &[(u32, u32)]) -> Result<(), SetFailure> {
    let unchanged = |error| SetFailure {
        error,
        changed: false,
    };
    let excluded_bytes: Vec<(u32, Vec<u8>)> = excluded
        .iter()
        .map(|(format, value)| (*format, value.to_le_bytes().to_vec()))
        .collect();
    // 置く前のメモリは RAII で持ち、途中で失敗しても残りをすべて解放する。
    let mut handles: Vec<(u32, NotPlaced)> = Vec::new();
    for (format, bytes) in contents.iter().chain(&excluded_bytes) {
        // SAFETY: 自分のメモリを確保するだけである。
        let memory = unsafe { alloc_one(bytes) }.map_err(unchanged)?;
        handles.push((*format, NotPlaced(Some(memory))));
    }
    // SAFETY: 開いているクリップボードを空にする。所有権はこのスレッドに移る。
    unsafe { EmptyClipboard() }.map_err(|error| unchanged(clipboard_error(error)))?;
    for (format, memory) in handles {
        // SAFETY: 開いているクリップボードに置く。
        unsafe { place_one(format, memory) }.map_err(|error| SetFailure {
            error,
            changed: true,
        })?;
    }
    Ok(())
}

/// 移せるメモリを確保して `bytes` をコピーする。所有権は呼び出し側にある。
///
/// # Safety
/// 確保したメモリの解放は呼び出し側の責務である。
unsafe fn alloc_one(bytes: &[u8]) -> Result<HGLOBAL, Error> {
    // SAFETY: 移せるメモリを確保する。置くデータが空でも、大きさは 1 バイト以上にする。
    let memory =
        unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)) }.map_err(clipboard_error)?;
    // SAFETY: 得たメモリをロックする。
    let locked = unsafe { GlobalLock(memory) };
    if locked.is_null() {
        // SAFETY: 自分で確保したメモリである。
        let _ = unsafe { GlobalFree(Some(memory)) };
        return Err(Error("clipboard: cannot lock clipboard memory".into()));
    }
    // SAFETY: ロックの間、`bytes` の長さだけ書ける領域が有効である。
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), locked.cast::<u8>(), bytes.len()) };
    // SAFETY: ロックを解く。
    let _ = unsafe { GlobalUnlock(memory) };
    Ok(memory)
}

/// クリップボードへ置く前のメモリ。落とすときに解放し、置けたら所有権を手放す。
struct NotPlaced(Option<HGLOBAL>);

impl Drop for NotPlaced {
    fn drop(&mut self) {
        if let Some(memory) = self.0.take() {
            // SAFETY: 自分で確保し、まだクリップボードへ渡していないメモリである。
            let _ = unsafe { GlobalFree(Some(memory)) };
        }
    }
}

/// 確保した `memory` をクリップボードに置く。成功したら所有権はシステムに渡り、失敗したら解放する。
///
/// # Safety
/// 呼び出し側はクリップボードを開いておくこと。
unsafe fn place_one(format: u32, mut memory: NotPlaced) -> Result<(), Error> {
    // SAFETY: 開いているクリップボードに置く。成功したらメモリの所有権はシステムに移る。
    match unsafe { SetClipboardData(format, Some(HANDLE(memory.0.unwrap().0))) } {
        Ok(_) => {
            // 所有権はシステムへ移ったため、落としても解放しない。
            memory.0 = None;
            Ok(())
        }
        // 置けなかったメモリは、まだ自分のものである（落とすときに解放される）。
        Err(error) => Err(clipboard_error(error)),
    }
}

/// # Safety
/// 呼び出し側はクリップボードを開いておくこと。
unsafe fn still_borrowed_open((format, token): (u32, u128), text: &[u8]) -> Result<bool, Error> {
    // SAFETY: 開いたクリップボードから、借用マーカーと終端までの文字列を比較する。
    unsafe {
        Ok(matches_open(format, &token.to_le_bytes())?
            && matches_open(u32::from(CF_UNICODETEXT.0), text)?)
    }
}

/// # Safety
/// 呼び出し側はクリップボードを開いておくこと。
unsafe fn matches_open(format: u32, expected: &[u8]) -> Result<bool, Error> {
    // SAFETY: この形式のクリップボードデータは HGLOBAL。
    if unsafe { IsClipboardFormatAvailable(format) }.is_err() {
        return Ok(false);
    }
    let handle = unsafe { GetClipboardData(format) }.map_err(clipboard_error)?;
    let memory = HGLOBAL(handle.0);
    if unsafe { GlobalSize(memory) } < expected.len() {
        return Ok(false);
    }
    let locked = unsafe { GlobalLock(memory) };
    if locked.is_null() {
        return Err(clipboard_error("cannot read the borrowed clipboard data"));
    }
    // SAFETY: ロックの間、確認済みの範囲を読む。終端より後の余分な領域は比較しない。
    let current = unsafe { std::slice::from_raw_parts(locked.cast::<u8>(), expected.len()) };
    let matches = current == expected;
    let _ = unsafe { GlobalUnlock(memory) };
    Ok(matches)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// クリップボードの形式 `format` の中身。
    fn read(format: u32) -> Option<Vec<u8>> {
        let _open = open().ok()?;
        // SAFETY: 開いているクリップボードから形式のデータを得る。
        let handle = unsafe { GetClipboardData(format) }.ok()?;
        let memory = HGLOBAL(handle.0);
        // SAFETY: `handle` はクリップボードのデータである。
        let size = unsafe { GlobalSize(memory) };
        // SAFETY: 得た `HGLOBAL` を、大きさの範囲で読む。
        let locked = unsafe { GlobalLock(memory) };
        if locked.is_null() {
            return None;
        }
        let bytes =
            // SAFETY: ロックの間、`size` バイトが有効である。
            unsafe { std::slice::from_raw_parts(locked.cast::<u8>(), size) }.to_vec();
        // SAFETY: ロックを解く。
        let _ = unsafe { GlobalUnlock(memory) };
        Some(bytes)
    }

    /// クリップボードにある形式の一覧。
    fn formats() -> Vec<u32> {
        let Ok(_open) = open() else {
            return Vec::new();
        };
        let mut list = Vec::new();
        let mut format = 0;
        loop {
            // SAFETY: 開いているクリップボードの形式を順に列挙する。
            format = unsafe { EnumClipboardFormats(format) };
            if format == 0 {
                break;
            }
            list.push(format);
        }
        list
    }

    fn text_of(bytes: &[u8]) -> String {
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|u| u16::from_le_bytes(*u))
            .take_while(|u| *u != 0)
            .collect();
        String::from_utf16_lossy(&units)
    }

    fn utf16(text: &str) -> Vec<u8> {
        text.encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect()
    }

    struct RestoreTestClipboard(Saved);

    impl Drop for RestoreTestClipboard {
        fn drop(&mut self) {
            let result = open().and_then(|_open| {
                // SAFETY: 開いたクリップボードに操作前の中身を戻す。
                unsafe { set(&self.0, &[]) }.map_err(|failure| failure.error)
            });
            if let Err(error) = result {
                if std::thread::panicking() {
                    eprintln!("cannot restore the test clipboard: {error}");
                } else {
                    panic!("cannot restore the test clipboard: {error}");
                }
            }
        }
    }

    /// 実機: 本物のクリップボードを借りて貼り付け、借りている間は対象外の形式が付き、
    /// 終わると元の中身（文字と `CF_DIB`）へ戻ることを確かめる。操作中の中身は最後に戻す。
    /// `cargo test -p desktop --lib windows::paste::tests -- --ignored --nocapture`
    #[test]
    #[ignore = "manual: changes the real clipboard (restored afterwards)"]
    fn paste_borrows_and_restores_the_clipboard() {
        let excluded = excluded_formats().unwrap();
        let excluded_ids: Vec<u32> = excluded.iter().map(|(f, _)| *f).collect();
        let current = {
            let _open = open().unwrap();
            // SAFETY: 開いたクリップボードの中身を保存する。保存できなければ、触る前に失敗させる。
            unsafe { save(&excluded_ids) }.unwrap()
        };
        let restore = RestoreTestClipboard(current);
        let dib: Vec<u8> = (0..=255u8).cycle().take(4096).collect();
        {
            let _open = open().unwrap();
            // SAFETY: 開いたクリップボードに、元の文字と `CF_DIB` を置く。
            unsafe {
                set(
                    &[
                        (u32::from(CF_UNICODETEXT.0), utf16("before")),
                        (8, dib.clone()),
                    ],
                    &[],
                )
            }
            .unwrap();
        }
        let unicode = u32::from(CF_UNICODETEXT.0);
        let mut seen = None;
        let mut history_excluded = false;
        let result = paste("borrowed🐈", || {
            seen = read(unicode).map(|bytes| text_of(&bytes));
            history_excluded = formats().contains(&excluded[1].0)
                && read(excluded[1].0).as_deref() == Some(&0u32.to_le_bytes()[..]);
            Ok(())
        });
        let after_text = read(unicode).map(|bytes| text_of(&bytes));
        let after_dib = read(8);
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(seen.as_deref(), Some("borrowed🐈"));
        assert!(
            history_excluded,
            "the borrowed text must say CanIncludeInClipboardHistory = 0"
        );
        assert_eq!(after_text.as_deref(), Some("before"));
        assert_eq!(after_dib.as_deref(), Some(dib.as_slice()));

        paste("same text", || {
            let _open = open()?;
            // SAFETY: 別のコピーが同じ文字を置いた状態を再現する。
            unsafe { set(&[(unicode, utf16("same text"))], &[]) }.map_err(|failure| failure.error)
        })
        .unwrap();
        assert_eq!(
            read(unicode).map(|b| text_of(&b)).as_deref(),
            Some("same text")
        );
        assert!(read(8).is_none());
        let marker = registered(::windows::core::w!("nyaw.ClipboardBorrow")).unwrap();
        paste("borrowed", || {
            let token = read(marker).unwrap();
            let _open = open()?;
            // SAFETY: マーカーを残して文字だけが変わった状態を再現する。
            unsafe { set(&[(marker, token), (unicode, utf16("changed"))], &[]) }
                .map_err(|failure| failure.error)
        })
        .unwrap();
        assert_eq!(
            read(unicode).map(|b| text_of(&b)).as_deref(),
            Some("changed")
        );
        drop(restore);
    }
}
