//! コンポジターに依存して動くアプリのプロセス。起動したものを記録し、このプロセスが終了する前に終了させる。
//!
//! 対象は、ウィンドウを出しているクライアントと、[`spawn`] で起動したプロセスグループのうち表示先がこのコンポジターの
//! ままのプロセスである。ウィンドウの無いアプリ（起動の途中、常駐）は後者で拾う。自分で新しいセッションを作る常駐
//! プロセス（tmux のサーバーなど）はグループから外れるため、終了させない。

use std::{
    collections::{BTreeMap, BTreeSet},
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
/// `xwayland-satellite` のプロセス ID。X11 アプリのウィンドウはこのプロセスのクライアントになるため、アプリとしては
/// 終了させない（終了させると、すべての X11 アプリが表示先を失う）。[`shutdown`] が最後に止める。
pub(super) static SATELLITE: AtomicU32 = AtomicU32::new(0);
/// 終了したコンポジターの表示先（Wayland のソケット名と X ディスプレイ）。再生成後も、旧表示先に依存するプロセスを見つけられるよう残す。
static RETIRED: Mutex<Vec<DisplayTarget>> = Mutex::new(Vec::new());
/// 退役したコンポジターでウィンドウを出していたクライアントの `pidfd`。
static RETIRED_CLIENTS: Mutex<BTreeMap<u32, Process>> = Mutex::new(BTreeMap::new());
/// 置き換えられた satellite のプロセス ID（グループ）。終了時にまとめて止める。
static RETIRED_SATELLITES: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// 終了したコンポジターの表示先と、ウィンドウを出していたクライアントを記録する。
pub(super) fn retire(handle: &Handle) {
    let windows = handle.shared.windows.lock().unwrap();
    let mut clients = RETIRED_CLIENTS.lock().unwrap();
    clients.retain(|_, p| p.alive());
    clients.extend(
        windows
            .iter()
            .filter_map(|w| w.process.as_ref())
            .filter(|p| p.alive())
            .map(|p| (p.pid, p.clone())),
    );
    RETIRED
        .lock()
        .unwrap()
        .push((handle.socket.clone(), handle.x11.clone()));
}

fn retired_clients() -> Vec<Process> {
    let mut clients = RETIRED_CLIENTS.lock().unwrap();
    clients.retain(|_, p| p.alive());
    clients.values().cloned().collect()
}

/// 置き換えられた satellite を記録する（終了時に止める対象として残す）。
pub(super) fn retire_satellite(pid: u32) {
    if pid > 1 {
        RETIRED_SATELLITES.lock().unwrap().push(pid);
    }
}

/// 終了した satellite を退避済みの一覧から外す（番号の再利用先を終了対象にしないため）。
pub(super) fn forget_satellite(pid: u32) {
    RETIRED_SATELLITES.lock().unwrap().retain(|&p| p != pid);
}

/// プロセスグループに satellite（本体または Xwayland）が残っているか。番号だけでは所有者を特定できないため、名前で確認する。
fn satellite_group_alive(group: u32) -> bool {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return false;
    };
    entries.flatten().any(|entry| {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
        else {
            return false;
        };
        let Some(pid_typed) = process(pid) else {
            return false;
        };
        let Ok(pgid) = getpgid(Some(pid_typed)) else {
            return false;
        };
        if pgid.as_raw_nonzero().get() as u32 != group {
            return false;
        }
        // `comm` は15文字で切られる。
        matches!(
            std::fs::read_to_string(format!("/proc/{pid}/comm"))
                .map(|c| c.trim().to_owned())
                .as_deref(),
            Ok("xwayland-satell" | "xwayland-satellite" | "Xwayland")
        )
    })
}

