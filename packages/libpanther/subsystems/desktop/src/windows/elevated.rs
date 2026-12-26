//! 権限の高いウィンドウ（管理者権限のタスクマネージャーなど）が前面にある間の、入力の遮断からの退避。
//!
//! Windows はこの間、`SendInput` の入力を捨てる（UIPI）。`SendInput` は成功を返すので、前面のプロセスの整合性レベルで
//! 判定する。`Win+Tab` の送信も捨てられるため、エクスプローラーにタスクビューを開かせてフォーカスを移す。
use std::{
    sync::{
        Condvar, Mutex, MutexGuard, OnceLock,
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
                MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE,
                MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEINPUT, SendInput,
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
    // SAFETY: 出力先は呼び出しの間有効。前面のウィンドウが無ければ `pid` は0のまま。
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid)) };
    pid != 0 && own.is_some_and(|own| integrity(pid).is_some_and(|level| level > own))
}

/// タスクビューを開くよう要求する。開くのは専用のスレッドで、呼び出し元は待たない。ミラーリングのワーカーが待つと、その間に
/// 入力が溜まり、過負荷としてミラーリングが止まるため。開いている最中の要求は、終わった後にもう一度だけ確認する。
pub(super) fn request() {
    let (requested, wake) = &REQUESTS;
    *requested.lock().unwrap_or_else(|error| error.into_inner()) = true;
    wake.notify_one();
    // 起動できなかったときや、COM を初期化できずに終わったときは、次の要求で再起動する。
    if !RUNNING.swap(true, Ordering::AcqRel)
        && let Err(error) = std::thread::Builder::new()
            .name("desktop-elevated-escape".into())
            .spawn(work)
    {
        RUNNING.store(false, Ordering::Release);
        logger::warn!("cannot start the Task View worker", error = error);
    }
}

/// 遮断されて届かなかったボタンの解放を預ける。`press` はその解放が対応する押下の番号（[`pressed`]）。次に
/// タスクビューを開けたとき、Esc でドラッグを取り消してから送る。同じボタンがその後にもう一度押されていれば、
/// そちらの押下と解放に任せて送らない（後のミラーリングの押下を途中で離さないため）。ボタンごとに預かる。
pub(super) fn hold(release: MOUSE_EVENT_FLAGS, press: u64) {
    let mut held = held();
    let slot = &mut held[slot(release)];
    // 遅れて届いた古い押下の解放で、後の押下の解放を上書きしない。
    if slot.is_none_or(|held| held < press) {
        *slot = Some(press);
    }
}

/// 押下を受理して送る間と、預けた解放を取り出して送る間を直列にする。押下を送ってから番号を記録するまでの間に
/// 古い解放が照合を通り、新しい押下を離してしまわないようにする。
pub(super) fn sending() -> MutexGuard<'static, ()> {
    SENDING.lock().unwrap_or_else(|error| error.into_inner())
}

/// 入力を送らずに捨てる間。遮断されているか、タスクビューを開いている最中。開きかけのタスクビューに押下を送ると
/// 閉じてしまうので、開き終わるまでは押下とスクロールを捨てる。
pub(super) fn held_back() -> bool {
    ESCAPING.load(Ordering::Acquire) || blocked()
}

/// ボタンを押した。その押下の番号を返す。同じボタンの預けた解放は、これより前のものになる。
pub(super) fn pressed(down: MOUSE_EVENT_FLAGS) -> u64 {
    PRESSES[slot(down)].fetch_add(1, Ordering::AcqRel) + 1
}

/// 要求の有無と、それを通知する条件変数。
static REQUESTS: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
/// タスクビューを開くスレッドが動いている。
static RUNNING: AtomicBool = AtomicBool::new(false);
/// 左・中・右のボタンごとの、預けた解放が対応する押下の番号。
static HELD: Mutex<[Option<u64>; 3]> = Mutex::new([None; 3]);
/// 左・中・右のボタンごとの、押下の回数。
static PRESSES: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static ESCAPING: AtomicBool = AtomicBool::new(false);
/// Esc の押下だけが届き、解放の再送も捨てられた。Esc が押されたまま残っているので、次の要求で離す。
static ESCAPE_DOWN: AtomicBool = AtomicBool::new(false);
static SENDING: Mutex<()> = Mutex::new(());
/// [`HELD`] と [`PRESSES`] の並びに合わせた、ボタンを離す入力。
const RELEASES: [MOUSE_EVENT_FLAGS; 3] = [
    MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MIDDLEUP,
    MOUSEEVENTF_RIGHTUP,
];

