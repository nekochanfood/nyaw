//! Luau の実行時間の上限と、外からの中止（凍結、別スレッドの計算の取り消し）。
//!
//! 割り込みを常に入れると、Luau はループの1周ごとにそれを呼び、計算が数倍遅くなる。そこで普段は割り込みを入れず、
//! 監視スレッドが、期限を過ぎた VM にだけ割り込みを入れる。

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use mlua::{InterruptHandle, Lua, VmState};

/// 時間の上限を超えたときのエラー。
pub(crate) const EXCEEDED: &str = "time limit exceeded";

/// 監視している VM。
struct Watched {
    vm: Arc<State>,
    /// 実行中の呼び出しの期限（実行していなければ `None`）。
    deadline: Option<Instant>,
}

struct Watch {
    vms: BTreeMap<u64, Watched>,
    /// 監視スレッドが次に起きる時刻（`None` なら、通知されるまで待つ）。
    wake: Option<Instant>,
    /// 監視スレッドを始めたか。
    started: bool,
}

static WATCH: Mutex<Watch> = Mutex::new(Watch {
    vms: BTreeMap::new(),
    wake: None,
    started: false,
});
static CHANGED: Condvar = Condvar::new();

fn watch() -> MutexGuard<'static, Watch> {
    WATCH.lock().unwrap_or_else(|e| e.into_inner())
}

/// VM を止める理由と、割り込みを入れるハンドル。
#[derive(Default)]
struct State {
    handle: OnceLock<InterruptHandle>,
    expired: AtomicBool,
    cancelled: AtomicBool,
}

impl State {
    /// 止める理由（止めないなら `None`）。
    fn reason(&self) -> Option<&'static str> {
        if crate::frozen() {
            Some("plugins are frozen")
        } else if self.cancelled.load(Ordering::SeqCst) {
            Some("cancelled")
        } else if self.expired.load(Ordering::SeqCst) {
            Some(EXCEEDED)
        } else {
            None
        }
    }

    fn arm(&self) {
        if let Some(handle) = self.handle.get() {
            handle.arm();
        }
    }
}

/// VM 1つの実行時間の上限。VM と一緒に持つ。
pub(crate) struct Limit {
    id: u64,
    vm: Arc<State>,
}

/// 別のスレッドから VM の実行を中止する。
#[derive(Clone)]
pub(crate) struct Cancel(Arc<State>);

impl Cancel {
    /// 実行中のものを打ち切り、以後の実行もすべて失敗にする。
    pub(crate) fn cancel(&self) {
        // `Limit::set` が、中止のフラグを見ずに割り込みを外すのと入れ違わないようにする。
        let _watch = watch();
        self.0.cancelled.store(true, Ordering::SeqCst);
        self.0.arm();
    }
}

impl Limit {
    /// `lua` に割り込みを登録し、監視の対象にする。
    pub(crate) fn new(lua: &Lua) -> mlua::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let vm = Arc::new(State::default());
        let state = vm.clone();
        let handle = lua.set_interrupt_oneshot(move |_| match state.reason() {
            // `pcall` で受け止められても次の確認でまた止まるよう、もう一度入れておく。
            Some(reason) => {
                state.arm();
                Err(mlua::Error::runtime(reason))
            }
            None => Ok(VmState::Continue),
        });
        let _ = vm.handle.set(handle);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let watched = Watched {
            vm: vm.clone(),
            deadline: None,
        };
        let mut watch = watch();
        // 監視スレッドが無ければ無限ループを止められないので、始められなければ VM も動かさない。
        if !watch.started {
            (std::thread::Builder::new().name("plugin-watchdog".into()))
                .spawn(run)
                .map_err(mlua::Error::external)?;
            watch.started = true;
        }
        watch.vms.insert(id, watched);
        // 登録と入れ違いに凍結されていたら、`arm_all` はこの VM を見ていない。
        if crate::frozen() {
            vm.arm();
        }
        Ok(Self { id, vm })
    }

    pub(crate) fn cancel(&self) -> Cancel {
        Cancel(self.vm.clone())
    }

    /// `run` を、`budget` を過ぎたら打ち切る形で実行する。
    pub(crate) fn within<R>(&self, budget: Duration, run: impl FnOnce() -> R) -> R {
        self.set(Some(Instant::now() + budget));
        // パニックで抜けても期限を消す。
        struct End<'a>(&'a Limit);
        impl Drop for End<'_> {
            fn drop(&mut self) {
                self.0.set(None);
            }
        }
        let _end = End(self);
        run()
    }

    fn set(&self, deadline: Option<Instant>) {
        let mut watch = watch();
        if let Some(vm) = watch.vms.get_mut(&self.id) {
            vm.deadline = deadline;
        }
        self.vm.expired.store(false, Ordering::SeqCst);
        // 前の呼び出しの期限で入れた割り込みを、次の呼び出しに残さない（凍結と中止は残す）。
        if self.vm.reason().is_none()
            && let Some(handle) = self.vm.handle.get()
        {
            handle.disarm();
        }
        // もっと早く起きる予定なら、起きたときに新しい期限も見る。
        if deadline.is_some_and(|d| watch.wake.is_none_or(|wake| d < wake)) {
            CHANGED.notify_one();
        }
    }
}

impl Drop for Limit {
    fn drop(&mut self) {
        watch().vms.remove(&self.id);
    }
}

/// すべての VM に割り込みを入れる（凍結したとき）。
pub(crate) fn arm_all() {
    for watched in watch().vms.values() {
        watched.vm.arm();
    }
}

/// 監視スレッド。期限を過ぎた VM に割り込みを入れ、次の期限まで待つ。
fn run() {
    let mut watch = watch();
    loop {
        let now = Instant::now();
        for watched in watch.vms.values_mut() {
            if watched.deadline.is_some_and(|d| d <= now) {
                watched.deadline = None;
                watched.vm.expired.store(true, Ordering::SeqCst);
                watched.vm.arm();
            }
        }
        watch.wake = watch.vms.values().filter_map(|w| w.deadline).min();
        watch = match watch.wake {
            Some(wake) => {
                let wait = wake.saturating_duration_since(now);
                let woken = CHANGED.wait_timeout(watch, wait);
                woken.unwrap_or_else(|e| e.into_inner()).0
            }
            None => CHANGED.wait(watch).unwrap_or_else(|e| e.into_inner()),
        };
    }
}