/// 環境変数がこのコンポジターを表示先にしているか。
fn targets(environ: &[u8], socket: &str, x11: Option<&str>) -> bool {
    environ.split(|&b| b == 0).any(|variable| {
        variable.strip_prefix(b"WAYLAND_DISPLAY=") == Some(socket.as_bytes())
            || x11.is_some_and(|x11| variable.strip_prefix(b"DISPLAY=") == Some(x11.as_bytes()))
    })
}

/// カーネルのスレッドはグループ ID が0なので、正の ID だけを扱う `rustix` の変換を通さない。
fn raw_group(pid: Pid) -> rustix::io::Result<u32> {
    // SAFETY: 正の PID を渡す。ポインターや呼び出し側のメモリーは使わない。
    let group = unsafe { libc::getpgid(pid.as_raw_nonzero().get()) };
    if group < 0 {
        Err(
            rustix::io::Errno::from_io_error(&std::io::Error::last_os_error())
                .unwrap_or(rustix::io::Errno::IO),
        )
    } else {
        Ok(group as u32)
    }
}

type DisplayTarget = (String, Option<String>);

struct LaunchScan<'a> {
    tracked: BTreeSet<u32>,
    current: Option<(&'a str, Option<&'a str>)>,
    retired: &'a [DisplayTarget],
    matched_retired: Vec<bool>,
    keep_groups: BTreeSet<u32>,
    unreadable: bool,
}

impl<'a> LaunchScan<'a> {
    fn new(
        groups: &[(u32, String)],
        current: Option<(&'a str, Option<&'a str>)>,
        retired: &'a [DisplayTarget],
    ) -> Self {
        Self {
            tracked: groups.iter().map(|&(group, _)| group).collect(),
            current,
            retired,
            matched_retired: vec![false; retired.len()],
            keep_groups: BTreeSet::new(),
            unreadable: false,
        }
    }

    /// 未登録のグループは終了対象にも、記録を残す根拠にもしない。
    fn inspect(&mut self, group: u32, read_environment: impl FnOnce() -> Option<Vec<u8>>) -> bool {
        if !self.tracked.contains(&group) {
            return false;
        }
        let Some(environ) = read_environment() else {
            self.keep_groups.insert(group);
            // このグループがどの旧表示先を頼っているかは判別できない。
            self.unreadable = true;
            return false;
        };
        let mut hit = self
            .current
            .is_some_and(|(socket, x11)| targets(&environ, socket, x11));
        for ((socket, x11), matched) in self.retired.iter().zip(&mut self.matched_retired) {
            if targets(&environ, socket, x11.as_deref()) {
                *matched = true;
                hit = true;
            }
        }
        if hit {
            self.keep_groups.insert(group);
        }
        hit
    }

    fn reclaim(
        self,
        same_handle: bool,
        groups: &[(u32, String)],
        targets: &mut Vec<DisplayTarget>,
        launched: &mut Vec<(u32, String)>,
    ) {
        // 走査と異なる表示先を使うグループは、次回の走査で調べる。
        if !same_handle || targets.as_slice() != self.retired {
            return;
        }
        // 走査中に新しく起動したグループが旧表示先を使う可能性がある。
        if !self.unreadable && launched.as_slice() == groups {
            let mut matches = self.matched_retired.into_iter();
            targets.retain(|_| matches.next().unwrap_or(true));
        }
        launched.retain(|&(group, _)| {
            !self.tracked.contains(&group)
                || self.keep_groups.contains(&group)
                || std::path::Path::new(&format!("/proc/{group}")).exists()
        });
    }
}

/// アプリを自分のプロセスグループで起動し、終了させる対象として記録する。`label` は [`launched`] で返す名前。
/// 別のグループにするので、起動元の端末の Ctrl+C はアプリに届かず、このプロセスが順に終了させられる。
pub fn spawn(command: &mut Command, label: &str) -> std::io::Result<()> {
    let mut child = command.process_group(0).spawn()?;
    let pid = child.id();
    LAUNCHED.lock().unwrap().push((pid, label.to_owned()));
    // 終了したアプリがゾンビとして残らないよう終了を待つ。記録は [`launched`] が、表示先の子が居なくなった時点で取り除く
    // （親だけが終了しても、同じグループの子は表示先を頼りに残りうるため）。
    let _ = thread::Builder::new()
        .name("app-reaper".into())
        .spawn(move || {
            let _ = child.wait();
        });
    Ok(())
}

