//! OpenXR の実行中のゲーム（主アプリ）の候補。OpenXR には主アプリのプロセスを知る API が無いので、推定する。
//!
//! このクレートは、どのランタイムにも共通の部分を持つ。使用中のランタイムのライブラリー（`libopenxr_wivrn.so`、
//! `libopenxr_monado.so` など）を読み込んでいる、自分以外のプロセスを探す。主アプリのほか、ほかのオーバーレイも含まれる。
//!
//! ランタイムが主アプリの有無や名前を通知する手段を持つなら、[`PrimaryProbe`] を実装したクレートを [`Opener`] として
//! [`Clients::watch`] へ渡すと、候補を絞り込める（例: Monado 系は `monado` クレート）。ランタイム別の処理は、このクレートに
//! 入れない。最終的にウィンドウを持つものへ絞るのは呼び出し側が行う。

#[cfg(target_os = "linux")]
mod watch;

use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};

/// ランタイムが通知する、主アプリの状態。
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

/// 入力の遮断の設定・解除の結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockOutcome {
    /// 設定できた（解除は、設定した遮断だけを戻せた）。
    Done,
    /// 一時的な失敗。再試行するまで対象を保持する。
    Retry,
    /// その手段が無い。再試行はしない。
    Unsupported,
}

/// ランタイム固有の手段で、主アプリの状態を調べる。背景のスレッドで繰り返し呼ばれる。
pub trait PrimaryProbe: Send {
    fn primary(&mut self) -> Primary;
    /// 主アプリへの入力の遮断を設定・解除する。主アプリが入れ替わったら新しい主アプリへ設定し直す。
    /// 解除は、自分が追加した遮断だけを戻す。未対応のランタイムは既定の [`BlockOutcome::Unsupported`] でよい。
    fn set_primary_input_blocked(&mut self, _blocked: bool) -> BlockOutcome {
        BlockOutcome::Unsupported
    }
    /// 主アプリへの入力が現在遮断されているか（起動時の残存の確認用）。分からなければ `false`。
    fn primary_input_blocked(&mut self) -> bool {
        false
    }
    /// 起動時に残っていた主アプリへの入力遮断を解除する。
    /// 誰が設定したものか区別できないため、ほかのソフトの遮断も解除してしまう（呼び出し側で警告する）。
    fn clear_leftover_input_block(&mut self) {}
}

/// 使用中のランタイムのライブラリーのパスから、そのランタイム用の [`PrimaryProbe`] を作る。対応しないランタイムなら `None`。
pub type Opener = fn(runtime_library: &Path) -> Option<Box<dyn PrimaryProbe>>;

/// ランタイムのライブラリーを読み込んでいるプロセスと、その名前（`/proc/<pid>/comm`）。
pub(crate) type Processes = Vec<(u32, String)>;

#[derive(Default)]
pub(crate) struct Shared {
    pub(crate) processes: Processes,
    pub(crate) primary: Primary,
}

/// 設定・解除に失敗したときの再試行の間隔。
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) const RETRY_DELAY: Duration = Duration::from_millis(500);

/// 主アプリへの入力遮断の要求と適用の状態。背景のスレッドだけが [`BlockState::tick`] で進める。
#[derive(Default)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) struct BlockState {
    desired: bool,
    applied: bool,
    /// 確定していない操作（失敗した設定・解除）。要求が変わったら現在の要求を直ちに配送する。
    pending: Option<bool>,
    /// 前回の失敗からの次回再試行の時刻。
    retry_at: Option<Instant>,
    stopping: bool,
    forwarding: Vec<mpsc::Sender<Option<Vec<u32>>>>,
}

impl BlockState {
    /// 再試行まであとどれだけか。
    fn retry_in(&self, now: Instant) -> Option<Duration> {
        self.retry_at.map(|at| at.saturating_duration_since(now))
    }