fn held() -> MutexGuard<'static, [Option<u64>; 3]> {
    HELD.lock().unwrap_or_else(|error| error.into_inner())
}

/// ボタンを押す・離す入力が、どのボタンのものか。
fn slot(flag: MOUSE_EVENT_FLAGS) -> usize {
    if flag == MOUSEEVENTF_MIDDLEDOWN || flag == MOUSEEVENTF_MIDDLEUP {
        1
    } else if flag == MOUSEEVENTF_RIGHTDOWN || flag == MOUSEEVENTF_RIGHTUP {
        2
    } else {
        0
    }
}

/// 預けた解放のうち、まだ送ってよいもの。取り出したボタンの預かりは空になり、送れなければ [`restore`] で戻す。
fn take_held() -> Vec<(usize, u64)> {
    let mut held = held();
    (0..held.len())
        .filter_map(|slot| {
            let press = held[slot].take()?;
            (press == PRESSES[slot].load(Ordering::Acquire)).then_some((slot, press))
        })
        .collect()
}

/// 送れなかった解放を預け直す。その間に同じボタンの後の押下の解放が預けられていれば、そちらを残す。
fn restore(releases: &[(usize, u64)]) {
    let mut held = held();
    for &(slot, press) in releases {
        if held[slot].is_none_or(|held| held < press) {
            held[slot] = Some(press);
        }
    }
}

fn work() {
    // SAFETY: このスレッドを MTA に入れる。シェルの COM オブジェクトを作るため。
    if let Err(error) = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok() {
        logger::warn!("cannot initialize COM for Task View", error = error);
        RUNNING.store(false, Ordering::Release);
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
        ESCAPING.store(true, Ordering::Release);
        release_escape();
        if blocked() {
            logger::info!("input is blocked by an elevated window; opening Task View");
            match open_task_view() {
                Ok(()) => release_held(),
                // 預けた解放は残し、次に開けたときに送る。
                Err(error) => logger::warn!("cannot open Task View", error = error),
            }
        } else {
            // 前の要求で開いたタスクビューが前面にあり、もう届く。その後に預けられた解放をここで送る。
            release_held();
        }
        ESCAPING.store(false, Ordering::Release);
    }
}

/// 預けた解放を送る。離す位置へは移動できずドロップ先を保証できないので、Esc でドラッグを取り消してから離す。
/// Esc と解放は1回の `SendInput` で送り、タスクビューが Esc で閉じる前にどちらも届くようにする。
fn release_held() {
    {
        let _sending = sending();
        let releases = take_held();
        if releases.is_empty() {
            return;
        }
        if !shell_in_front() {
            // 待つ間に PC 側で別のアプリが前面になった。Esc がそのアプリの操作を取り消さないよう送らず、次に
            // タスクビューを開けたときに回す。
            restore(&releases);
            return;
        }
        send_releases(&releases);
    }
    reopen();
}

/// Esc と預けた解放を送る。届かなかった解放は預け直す。
fn send_releases(releases: &[(usize, u64)]) {
    let size = size_of::<INPUT>() as i32;
    let inputs: Vec<INPUT> = [
        super::escape_key(KEYBD_EVENT_FLAGS(0)),
        super::escape_key(KEYEVENTF_KEYUP),
    ]
    .into_iter()
    .chain(releases.iter().map(|&(slot, _)| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: RELEASES[slot],
                ..Default::default()
            },
        },
    }))
    .collect();
    // SAFETY: 有効な INPUT 配列と構造体の大きさを渡す。
    let sent = unsafe { SendInput(&inputs, size) } as usize;
    if sent < inputs.len() {
        logger::warn!(
            "desktop drag cancellation was rejected by Windows",
            sent = sent
        );
        if sent == 1 {
            // 挿入された Esc の押下に対応する解放を再送する。届かなければ次の要求で離す。
            ESCAPE_DOWN.store(true, Ordering::Release);
            release_escape();
        }
        // 届かなかった解放は預け直し、次にタスクビューを開けたときに送る。
        restore(&releases[sent.saturating_sub(2)..]);
    }
}

