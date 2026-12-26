//! Windows のほかのアプリの入力欄への出力。テキスト サービス（`tsf/desktop.cpp`）を、つないでいる間だけユーザーの
//! キーボードの代わりに選択し、入力欄のあるスレッドで動くサービスのウィンドウと `WM_COPYDATA` でやり取りする。
//!
//! 番号とメッセージの形は `tsf/desktop.cpp` と揃え、変えたら [`PROTOCOL`] を上げる。
//!
//! `WM_COPYDATA` は送り手を確認できないので、入力欄を名乗る通知は、前面のアプリのスレッドにあるサービスのウィンドウからのもの
//! だけを受け、文字列もそこにだけ送る（[`in_front`]）。サービスは通知するときに合言葉を渡し、こちらはそれを付けて送る。合言葉が
//! 違う要求は、サービスが断る。

use std::{
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicIsize, AtomicU32, AtomicU64, Ordering},
        mpsc::{self, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize,
            },
            DataExchange::COPYDATASTRUCT,
            LibraryLoader::GetModuleHandleW,
            Threading::GetCurrentThreadId,
        },
        UI::{
            Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
            Input::KeyboardAndMouse::HKL,
            TextServices::{
                CLSID_TF_InputProcessorProfiles, GUID_TFCAT_TIP_KEYBOARD,
                ITfInputProcessorProfileMgr, TF_INPUTPROCESSORPROFILE, TF_IPPMF_DISABLEPROFILE,
                TF_IPPMF_DONTCARECURRENTINPUTLANGUAGE, TF_IPPMF_ENABLEPROFILE, TF_IPPMF_FORSESSION,
                TF_PROFILETYPE_INPUTPROCESSOR,
            },
            WindowsAndMessaging::{
                CREATESTRUCTW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
                EVENT_SYSTEM_FOREGROUND, FindWindowExW, GUITHREADINFO, GWLP_USERDATA,
                GetClassNameW, GetForegroundWindow, GetGUIThreadInfo, GetMessageW,
                GetWindowLongPtrW, GetWindowThreadProcessId, HWND_MESSAGE, IsWindow, KillTimer,
                MSG, PM_REMOVE, PeekMessageW, PostMessageW, PostQuitMessage, PostThreadMessageW,
                RegisterClassW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, SetTimer, SetWindowLongPtrW,
                WINDOW_EX_STYLE, WINDOW_STYLE, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
                WM_APP, WM_CLOSE, WM_COPYDATA, WM_DESTROY, WM_NCCREATE, WM_TIMER, WNDCLASSW,
            },
        },
    },
    core::{GUID, PCWSTR, w},
};

use super::*;

#[path = "windows/registration.rs"]
pub(super) mod registration;
#[cfg(test)]
#[path = "windows/tests.rs"]
mod tests;

/// `tsf/desktop.cpp` との取り決めの版。登録したものと違えば、登録し直すまで使わない（ユーザーは管理者の許可を出し直す）。
const PROTOCOL: u32 = 5;
const CLSID: GUID = GUID::from_u128(0x6e1b3c50_0f0c_4b57_9e0a_5c6b0a7b8f21);
const PROFILE: GUID = GUID::from_u128(0x6e1b3c51_0f0c_4b57_9e0a_5c6b0a7b8f21);

const SERVER: PCWSTR = w!("PantherImeDesktop");
const CLIENT: PCWSTR = w!("PantherImeField");

const FIELD: usize = 1;
const CANCELLED: usize = 2;
const DONE: usize = 3;
const PREEDIT: usize = 11;
const COMMIT: usize = 12;
const ASK: usize = 13;

/// 閉じる要求を置き直す回数と間隔。
const CLOSE_TRIES: u32 = 20;
const CLOSE_RETRY: Duration = Duration::from_millis(50);

/// サービスを選択し直すように、[`serve`] のスレッドに要求するメッセージ。
const SELECT: u32 = WM_APP + 1;
/// キーボードを表す字（[`registration::label`]）が変わったと、サービスのウィンドウに通知するメッセージ。
const RELABEL: u32 = WM_APP + 4;

