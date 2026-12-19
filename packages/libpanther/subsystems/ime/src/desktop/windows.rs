//! Windows のほかのアプリの入力欄への出力。テキスト サービス（`tsf/desktop.cpp`）を、つないでいる間だけ利用者の
//! キーボードの代わりに選択し、入力欄のあるスレッドで動くサービスのウィンドウと WM_COPYDATA でやり取りする。
//!
//! 番号とメッセージの形は `tsf/desktop.cpp` と揃え、変えたら [`PROTOCOL`] を上げる。

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicIsize, AtomicU64, Ordering},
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
                EVENT_SYSTEM_FOREGROUND, FindWindowExW, GWLP_USERDATA, GetMessageW,
                GetWindowLongPtrW, HWND_MESSAGE, IsWindow, KillTimer, MSG, PM_REMOVE, PeekMessageW,
                PostMessageW, PostQuitMessage, PostThreadMessageW, RegisterClassW,
                SMTO_ABORTIFHUNG, SendMessageTimeoutW, SetTimer, SetWindowLongPtrW,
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

/// `tsf/desktop.cpp` との取り決めの版。登録したものと違えば、登録し直すまで使わない。
const PROTOCOL: u32 = 1;
const CLSID: GUID = GUID::from_u128(0x6e1b3c50_0f0c_4b57_9e0a_5c6b0a7b8f21);
const PROFILE: GUID = GUID::from_u128(0x6e1b3c51_0f0c_4b57_9e0a_5c6b0a7b8f21);

const SERVER: PCWSTR = w!("PantherImeDesktop");
const CLIENT: PCWSTR = w!("PantherImeField");

const FIELD: usize = 1;
const CANCELLED: usize = 2;
const PREEDIT: usize = 11;
const COMMIT: usize = 12;
const ASK: usize = 13;

/// サービスを選択し直すように、[`serve`] のスレッドに頼むメッセージ。
const SELECT: u32 = WM_APP + 1;

const SEND_TIMEOUT: u32 = 500;
/// 応答しなかった入力欄に、今の入力欄を尋ね直す間隔と回数。
const ASK_AGAIN: Duration = Duration::from_secs(1);
const ASK_AGAIN_TIMES: u32 = 30;
/// 入力欄の知らせが来るまで、サービスを選択し直す間隔（ミリ秒）と、それを続ける時間。
const SELECT_AGAIN: u32 = 2000;
const SETTLE_LIMIT: Duration = Duration::from_secs(120);
/// 選択が反映されるまで待つ時間。
const SELECT_LIMIT: Duration = Duration::from_secs(3);

pub(super) fn supported() -> bool {
    registration::registered() == Some(true)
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
    /// 文字を入れる先の入力欄の、サービスのウィンドウ。無ければ 0。
    field: AtomicIsize,
    /// 文字を入れる先の入力欄の番号（[`Field::id`]）。無ければ 0。
    id: AtomicU64,
    /// 入れる先を変えて知らせる間、持つ（入力欄からの知らせと送れなかったときの後始末で、番号と知らせの順が入れ違わない）。
    changing: Mutex<()>,
}

impl Link {
    /// 入力欄からの知らせを受けるウィンドウを作る。`select` なら、サービスを選択する（試験では選択しない）。
    fn open(events: Sender<Event>, select: bool) -> Result<Self> {
        let shared = Arc::new(Shared {
            events,
            field: AtomicIsize::new(0),
            id: AtomicU64::new(0),
            changing: Mutex::new(()),
        });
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

    fn send(&self, kind: usize, bytes: &[u8]) -> Result<()> {
        let field = self.shared.field.load(Ordering::Acquire);
        if field == 0 {
            return Err("no input field has the focus".into());
        }
        let sent = copy_data(self.server, field, kind, bytes);
        // 入力欄のあったプロセスが終わっていたか、応答しなかった。応答しなかっただけなら、間を空けて今の入力欄を尋ね直す
        // （同じ入力欄のままでも、サービスは知らせ直さないため）。届かなかった文字列は送り直さない（相手が受け取っていれば、
        // 二重に入る）。
        if sent.is_err()
            && self.shared.leave(field)
            && unsafe { IsWindow(Some(hwnd(field))) }.as_bool()
        {
            let server = self.server;
            let _ = thread::Builder::new()
                .name("ime-field-ask".into())
                .spawn(move || ask_again(server, field));
        }
        sent
    }
}

impl Shared {
    /// 入れる先が `field` のままなら、無くして知らせる。
    fn leave(&self, field: isize) -> bool {
        let _changing = self.changing.lock().unwrap_or_else(|e| e.into_inner());
        let left = self
            .field
            .compare_exchange(field, 0, Ordering::AcqRel, Ordering::Acquire)
            .is_ok();
        if left {
            self.id.store(0, Ordering::Release);
            let _ = self.events.send(Event::Field(None));
        }
        left
    }