/// 押されたまま残った Esc を離す。遮断されている間は捨てられるので送らず、次の要求に回す。
fn release_escape() {
    if !ESCAPE_DOWN.load(Ordering::Acquire) || blocked() {
        return;
    }
    let up = super::escape_key(KEYEVENTF_KEYUP);
    // SAFETY: 有効な INPUT 配列と構造体の大きさを渡す。
    if unsafe { SendInput(&[up], size_of::<INPUT>() as i32) } == 1 {
        ESCAPE_DOWN.store(false, Ordering::Release);
    } else {
        logger::warn!("cannot release the Esc key; retrying on the next request");
    }
}

/// 前面がエクスプローラー（タスクビューやデスクトップ）。調べられなければ `false`。
fn shell_in_front() -> bool {
    // SAFETY: 前面のウィンドウのプロセスを調べるだけ。
    unsafe { super::process_path(GetForegroundWindow()) }.is_some_and(|path| {
        String::from_utf16_lossy(&path)
            .to_ascii_lowercase()
            .ends_with("\\explorer.exe")
    })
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
        // 最後に入力が届いてから時間が経つと、タスクビューは開かない（実測では4秒後は開き、28秒後は開かなかった）。
        // 遮断された入力は数えられないので、すべて最小化して抜け出し、動かない移動を1つ届けてから開き直す。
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
        // `TOKEN_MANDATORY_LABEL` と、それが指す SID（最大68バイト）が入る大きさ。`u64` でポインターの境界に整列する。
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
    use windows::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_LEFTDOWN;

    #[test]
    fn keeps_held_releases_per_button() {
        let left = pressed(MOUSEEVENTF_LEFTDOWN);
        hold(MOUSEEVENTF_LEFTUP, left);
        assert_eq!(take_held(), [(0, left)]);
        assert_eq!(take_held(), [], "a held release is sent once");

        // 同じボタンが後で押されていれば、古い解放は送らない。預けるのが後でも同じ。
        let old = pressed(MOUSEEVENTF_LEFTDOWN);
        let newer = pressed(MOUSEEVENTF_LEFTDOWN);
        hold(MOUSEEVENTF_LEFTUP, old);
        assert_eq!(take_held(), [], "the newer press is released on its own");

        // 別のボタンの押下では消えず、上書きもされない。
        let right = pressed(MOUSEEVENTF_RIGHTDOWN);
        hold(MOUSEEVENTF_RIGHTUP, right);
        hold(MOUSEEVENTF_LEFTUP, newer);
        pressed(MOUSEEVENTF_MIDDLEDOWN);
        let releases = take_held();
        assert_eq!(releases, [(0, newer), (2, right)]);

        // 送れなかった解放は預け直す。
        restore(&releases);
        assert_eq!(take_held(), releases);

        // 遅れて届いた古い押下の解放は、後の押下の解放を上書きしない。
        let first = pressed(MOUSEEVENTF_LEFTDOWN);
        let second = pressed(MOUSEEVENTF_LEFTDOWN);
        hold(MOUSEEVENTF_LEFTUP, second);
        hold(MOUSEEVENTF_LEFTUP, first);
        let newest = take_held();
        assert_eq!(newest, [(0, second)]);

        // 送れずに預け直すときも、その間に預けられた古い解放より新しい解放を残す。
        hold(MOUSEEVENTF_LEFTUP, first);
        restore(&newest);
        assert_eq!(take_held(), newest);
    }

    #[test]
    fn reads_the_integrity_of_this_process() {
        // 低（0x1000）からシステム（0x4000）まで。
        let level = integrity(std::process::id()).expect("the own token is readable");
        assert!((0x1000..=0x4000).contains(&level), "{level:#x}");
        assert_eq!(integrity(0), None, "a process that cannot be opened");
    }
}