const SEND_TIMEOUT: u32 = 500;
/// サービスが確定を書き終えるのを待つ上限。待つ間は、続けて打たれたキーを送らない。
const COMMIT_WAIT: Duration = Duration::from_millis(500);
/// 合言葉の長さ。
const TOKEN: usize = 16;
type Token = [u8; TOKEN];
/// 応答しなかった入力欄に、今の入力欄を照会し直す間隔と回数。
const ASK_AGAIN: Duration = Duration::from_secs(1);
const ASK_AGAIN_TIMES: u32 = 30;
/// 入力欄の知らせが来るまで、サービスを選択し直す間隔（ミリ秒）と、それを続ける時間。
const SELECT_AGAIN: u32 = 2000;
const SETTLE_LIMIT: Duration = Duration::from_secs(120);
/// 選択が反映されるまで待つ時間。
const SELECT_LIMIT: Duration = Duration::from_secs(3);

pub(super) fn supported() -> bool {
    registration::usable()
}

pub(super) fn open(events: Sender<Event>) -> Result<Box<dyn Host>> {
    if !supported() {
        return Err("the text service is not registered".into());
    }
    Ok(Box::new(Link::open(events, true)?))
}

struct Link {
    server: isize,
    thread: Option<JoinHandle<()>>,
    shared: Arc<Shared>,
}

struct Shared {
    events: Sender<Event>,
    /// 文字を入れる先の入力欄の、サービスのウィンドウ。無ければ0。
    field: AtomicIsize,
    /// 文字を入れる先の入力欄の番号（[`Field::id`]）。無ければ0。
    id: AtomicU64,
    /// 入れる先を変えて通知する間、持つ（入力欄からの通知と送れなかったときのクリーンアップで、番号と通知の順が入れ違わない）。
    /// 入れる先のサービスの合言葉も持つ。
    changing: Mutex<Token>,
    /// 入力欄を名乗ったウィンドウが、前面のアプリのものか（[`in_front`]。テストでは差し替える）。
    in_front: fn(isize) -> bool,
    /// 最後に要求した確定の番号。
    serial: AtomicU32,
    /// サービスが書き終えたと通知した、最後の確定の番号。
    done: Mutex<u32>,
    finished: Condvar,
}

impl Link {
    /// 入力欄からの通知を受けるウィンドウを作る。`select` なら、サービスを選択する（テストでは選択しない）。
    fn open(events: Sender<Event>, select: bool) -> Result<Self> {
        let shared = Arc::new(Shared::new(events, in_front));
        let (opened, ready) = mpsc::channel();
        let for_window = shared.clone();
        let thread = thread::Builder::new()
            .name("ime-fields".into())
            .spawn(move || serve(&for_window, select, &opened))?;
        match ready.recv()? {
            Ok(server) => Ok(Self {
                server,
                thread: Some(thread),
                shared,
            }),
            Err(e) => {
                let _ = thread.join();
                Err(e.into())
            }
        }
    }

