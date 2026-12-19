//! 権限の高いウィンドウ（管理者権限のタスクマネージャーなど）が前面にある間の、入力の遮断からの退避。
//!
//! Windows はこの間、`SendInput` の入力を捨てる（UIPI）。`SendInput` は成功を返すので、前面のプロセスの整合性レベルで
//! 判定する。`Win+Tab` の送信も捨てられるため、エクスプローラーにタスクビューを開かせてフォーカスを移す。
use std::{
    sync::{
        Condvar, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        Security::{
            GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation,
            TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenIntegrityLevel,
        },
        System::{
            Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx},
            Threading::{OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION},
        },
        UI::{
            Input::KeyboardAndMouse::{
                INPUT, INPUT_0, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, MOUSE_EVENT_FLAGS,
                MOUSEEVENTF_MOVE, MOUSEINPUT, SendInput,
            },
            Shell::IShellDispatch5,
            WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
        },
    },
    core::GUID,
};

/// `Shell.Application`。
const SHELL: GUID = GUID::from_u128(0x13709620_c279_11ce_a49e_444553540000);

/// 前面から外れるのを待つ上限（実測では 100ms 以内に外れる）。待たずに次の押下を処理すると、開きかけのタスクビューを
/// 閉じてしまう。
const OPEN_WAIT: Duration = Duration::from_millis(500);

/// 前面のウィンドウの権限が自分より高く、送った入力が捨てられる。調べられなければ `false`。
pub(super) fn blocked() -> bool {
    static OWN: OnceLock<Option<u32>> = OnceLock::new();
    let own = *OWN.get_or_init(|| integrity(std::process::id()));
    let mut pid = 0;
    // SAFETY: 出力先は呼び出しの間有効。前面のウィンドウが無ければ `pid` は 0 のまま。
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid)) };
    pid != 0 && own.is_some_and(|own| integrity(pid).is_some_and(|level| level > own))
}

/// タスクビューを開くよう頼む。開くのは専用のスレッドで、呼び出し元は待たない。配信のワーカーが待つと、その間に
/// 入力が溜まり、過負荷として配信が止まるため。開いている最中の依頼は、終わった後にもう一度だけ確かめる。
pub(super) fn request() {
    let (requested, wake) = &REQUESTS;
    *requested.lock().unwrap_or_else(|error| error.into_inner()) = true;
    wake.notify_one();
    WORKER.get_or_init(|| {
        if let Err(error) = std::thread::Builder::new()
            .name("desktop-elevated-escape".into())
            .spawn(work)
        {
            logger::warn!("cannot start the Task View worker", error = error);
        }
    });
}

/// 遮断されて届かなかったボタンの解放を預ける。次にタスクビューを開けたとき、Esc でドラッグを取り消してから送る。
/// それより後に押下があれば、そちらの押下と解放に任せて送らない（後の配信の押下を途中で離さないため）。
pub(super) fn hold(release: MOUSE_EVENT_FLAGS) {
    let pressed = PRESSES.load(Ordering::Acquire);
    *HELD.lock().unwrap_or_else(|error| error.into_inner()) = Some((release.0, pressed));
}

/// 入力を送らずに捨てる間。遮断されているか、タスクビューを開いている最中。開きかけのタスクビューに押下を送ると
/// 閉じてしまうので、開き終わるまでは押下とスクロールを捨てる。
pub(super) fn held_back() -> bool {
    ESCAPING.load(Ordering::Acquire) || blocked()
}

/// ボタンを押した。預けた解放は、これより前のものになる。
pub(super) fn pressed() {
    PRESSES.fetch_add(1, Ordering::AcqRel);
}

/// 依頼の有無と、それを知らせる条件変数。
static REQUESTS: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
static WORKER: OnceLock<()> = OnceLock::new();
/// 預けた解放（`MOUSE_EVENT_FLAGS` の値）と、預けたときの押下の回数。
static HELD: Mutex<Option<(u32, u64)>> = Mutex::new(None);
static PRESSES: AtomicU64 = AtomicU64::new(0);
static ESCAPING: AtomicBool = AtomicBool::new(false);

/// 預けた解放のうち、まだ送ってよいもの。取り出すと預かりは空になる。
fn take_held() -> Option<MOUSE_EVENT_FLAGS> {
    let (release, pressed) = HELD
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take()?;
    (pressed == PRESSES.load(Ordering::Acquire)).then_some(MOUSE_EVENT_FLAGS(release))
}

fn work() {
    // SAFETY: このスレッドを MTA に入れる。シェルの COM オブジェクトを作るため。
    if let Err(error) = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok() {
        logger::warn!("cannot initialize COM for Task View", error = error);
        return;
    }
    let (requested, wake) = &REQUESTS;
    loop {
        {
            let mut pending = requested.lock().unwrap_or_else(|error| error.into_inner());
            while !*pending {
                pending = wake
                    .wait(pending)
                    .unwrap_or_else(|error| error.into_inner());
            }
            *pending = false;
        }
        // 前の依頼で開いたタスクビューが前面にあれば、もう届く。
        if !blocked() {
            continue;
        }
        logger::info!("input is blocked by an elevated window; opening Task View");
        ESCAPING.store(true, Ordering::Release);
        match open_task_view() {
            Ok(()) => release_held(),
            // 預けた解放は残し、次に開けたときに送る。
            Err(error) => logger::warn!("cannot open Task View", error = error),
        }
        ESCAPING.store(false, Ordering::Release);
    }
}