    /// いま処理すべき要求があるか（待機せずに次へ進むかの判定）。
    /// 停止中でも、保留中の操作の再試行期限前は `true` にしない（期限まで待機し、空回りしないため）。
    fn due(&self, now: Instant) -> bool {
        if let Some(want) = self.pending {
            return want != self.desired || self.retry_in(now).is_some_and(|d| d.is_zero());
        }
        if self.stopping {
            return true;
        }
        self.desired != self.applied
    }

    /// 遮断の付け外しが必要なら `Some(遮断する)` / `Some(解除する)` を返す。
    /// 適用済みにはせず、結果は [`BlockState::confirm`] で確定させる。
    /// 確定していない操作があるときは、現在の要求をそのまま配送する（期限で消さない）。
    pub(crate) fn tick(&mut self, now: Instant, primary_changed: bool) -> Option<bool> {
        if let Some(want) = self.pending {
            if want == self.desired && self.retry_in(now).is_some_and(|d| !d.is_zero()) {
                return None;
            }
            self.pending = None;
            self.retry_at = None;
            return Some(self.desired);
        }
        match (self.desired, self.applied) {
            (true, false) => Some(true),
            // 主アプリが入れ替わったら、新しい主アプリへ設定し直す。
            (true, true) if primary_changed => Some(true),
            (false, true) => Some(false),
            _ => None,
        }
    }