    /// 今の入力欄に、合言葉と入力欄の番号、要求の番号 `serial` を付けて送り、送った先のウィンドウを返す。`expected` があれば、
    /// 今の入力欄がその番号（[`Field::id`]）のときだけ送る。
    fn send(&self, kind: usize, serial: u32, bytes: &[u8], expected: Option<u64>) -> Result<isize> {
        let (field, id, message) = {
            let token = self
                .shared
                .changing
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let field = self.shared.field.load(Ordering::Acquire);
            let id = self.shared.id.load(Ordering::Acquire);
            if expected.is_some_and(|expected| expected != id) {
                return Err("the input field lost the focus".into());
            }
            let mut message = Vec::with_capacity(TOKEN + 8 + bytes.len());
            message.extend(*token);
            message.extend((id as u32).to_ne_bytes());
            message.extend(serial.to_ne_bytes());
            message.extend(bytes);
            (field, id, message)
        };
        if field == 0 {
            return Err("no input field has the focus".into());
        }
        // 前面のアプリが変わっていたら（入力欄の知らせより先に）、そのアプリには送らない。
        if !(self.shared.in_front)(field) {
            if self.shared.leave(id) {
                select_again(self.thread());
            }
            return Err("the input field is no longer in front".into());
        }
        let sent = copy_data(self.server, field, kind, &message);
        // 入力欄のあったプロセスが終わっていたか、応答しなかった。応答しなかっただけなら、間を空けて今の入力欄を照会し直す
        // （同じ入力欄のままでも、サービスは知らせ直さないため）。届かなかった文字列は送り直さない（相手が受け取っていれば、
        // 二重に入る）。送る間に別の入力欄へ移っていたら、その欄は残す。
        if sent.is_err() && self.shared.leave(id) {
            if unsafe { IsWindow(Some(hwnd(field))) }.as_bool() {
                let server = self.server;
                let _ = thread::Builder::new()
                    .name("ime-field-ask".into())
                    .spawn(move || ask_again(server, field));
            } else {
                select_again(self.thread());
            }
        }
        sent.map(|()| field)
    }

    /// [`serve`] のスレッド。
    fn thread(&self) -> u32 {
        unsafe { GetWindowThreadProcessId(hwnd(self.server), None) }
    }
}

impl Shared {
    fn new(events: Sender<Event>, in_front: fn(isize) -> bool) -> Self {
        Self {
            events,
            field: AtomicIsize::new(0),
            id: AtomicU64::new(0),
            changing: Mutex::new([0; TOKEN]),
            in_front,
            serial: AtomicU32::new(0),
            done: Mutex::new(0),
            finished: Condvar::new(),
        }
    }

    /// 入れる先が `current` を満たせば、無くして通知する。
    fn leave_if(&self, current: impl FnOnce(&Token) -> bool) -> bool {
        let mut known = self.changing.lock().unwrap_or_else(|e| e.into_inner());
        if self.field.load(Ordering::Acquire) == 0 || !current(&known) {
            return false;
        }
        self.field.store(0, Ordering::Release);
        self.id.store(0, Ordering::Release);
        *known = [0; TOKEN];
        let _ = self.events.send(Event::Field(None));
        true
    }

    /// 入れる先が、番号 `id`（[`Field::id`]）の入力欄のままなら、無くして通知する。
    fn leave(&self, id: u64) -> bool {
        self.leave_if(|_| self.id.load(Ordering::Acquire) == id)
    }

    /// 今の入れる先（ウィンドウ `from`、合言葉 `token`）からの知らせか。
    fn current(&self, from: isize, token: &[u8]) -> bool {
        let known = self.changing.lock().unwrap_or_else(|e| e.into_inner());
        self.field.load(Ordering::Acquire) == from && token == known.as_slice()
    }

    /// 入力欄（ウィンドウ `from`）からの通知。`from` は送り手が名乗ったものなので、確認してから使う。
    fn receive(&self, from: isize, kind: usize, bytes: &[u8]) -> bool {
        match kind {
            FIELD => {
                let Some((numbers, token)) = bytes.split_at_checked(12) else {
                    return false;
                };
                let (&[a, b, c], Ok(token)) = (numbers.as_chunks::<4>().0, Token::try_from(token))
                else {
                    return false;
                };
                // `kind` は、`tsf/desktop.cpp` の `Kind`。
                let [present, kind, number] = [a, b, c].map(u32::from_ne_bytes);
                logger::debug!(
                    "an input field reported itself",
                    window = from,
                    present = present,
                    kind = kind,
                    number = number
                );
                if present != 0 {
                    // 前面のアプリのサービスのほかが名乗っても、文字列を渡さない。
                    if !(self.in_front)(from) {
                        logger::debug!(
                            "refused an input field that is not in front",
                            window = from
                        );
                        return false;
                    }
                    let id = (from as u64) << 32 | u64::from(number);
                    let mut known = self.changing.lock().unwrap_or_else(|e| e.into_inner());
                    self.field.store(from, Ordering::Release);
                    self.id.store(id, Ordering::Release);
                    *known = token;
                    let _ = self.events.send(Event::Field(Some(Field {
                        id,
                        secret: kind == 1,
                        private: kind == 2,
                    })));
                } else if self
                    .leave_if(|known| self.field.load(Ordering::Acquire) == from && token == *known)
                {
                    // 知らせは [`serve`] のスレッドで受ける。
                    select_again(unsafe { GetCurrentThreadId() });
                }
                true
            }
            CANCELLED => {
                if self.current(from, bytes) {
                    let _ = self.events.send(Event::Cancelled);
                }
                true
            }
            DONE => {
                let Some((token, serial)) = bytes.split_at_checked(TOKEN) else {
                    return false;
                };
                let Ok(serial) = <[u8; 4]>::try_from(serial) else {
                    return false;
                };
                if self.current(from, token) {
                    *self.done.lock().unwrap_or_else(|e| e.into_inner()) =
                        u32::from_ne_bytes(serial);
                    self.finished.notify_all();
                }
                true
            }
            _ => false,
        }
    }

