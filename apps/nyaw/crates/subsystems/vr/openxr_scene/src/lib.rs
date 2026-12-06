//! OpenXR の実行中のゲーム（主アプリ）の候補。OpenXR には主アプリのプロセスを知る API が無いので、推定する。
//!
//! このクレートは、どのランタイムにも共通の部分を持つ。使用中のランタイムのライブラリ（`libopenxr_wivrn.so`、
//! `libopenxr_monado.so` など）を読み込んでいる、自分以外のプロセスを探す。主アプリのほか、ほかのオーバーレイも含まれる。
//!
//! ランタイムが主アプリの有無や名前を知らせる手段を持つなら、[`PrimaryProbe`] を実装したクレートを [`Opener`] として
//! [`Clients::watch`] へ渡すと、候補を絞り込める（例: Monado 系は `monado` クレート）。ランタイム別の処理は、このクレートに
//! 入れない。最終的にウィンドウを持つものへ絞るのは呼び出し側が行う。

#[cfg(target_os = "linux")]
mod watch;

use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// ランタイムが知らせる、主アプリの状態。
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Primary {
    /// ランタイムに問い合わせる手段が無いか、問い合わせに失敗した。
    #[default]
    Unknown,
    /// 主アプリが無い。
    Absent,
    /// 主アプリがあり、そのアプリ名（`XrApplicationInfo` の `applicationName`）。
    Named(String),
}

/// ランタイム固有の手段で、主アプリの状態を調べる。背景のスレッドで繰り返し呼ばれる。
pub trait PrimaryProbe: Send {
    fn primary(&mut self) -> Primary;
    /// 主アプリへの入力の遮断を設定・解除する。主アプリが入れ替わったら新しい主アプリへ設定し直す。
    /// 解除は、自分が設定した遮断だけを戻す。未対応のランタイムは既定の何もしない実装でよい。
    fn set_primary_input_blocked(&mut self, _blocked: bool) {}
    /// 主アプリへの入力が現在遮断されているか（起動時の残存の確認用）。分からなければ `false`。
    fn primary_input_blocked(&mut self) -> bool {
        false
    }
    /// 起動時に残っていた主アプリへの入力遮断を解除する。ほかのソフトが設定したものと区別できない遮断は戻さない。
    fn clear_leftover_input_block(&mut self) {}
}

/// 使用中のランタイムのライブラリのパスから、そのランタイム用の [`PrimaryProbe`] を作る。対応しないランタイムなら `None`。
pub type Opener = fn(runtime_library: &Path) -> Option<Box<dyn PrimaryProbe>>;

/// ランタイムのライブラリを読み込んでいるプロセスと、その名前（`/proc/<pid>/comm`）。
pub(crate) type Processes = Vec<(u32, String)>;

#[derive(Default)]
pub(crate) struct Shared {
    pub(crate) processes: Processes,
    pub(crate) primary: Primary,
}

/// 入力遮断の上限時間。要求が無くてもこの時間で解除し、遮断したままにならないようにする。
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) const BLOCK_LIMIT: Duration = Duration::from_secs(300);

/// 主アプリへの入力遮断の要求と適用の状態。背景のスレッドだけが [`BlockState::tick`] で進める。
#[derive(Default)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) struct BlockState {
    desired: bool,
    applied: bool,
    deadline: Option<Instant>,
    stopping: bool,
}

impl BlockState {
    /// 遮断の付け外しが必要なら `Some(遮断する)` / `Some(解除する)` を返す。
    pub(crate) fn tick(&mut self, now: Instant, primary_changed: bool) -> Option<bool> {
        if self.applied && self.deadline.is_some_and(|d| now >= d) {
            self.applied = false;
            self.desired = false;
            self.deadline = None;
            logger::warn!("releasing the primary app input block at the time limit");
            return Some(false);
        }
        match (self.desired, self.applied) {
            (true, false) => {
                self.applied = true;
                self.deadline = Some(now + BLOCK_LIMIT);
                Some(true)
            }
            // 主アプリが入れ替わったら、新しい主アプリへ設定し直す（上限も延ばす）。
            (true, true) if primary_changed => {
                self.deadline = Some(now + BLOCK_LIMIT);
                Some(true)
            }
            (false, true) => {
                self.applied = false;
                self.deadline = None;
                Some(false)
            }
            _ => None,
        }
    }
}