    /// 入力欄（ウィンドウ `from`）からの知らせ。
    fn receive(&self, from: isize, kind: usize, bytes: &[u8]) -> bool {
        match kind {
            FIELD => {
                let &[a, b, c] = bytes.as_chunks::<4>().0 else {
                    return false;
                };
                let [present, secret, number] = [a, b, c].map(u32::from_ne_bytes);
                if present != 0 {
                    let id = (from as u64) << 32 | u64::from(number);
                    let _changing = self.changing.lock().unwrap_or_else(|e| e.into_inner());
                    self.field.store(from, Ordering::Release);
                    self.id.store(id, Ordering::Release);
                    let _ = self.events.send(Event::Field(Some(Field {
                        id,
                        secret: secret != 0,
                    })));
                } else if self.leave(from) {
                    select_again();
                }
                true
            }
            CANCELLED => {
                if self.field.load(Ordering::Acquire) == from {
                    let _ = self.events.send(Event::Cancelled);
                }
                true
            }
            _ => false,
        }
    }
}

impl Host for Link {
    fn announce(&self) {
        let _ = self.shared.events.send(Event::Connected(true));
        // 前から開いている入力欄に、知らせ直してもらう。
        let mut last = None;
        while let Ok(window) =
            unsafe { FindWindowExW(Some(HWND_MESSAGE), last, CLIENT, PCWSTR::null()) }
        {
            let _ = copy_data(self.server, window.0 as isize, ASK, &[]);
            last = Some(window);
        }
    }

    fn preedit(&self, segments: &[Segment], cursor: Option<usize>) -> Result<()> {
        if self.shared.field.load(Ordering::Acquire) == 0 {
            return Ok(());
        }
        self.send(PREEDIT, &encode(segments, cursor))
    }

    fn commit(&self, text: &str, field: u64) -> Result<()> {
        // 頼んだ後に別の入力欄へフォーカスが移っていたら入れない。
        if self.shared.id.load(Ordering::Acquire) != field {
            return Err("the input field lost the focus".into());
        }
        self.send(COMMIT, &utf16(text))
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        let _ = self.preedit(&[], None);
        let _ = unsafe { PostMessageW(Some(hwnd(self.server)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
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

/// 応答しなかった入力欄（ウィンドウ `field`）に、応答するようになるまで、今の入力欄を知らせ直すよう頼む。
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
                // 入力欄がある間に選択し直すと、変換中の文字列が打ち切られる。欄が無くなると、`receive` が頼み直す。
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

/// 前面のウィンドウが変わった（[`serve`] のスレッドで呼ばれる）。つないだ後に起動したアプリは、利用者の既定のキーボードで始まるので、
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
    select_again();
}

/// [`serve`] のスレッドから、サービスを選択し直すように頼む。
fn select_again() {
    let _ = unsafe { PostThreadMessageW(GetCurrentThreadId(), SELECT, WPARAM(0), LPARAM(0)) };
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
        // 2 回目からは、前に登録したものを使う。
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
        // 前回、選択したまま終わっていた（強制終了など）。そのときに覚えたキーボードを、戻す先にする。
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
        // 利用者のキーボードの一覧に残さない。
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