    /// サービスが確定 `serial` を書き終えるまで待つ（入れる先が `field` から変わるか、[`COMMIT_WAIT`] を過ぎるまで）。
    fn wait(&self, field: isize, serial: u32) {
        let deadline = Instant::now() + COMMIT_WAIT;
        let mut done = self.done.lock().unwrap_or_else(|e| e.into_inner());
        // 番号は一周しうるので、差で比べる。
        while (serial.wrapping_sub(*done) as i32) > 0 && self.field.load(Ordering::Acquire) == field
        {
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                return;
            };
            done = self
                .finished
                .wait_timeout(done, left.min(Duration::from_millis(20)))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

/// ウィンドウ `window` が、前面のアプリ（キーボードのフォーカスがあるスレッド）のサービスのウィンドウか。送り手が名乗るウィンドウは
/// 偽れるので、文字列を受け取るウィンドウはここで確認する。
fn in_front(window: isize) -> bool {
    let window = hwnd(window);
    let mut name = [0u16; 32];
    let length = unsafe { GetClassNameW(window, &mut name) }.max(0) as usize;
    if !unsafe { CLIENT.as_wide() }.eq(&name[..length.min(name.len())]) {
        return false;
    }
    let thread = unsafe { GetWindowThreadProcessId(window, None) };
    let front = unsafe { GetForegroundWindow() };
    if thread == 0 || front.is_invalid() {
        return false;
    }
    let front_thread = unsafe { GetWindowThreadProcessId(front, None) };
    if thread == front_thread {
        return true;
    }
    // 前面のウィンドウの中の、別のスレッドの子ウィンドウにフォーカスがあることがある。
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetGUIThreadInfo(front_thread, &mut info) }.is_ok()
        && !info.hwndFocus.is_invalid()
        && unsafe { GetWindowThreadProcessId(info.hwndFocus, None) } == thread
}

impl Host for Link {
    fn announce(&self) {
        let _ = self.shared.events.send(Event::Connected(true));
        // 前から開いている入力欄に、知らせ直してもらう。
        for window in clients() {
            let _ = copy_data(self.server, window.0 as isize, ASK, &[]);
        }
    }

    fn preedit(&self, segments: &[Segment], cursor: Option<usize>) -> Result<()> {
        if self.shared.field.load(Ordering::Acquire) == 0 {
            return Ok(());
        }
        self.send(PREEDIT, 0, &encode(segments, cursor), None)
            .map(drop)
    }

    fn commit(&self, text: &str, field: u64) -> Result<()> {
        let serial = self
            .shared
            .serial
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        // 要求した後に別の入力欄へフォーカスが移っていたら入れない。
        let window = self.send(COMMIT, serial, &utf16(text), Some(field))?;
        // すぐに書かせない入力欄では、後で書かれる。書き終えるまで戻らず、続けて打たれたキーを先に送らせない。
        self.shared.wait(window, serial);
        Ok(())
    }