/// [`Clients::set_blocked`] の要求を背景のスレッドへ伝える共有状態。
pub(crate) struct BlockControl {
    state: Mutex<BlockState>,
    wake: Condvar,
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
impl BlockControl {
    fn new() -> Self {
        Self {
            state: Mutex::new(BlockState::default()),
            wake: Condvar::new(),
        }
    }

    /// 要求を記録して背景のスレッドを起こす（ランタイムへの呼び出しは背景のスレッドが行う）。
    fn set_desired(&self, blocked: bool) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        if state.stopping || state.desired == blocked {
            return;
        }
        state.desired = blocked;
        drop(state);
        self.wake.notify_all();
    }

    fn tick(&self, now: Instant, primary_changed: bool) -> Option<bool> {
        self.state
            .lock()
            .ok()
            .and_then(|mut s| s.tick(now, primary_changed))
    }

    fn stopping(&self) -> bool {
        self.state.lock().is_ok_and(|s| s.stopping)
    }

    fn request_stop(&self) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        state.stopping = true;
        state.desired = false;
        drop(state);
        self.wake.notify_all();
    }

    fn wait(&self, timeout: Duration) {
        let Ok(state) = self.state.lock() else {
            return;
        };
        let _ = self.wake.wait_timeout(state, timeout);
    }
}

impl Default for BlockControl {
    fn default() -> Self {
        Self::new()
    }
}

