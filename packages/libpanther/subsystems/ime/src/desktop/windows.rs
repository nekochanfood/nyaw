//! Windows のほかのアプリの入力欄への出力。確定した文字列を、キーの入力（`SendInput` の `KEYEVENTF_UNICODE`）として前面の
//! アプリに打つ。
//!
//! テキスト サービス（TSF）は使わない。テキスト サービスは PC に登録すると権限の高いアプリのプロセスにも読み込まれ、登録には
//! 管理者の許可が要る。このアプリは利用者の権限だけで動かすので、PC には何も登録せず、何も置かない。そのため次のようになる。
//!
//! - 変換中の文字列は、相手の入力欄には出ない（[`SHOWS_PREEDIT`]）。候補と一緒に、呼び出し側の画面に出す。
//! - 入力欄があるかは分からないので、前面のウィンドウ（キーボードのフォーカスのある所）を入力欄とみなす。
//! - アプリより権限の高いプロセスには、Windows が打たせない（UIPI）。そのようなウィンドウが前面のときは、入力欄が無いとみなす。
//! - 物理キーボードで打ったことは分からないので、[`Event::Cancelled`] は送らない。

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use windows::Win32::{
    Foundation::{CloseHandle, HANDLE, HWND},
    Security::{GetTokenInformation, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenIntegrityLevel},
    System::Threading::{
        GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken,
        PROCESS_QUERY_LIMITED_INFORMATION,
    },
    UI::{
        Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
            KEYEVENTF_UNICODE, SendInput, VIRTUAL_KEY,
        },
        WindowsAndMessaging::{
            ES_PASSWORD, GUITHREADINFO, GWL_STYLE, GetClassNameW, GetForegroundWindow,
            GetGUIThreadInfo, GetWindowLongW, GetWindowThreadProcessId,
        },
    },
};

use super::*;

#[cfg(test)]
#[path = "windows/tests.rs"]
mod tests;

/// 前面のウィンドウが変わったかを見る間隔（1 回は約 15 マイクロ秒）。
// ponytail: 知らせが届くまでに打った字は、パスワードの欄に移った後でも変換エンジンに渡る（入力欄には入らず、変換も取り消す）。
// 間隔を縮めて起こりにくくしているだけなので、起きるようなら、エンジンに渡す直前にも欄を見る。
const WATCH: Duration = Duration::from_millis(10);

pub(super) fn supported() -> bool {
    true
}

pub(super) fn open(events: Sender<Event>) -> Result<Box<dyn Host>> {
    Ok(Box::new(Link::open(events)?))
}

/// 文字を打つ先。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    /// 前面のウィンドウ。
    window: isize,
    /// その中でキーボードのフォーカスのあるウィンドウ（分からなければ `window`）。
    focus: isize,
    /// パスワードの欄か（分かる範囲で）。
    secret: bool,
}

/// 今の打つ先と、それに付けた番号（[`Field::id`]）。
#[derive(Default)]
struct Current {
    place: Option<Place>,
    id: u64,
    /// 最後に付けた番号。
    last: u64,
}

impl Current {
    /// 打つ先が `place` になった。変わっていれば番号を付け直し、知らせるものを返す。
    fn observe(&mut self, place: Option<Place>) -> Option<Event> {
        if place == self.place {
            return None;
        }
        self.place = place;
        self.id = match place {
            Some(_) => {
                self.last += 1;
                self.last
            }
            None => 0,
        };
        Some(self.event())
    }

    fn event(&self) -> Event {
        Event::Field(self.place.map(|place| Field {
            id: self.id,
            secret: place.secret,
        }))
    }
}

struct Link {
    events: Sender<Event>,
    current: Arc<Mutex<Current>>,
    stop: Arc<AtomicBool>,
    watcher: Option<JoinHandle<()>>,
}