    fn label(&self, text: &str) -> Result<()> {
        registration::label(text)?;
        for window in clients() {
            let _ = unsafe { PostMessageW(Some(window), RELABEL, WPARAM(0), LPARAM(0)) };
        }
        Ok(())
    }
}

/// 動いているサービスのウィンドウ。
fn clients() -> impl Iterator<Item = HWND> {
    let next = |last| unsafe { FindWindowExW(Some(HWND_MESSAGE), last, CLIENT, PCWSTR::null()) };
    std::iter::successors(next(None).ok(), move |last| next(Some(*last)).ok())
}

impl Drop for Link {
    fn drop(&mut self) {
        let _ = self.preedit(&[], None);
        // ウィンドウのメッセージの列が一杯だと、閉じる要求を置けない。少し待って置き直し、置けなければ待たずに切り離す（届かない
        // 要求を待ち続けると、ほかの要求を処理できなくなる）。
        let closing = (0..CLOSE_TRIES).any(|attempt| {
            if attempt > 0 {
                thread::sleep(CLOSE_RETRY);
            }
            unsafe { PostMessageW(Some(hwnd(self.server)), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok()
        });
        match self.thread.take() {
            Some(thread) if closing => {
                let _ = thread.join();
            }
            Some(_) => logger::error!("cannot close the window for the input fields"),
            None => {}
        }
    }
}

fn hwnd(window: isize) -> HWND {
    HWND(window as *mut _)
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_ne_bytes).collect()
}

/// 変換中の文字列を、カーソル、区切りの数、区切りごとの長さと選択中か、文字列の順に並べる。長さと位置は UTF-16 で数える。
fn encode(segments: &[Segment], cursor: Option<usize>) -> Vec<u8> {
    let text: String = segments.iter().map(|s| s.text.as_str()).collect();
    let length = |text: &str| text.encode_utf16().count() as u32;
    let before = cursor.and_then(|at| text.get(..at)).unwrap_or(&text);
    let mut numbers = vec![length(before), segments.len() as u32];
    for segment in segments {
        numbers.extend([length(&segment.text), u32::from(segment.focused)]);
    }
    let mut bytes: Vec<u8> = numbers.into_iter().flat_map(u32::to_ne_bytes).collect();
    bytes.extend(utf16(&text));
    bytes
}

/// 応答しなかった入力欄（ウィンドウ `field`）に、応答するようになるまで、今の入力欄を通知し直すよう要求する。
fn ask_again(server: isize, field: isize) {
    for _ in 0..ASK_AGAIN_TIMES {
        thread::sleep(ASK_AGAIN);
        if !unsafe { IsWindow(Some(hwnd(field))) }.as_bool()
            || copy_data(server, field, ASK, &[]).is_ok()
        {
            return;
        }
    }
}

fn copy_data(from: isize, to: isize, kind: usize, bytes: &[u8]) -> Result<()> {
    let data = COPYDATASTRUCT {
        dwData: kind,
        cbData: bytes.len().try_into()?,
        lpData: bytes.as_ptr() as *mut _,
    };
    let mut accepted = 0;
    let sent = unsafe {
        SendMessageTimeoutW(
            hwnd(to),
            WM_COPYDATA,
            WPARAM(from as usize),
            LPARAM(&raw const data as isize),
            SMTO_ABORTIFHUNG,
            SEND_TIMEOUT,
            Some(&mut accepted),
        )
    };
    match (sent.0, accepted) {
        (0, _) => Err(windows::core::Error::from_thread().into()),
        (_, 0) => Err("the input field refused the text".into()),
        _ => Ok(()),
    }
}

/// 入力欄からの知らせを受けるウィンドウを作り、閉じるまで動かす。サービスの選択も、このスレッドで行う。
fn serve(shared: &Arc<Shared>, select: bool, opened: &Sender<std::result::Result<isize, String>>) {
    let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let selected = window(shared).and_then(|window| match select.then(Selected::new).transpose() {
        Ok(selected) => Ok((window, selected)),
        Err(e) => {
            let _ = unsafe { DestroyWindow(window) };
            Err(e)
        }
    });
    match selected {
        Ok((window, selected)) => {
            let _ = opened.send(Ok(window.0 as isize));
            let hook = selected.is_some().then(|| unsafe {
                SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    None,
                    Some(foreground_changed),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                )
            });
            // 登録した直後は、ほかのプロセスに登録が届くまで数秒かかり、その前に選択しても無視される。
            if selected.is_some() {
                unsafe { SetTimer(Some(window), 1, SELECT_AGAIN, None) };
            }
            let until = Instant::now() + SETTLE_LIMIT;
            let mut message = MSG::default();
            while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
                let tick = message.message == WM_TIMER;
                if tick && Instant::now() >= until {
                    let _ = unsafe { KillTimer(Some(window), 1) };
                }
                // 入力欄がある間に選択し直すと、変換中の文字列が打ち切られる。欄が無くなると、`receive` が要求し直す。
                if (tick || (message.message == SELECT && message.hwnd.is_invalid()))
                    && shared.field.load(Ordering::Acquire) == 0
                    && let Some(selected) = &selected
                    && let Err(e) = selected.select()
                {
                    logger::warn!("cannot select the text service again", error = e);
                }
                unsafe { DispatchMessageW(&message) };
            }
            if let Some(hook) = hook {
                let _ = unsafe { UnhookWinEvent(hook) };
            }
            drop(selected);
        }
        Err(e) => {
            let _ = opened.send(Err(e.to_string()));
        }
    }
    if initialized.is_ok() {
        unsafe { CoUninitialize() };
    }
}

