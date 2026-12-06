//! コンポジタに依存して動くアプリのプロセス。起動したものを記録し、nyaw が終了する前に終了させる。
//!
//! 対象は、ウィンドウを出しているクライアントと、[`spawn`] で起動したプロセスグループのうち表示先がこのコンポジタの
//! ままのプロセスである。ウィンドウの無いアプリ（起動の途中、常駐）は後者で拾う。自分で新しいセッションを作る常駐
//! プロセス（tmux のサーバーなど）はグループから外れるので、終了させない。

use std::{
    collections::BTreeSet,
    os::fd::{AsRawFd, FromRawFd},
    os::unix::process::CommandExt,
    process::Command,
    sync::{Mutex, atomic::AtomicU32},
    thread,
    time::{Duration, Instant},
};

use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    process::{
        Pid, PidfdFlags, Signal, getpgid, kill_process_group, pidfd_open, pidfd_send_signal,
    },
};

use super::*;

/// 終了対象を数値の PID の再利用と切り離して保持する。
#[derive(Clone, Debug)]
pub struct Process {
    pid: u32,
    fd: Arc<OwnedFd>,
}

impl PartialEq for Process {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.fd, &other.fd)
    }
}
impl Eq for Process {}

impl Process {
    pub(super) fn from_peer(pid: u32, fd: Arc<OwnedFd>) -> Self {
        Self { pid, fd }
    }

    fn open(pid: u32) -> Option<Self> {
        let fd = pidfd_open(process(pid)?, PidfdFlags::empty()).ok()?;
        Some(Self::from_peer(pid, Arc::new(fd)))
    }

    fn alive(&self) -> bool {
        let mut fds = [PollFd::new(self.fd.as_ref(), PollFlags::IN)];
        let timeout = Timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        poll(&mut fds, Some(&timeout)) == Ok(0)
    }
}

/// 接続相手そのものの pidfd を得る。終了済みの相手の PID を開き直さない。
pub(super) fn peer_pidfd(stream: &UnixStream) -> Option<OwnedFd> {
    let mut fd: libc::c_int = -1;
    let mut len = std::mem::size_of_val(&fd) as libc::socklen_t;
    // SAFETY: fd と len は書き込み可能で、カーネルは成功時に所有権付きの fd を返す。
    let result = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERPIDFD,
            (&mut fd as *mut libc::c_int).cast(),
            &mut len,
        )
    };
    if result != 0 || fd < 0 {
        return None;
    }
    // SAFETY: getsockopt が新しい fd を返した。
    Some(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// 起動したアプリのプロセスグループ（先頭のプロセスの ID）と、起動に使った名前。
static LAUNCHED: Mutex<Vec<(u32, String)>> = Mutex::new(Vec::new());
/// xwayland-satellite のプロセス ID。X11 のアプリのウィンドウはこのプロセスのクライアントになるので、アプリとしては
/// 終了させない（終了させると、すべての X11 のアプリが表示先を失う）。[`shutdown`] が最後に止める。
pub(super) static SATELLITE: AtomicU32 = AtomicU32::new(0);

/// アプリを自分のプロセスグループで起動し、終了させる対象として記録する。`label` は [`launched`] で返す名前。
/// 別のグループにするので、nyaw の端末の Ctrl+C はアプリに届かず、nyaw が順に終了させられる。
pub fn spawn(command: &mut Command, label: &str) -> std::io::Result<()> {
    let mut child = command.process_group(0).spawn()?;
    LAUNCHED
        .lock()
        .unwrap()
        .push((child.id(), label.to_owned()));
    // 終了したアプリがゾンビとして残らないよう、終了を待つ。
    let _ = thread::Builder::new()
        .name("app-reaper".into())
        .spawn(move || child.wait());
    Ok(())
}

/// [`spawn`] で起動したアプリのうち、まだ動いているプロセス（起動した名前ごと）。
pub fn launched() -> Vec<(String, Vec<Process>)> {
    let Some(handle) = running() else {
        return Vec::new();
    };
    let groups = LAUNCHED.lock().unwrap().clone();
    if groups.is_empty() {
        return Vec::new();
    }
    let members: Vec<(u32, Process)> = std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok())
        // 終了したアプリのグループ ID は、後で別のプロセスに再利用されることがある。表示先を確かめて、無関係な
        // プロセスを終了させない。カーネルのスレッドはグループ ID が 0 で `getpgid` がパニックするので、環境変数の
        // 無いこれらを先に除く。
        .filter_map(|pid| {
            let member = Process::open(pid)?;
            if !handle.displays_to(pid) {
                return None;
            }
            let group = getpgid(Some(process(pid)?)).ok()?;
            // /proc と group の検査中に PID が変わっていれば採用しない。
            member
                .alive()
                .then_some((group.as_raw_nonzero().get() as u32, member))
        })
        .filter(|(group, _)| groups.iter().any(|(g, _)| g == group))
        .collect();
    groups
        .into_iter()
        .filter_map(|(group, label)| {
            let pids: Vec<Process> = members
                .iter()
                .filter(|(g, _)| *g == group)
                .map(|(_, member)| member.clone())
                .collect();
            (!pids.is_empty()).then_some((label, pids))
        })
        .collect()
}