impl Link {
    fn open(events: Sender<Event>) -> Result<Self> {
        let current = Arc::new(Mutex::new(Current::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (watched, stopping, sender) = (current.clone(), stop.clone(), events.clone());
        let watcher = thread::Builder::new()
            .name("ime-desktop-front".into())
            .spawn(move || {
                while !stopping.load(Ordering::Acquire) {
                    // 知らせるまでロックを持つ（`commit` と `announce` の知らせと、状態を変えた順に届くように）。
                    let mut current = watched.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(event) = current.observe(front()) {
                        let _ = sender.send(event);
                    }
                    drop(current);
                    thread::sleep(WATCH);
                }
            })?;
        Ok(Self {
            events,
            current,
            stop,
            watcher: Some(watcher),
        })
    }
}

impl Host for Link {
    fn announce(&self) {
        let _ = self.events.send(Event::Connected(true));
        let mut current = self.current.lock().unwrap_or_else(|e| e.into_inner());
        // 変わっていなくても、今の打つ先を知らせ直す。
        current.observe(front());
        let _ = self.events.send(current.event());
    }

    /// 相手の入力欄には出さない（[`SHOWS_PREEDIT`]）。
    fn preedit(&self, _: &[Segment], _: Option<usize>) -> Result<()> {
        Ok(())
    }

    fn commit(&self, text: &str, field: u64) -> Result<()> {
        let mut current = self.current.lock().unwrap_or_else(|e| e.into_inner());
        // 打つ直前の前面を見直す。頼んだ後に前面か入力欄が変わっていたら、そこには打たない。
        if let Some(event) = current.observe(front()) {
            let _ = self.events.send(event);
        }
        if current.place.is_none() || current.id != field {
            return Err("the input field lost the focus".into());
        }
        let inputs = inputs(text);
        if inputs.is_empty() {
            return Ok(());
        }
        // 前面を確かめてから打ち終えるまで、打つ先を見るスレッドを待たせる（ロックを持ったまま打つ）。`SendInput` は宛先を
        // 選べないので、確かめてから打つまでのわずかな間に利用者が前面を変えると、変えた先に入る（キーの入力と同じ）。
        let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) } as usize;
        drop(current);
        match sent == inputs.len() {
            true => Ok(()),
            // ほかのスレッドが入力を止めていた（UIPI で止めたときは、Windows は知らせないことがある）。
            false => Err(windows::core::Error::from_thread().into()),
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(watcher) = self.watcher.take() {
            let _ = watcher.join();
        }
    }
}

/// `text` を打つキーの入力。UTF-16 の単位ごとに押して離す（BMP の外の字は 2 つの単位で打つ）。
fn inputs(text: &str) -> Vec<INPUT> {
    let key = |unit: u16, flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: unit,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    text.encode_utf16()
        .flat_map(|unit| {
            [
                key(unit, KEYEVENTF_UNICODE),
                key(unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP),
            ]
        })
        .collect()
}

/// 今の打つ先。前面のウィンドウが無いか、このアプリのものか、このアプリより権限の高いプロセスのもの（打てない）なら `None`。
fn front() -> Option<Place> {
    let window = unsafe { GetForegroundWindow() };
    if window.is_invalid() {
        return None;
    }
    let mut process = 0;
    let thread = unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
    if thread == 0 || process == unsafe { GetCurrentProcessId() } || above(process) {
        return None;
    }
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    let focus = match unsafe { GetGUIThreadInfo(thread, &mut info) } {
        Ok(()) if !info.hwndFocus.is_invalid() => info.hwndFocus,
        _ => window,
    };
    Some(Place {
        window: window.0 as isize,
        focus: focus.0 as isize,
        secret: password(focus),
    })
}

/// パスワードの欄か。分かるのは、Windows の標準の入力欄（とそれを使う WinForms など）だけである。
fn password(window: HWND) -> bool {
    let mut name = [0u16; 64];
    let length = unsafe { GetClassNameW(window, &mut name) }.max(0) as usize;
    let class = String::from_utf16_lossy(&name[..length.min(name.len())]).to_ascii_uppercase();
    let style = unsafe { GetWindowLongW(window, GWL_STYLE) } as u32;
    (class == "EDIT" || class.contains(".EDIT.")) && style & ES_PASSWORD as u32 != 0
}

/// プロセス `process` が、このプロセスより権限が高い（整合性レベルが上）か。分からなければ高いとみなす（打てるか分からない
/// 所には打たない）。
fn above(process: u32) -> bool {
    let theirs = match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) } {
        Ok(handle) => {
            let level = integrity(handle);
            let _ = unsafe { CloseHandle(handle) };
            level
        }
        Err(_) => None,
    };
    let ours = integrity(unsafe { GetCurrentProcess() });
    match (theirs, ours) {
        (Some(theirs), Some(ours)) => theirs > ours,
        _ => true,
    }
}

/// プロセスの整合性レベル。
fn integrity(process: HANDLE) -> Option<u32> {
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }.ok()?;
    // TOKEN_MANDATORY_LABEL とそれが指す SID が入る大きさで、ポインターの境界に揃える。
    let mut bytes = [0u64; 16];
    let mut size = 0;
    let read = unsafe {
        GetTokenInformation(
            token,
            TokenIntegrityLevel,
            Some(bytes.as_mut_ptr().cast()),
            size_of_val(&bytes) as u32,
            &mut size,
        )
    };
    let _ = unsafe { CloseHandle(token) };
    read.ok()?;
    let label = unsafe { &*bytes.as_ptr().cast::<TOKEN_MANDATORY_LABEL>() };
    let sid = label.Label.Sid;
    unsafe {
        let count = *windows::Win32::Security::GetSidSubAuthorityCount(sid);
        Some(*windows::Win32::Security::GetSidSubAuthority(
            sid,
            u32::from(count) - 1,
        ))
    }
}