/// 前面のウィンドウが変わった（[`serve`] のスレッドで呼ばれる）。つないだ後に起動したアプリは、ユーザーの既定のキーボードで始まるので、
/// サービスを選択し直す。
extern "system" fn foreground_changed(
    _: HWINEVENTHOOK,
    _: u32,
    _: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    select_again(unsafe { GetCurrentThreadId() });
}

/// [`serve`] のスレッド `thread` に、サービスを選択し直すように要求する。
fn select_again(thread: u32) {
    let _ = unsafe { PostThreadMessageW(thread, SELECT, WPARAM(0), LPARAM(0)) };
}

fn window(shared: &Arc<Shared>) -> Result<HWND> {
    unsafe {
        if FindWindowExW(Some(HWND_MESSAGE), None, SERVER, PCWSTR::null()).is_ok() {
            return Err("another running app is already using the text service".into());
        }
        let instance = HINSTANCE::from(GetModuleHandleW(None)?);
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: SERVER,
            ..Default::default()
        };
        // 2回目からは、前に登録したものを使う。
        RegisterClassW(&class);
        // ウィンドウが動いている間は `serve` が `shared` を持っているので、参照のまま渡す。
        Ok(CreateWindowExW(
            WINDOW_EX_STYLE(0),
            SERVER,
            None,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(instance),
            Some(Arc::as_ptr(shared).cast()),
        )?)
    }
}

extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match message {
            WM_NCCREATE => {
                let create = &*(lparam.0 as *const CREATESTRUCTW);
                SetWindowLongPtrW(window, GWLP_USERDATA, create.lpCreateParams as isize);
            }
            WM_COPYDATA => {
                let data = &*(lparam.0 as *const COPYDATASTRUCT);
                let bytes = match data.lpData.is_null() {
                    true => &[],
                    false => {
                        std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize)
                    }
                };
                let shared = GetWindowLongPtrW(window, GWLP_USERDATA) as *const Shared;
                let accepted = shared
                    .as_ref()
                    .is_some_and(|s| s.receive(wparam.0 as isize, data.dwData, bytes));
                return LRESULT(accepted.into());
            }
            WM_DESTROY => PostQuitMessage(0),
            _ => {}
        }
        DefWindowProcW(window, message, wparam, lparam)
    }
}