/// このコンポジタに依存して動いているプロセス。
fn dependents() -> Vec<Process> {
    windows()
        .into_iter()
        .filter_map(|w| w.process)
        .chain(launched().into_iter().flat_map(|(_, members)| members))
        .filter(Process::alive)
        .collect()
}

/// `processes` に終了を求める（SIGTERM）。`force` なら強制的に終了させる（SIGKILL）。
pub fn terminate(processes: &[Process], force: bool) {
    let signal = if force { Signal::KILL } else { Signal::TERM };
    let mut sent = BTreeSet::new();
    for process in processes.iter().filter(|p| p.alive()) {
        if !sent.contains(&process.pid) && pidfd_send_signal(process.fd.as_ref(), signal).is_ok() {
            sent.insert(process.pid);
        }
    }
}

/// `pid` を指すプロセス ID。0（呼び出し元のグループを指す）、1（init）、自分自身は指さない。
fn process(pid: u32) -> Option<Pid> {
    (pid > 1 && pid != std::process::id())
        .then(|| Pid::from_raw(i32::try_from(pid).ok()?))
        .flatten()
}

/// nyaw が終了する前に、コンポジタに依存するアプリを終了させ、続けて xwayland-satellite を止める。アプリは、まず全
/// ウィンドウを閉じるよう頼んで `close_wait` まで待ち、残ったプロセスには SIGTERM を送って `term_wait` まで待つ。
/// 強制終了はしない。呼び出し元のスレッドを止める。
pub fn shutdown(close_wait: Duration, term_wait: Duration) {
    if running().is_none() {
        return;
    }
    close_apps(close_wait, term_wait);
    // X11 のアプリは satellite を表示先にしているので、アプリの後に止める。
    stop_satellite();
}

fn close_apps(close_wait: Duration, term_wait: Duration) {
    let gone = || windows().is_empty() && dependents().is_empty();
    if gone() {
        return;
    }
    let open = windows();
    logger::info!("closing the apps before quitting", windows = open.len());
    for window in open {
        close(window.id);
    }
    if wait_until(close_wait, gone) {
        return;
    }
    let rest = dependents();
    logger::warn!("terminating the apps that did not exit", pids = ?rest);
    terminate(&rest, false);
    if !wait_until(term_wait, gone) {
        logger::warn!("some apps are still running", pids = ?dependents());
    }
}

/// xwayland-satellite の終了を待つ時間。
const SATELLITE_WAIT: Duration = Duration::from_secs(2);

/// xwayland-satellite を、Xwayland を含むプロセスグループごと終了させる。コンポジタの接続が先に切れると、satellite は
/// パニックする。Xwayland は SIGTERM を受けると、X のソケットとロックファイルを消して終わる。
fn stop_satellite() {
    if !xwayland::XWAYLAND_RUNNING.load(Ordering::Acquire) {
        return;
    }
    let Some(group) = process(SATELLITE.load(Ordering::Relaxed)) else {
        return;
    };
    xwayland::STOPPING.store(true, Ordering::Release);
    // すでに終了していれば失敗するだけである。
    let _ = kill_process_group(group, Signal::TERM);
    if !wait_until(SATELLITE_WAIT, || {
        !xwayland::XWAYLAND_RUNNING.load(Ordering::Acquire)
    }) {
        logger::warn!("xwayland-satellite is still running");
    }
}

/// `done` が真になるまで、`timeout` を上限に待つ。真になったら `true`。
fn wait_until(timeout: Duration, done: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if done() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(50));
    }
}

impl Handle {
    /// `pid` の表示先が、このコンポジタ（かその X ディスプレイ）である。
    fn displays_to(&self, pid: u32) -> bool {
        let Ok(environ) = std::fs::read(format!("/proc/{pid}/environ")) else {
            return false;
        };
        environ.split(|&b| b == 0).any(|variable| {
            variable.strip_prefix(b"WAYLAND_DISPLAY=") == Some(self.socket.as_bytes())
                || self
                    .x11
                    .as_deref()
                    .is_some_and(|x11| variable.strip_prefix(b"DISPLAY=") == Some(x11.as_bytes()))
        })
    }
}