/// 実行中のゲームの候補。背景のスレッドが更新する。Linux 以外では、候補は常に空になる。
pub struct Clients {
    shared: Arc<Mutex<Shared>>,
    block: Arc<BlockControl>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Clients {
    /// 自分が読み込んだランタイムのライブラリを調べ、候補を探し続ける。ライブラリが見つからなければ、候補は常に空になる。
    /// `openers` は先頭から試し、最初に作れた [`PrimaryProbe`] を使う。
    pub fn watch(openers: &[Opener]) -> Self {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let block = Arc::new(BlockControl::default());
        #[cfg(target_os = "linux")]
        let thread = watch::spawn(&shared, &block, openers.to_vec());
        #[cfg(not(target_os = "linux"))]
        let thread = {
            let _ = openers;
            None
        };
        Self {
            shared,
            block,
            thread,
        }
    }

    /// 候補のプロセス ID。主アプリが無ければ空。主アプリの名前が分かり、ちょうど 1 つのプロセスに一致すれば、そのプロセスだけ。
    pub fn pids(&self) -> Vec<u32> {
        let Ok(shared) = self.shared.lock() else {
            return Vec::new();
        };
        narrow(&shared.processes, &shared.primary)
    }

    /// 主アプリへの入力の遮断を設定・解除する。実際にランタイムへ行うのは背景のスレッドなので、ここでは要求を記録するだけ。
    pub fn set_blocked(&self, blocked: bool) {
        self.block.set_desired(blocked);
    }
}

impl Drop for Clients {
    fn drop(&mut self) {
        // 背景のスレッドに解除させてから待ち合わせる（遮断が残ったまま終わらせないため）。
        self.block.request_stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// 主アプリの状態で候補を絞る。
pub(crate) fn narrow(processes: &[(u32, String)], primary: &Primary) -> Vec<u32> {
    let all = || processes.iter().map(|(pid, _)| *pid).collect();
    match primary {
        Primary::Unknown => all(),
        Primary::Absent => Vec::new(),
        Primary::Named(name) => {
            let mut matching = processes.iter().filter(|(_, comm)| same_app(name, comm));
            match (matching.next(), matching.next()) {
                (Some((pid, _)), None) => vec![*pid],
                _ => all(),
            }
        }
    }
}

/// このプロセスが読み込んだランタイムのライブラリ（`libopenxr_*.so`）のパス。Linux 以外では `None`。
/// ランタイム専用のクレートが、そばの管理用ライブラリ（libmonado など）を探すために使う。
pub fn loaded_runtime_library() -> Option<std::path::PathBuf> {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/proc/self/maps")
            .ok()
            .and_then(|maps| watch::runtime_library(&maps))
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// アプリ名とプロセス名（`comm`。15 文字で切られる）が同じアプリを指すか。大文字小文字と、末尾の `.exe` は区別しない。
pub fn same_app(name: &str, comm: &str) -> bool {
    let name = normalize(name);
    let comm = normalize(comm);
    !comm.is_empty() && (name == comm || (comm.len() >= 15 && name.starts_with(&comm)))
}

fn normalize(name: &str) -> String {
    let lower = name.trim().to_lowercase();
    lower.strip_suffix(".exe").unwrap_or(&lower).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn procs() -> Processes {
        vec![(10, "VRChat.exe".into()), (20, "wayvr".into())]
    }

    #[test]
    fn the_primary_app_narrows_the_candidates() {
        assert_eq!(narrow(&procs(), &Primary::Unknown), vec![10, 20]);
        assert_eq!(narrow(&procs(), &Primary::Absent), Vec::<u32>::new());
        assert_eq!(narrow(&procs(), &Primary::Named("VRChat".into())), vec![10]);
        // 一致するものが無い、または複数あるときは絞らない（ウィンドウで絞る）。
        assert_eq!(
            narrow(&procs(), &Primary::Named("Other".into())),
            vec![10, 20]
        );
    }

    #[test]
    fn watching_without_a_runtime_finds_no_candidates() {
        // ランタイムが読み込まれていないため、候補は空のまま終わる（背景スレッドの入口も通る）。
        let clients = Clients::watch(&[]);
        assert!(clients.pids().is_empty());
    }

    #[test]
    fn no_runtime_library_is_loaded_in_the_test_binary() {
        // テストバイナリは libopenxr_* を読み込んでいない（Linux では自分の maps に無い、ほかでは常に None）。
        assert_eq!(loaded_runtime_library(), None);
    }

    #[test]
    fn the_process_name_is_cut_at_fifteen_characters() {
        assert!(same_app("Resonite Platform", "resonite platfo"));
        assert!(!same_app("Resonite", "resonite platfo"));
        assert!(!same_app("", ""));
    }

    #[test]
    fn block_state_applies_releases_and_reapplies_on_primary_change() {
        let mut state = BlockState::default();
        let now = Instant::now();
        // 要求が無ければ何もしない。
        assert_eq!(state.tick(now, false), None);
        state.desired = true;
        assert_eq!(state.tick(now, false), Some(true));
        assert_eq!(state.tick(now, false), None);
        // 主アプリが入れ替わったら設定し直す。
        assert_eq!(state.tick(now, true), Some(true));
        state.desired = false;
        assert_eq!(state.tick(now, true), Some(false));
        assert_eq!(state.tick(now, true), None);
    }

    #[test]
    fn block_state_releases_at_the_time_limit() {
        let mut state = BlockState::default();
        let now = Instant::now();
        state.desired = true;
        assert_eq!(state.tick(now, false), Some(true));
        // 上限の直前は遮断したままにし、過ぎたら解除して要求も落とす。
        assert_eq!(state.tick(now + BLOCK_LIMIT / 2, false), None);
        assert_eq!(state.tick(now + BLOCK_LIMIT, false), Some(false));
        assert!(!state.desired);
        assert_eq!(state.tick(now + BLOCK_LIMIT, false), None);
    }

    #[test]
    fn block_control_wait_wakes_on_a_new_request() {
        let control = Arc::new(BlockControl::default());
        let setter = Arc::clone(&control);
        let thread = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            setter.set_desired(true);
        });
        let start = Instant::now();
        control.wait(Duration::from_secs(5));
        // 制限時間まで待たず、新しい要求で起きる。
        assert!(start.elapsed() < Duration::from_secs(2));
        assert_eq!(control.tick(Instant::now(), false), Some(true));
        thread.join().unwrap();
    }

    #[test]
    fn clients_accepts_block_requests_without_a_runtime() {
        let clients = Clients::watch(&[]);
        clients.set_blocked(true);
        clients.set_blocked(false);
        assert!(clients.pids().is_empty());
    }

    #[test]
    fn block_control_records_the_request() {
        let control = BlockControl::default();
        control.set_desired(true);
        assert_eq!(control.tick(Instant::now(), false), Some(true));
        control.set_desired(true);
        assert_eq!(control.tick(Instant::now(), false), None);
        control.request_stop();
        assert!(control.stopping());
        assert_eq!(control.tick(Instant::now(), false), Some(false));
    }
}