/// 預けた解放を送る。離す位置へは移動できずドロップ先を保証できないので、Esc でドラッグを取り消してから離す。
/// Esc と解放は 1 回の `SendInput` で送り、タスクビューが Esc で閉じる前にどちらも届くようにする。
fn release_held() {
    let Some(release) = take_held() else {
        return;
    };
    let inputs = [
        super::escape_key(KEYBD_EVENT_FLAGS(0)),
        super::escape_key(KEYEVENTF_KEYUP),
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dwFlags: release,
                    ..Default::default()
                },
            },
        },
    ];
    // SAFETY: 有効な INPUT 配列と構造体の大きさを渡す。
    if unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) } != inputs.len() as u32 {
        logger::warn!("desktop drag cancellation was rejected by Windows");
    }
    reopen();
}

/// 送った Esc でタスクビューが閉じ、権限の高いウィンドウが前面に戻ったら、タスクビューを開き直す。
/// 入力が届いた直後なので、すべて最小化しなくても開く。
fn reopen() {
    let deadline = Instant::now() + OPEN_WAIT;
    while !blocked() {
        if Instant::now() >= deadline {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    logger::info!("Task View closed after the drag was cancelled; opening it again");
    // SAFETY: COM を初期化した専用のスレッドから呼ぶ。
    let opened = shell().and_then(|shell| unsafe { shell.WindowSwitcher() }.map_err(Into::into));
    match opened {
        Ok(()) => {
            freed();
        }
        Err(error) => logger::warn!("cannot open Task View", error = error),
    }
}

fn shell() -> Result<IShellDispatch5, super::Error> {
    // SAFETY: COM を初期化した専用のスレッドから呼ぶ。
    Ok(unsafe { CoCreateInstance(&SHELL, None, CLSCTX_INPROC_SERVER) }?)
}

fn open_task_view() -> Result<(), super::Error> {
    let shell = shell()?;
    // SAFETY: COM を初期化した専用のスレッドから呼ぶ。
    unsafe {
        shell.WindowSwitcher()?;
        if freed() {
            return Ok(());
        }
        // 最後に入力が届いてから時間が経つと、タスクビューは開かない（実測では 4 秒後は開き、28 秒後は開かなかった）。
        // 遮断された入力は数えられないので、すべて最小化して抜け出し、動かない移動を 1 つ届けてから開き直す。
        shell.MinimizeAll()?;
        if !freed() {
            return Err(super::Error("the elevated window stays in front".into()));
        }
        super::MouseDevice::input(MOUSEINPUT {
            dwFlags: MOUSEEVENTF_MOVE,
            ..Default::default()
        })?;
        shell.WindowSwitcher()?;
    }
    Ok(())
}

/// 入力が届くようになるまで [`OPEN_WAIT`] だけ待つ。
fn freed() -> bool {
    let deadline = Instant::now() + OPEN_WAIT;
    while blocked() {
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}

/// プロセスの整合性レベル（大きいほど権限が高い）。
fn integrity(pid: u32) -> Option<u32> {
    // SAFETY: 開いたハンドルはこの関数の中で閉じる。
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut token = HANDLE::default();
        let opened = OpenProcessToken(process, TOKEN_QUERY, &mut token);
        let _ = CloseHandle(process);
        opened.ok()?;
        // TOKEN_MANDATORY_LABEL と、それが指す SID（最大 68 バイト）が入る大きさ。u64 でポインタの境界に揃える。
        let mut buffer = [0u64; 16];
        let mut written = 0;
        let read = GetTokenInformation(
            token,
            TokenIntegrityLevel,
            Some(buffer.as_mut_ptr().cast()),
            size_of_val(&buffer) as u32,
            &mut written,
        );
        let _ = CloseHandle(token);
        read.ok()?;
        let sid = (*buffer.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
        let last = u32::from(*GetSidSubAuthorityCount(sid)).checked_sub(1)?;
        Some(*GetSidSubAuthority(sid, last))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_LEFTUP;

    #[test]
    fn drops_a_held_release_after_a_newer_press() {
        hold(MOUSEEVENTF_LEFTUP);
        assert_eq!(take_held(), Some(MOUSEEVENTF_LEFTUP));
        assert_eq!(take_held(), None, "a held release is sent once");
        hold(MOUSEEVENTF_LEFTUP);
        pressed();
        assert_eq!(take_held(), None, "the newer press is released on its own");
    }

    #[test]
    fn reads_the_integrity_of_this_process() {
        // 低（0x1000）からシステム（0x4000）まで。
        let level = integrity(std::process::id()).expect("the own token is readable");
        assert!((0x1000..=0x4000).contains(&level), "{level:#x}");
        assert_eq!(integrity(0), None, "a process that cannot be opened");
    }
}
