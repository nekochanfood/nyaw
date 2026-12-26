//! 貼り付けによる入力。クリップボードを一時的に借りて `Ctrl+V` を送り、元の内容へ戻す。
//!
//! キーボード配列にない文字（日本語など）も送信できる。借用中もクリップボード履歴（KDE の Klipper、CopyQ など、
//! `x-kde-passwordManagerHint` を参照する管理ソフト）には残さない。
//!
//! - **Wayland**（`wl-clipboard-rs`。`data-control` が必要）: 元の内容を形式ごと（HTML 付きテキスト、画像、空を含む）に保存し、
//!   同じ形式で復元する。保存できない形式がある場合はクリップボードに触らず貼り付けない。
//! - **X11**（`arboard`）: 元の内容がテキストならテキスト、画像なら画像を復元する。それ以外（ファイル一覧など）は復元できないため
//!   空として扱う。
//!   Wayland でも `data-control` がない環境（GNOME）ではこちらを使い、Xwayland のウィンドウへ貼り付ける。
//!
//! 貼り付けは直列化する。借用と復元が重なると、戻す内容を取り違える。
//! 借用中に他のアプリがクリップボードを差し替えていたら、元の内容で上書きしない（Windows の貼り付けと同じ）。

use std::{
    collections::HashSet,
    io::{self, Read},
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use arboard::{Clipboard, ImageData, SetExtLinux};
use rustix::event::{PollFd, PollFlags, poll};
use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_registry, wl_seat},
};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1, ext_data_control_manager_v1, ext_data_control_offer_v1,
};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1, zwlr_data_control_manager_v1, zwlr_data_control_offer_v1,
};
use wl_clipboard_rs::{
    copy::{self, MimeSource, MimeType, Options, Source},
    paste::{self, ClipboardType, Seat},
};

use crate::Error;

/// `Ctrl+V` を送ってから、ゲームがクリップボードを読み終えるのを待つ時間。読む前に戻すと元の内容が貼り付く。
const WAIT: Duration = Duration::from_millis(500);
/// 保存する内容の合計サイズ上限。超える場合は復元不能を避けるため貼り付けない。
const MAX_SAVED: u64 = 64 * 1024 * 1024;
/// 形式を列挙した後、パイプから全形式を読み終えるまでの上限。
const SAVE_WAIT: Duration = Duration::from_secs(2);
/// 履歴に残さないことを、クリップボードの管理ソフトに伝える形式（KDE の Klipper、CopyQ など）。
const HINT_MIME: &str = "x-kde-passwordManagerHint";
const HINT: &[u8] = b"secret";
/// X11 のクリップボードの形式を読む上限時間。所有者が応答しなければ、滞留させずに諦める。
const READ_WAIT: Duration = Duration::from_secs(5);

/// 貼り付けの直列化。借用・送信・復元はこのロックを持ったまま行う。
static SERIAL: Mutex<()> = Mutex::new(());

