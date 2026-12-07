//! コンポジタに依存して動くアプリのプロセス。起動したものを記録し、nyaw が終了する前に終了させる。
//!
//! 対象は、ウィンドウを出しているクライアントと、[`spawn`] で起動したプロセスグループのうち表示先がこのコンポジタの
//! ままのプロセスである。ウィンドウの無いアプリ（起動の途中、常駐）は後者で拾う。自分で新しいセッションを作る常駐
//! プロセス（tmux のサーバーなど）はグループから外れるので、終了させない。

use std::{
    collections::BTreeSet,
    os::unix::process::CommandExt,
    process::Command,
    sync::{Mutex, atomic::AtomicU32},
    thread,
    time::{Duration, Instant},
};

use rustix::process::{Pid, Signal, getpgid, kill_process, kill_process_group};

use super::*;

/// 起動したアプリのプロセスグループ（先頭のプロセスの ID）と、起動に使った名前。
static LAUNCHED: Mutex<Vec<(u32, String)>> = Mutex::new(Vec::new());
/// xwayland-satellite のプロセス ID。X11 のアプリのウィンドウはこのプロセスのクライアントになるので、アプリとしては
/// 終了させない（終了させると、すべての X11 のアプリが表示先を失う）。[`shutdown`] が最後に止める。
pub(super) static SATELLITE: AtomicU32 = AtomicU32::new(0);
/// 終了したコンポジタの表示先（Wayland のソケット名と X ディスプレイ）。作り直し後も、旧表示先を頼るプロセスを見つけられるよう残す。
static RETIRED: Mutex<Vec<(String, Option<String>)>> = Mutex::new(Vec::new());
/// 置き換えられた satellite のプロセス ID（グループ）。終了時にまとめて止める。
static RETIRED_SATELLITES: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// 終了したコンポジタの表示先を記録する（回収は [`launched`] が、頼るプロセスが居なくなったときに行う）。
pub(super) fn retire(socket: &str, x11: Option<&str>) {
    RETIRED
        .lock()
        .unwrap()
        .push((socket.to_owned(), x11.map(str::to_owned)));
}

/// 置き換えられた satellite を記録する（終了時に止める対象として残す）。
pub(super) fn retire_satellite(pid: u32) {
    if pid > 1 {
        RETIRED_SATELLITES.lock().unwrap().push(pid);
    }
}

/// `pid` が表示先 `(socket, x11)` のコンポジタを頼っているか。
fn targets(pid: u32, socket: &str, x11: Option<&str>) -> bool {
    let Ok(environ) = std::fs::read(format!("/proc/{pid}/environ")) else {
        return false;
    };
    environ.split(|&b| b == 0).any(|variable| {
        variable.strip_prefix(b"WAYLAND_DISPLAY=") == Some(socket.as_bytes())
            || x11.is_some_and(|x11| variable.strip_prefix(b"DISPLAY=") == Some(x11.as_bytes()))
    })
}

/// アプリを自分のプロセスグループで起動し、終了させる対象として記録する。`label` は [`launched`] で返す名前。
/// 別のグループにするので、nyaw の端末の Ctrl+C はアプリに届かず、nyaw が順に終了させられる。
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
pub fn launched() -> Vec<(String, Vec<u32>)> {
    let handle = running();
    let retired = RETIRED.lock().unwrap().clone();
    if handle.is_none() && retired.is_empty() {
        return Vec::new();
    }
    let groups = LAUNCHED.lock().unwrap().clone();
    let mut matched_retired = vec![false; retired.len()];
    let members: Vec<(u32, u32)> = std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok())
        // 終了したアプリのグループ ID は、後で別のプロセスに再利用されることがある。表示先を確かめて、無関係な
        // プロセスを終了させない。カーネルのスレッドはグループ ID が 0 で `getpgid` がパニックするので、環境変数の
        // 無いこれらを先に除く。
        .filter(|&pid| {
            let mut hit = handle.as_ref().is_some_and(|h| h.displays_to(pid));
            for (i, (socket, x11)) in retired.iter().enumerate() {
                if targets(pid, socket, x11.as_deref()) {
                    matched_retired[i] = true;
                    hit = true;
                }
            }
            hit
        })
        .filter_map(|pid| {
            let group = getpgid(Some(process(pid)?)).ok()?;
            Some((group.as_raw_nonzero().get() as u32, pid))
        })
        .filter(|(group, _)| groups.iter().any(|(g, _)| g == group))
        .collect();
    // 頼るプロセスが居なくなった旧表示先は回収する（件数では数えない）。
    let unmatched: Vec<_> = retired
        .iter()
        .zip(&matched_retired)
        .filter(|(_, matched)| !**matched)
        .map(|(entry, _)| entry.clone())
        .collect();
    if !unmatched.is_empty() {
        RETIRED.lock().unwrap().retain(|e| !unmatched.contains(e));
    }
    // 表示先の子も親プロセスも居なくなった記録は取り除く（起動のたびに積み上げない）。
    // 今回の走査に含まれなかった記録（走査の途中で追加されたもの）は残す。
    LAUNCHED.lock().unwrap().retain(|&(group, _)| {
        !groups.iter().any(|(g, _)| *g == group)
            || members.iter().any(|(g, _)| *g == group)
            || std::path::Path::new(&format!("/proc/{group}")).exists()
    });
    groups
        .into_iter()
        .filter_map(|(group, label)| {
            let pids: Vec<u32> = members
                .iter()
                .filter(|(g, _)| *g == group)
                .map(|(_, pid)| *pid)
                .collect();
            (!pids.is_empty()).then_some((label, pids))
        })
        .collect()
}

/// このコンポジタに依存して動いているプロセス。
pub fn dependents() -> Vec<u32> {
    let mut pids: BTreeSet<u32> = windows().into_iter().filter_map(|w| w.pid).collect();
    pids.extend(launched().into_iter().flat_map(|(_, pids)| pids));
    pids.into_iter().collect()
}

/// `pids` に終了を求める（SIGTERM）。`force` なら強制的に終了させる（SIGKILL）。
pub fn terminate(pids: &[u32], force: bool) {
    let signal = if force { Signal::KILL } else { Signal::TERM };
    for pid in pids.iter().copied().filter_map(process) {
        // すでに終了していれば失敗するだけである。
        let _ = kill_process(pid, signal);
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
    if running().is_none() && RETIRED.lock().unwrap().is_empty() {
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
    let current = SATELLITE.load(Ordering::Relaxed);
    let retired = std::mem::take(&mut *RETIRED_SATELLITES.lock().unwrap());
    if current == 0 && retired.is_empty() {
        return;
    }
    xwayland::STOPPING.store(true, Ordering::Release);
    let mut groups: Vec<u32> = retired;
    if current > 1 {
        groups.push(current);
    }
    // すでに終了していれば失敗するだけである。
    for group in groups.iter().filter_map(|&pid| process(pid)) {
        let _ = kill_process_group(group, Signal::TERM);
    }
    let all_gone = |groups: &[u32]| {
        !xwayland::XWAYLAND_RUNNING.load(Ordering::Acquire)
            && groups
                .iter()
                .all(|pid| !std::path::Path::new(&format!("/proc/{pid}")).exists())
    };
    if !wait_until(SATELLITE_WAIT, || all_gone(&groups)) {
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
        targets(pid, &self.socket, self.x11.as_deref())
    }
}