/// [`spawn`] で起動したアプリのうち、まだ動いているプロセス（起動した名前ごと）。
pub fn launched() -> Vec<(String, Vec<Process>)> {
    let (handle, retired) = {
        let slot = running_slot();
        let retired = RETIRED.lock().unwrap().clone();
        (slot.clone(), retired)
    };
    if handle.is_none() && retired.is_empty() {
        return Vec::new();
    }
    let groups = LAUNCHED.lock().unwrap().clone();
    let current = handle
        .as_ref()
        .map(|h| (h.socket.as_str(), h.x11.as_deref()));
    let mut scan = LaunchScan::new(&groups, current, &retired);
    let mut scan_ok = true;
    let mut members = Vec::new();
    if !groups.is_empty() {
        match std::fs::read_dir("/proc") {
            Ok(entries) => {
                for entry in entries {
                    let Ok(entry) = entry else {
                        scan_ok = false;
                        continue;
                    };
                    let Some((pid, id)) = entry
                        .file_name()
                        .to_str()
                        .and_then(|n| n.parse::<u32>().ok())
                        .and_then(|pid| Some((pid, process(pid)?)))
                    else {
                        continue;
                    };
                    let group = match raw_group(id) {
                        Ok(group) => group,
                        Err(rustix::io::Errno::SRCH) => continue,
                        Err(_) => {
                            scan_ok = false;
                            continue;
                        }
                    };
                    let mut member = None;
                    let hit = scan.inspect(group, || {
                        // 環境を読む前に pidfd を得て、終了対象を PID の再利用と切り離す。
                        member = Process::open(pid);
                        match std::fs::read(format!("/proc/{pid}/environ")) {
                            Ok(environ) => Some(environ),
                            // 走査中に終了したプロセスは記録を残す根拠にしない。
                            Err(_) if raw_group(id) == Err(rustix::io::Errno::SRCH) => {
                                Some(Vec::new())
                            }
                            Err(_) => None,
                        }
                    });
                    if let Some(member) =
                        member.filter(|p| hit && raw_group(id) == Ok(group) && p.alive())
                    {
                        members.push((group, member));
                    }
                }
            }
            Err(_) => scan_ok = false,
        }
    }
    if scan_ok {
        // 表示先の照合から回収の完了まで起動・退役・別の走査による変更を防ぐ。
        let slot = running_slot();
        let mut targets = RETIRED.lock().unwrap();
        let same_handle = match (handle.as_ref(), slot.as_ref()) {
            (None, None) => true,
            (Some(before), Some(now)) => Arc::ptr_eq(before, now),
            _ => false,
        };
        scan.reclaim(
            same_handle,
            &groups,
            &mut targets,
            &mut LAUNCHED.lock().unwrap(),
        );
    }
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

/// このコンポジターに依存して動いているプロセス。
fn dependents() -> Vec<Process> {
    windows()
        .into_iter()
        .filter_map(|w| w.process)
        .chain(launched().into_iter().flat_map(|(_, members)| members))
        .chain(retired_clients())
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

/// このプロセスが終了する前に、コンポジターに依存するアプリを終了させ、続けて `xwayland-satellite` を止める。アプリは、まず全
/// ウィンドウを閉じるよう要求して `close_wait` まで待ち、残ったプロセスには SIGTERM を送って `term_wait` まで待つ。
/// 強制終了はしない。呼び出し元のスレッドをブロックする。
pub fn shutdown(close_wait: Duration, term_wait: Duration) {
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

/// `xwayland-satellite` を、Xwayland を含むプロセスグループごと終了させる。コンポジターの接続が先に切れると、satellite は
/// パニックする。Xwayland は SIGTERM を受けると、X のソケットとロックファイルを消して終わる。
fn stop_satellite() {
    let current = SATELLITE.load(Ordering::Relaxed);
    let retired = std::mem::take(&mut *RETIRED_SATELLITES.lock().unwrap());
    // 現在の satellite は、稼働中（終了が確認されていない）ときだけ対象にする。
    // 置き換え済みは、同じグループに satellite が残っているときだけ対象にする（番号の再利用先を止めない）。
    let mut groups: Vec<u32> = retired
        .into_iter()
        .filter(|&pid| satellite_group_alive(pid))
        .collect();
    if current > 1 && xwayland::XWAYLAND_RUNNING.load(Ordering::Acquire) {
        groups.push(current);
    }
    if groups.is_empty() {
        return;
    }
    xwayland::STOPPING.store(true, Ordering::Release);
    // すでに終了していれば失敗するだけである。
    for group in groups.iter().filter_map(|&pid| process(pid)) {
        let _ = kill_process_group(group, Signal::TERM);
    }
    let all_gone = |groups: &[u32]| {
        groups
            .iter()
            .all(|pid| !std::path::Path::new(&format!("/proc/{pid}")).exists())
    };
    if !wait_until(SATELLITE_WAIT, || all_gone(&groups)) {
        logger::warn!("xwayland-satellite is still running");
    }
}

/// `done` が `true` になるまで、`timeout` を上限に待つ。`true` になったら `true`。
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unrelated_group_cannot_block_reclaiming_launch_records() {
        let groups = [(10, "exited".into()), (20, "running".into())];
        let retired = [("wayland-old".into(), Some(":10".into()))];
        let mut scan = LaunchScan::new(&groups, Some(("wayland-current", None)), &retired);

        assert!(!scan.inspect(30, || panic!("untracked environment must not be read")));
        assert!(scan.inspect(20, || Some(b"DISPLAY=:10\0".to_vec())));
        assert_eq!(scan.keep_groups, BTreeSet::from([20]));
        assert_eq!(scan.matched_retired, [true]);
        assert!(!scan.unreadable);
    }

    #[test]
    fn reclaim_waits_for_a_scan_with_unchanged_displays() {
        // 有効なプロセス ID の範囲外なので、終了済みグループの親を再現できる。
        let groups = [(u32::MAX, "exited".into())];
        let retired = [("wayland-old".into(), None)];
        let mut launched = groups.to_vec();
        let mut targets = retired.to_vec();

        LaunchScan::new(&groups, None, &retired).reclaim(
            false,
            &groups,
            &mut targets,
            &mut launched,
        );
        assert_eq!(launched, groups);
        assert_eq!(targets, retired);

        targets.push(("wayland-newly-retired".into(), None));
        LaunchScan::new(&groups, None, &retired).reclaim(
            true,
            &groups,
            &mut targets,
            &mut launched,
        );
        assert_eq!(launched, groups);
        assert_eq!(targets.len(), 2);

        let snapshot = targets.clone();
        LaunchScan::new(&groups, None, &snapshot).reclaim(
            true,
            &groups,
            &mut targets,
            &mut launched,
        );
        assert!(launched.is_empty());
        assert!(targets.is_empty());
    }

    #[test]
    fn only_the_unreadable_group_and_its_possible_displays_are_protected() {
        let groups = [(10, "exited".into()), (20, "unknown".into())];
        let retired = [("wayland-old".into(), None)];
        let mut scan = LaunchScan::new(&groups, None, &retired);

        assert!(!scan.inspect(20, || None));
        assert_eq!(scan.keep_groups, BTreeSet::from([20]));
        assert_eq!(scan.matched_retired, [false]);
        assert!(scan.unreadable);
    }
}