/// 貼り付けの直列化を持つ（QR コードリーダーのコピーが、貼り付けの借用と復元のあいだにクリップボードを書き換えない
/// ように。持っている間、貼り付けは待つ）。
pub(crate) fn hold() -> impl Sized {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

/// `text` を貼り付ける。`send` は、貼り付けを起こすキー（`Ctrl+V`）を送り、送れたかを返す。送れなかったとき、
/// クリップボードを借りられないときや、Wayland の所有を確認できず復元を見送ったときは、エラーを返す。
pub(super) fn paste(text: &str, send: impl FnOnce() -> SendResult) -> Result<(), Error> {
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

/// Wayland のクリップボードを借りられるか（`data-control` があるか）。結果は一度だけキャッシュする。
/// 確認が通信エラーで失敗した場合はキャッシュせずエラーを返し、次回再確認する。
/// ない環境（GNOME）では Wayland のクリップボードは借りられず、X11 側（Xwayland）を使う。
/// 確認画面を出す `portal` と異なり、借りるだけなのでユーザーの操作は不要。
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

/// 貼り付けキーを `portal` で送る環境か。Wayland だが `data-control` がない環境（GNOME）に限る。
/// X11 環境では従来どおり XTest で送る。確認に失敗した場合はそのエラーを返し、
/// 経路を選ぶ前に貼り付けを中止する（再試行で経路が入れ替わらないようにするため）。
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

fn paste_wayland(text: &str, send: impl FnOnce() -> SendResult) -> Result<(), Error> {
    let saved = save()?;
    static NEXT_LOAN: AtomicUsize = AtomicUsize::new(0);
    let marker = format!(
        "application/x-libpanther-clipboard-loan-{}-{}",
        std::process::id(),
        NEXT_LOAN.fetch_add(1, Ordering::Relaxed)
    );
    wayland_set(text, &marker)?;
    let result = catch_unwind(AssertUnwindSafe(|| send_and_wait(send)));
    // 送信側が panic しても、借用したまま終わらせない。
    // 借りている間に別のアプリがコピーしたか、所有者を確認できないときは上書きしない。
    let restored = match still_owning_wayland(&marker) {
        Ok(true) => {
            restore(saved);
            Ok(())
        }
        Ok(false) => {
            logger::warn!(
                "the clipboard changed while borrowing the text; keeping the new content"
            );
            Ok(())
        }
        Err(error) => {
            logger::warn!(
                "cannot verify clipboard ownership; the clipboard was not restored",
                error = error
            );
            Err(Error(format!(
                "the clipboard could not be restored: {error}"
            )))
        }
    };
    finish(result).and(restored)
}

fn paste_x11(text: &str, send: impl FnOnce() -> SendResult) -> Result<(), Error> {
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
        // 画像は、保存する転送そのものの受信量を制限する。
        let Some(png) = clipboard_png(MAX_SAVED as usize)? else {
            return Ok(Self::Empty);
        };
        let image = image::ImageReader::with_format(io::Cursor::new(png), image::ImageFormat::Png)
            .decode()
            .map_err(clipboard_error)?
            .into_rgba8();
        Ok(Self::Image(ImageData {
            width: image.width() as usize,
            height: image.height() as usize,
            bytes: image.into_raw().into(),
        }))
    }

    fn restore(self, clipboard: &mut Clipboard) -> Result<(), arboard::Error> {
        match self {
            Self::Text(text) => clipboard.set().exclude_from_history().text(text),
            Self::Image(image) => clipboard.set().exclude_from_history().image(image),
            Self::Empty => clipboard.clear(),
        }
    }
}

/// CLIPBOARD の PNG を、直接転送でも INCR でも上限内で読む。
fn clipboard_png(limit: usize) -> Result<Option<Vec<u8>>, Error> {
    use x11rb::{
        connection::Connection as _,
        protocol::{
            Event,
            xproto::{
                AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, Property, WindowClass,
            },
        },
    };

    // 専用の接続なので、中断時にも切断によって要求元のウィンドウは破棄される。
    let (conn, screen) = x11rb::connect(None).map_err(clipboard_error)?;
    let atom = |name| {
        conn.intern_atom(false, name)
            .map_err(clipboard_error)?
            .reply()
            .map(|reply| reply.atom)
            .map_err(clipboard_error)
    };
    let clipboard = atom(b"CLIPBOARD")?;
    let png = atom(b"image/png")?;
    let incr = atom(b"INCR")?;
    let property = atom(b"PANTHER_PASTE_PNG")?;
    let requestor = conn.generate_id().map_err(clipboard_error)?;
    conn.create_window(
        0,
        requestor,
        conn.setup().roots[screen].root,
        0,
        0,
        1,
        1,
        0,
        WindowClass::INPUT_ONLY,
        0,
        &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
    )
    .map_err(clipboard_error)?
    .check()
    .map_err(clipboard_error)?;
    conn.convert_selection(requestor, clipboard, png, property, x11rb::CURRENT_TIME)
        .map_err(clipboard_error)?;
    conn.flush().map_err(clipboard_error)?;

    let deadline = Instant::now() + READ_WAIT;
    let wait_for = |matches: &dyn Fn(&Event) -> bool| {
        while Instant::now() < deadline {
            match conn.poll_for_event().map_err(clipboard_error)? {
                Some(event) if matches(&event) => return Ok(event),
                Some(_) => {}
                None => thread::sleep(Duration::from_millis(2)),
            }
        }
        Err(Error("clipboard: owner did not answer".into()))
    };
    let Event::SelectionNotify(notify) = wait_for(&|event| {
        matches!(event, Event::SelectionNotify(n)
            if n.requestor == requestor && n.selection == clipboard && n.target == png)
    })?
    else {
        unreachable!();
    };
    if notify.property == x11rb::NONE {
        return Ok(None);
    }
    let invalid = || Error("clipboard: invalid PNG transfer".into());
    if notify.property != property {
        return Err(invalid());
    }

    let get = |delete, kind: u32, length| {
        conn.get_property(delete, requestor, property, kind, 0, length)
            .map_err(clipboard_error)?
            .reply()
            .map_err(clipboard_error)
    };
    let too_large = || Error("the clipboard image is too large to hold".into());
    let header = get(false, AtomEnum::ANY.into(), 0)?;
    let read_chunk = |budget: usize| {
        // 先に属性の長さを読むので、大きすぎる本文を受信しない。
        let meta = get(false, png, 0)?;
        if meta.type_ != png || meta.format != 8 {
            return Err(invalid());
        }
        let len = meta.bytes_after as usize;
        if len > budget {
            return Err(too_large());
        }
        let chunk = get(true, png, meta.bytes_after.div_ceil(4))?;
        if chunk.bytes_after != 0 || chunk.value.len() > budget {
            return Err(too_large());
        }
        if chunk.type_ != png || chunk.format != 8 || chunk.value.len() != len {
            return Err(invalid());
        }
        Ok(chunk.value)
    };
    if header.type_ != incr {
        return read_chunk(limit).map(Some);
    }

    // INCR の最初の値は下限に過ぎない。xclip のように値が無い場合も、各断片を実際に数える。
    if header.format != 32 || !matches!(header.bytes_after, 0 | 4) {
        return Err(invalid());
    }
    let announcement = get(true, incr, 1)?;
    let mut lengths = announcement.value32().ok_or_else(invalid)?;
    if announcement.type_ != incr || announcement.bytes_after != 0 {
        return Err(invalid());
    }
    if lengths
        .next()
        .is_some_and(|minimum| minimum as usize > limit)
    {
        return Err(too_large());
    }
    let mut saved = Vec::new();
    loop {
        wait_for(&|event| {
            matches!(event, Event::PropertyNotify(n)
                if n.window == requestor && n.atom == property && n.state == Property::NEW_VALUE)
        })?;
        let chunk = read_chunk(limit - saved.len())?;
        if chunk.is_empty() {
            return Ok(Some(saved));
        }
        saved.extend(chunk);
    }
}

/// 送信の結果を返す。panic していたら、復元の後にそのまま伝播させる。
fn finish<T>(result: Result<Result<T, Error>, Box<dyn std::any::Any + Send>>) -> Result<T, Error> {
    match result {
        Ok(result) => result,
        Err(panic) => resume_unwind(panic),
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

/// 形式（MIME タイプ）とその内容。履歴に残さない指定は含めない。
type Saved = Vec<(String, Vec<u8>)>;

/// 現在のクリップボードの内容をすべて保存する。空なら空の一覧。
/// 1つでも読めなければエラーにする（読めない形式を借用後に失わせないため）。
fn save() -> Result<Saved, Error> {
    save_selection(&Connection::connect_to_env().map_err(clipboard_error)?)
}

fn save_selection(conn: &Connection) -> Result<Saved, Error> {
    let (globals, mut queue) = registry_queue_init::<Snapshot>(conn).map_err(clipboard_error)?;
    let qh = queue.handle();
    let seat = globals
        .contents()
        .with_list(|list| {
            list.iter()
                .find(|global| global.interface == "wl_seat" && global.version >= 2)
                .map(|g| g.name)
        })
        .ok_or_else(|| Error("clipboard: no Wayland seat".into()))?;
    let seat = globals
        .registry()
        .bind::<wl_seat::WlSeat, _, _>(seat, 2, &qh, ());

    // wl-clipboard-rs と同様に ext を優先し、無い場合は wlr を使う。
    if let Ok(manager) =
        globals.bind::<ext_data_control_manager_v1::ExtDataControlManagerV1, _, _>(&qh, 1..=1, ())
    {
        manager.get_data_device(&seat, &qh, ());
    } else {
        let manager = globals
            .bind::<zwlr_data_control_manager_v1::ZwlrDataControlManagerV1, _, _>(&qh, 1..=1, ())
            .map_err(clipboard_error)?;
        manager.get_data_device(&seat, &qh, ());
    }

    let mut snapshot = Snapshot::default();
    queue.roundtrip(&mut snapshot).map_err(clipboard_error)?;
    if snapshot.finished || snapshot.generation == 0 {
        return Err(Error("clipboard: no initial selection received".into()));
    }
    let generation = snapshot.generation;
    let deadline = Instant::now() + SAVE_WAIT;
    let mut budget = MAX_SAVED;
    let mut saved = Vec::new();
    if let Some(offer) = &snapshot.offer {
        for mime in offer.mimes().into_iter().filter(|m| m != HINT_MIME) {
            let (pipe, write) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC)
                .map_err(clipboard_error)?;
            offer.receive(&mime, &write);
            drop(write);
            queue.flush().map_err(clipboard_error)?;
            let bytes = read_saved(std::fs::File::from(pipe), deadline, budget)?;
            budget -= bytes.len() as u64;
            saved.push((mime, bytes));
        }
    }
    // 形式一覧だけでは同じ形式の別コピーを識別できない。保存の間の `selection` イベントを確認する。
    queue.roundtrip(&mut snapshot).map_err(clipboard_error)?;
    if snapshot.finished || snapshot.generation != generation {
        return Err(Error("clipboard: selection changed while saving".into()));
    }
    Ok(saved)
}

#[derive(Default)]
struct Snapshot {
    offer: Option<SnapshotOffer>,
    generation: u64,
    finished: bool,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Snapshot {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Snapshot: ignore wl_seat::WlSeat);

type MimeList = Mutex<HashSet<String>>;

// ext と wlr は通常の選択に同じイベントを使う。
macro_rules! snapshot_protocols {
    ($($variant:ident: $manager:ident::$Manager:ident,
        $device:ident::$Device:ident, $offer:ident::$Offer:ident);+ $(;)?) => {
        enum SnapshotOffer {
            $($variant($offer::$Offer)),+
        }

        impl SnapshotOffer {
            fn mimes(&self) -> HashSet<String> {
                use wayland_client::Proxy as _;
                match self {
                    $(Self::$variant(offer) => offer.data::<MimeList>().unwrap().lock().unwrap().clone()),+
                }
            }

            fn receive(&self, mime: &str, write: &impl std::os::fd::AsFd) {
                match self {
                    $(Self::$variant(offer) => offer.receive(mime.into(), write.as_fd())),+
                }
            }
        }

        impl Drop for SnapshotOffer {
            fn drop(&mut self) {
                match self {
                    $(Self::$variant(offer) => offer.destroy()),+
                }
            }
        }

        $(
            delegate_noop!(Snapshot: ignore $manager::$Manager);

            impl Dispatch<$device::$Device, ()> for Snapshot {
                fn event(
                    state: &mut Self, _: &$device::$Device, event: $device::Event,
                    _: &(), _: &Connection, _: &QueueHandle<Self>,
                ) {
                    match event {
                        $device::Event::Selection { id } => {
                            state.offer = id.map(SnapshotOffer::$variant);
                            state.generation += 1;
                        }
                        $device::Event::Finished => state.finished = true,
                        _ => {}
                    }
                }

                wayland_client::event_created_child!(Snapshot, $device::$Device, [
                    $device::EVT_DATA_OFFER_OPCODE => ($offer::$Offer, MimeList::default())
                ]);
            }

            impl Dispatch<$offer::$Offer, MimeList> for Snapshot {
                fn event(
                    _: &mut Self, _: &$offer::$Offer, event: $offer::Event,
                    mimes: &MimeList, _: &Connection, _: &QueueHandle<Self>,
                ) {
                    if let $offer::Event::Offer { mime_type } = event {
                        mimes.lock().unwrap().insert(mime_type);
                    }
                }
            }
        )+
    };
}

snapshot_protocols! {
    Ext: ext_data_control_manager_v1::ExtDataControlManagerV1,
        ext_data_control_device_v1::ExtDataControlDeviceV1, ext_data_control_offer_v1::ExtDataControlOfferV1;
    Wlr: zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
        zwlr_data_control_device_v1::ZwlrDataControlDeviceV1, zwlr_data_control_offer_v1::ZwlrDataControlOfferV1;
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

/// 保存した内容を同じ形式で復元する。復元できなくても貼り付け結果は変わらないため、記録のみ行う。
/// 空だった場合は空文字列にする。クリップボードを消しても Xwayland が送った文字列を提示し続けることがあるため。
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
        let marker = "application/x-libpanther-clipboard-loan-1-2";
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

    /// 借用中に内容が変化していたら元へ戻さない。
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

    /// INCR の通知値は小さくても、実際に届く断片の合計で判定する。
    #[test]
    #[ignore = "manual: needs an X11 display (Xvfb is enough)"]
    fn x11_paste_enforces_the_limit_across_incremental_chunks() {
        use x11rb::{
            connection::Connection as _,
            protocol::{
                Event,
                xproto::{
                    ChangeWindowAttributesAux, ConnectionExt as _, CreateWindowAux, EventMask,
                    PropMode, Property, SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, WindowClass,
                },
            },
            wrapper::ConnectionExt as _,
        };

        // 最後のクライアントが切断されても、Xvfb がケースの間でリセットされないようにする。
        let _keepalive = x11rb::connect(None).unwrap();
        for (limit, announcement) in [(7, &[1][..]), (7, &[][..]), (6, &[1][..])] {
            let (owner, screen) = x11rb::connect(None).unwrap();
            let root = owner.setup().roots[screen].root;
            let window = owner.generate_id().unwrap();
            owner
                .create_window(
                    0,
                    window,
                    root,
                    0,
                    0,
                    1,
                    1,
                    0,
                    WindowClass::INPUT_ONLY,
                    0,
                    &CreateWindowAux::new(),
                )
                .unwrap()
                .check()
                .unwrap();
            let atom = |name| {
                owner
                    .intern_atom(false, name)
                    .unwrap()
                    .reply()
                    .unwrap()
                    .atom
            };
            let clipboard = atom(b"CLIPBOARD");
            let png = atom(b"image/png");
            let incr = atom(b"INCR");
            owner
                .set_selection_owner(window, clipboard, x11rb::CURRENT_TIME)
                .unwrap()
                .check()
                .unwrap();

            thread::scope(|scope| {
                let transfer = scope.spawn(move || {
                    let deadline = Instant::now() + READ_WAIT;
                    let wait_for = |matches: &dyn Fn(&Event) -> bool| {
                        while Instant::now() < deadline {
                            match owner.poll_for_event().unwrap() {
                                Some(event) if matches(&event) => return event,
                                Some(_) => {}
                                None => thread::sleep(Duration::from_millis(2)),
                            }
                        }
                        panic!("clipboard requestor timed out")
                    };
                    let request = wait_for(&|e| matches!(e, Event::SelectionRequest(_)));
                    let Event::SelectionRequest(r) = request else {
                        unreachable!();
                    };
                    assert_eq!(r.target, png);
                    owner
                        .change_window_attributes(
                            r.requestor,
                            &ChangeWindowAttributesAux::new()
                                .event_mask(EventMask::PROPERTY_CHANGE),
                        )
                        .unwrap();
                    owner
                        .change_property32(
                            PropMode::REPLACE,
                            r.requestor,
                            r.property,
                            incr,
                            announcement,
                        )
                        .unwrap();
                    let notify = SelectionNotifyEvent {
                        response_type: SELECTION_NOTIFY_EVENT,
                        sequence: 0,
                        time: r.time,
                        requestor: r.requestor,
                        selection: r.selection,
                        target: r.target,
                        property: r.property,
                    };
                    owner
                        .send_event(false, r.requestor, EventMask::NO_EVENT, notify)
                        .unwrap();
                    owner.flush().unwrap();
                    for bytes in [b"abc".as_slice(), b"defg", b""] {
                        if limit == 6 && bytes.is_empty() {
                            break;
                        }
                        wait_for(&|e| {
                            matches!(e, Event::PropertyNotify(n)
                                if n.window == r.requestor
                                    && n.atom == r.property
                                    && n.state == Property::DELETE)
                        });
                        owner
                            .change_property8(
                                PropMode::REPLACE,
                                r.requestor,
                                r.property,
                                png,
                                bytes,
                            )
                            .unwrap();
                        owner.flush().unwrap();
                    }
                    // Keep the selection owner connected until the requestor reads or rejects the last property.
                    owner
                });
                let result = clipboard_png(limit);
                let _owner = transfer.join().unwrap();
                if limit == 7 {
                    assert_eq!(result.unwrap().unwrap(), b"abcdefg");
                } else {
                    assert!(matches!(result, Err(Error(message)) if message.contains("too large")));
                }
            });
        }
    }

    /// 借用中に他のアプリがコピーしたら、その内容を元の内容で上書きしない。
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

#[cfg(test)]
mod snapshot_tests;
