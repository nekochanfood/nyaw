//! 権限の高いウィンドウ（管理者権限のタスクマネージャーなど）が前面にある間の、入力の遮断からの退避。
//!
//! Windows はこの間、`SendInput` の入力を捨てる（UIPI）。`SendInput` は成功を返すので、前面のプロセスの整合性レベルで
//! 判定する。`Win+Tab` の送信も捨てられるため、エクスプローラーにタスクビューを開かせてフォーカスを移す。
use std::{
    sync::OnceLock,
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
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            Threading::{OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION},
        },
        UI::{
            Input::KeyboardAndMouse::{MOUSEEVENTF_MOVE, MOUSEINPUT},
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

/// タスクビューを開き、入力が届くようになるまで待つ。
pub(super) fn escape() {
    logger::info!("input is blocked by an elevated window; opening Task View");
    if let Err(error) = open_task_view() {
        logger::warn!("cannot open Task View", error = error);
    }
}

/// [`escape`] の後に送った Esc でタスクビューが閉じ、権限の高いウィンドウが前面に戻ったら、タスクビューを開き直す。
/// 入力が届いた直後なので、すべて最小化しなくても開く。
pub(super) fn reopen() {
    let deadline = Instant::now() + OPEN_WAIT;
    while !blocked() {
        if Instant::now() >= deadline {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    logger::info!("Task View closed after the drag was cancelled; opening it again");
    // SAFETY: COM を初期化したワーカースレッドから呼ぶ。
    let opened = shell().and_then(|shell| unsafe { shell.WindowSwitcher() }.map_err(Into::into));
    match opened {
        Ok(()) => {
            freed();
        }
        Err(error) => logger::warn!("cannot open Task View", error = error),
    }
}

fn shell() -> Result<IShellDispatch5, super::Error> {
    // SAFETY: COM を初期化したワーカースレッドから呼ぶ。
    Ok(unsafe { CoCreateInstance(&SHELL, None, CLSCTX_INPROC_SERVER) }?)
}

fn open_task_view() -> Result<(), super::Error> {
    let shell = shell()?;
    // SAFETY: COM を初期化したワーカースレッドから呼ぶ。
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

    #[test]
    fn reads_the_integrity_of_this_process() {
        // 低（0x1000）からシステム（0x4000）まで。
        let level = integrity(std::process::id()).expect("the own token is readable");
        assert!((0x1000..=0x4000).contains(&level), "{level:#x}");
        assert_eq!(integrity(0), None, "a process that cannot be opened");
    }
}