    /// 設定の結果で状態を確定させる。一時的な失敗は未確定の操作として残し、非対応は確定として扱う。
    pub(crate) fn confirm(&mut self, blocked: bool, outcome: BlockOutcome, now: Instant) {
        match outcome {
            BlockOutcome::Retry => {
                self.pending = Some(blocked);
                self.retry_at = Some(now + RETRY_DELAY);
            }
            BlockOutcome::Done | BlockOutcome::Unsupported => {
                self.pending = None;
                self.retry_at = None;
                self.applied = blocked;
            }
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
    /// 新しい要求は再試行の間隔を待たずに処理する。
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

    fn tick(&self, primary_changed: bool) -> Option<bool> {
        self.state
            .lock()
            .ok()
            .and_then(|mut s| s.tick(Instant::now(), primary_changed))
    }

    fn confirm(&self, blocked: bool, outcome: BlockOutcome) {
        if let Ok(mut state) = self.state.lock() {
            state.confirm(blocked, outcome, Instant::now());
        }
    }

    fn take_forwarding_checks(&self) -> Vec<mpsc::Sender<Option<Vec<u32>>>> {
        self.state
            .lock()
            .map(|mut s| std::mem::take(&mut s.forwarding))
            .unwrap_or_default()
    }

    fn stopping(&self) -> bool {
        self.state.lock().is_ok_and(|s| s.stopping)
    }

    /// 遮断中で、解除がまだ確定していないか（停止時も解除を試みるかの判定）。
    fn release_pending(&self) -> bool {
        self.state
            .lock()
            .is_ok_and(|s| !s.desired && (s.applied || s.pending.is_some()))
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

    /// 処理すべき要求があれば待たずに戻り、再試行が残っていればその時刻まで待つ
    /// （通知が待機開始より先に届いても取りこぼさず、通知の無い復帰でも期限前に戻らず、失敗時も空回りしないため）。
    /// 停止中で解除の再試行が残っているときも、その期限まで待ってから再試行する。
    fn wait(&self, timeout: Duration) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        let deadline = Instant::now() + timeout;
        loop {
            let now = Instant::now();
            if state.due(now)
                || (!state.stopping && !state.forwarding.is_empty())
                || now >= deadline
            {
                return;
            }
            let remaining = deadline - now;
            let wait_for = state.retry_in(now).map_or(remaining, |d| d.min(remaining));
            state = match self.wake.wait_timeout(state, wait_for) {
                Ok((guard, _)) => guard,
                Err(_) => return,
            };
        }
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
    /// 自分が読み込んだランタイムのライブラリーを調べ、候補を探し続ける。ライブラリーが見つからなければ、候補は常に空になる。
    /// `openers` は先頭から試し、最初に作れた [`PrimaryProbe`] を使う。
    /// `handle_block` が `true` のときだけ入力の遮断を扱う（主アプリとして起動しているときは対象が自分自身になるため `false` にする）。
    pub fn watch(openers: &[Opener], handle_block: bool) -> Self {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let block = Arc::new(BlockControl::default());
        #[cfg(target_os = "linux")]
        let thread = watch::spawn(&shared, &block, handle_block, openers.to_vec());
        #[cfg(not(target_os = "linux"))]
        let thread = {
            let _ = (openers, handle_block);
            None
        };
        Self {
            shared,
            block,
            thread,
        }
    }

    /// 候補のプロセス ID。主アプリが無ければ空。主アプリの名前が分かり、ちょうど1つのプロセスに一致すれば、そのプロセスだけ。
    pub fn pids(&self) -> Vec<u32> {
        let Ok(shared) = self.shared.lock() else {
            return Vec::new();
        };
        narrow(&shared.processes, &shared.primary)
    }

    /// 主アプリと名前が一致する候補だけを返す。未同定なら `None`。
    pub fn identified_pids(&self) -> Option<Vec<u32>> {
        self.shared.lock().ok()?.identified_pids()
    }

    /// 次の照会で調べた候補を返す。ランタイムの IPC とプロセスの走査は背景で行う。
    pub fn check_forwarding_apps(&self) -> mpsc::Receiver<Option<Vec<u32>>> {
        let (send, receive) = mpsc::channel();
        if self
            .thread
            .as_ref()
            .is_some_and(|thread| !thread.is_finished())
            && let Ok(mut state) = self.block.state.lock()
            && !state.stopping
            && state.forwarding.len() < 8
        {
            state.forwarding.push(send);
            drop(state);
            self.block.wake.notify_all();
        }
        receive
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

impl Shared {
    fn identified_pids(&self) -> Option<Vec<u32>> {
        match &self.primary {
            Primary::Unknown => None,
            Primary::Absent => Some(Vec::new()),
            Primary::Named(name) => Some(
                self.processes
                    .iter()
                    .filter(|(_, comm)| same_app(name, comm))
                    .map(|(pid, _)| *pid)
                    .collect(),
            ),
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

/// このプロセスが読み込んだランタイムのライブラリー（`libopenxr_*.so`）のパス。Linux 以外では `None`。
/// ランタイム専用のクレートが、同じディレクトリーの管理用ライブラリー（`libmonado` など）を探すために使う。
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

/// アプリ名とプロセス名（`comm`。15文字で切られる）が同じアプリを指すか。大文字小文字と、末尾の `.exe` は区別しない。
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
    use std::time::Instant;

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
    fn forwarding_candidates_require_a_matching_primary() {
        let clients = Clients {
            shared: Arc::new(Mutex::new(Shared {
                processes: vec![(20, "wayvr".into())],
                primary: Primary::Unknown,
            })),
            block: Arc::new(BlockControl::default()),
            thread: None,
        };
        assert_eq!(clients.pids(), vec![20]);
        assert_eq!(clients.identified_pids(), None);
        clients.shared.lock().unwrap().primary = Primary::Named("VRChat".into());
        assert_eq!(clients.identified_pids(), Some(Vec::new()));
        clients.shared.lock().unwrap().processes = procs();
        assert_eq!(clients.identified_pids(), Some(vec![10]));
    }

    #[test]
    fn watching_without_a_runtime_finds_no_candidates() {
        // ランタイムが読み込まれていないため、候補は空のまま終わる（バックグラウンドスレッドの入口も通る）。
        let clients = Clients::watch(&[], true);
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
        // 確定するまでは再試行する。
        assert_eq!(state.tick(now, false), Some(true));
        state.confirm(true, BlockOutcome::Done, now);
        assert_eq!(state.tick(now, false), None);
        // 主アプリが入れ替わったら設定し直す。
        assert_eq!(state.tick(now, true), Some(true));
        state.confirm(true, BlockOutcome::Done, now);
        state.desired = false;
        assert_eq!(state.tick(now, true), Some(false));
        state.confirm(false, BlockOutcome::Done, now);
        assert_eq!(state.tick(now, true), None);
    }

    #[test]
    fn block_state_retries_until_the_outcome_is_confirmed() {
        let mut state = BlockState {
            desired: true,
            ..Default::default()
        };
        let now = Instant::now();
        let due = now + RETRY_DELAY;
        assert_eq!(state.tick(now, false), Some(true));
        // 一時的な失敗では間隔を置いて再試行し、時刻が来るまでは何もしない。
        state.confirm(true, BlockOutcome::Retry, now);
        assert_eq!(state.tick(now, false), None);
        assert_eq!(state.tick(due, false), Some(true));
        state.confirm(true, BlockOutcome::Done, due);
        assert_eq!(state.tick(due, false), None);

        // 解除の失敗も、成功するまで再試行する。
        state.desired = false;
        assert_eq!(state.tick(due, false), Some(false));
        state.confirm(false, BlockOutcome::Retry, due);
        assert_eq!(state.tick(due, false), None);
        assert_eq!(state.tick(due + RETRY_DELAY, false), Some(false));
        state.confirm(false, BlockOutcome::Done, due + RETRY_DELAY);
        assert_eq!(state.tick(due + RETRY_DELAY, false), None);

        // 非対応は確定として扱い、再試行しない。
        state.desired = true;
        assert_eq!(state.tick(due, false), Some(true));
        state.confirm(true, BlockOutcome::Unsupported, due);
        assert_eq!(state.tick(due, false), None);

        // 設定の途中で要求が解除に変わったら、期限を待たずに解除を配送する。
        state.desired = false;
        assert_eq!(state.tick(due, false), Some(false));
        state.confirm(false, BlockOutcome::Done, due);
        state.desired = true;
        assert_eq!(state.tick(due, false), Some(true));
        state.confirm(true, BlockOutcome::Retry, due);
        state.desired = false;
        assert_eq!(state.tick(due, false), Some(false));
        state.confirm(false, BlockOutcome::Done, due);

        // 解除の途中で再び遮断になったら、同じく直ちに配送する。
        state.desired = true;
        assert_eq!(state.tick(due, false), Some(true));
        state.confirm(true, BlockOutcome::Done, due);
        state.desired = false;
        assert_eq!(state.tick(due, false), Some(false));
        state.confirm(false, BlockOutcome::Retry, due);
        state.desired = true;
        assert_eq!(state.tick(due, false), Some(true));
        state.confirm(true, BlockOutcome::Done, due);
        assert_eq!(state.tick(due, false), None);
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
        // 制限時間まで待たず、新しい要求で起きる（通知が先でも後でも取りこぼさない）。
        assert!(start.elapsed() < Duration::from_secs(2));
        assert_eq!(control.tick(false), Some(true));
        thread.join().unwrap();
    }

    #[test]
    fn block_control_wait_returns_immediately_when_a_request_is_already_pending() {
        let control = BlockControl::default();
        // 通知より先に要求が記録されている場合も、待機せずに戻る。
        control.set_desired(true);
        let start = Instant::now();
        control.wait(Duration::from_secs(5));
        assert!(start.elapsed() < Duration::from_secs(2));
        assert_eq!(control.tick(false), Some(true));

        // 停止要求が先に記録されている場合も同様で、そのまま解除を試せる。
        control.confirm(true, BlockOutcome::Done);
        control.request_stop();
        let start = Instant::now();
        control.wait(Duration::from_secs(5));
        assert!(start.elapsed() < Duration::from_secs(2));
        assert_eq!(control.tick(false), Some(false));
    }

    #[test]
    fn a_pending_retry_is_not_due_before_its_deadline_even_when_stopping() {
        let now = Instant::now();
        let mut state = BlockState {
            applied: true,
            pending: Some(false),
            retry_at: Some(now + RETRY_DELAY),
            stopping: true,
            ..Default::default()
        };
        // 停止要求が出ていても、解除の再試行期限前は処理すべきではない（待機せずに空回りする）。
        assert!(!state.due(now));
        assert!(state.due(now + RETRY_DELAY));
        // 現在の要求が保留中の操作と変わったら、期限を待たずに処理する。
        state.desired = true;
        assert!(state.due(now));
        // 保留が無ければ、停止中は直ちに解除を処理する。
        state.desired = false;
        state.pending = None;
        state.retry_at = None;
        assert!(state.due(now));
    }

    #[test]
    fn block_control_waits_for_the_retry_deadline_even_when_stopping() {
        let control = BlockControl::default();
        let (check, _result) = mpsc::channel();
        control.state.lock().unwrap().forwarding.push(check);
        // 通常時はキューにある転送照会で待機を抜ける。
        let queued = Instant::now();
        control.wait(Duration::from_secs(5));
        assert!(queued.elapsed() < Duration::from_secs(2));
        control.set_desired(true);
        assert_eq!(control.tick(false), Some(true));
        control.confirm(true, BlockOutcome::Done);
        control.set_desired(false);
        assert_eq!(control.tick(false), Some(false));
        // 計測は再試行期限を設定する confirm より前に始める（期限を過ぎてからの計測では、
        // 待機が直ちに戻ることを失敗と誤認するため）。
        let start = Instant::now();
        control.confirm(false, BlockOutcome::Retry);
        control.request_stop();
        // 停止中でも再試行期限までは待機し、期限後に解除を配送する。
        // 最初の待機が即座に戻っていないことをここで確認する（ループで繰り返すと、
        // 即時復帰する回帰でも期限後に配送されてしまうため検出できない）。
        control.wait(Duration::from_secs(5));
        assert!(start.elapsed() >= Duration::from_millis(100));
        loop {
            if let Some(blocked) = control.tick(false) {
                assert!(!blocked);
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(2));
            control.wait(Duration::from_secs(5));
        }
        assert!(start.elapsed() >= Duration::from_millis(100));
    }

    #[test]
    fn block_control_waits_until_the_retry_is_due_and_new_requests_skip_it() {
        let control = BlockControl::default();
        control.set_desired(true);
        assert_eq!(control.tick(false), Some(true));
        control.confirm(true, BlockOutcome::Retry);
        // 期限までは待機し、空回りしない（起床しても期限前なら `tick` は `None` を返す）。
        let start = Instant::now();
        loop {
            if let Some(blocked) = control.tick(false) {
                assert!(blocked);
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(2));
            control.wait(Duration::from_secs(5));
        }
        control.confirm(true, BlockOutcome::Done);

        // 解除の再試行が残っていても、新しい要求（再び遮断）は間隔を待たずに配送される。
        control.set_desired(false);
        assert_eq!(control.tick(false), Some(false));
        control.confirm(false, BlockOutcome::Retry);
        control.set_desired(true);
        assert_eq!(control.tick(false), Some(true));
        control.confirm(true, BlockOutcome::Done);
        assert_eq!(control.tick(false), None);
    }

    #[test]
    fn clients_accepts_block_requests_without_a_runtime() {
        let clients = Clients::watch(&[], true);
        clients.set_blocked(true);
        clients.set_blocked(false);
        assert!(clients.pids().is_empty());
    }

    #[test]
    fn block_control_records_the_request() {
        let control = BlockControl::default();
        control.set_desired(true);
        assert_eq!(control.tick(false), Some(true));
        control.confirm(true, BlockOutcome::Done);
        control.set_desired(true);
        assert_eq!(control.tick(false), None);
        control.request_stop();
        assert!(control.stopping());
        assert_eq!(control.tick(false), Some(false));
    }
}