/// サービスを選択している間。ドロップすると、前に選択していたキーボードに戻す。
struct Selected {
    profiles: ITfInputProcessorProfileMgr,
    previous: TF_INPUTPROCESSORPROFILE,
    /// 選ぶプロファイルの入力言語。今の入力言語に登録していればそれ、無ければ [`registration::LANGUAGE`]。
    language: u16,
}

impl Selected {
    fn new() -> Result<Self> {
        let profiles = profiles()?;
        let mut previous = current(&profiles)?;
        // 前回、選択したまま終わっていた（強制終了など）。そのときに保持したキーボードを、戻す先にする。
        if previous.clsid == CLSID {
            previous = registration::previous().ok_or("the keyboard to return to is unknown")?;
        }
        // 選択したまま終わったときに、サービスの側で戻せるように残す。
        registration::remember(Some(&previous))?;
        let language = Some(previous.langid)
            .filter(|l| registration::languages().contains(l))
            .unwrap_or(registration::LANGUAGE);
        let this = Self {
            profiles,
            previous,
            language,
        };
        let deadline = Instant::now() + SELECT_LIMIT;
        loop {
            let selected = this.select();
            pump(Duration::from_millis(50));
            if current(&this.profiles)?.clsid == CLSID {
                return Ok(this);
            }
            // 登録した直後は、登録がこのプロセスに届くまで選択できない。
            if Instant::now() >= deadline {
                selected?;
                return Err("Windows did not select the text service".into());
            }
        }
    }

    fn select(&self) -> Result<()> {
        Ok(unsafe {
            self.profiles.ActivateProfile(
                TF_PROFILETYPE_INPUTPROCESSOR,
                self.language,
                &CLSID,
                &PROFILE,
                HKL::default(),
                TF_IPPMF_FORSESSION
                    | TF_IPPMF_ENABLEPROFILE
                    | TF_IPPMF_DONTCARECURRENTINPUTLANGUAGE,
            )
        }?)
    }
}

impl Drop for Selected {
    fn drop(&mut self) {
        let previous = &self.previous;
        let restored = unsafe {
            self.profiles.ActivateProfile(
                previous.dwProfileType,
                previous.langid,
                &previous.clsid,
                &previous.guidProfile,
                previous.hkl,
                TF_IPPMF_FORSESSION | TF_IPPMF_DONTCARECURRENTINPUTLANGUAGE,
            )
        };
        if let Err(e) = restored {
            logger::error!("cannot return to the previous keyboard", error = e);
            return;
        }
        // 頼めても、戻らないことがある（前のキーボードが使えなくなった）。戻っていなければ、戻す先を残したままにする（次につなぐ
        // ときと、サービスの側で使う）。
        pump(Duration::from_millis(50));
        if current(&self.profiles).is_ok_and(|now| now.clsid == CLSID) {
            logger::error!("the previous keyboard was not selected again");
            return;
        }
        // ユーザーのキーボードの一覧に残さない。
        let _ = unsafe {
            self.profiles.DeactivateProfile(
                TF_PROFILETYPE_INPUTPROCESSOR,
                self.language,
                &CLSID,
                &PROFILE,
                HKL::default(),
                TF_IPPMF_FORSESSION | TF_IPPMF_DISABLEPROFILE,
            )
        };
        let _ = registration::remember(None);
    }
}

/// このスレッドで選択しているキーボード。
fn current(profiles: &ITfInputProcessorProfileMgr) -> Result<TF_INPUTPROCESSORPROFILE> {
    let mut current = TF_INPUTPROCESSORPROFILE::default();
    unsafe { profiles.GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut current) }?;
    Ok(current)
}

/// このスレッドに届いたメッセージを、`time` の間処理する（キーボードの選択は、メッセージを処理する間に反映される）。
fn pump(time: Duration) {
    let deadline = Instant::now() + time;
    loop {
        let mut message = MSG::default();
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&message) };
        }
        if Instant::now() >= deadline {
            return;
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn profiles() -> Result<ITfInputProcessorProfileMgr> {
    Ok(unsafe { CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER) }?)
}
