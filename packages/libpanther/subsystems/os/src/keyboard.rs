//! フォアグラウンドのキー配列・IME 状態の監視と OS への入力送信。ディスク / IPC / ブロッキング処理は専用スレッドに閉じる。
//! Linux の送信先は表示サーバーとの接続を要するため `desktop` が [`Host`] を実装し、ここは配列の検出だけを持つ。
use std::{
    collections::HashMap,
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
#[path = "keyboard/windows.rs"]
mod platform;
#[cfg(target_os = "linux")]
pub use linux::detect_layout;
#[cfg(target_os = "linux")]
pub mod xkb;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub layout: Option<(String, String)>,
    pub input_method: String,
    pub layout_description: Option<String>,
    /// OS の入力送信先ウィンドウ。0 は取得不可の場合。
    pub foreground: u64,
    pub own_process: bool,
    pub caps_lock: bool,
    pub num_lock: bool,
    pub error: Option<String>,
    /// OS が入力の送信を断った（Wayland の portal で、キーの送信を許されなかった）。
    pub denied: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    /// 配列データで使用する evdev キーコード（XKB の +8 を含まない）。
    pub code: u16,
    pub down: bool,
}

#[derive(Clone, Debug)]
pub enum Output {
    Keys(Vec<KeyEvent>),
    Text(String),
}

enum Command {
    Send {
        target: u64,
        output: Output,
    },
    /// 修飾キーを押したままにする（[`Held::press`]）。修飾キーの状態は OS 全体で 1 つのため、入力先を指定せずに送る。
    /// ただし `target`（0 以外）が入力先になるまで [`FOREGROUND_WAIT`] まで待ち、ならなければ押さない（別のアプリに
    /// キーだけが届かないように）。`cancelled` が立っていれば押さない。押せたかを `done` に返す。
    Hold {
        id: u64,
        keys: Vec<u16>,
        target: u64,
        cancelled: Arc<AtomicBool>,
        done: mpsc::Sender<bool>,
    },
    /// [`Command::Hold`] で押したキーを、ほかに押したままにしている保持者がいなければ離す。離せたかを `done` に返す
    /// （送れなかったキーは監視スレッドが離せるまで送り直す）。
    Release {
        id: u64,
        done: Option<mpsc::Sender<bool>>,
    },
}

/// 押下・解放の完了を待つ上限。監視スレッドが詰まっていても、配信のワーカーを止め続けない。
const HOLD_WAIT: Duration = Duration::from_millis(200);
/// 修飾キーを押す前に、対象のウィンドウが入力先になるのを待つ上限（前面化の要求は非同期のため）。
const FOREGROUND_WAIT: Duration = Duration::from_millis(200);
/// 入力先になるのを待つ間に確かめる間隔。
const FOREGROUND_POLL: Duration = Duration::from_millis(10);

/// 修飾キーを押したままにする間（[`Watcher::hold`]）。[`Self::press`] で押し、[`Self::release`] か破棄で離す。
/// 同じキーをほかの [`Held`] も押していれば、最後の保持者が離すまで OS では離さない。
pub struct Held {
    commands: mpsc::Sender<Command>,
    id: u64,
    keys: Vec<u16>,
    /// 押す前に入力先であることを確かめるウィンドウ（0 は確かめない）。
    target: u64,
    released: AtomicBool,
}

impl Held {
    /// 押して、OS への送信を待つ（直後のマウス入力に修飾が付くように）。対象のウィンドウが [`FOREGROUND_WAIT`] 内に
    /// 入力先にならなかったか、送れなかったか、監視スレッドが詰まって終わらなければ `false`（そのときは遅れて押さない
    /// よう取り消し、押してしまっていれば離す）。
    pub fn press(&self) -> bool {
        let (done, result) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let command = Command::Hold {
            id: self.id,
            keys: self.keys.clone(),
            target: self.target,
            cancelled: cancelled.clone(),
            done,
        };
        if self.commands.send(command).is_err() {
            return false;
        }
        match result.recv_timeout(FOREGROUND_WAIT + HOLD_WAIT) {
            Ok(pressed) => pressed,
            Err(_) => {
                cancelled.store(true, Ordering::Release);
                // 取り消しより先に押していた場合に備え、離す（押していなければ何もしない）。
                let _ = self.commands.send(Command::Release {
                    id: self.id,
                    done: None,
                });
                false
            }
        }
    }

    /// 離して、OS への送信を待つ（直後のマウス入力に修飾が残らないように）。待つのは [`HOLD_WAIT`] まで。
    /// 送れなかったか、時間内に終わらなければ `false`（OS ではまだ押したままかもしれない。監視スレッドは離せるまで
    /// 送り直す）。
    pub fn release(&self) -> bool {
        if self.released.swap(true, Ordering::AcqRel) {
            return true;
        }
        let (done, finished) = mpsc::channel();
        let command = Command::Release {
            id: self.id,
            done: Some(done),
        };
        self.commands.send(command).is_ok() && finished.recv_timeout(HOLD_WAIT).unwrap_or(false)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        if !self.released.load(Ordering::Acquire) {
            let _ = self.commands.send(Command::Release {
                id: self.id,
                done: None,
            });
        }
    }
}

/// 監視スレッドが持つ、[`Held`] が押したままにしている修飾キー。キーごとの保持者の数で、OS で離す時を決める。
#[derive(Default)]
struct Holders {
    by_id: HashMap<u64, Vec<u16>>,
    count: HashMap<u16, usize>,
    /// 保持者はいないが、離す送信に失敗して OS ではまだ押したままかもしれないキー。離せるまで送り直す。
    unreleased: Vec<u16>,
}

impl Holders {
    /// `id` が `keys` を押す。ほかの保持者が押していないキー（送るべき押下）を返す。離せずに残っているキーも、OS で
    /// 押したままかどうか分からない（一部だけ離せたこともある）ため、押し直して確かめる。
    fn to_press(&self, keys: &[u16]) -> Vec<u16> {
        let mut press: Vec<u16> = Vec::new();
        for &key in keys {
            if self.count.get(&key).is_none_or(|&n| n == 0) && !press.contains(&key) {
                press.push(key);
            }
        }
        press
    }

    fn add(&mut self, id: u64, keys: Vec<u16>) {
        for &key in &keys {
            *self.count.entry(key).or_default() += 1;
        }
        // 離せずに残っていたキーは、この保持者のものとして扱う（離すのは保持者が離すとき）。
        self.unreleased.retain(|key| !keys.contains(key));
        self.by_id.insert(id, keys);
    }

    /// `id` の保持を外し、ほかに保持者のいなくなったキー（送るべき解放、押した順の逆）を返す。
    fn remove(&mut self, id: u64) -> Vec<u16> {
        let Some(keys) = self.by_id.remove(&id) else {
            return Vec::new();
        };
        let mut release = Vec::new();
        for &key in keys.iter().rev() {
            if let Some(n) = self.count.get_mut(&key) {
                *n = n.saturating_sub(1);
                if *n == 0 {
                    self.count.remove(&key);
                    release.push(key);
                }
            }
        }
        release
    }

    /// 押下を送れなかったキー `keys`（ほかの保持者が押していないもの）を、OS で押したままかもしれないキーとして残す。
    fn uncertain(&mut self, keys: &[u16]) {
        for &key in keys {
            if !self.holds(key) && !self.unreleased.contains(&key) {
                self.unreleased.push(key);
            }
        }
    }

    fn holds(&self, key: u16) -> bool {
        self.count.contains_key(&key)
    }

    /// 離すキー `keys` と、前に離せなかったキーを送る。送れなければ、離せなかったキーとして残す。
    fn release(&mut self, keys: Vec<u16>, host: &mut dyn Host) -> io::Result<()> {
        let mut keys = keys;
        for &key in &self.unreleased {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        if keys.is_empty() {
            return Ok(());
        }
        let events = keys.iter().map(|&code| KeyEvent { code, down: false });
        let result = host.send(Output::Keys(events.collect()));
        self.unreleased = if result.is_ok() { Vec::new() } else { keys };
        result
    }
}

/// 監視・送信を同一オーナーで実行する。テストでは実 OS の代わりに記録用ホストを注入可能。
pub trait Host: Send + 'static {
    fn settings(&mut self) -> Settings;
    fn send(&mut self, output: Output) -> io::Result<()>;
}

#[cfg(windows)]
impl Host for platform::Backend {
    fn settings(&mut self) -> Settings {
        self.settings()
    }
    fn send(&mut self, output: Output) -> io::Result<()> {
        self.send(output)
    }
}

pub struct Watcher {
    state: Arc<Mutex<Settings>>,
    commands: mpsc::Sender<Command>,
    /// 送り終えていない入力の数。
    left: Arc<AtomicUsize>,
}

#[cfg(windows)]
impl Default for Watcher {
    fn default() -> Self {
        Self::new()
    }
}

impl Watcher {
    /// OS の API を直接使う送信先（Windows）を監視する。
    #[cfg(windows)]
    pub fn new() -> Self {
        Self::start(|| Box::new(platform::Backend::new()))
    }

    pub fn with_host(host: impl Host) -> Self {
        Self::start(move || Box::new(host))
    }

    fn start(create: impl FnOnce() -> Box<dyn Host> + Send + 'static) -> Self {
        let state = Arc::new(Mutex::new(Settings::default()));
        let shared = state.clone();
        let (commands, receiver) = mpsc::channel();
        let left = Arc::new(AtomicUsize::new(0));
        let sending = left.clone();
        thread::spawn(move || {
            let mut backend = create();
            let mut last_error = None;
            let mut holders = Holders::default();
            loop {
                let mut settings = backend.settings();
                settings.error = last_error.clone().or(settings.error);
                *shared.lock().unwrap() = settings;
                match receiver.recv_timeout(Duration::from_millis(150)) {
                    Ok(Command::Send { target, output }) => {
                        let settings = backend.settings();
                        let leftover = !holders.unreleased.is_empty();
                        // 遅延中に他のアプリへ切り替わった操作は送信しない。
                        // エミュレーターが入力先であっても、明示的な OS 入力は送信する。
                        let result = if target == 0 || target != settings.foreground {
                            Err(io::Error::other(
                                "OS input target changed or is unavailable",
                            ))
                        } else if let Err(error) = holders.release(Vec::new(), backend.as_mut()) {
                            // 離せずに残っている修飾キーが付いてしまうため、離せるまでは送らない。
                            Err(error)
                        } else if leftover && target != backend.settings().foreground {
                            // 離している間に入力先が変わっていれば送らない。
                            Err(io::Error::other(
                                "OS input target changed or is unavailable",
                            ))
                        } else {
                            match without_held(output, &holders) {
                                Some(output) => backend.send(output),
                                None => Ok(()),
                            }
                        };
                        // 送った後の状態を取り直してから知らせ、その後で送り終えたことにする（送る間に、OS が送信を断った
                        // ことが分かることがある。呼び出し側は、送り終えたと見てから状態を読む）。
                        let mut updated = backend.settings();
                        last_error = result.err().map(|e| e.to_string());
                        updated.error = last_error.clone().or(updated.error);
                        *shared.lock().unwrap() = updated;
                        sending.fetch_sub(1, Ordering::AcqRel);
                    }
                    Ok(Command::Hold {
                        id,
                        keys,
                        target,
                        cancelled,
                        done,
                    }) => {
                        let foreground = target == 0
                            || wait_for_foreground(backend.as_mut(), target, &cancelled);
                        let leftover = !holders.unreleased.is_empty();
                        let pressed = if cancelled.load(Ordering::Acquire) {
                            false
                        } else if !foreground {
                            last_error = Some("modifier keys target is not in front".into());
                            false
                        } else if let Err(error) = holders.release(Vec::new(), backend.as_mut()) {
                            // 前に離せなかったキー（この保持者が押さないものも）が付かないよう、先に離す。
                            last_error = Some(error.to_string());
                            false
                        } else if leftover
                            && ((target != 0 && backend.settings().foreground != target)
                                // 入力先を確かめている間の取り消しも拾うよう、確かめた後で読む。
                                || cancelled.load(Ordering::Acquire))
                        {
                            // 離している間に取り消されたか、入力先が変わっていれば押さない。
                            last_error = Some("modifier keys target is not in front".into());
                            false
                        } else {
                            let press = holders.to_press(&keys);
                            let result = if press.is_empty() {
                                Ok(())
                            } else {
                                backend.send(Output::Keys(
                                    press
                                        .iter()
                                        .map(|&code| KeyEvent { code, down: true })
                                        .collect(),
                                ))
                            };
                            last_error = result.as_ref().err().map(|e| e.to_string());
                            if result.is_ok() {
                                holders.add(id, keys);
                            } else {
                                // 一部だけ押せたかもしれない（送り直しも失敗することがある）。離せるまで送り直す。
                                holders.uncertain(&press);
                            }
                            result.is_ok()
                        };
                        let _ = done.send(pressed);
                    }
                    Ok(Command::Release { id, done }) => {
                        let release = holders.remove(id);
                        let result = holders.release(release, backend.as_mut());
                        last_error = result.as_ref().err().map(|e| e.to_string());
                        if let Some(done) = done {
                            let _ = done.send(result.is_ok());
                        }
                    }
                    // 離せなかったキーは、ほかの要求が無い間も送り直す。
                    Err(mpsc::RecvTimeoutError::Timeout) if !holders.unreleased.is_empty() => {
                        last_error = holders
                            .release(Vec::new(), backend.as_mut())
                            .err()
                            .map(|e| e.to_string());
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        });
        Self {
            state,
            commands,
            left,
        }
    }

    pub fn settings(&self) -> Settings {
        self.state.lock().unwrap().clone()
    }

    /// 修飾キー `keys`（evdev キーコード）を押したままにするための [`Held`]。`target`（0 以外）は、押す前に入力先で
    /// あることを確かめるウィンドウ（[`Settings::foreground`] と同じ識別子。ミラーリング中のウィンドウ）。
    pub fn hold(&self, keys: &[u16], target: u64) -> Held {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Held {
            commands: self.commands.clone(),
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            keys: keys.to_vec(),
            target,
            released: AtomicBool::new(false),
        }
    }

    pub fn send(&self, target: u64, output: Output) -> io::Result<()> {
        self.left.fetch_add(1, Ordering::AcqRel);
        self.commands
            .send(Command::Send { target, output })
            .map_err(|_| {
                self.left.store(0, Ordering::Release);
                io::Error::other("keyboard worker stopped")
            })
    }

    /// 頼んだ入力を、まだ OS へ送り終えていない。
    pub fn busy(&self) -> bool {
        self.left.load(Ordering::Acquire) > 0
    }
}

/// ウィンドウ `target` が入力先になるまで、[`FOREGROUND_WAIT`] まで待つ。取り消されたら待たない。
fn wait_for_foreground(host: &mut dyn Host, target: u64, cancelled: &AtomicBool) -> bool {
    let deadline = std::time::Instant::now() + FOREGROUND_WAIT;
    loop {
        if host.settings().foreground == target {
            return true;
        }
        if cancelled.load(Ordering::Acquire) || std::time::Instant::now() >= deadline {
            return false;
        }
        thread::sleep(FOREGROUND_POLL);
    }
}

/// キーの入力 `output` から、[`Held`] が押したままにしているキーの押下・解放を除く（仮想キーの組み合わせが、クリック中の
/// 修飾キーを OS で離してしまわないように）。送るものが残らなければ `None`。
fn without_held(output: Output, holders: &Holders) -> Option<Output> {
    match output {
        Output::Keys(keys) => {
            let keys: Vec<_> = keys
                .into_iter()
                .filter(|k| !holders.holds(k.code))
                .collect();
            (!keys.is_empty()).then_some(Output::Keys(keys))
        }
        text => Some(text),
    }
}

/// 押下と解放を一括送信し、パネルを閉じても OS にキー押下状態が残らないようにする。
pub fn chord(held: &[u16], key: u16) -> Vec<KeyEvent> {
    let locks: Vec<_> = held
        .iter()
        .copied()
        .filter(|k| matches!(k, 58 | 69 | 70))
        .collect();
    let mut keys: Vec<_> = held
        .iter()
        .copied()
        .filter(|k| !matches!(k, 58 | 69 | 70))
        .collect();
    if !keys.contains(&key) {
        keys.push(key);
    }
    let tap = |&code| {
        [
            KeyEvent { code, down: true },
            KeyEvent { code, down: false },
        ]
    };
    locks
        .iter()
        .flat_map(tap)
        .chain(
            keys.iter()
                .map(|&code| KeyEvent { code, down: true })
                .chain(
                    keys.iter()
                        .rev()
                        .map(|&code| KeyEvent { code, down: false }),
                ),
        )
        .chain(locks.iter().rev().flat_map(tap))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    struct RecordingHost {
        settings: Arc<Mutex<Settings>>,
        output: mpsc::Sender<Output>,
    }
    impl Host for RecordingHost {
        fn settings(&mut self) -> Settings {
            self.settings.lock().unwrap().clone()
        }
        fn send(&mut self, output: Output) -> io::Result<()> {
            self.output.send(output).unwrap();
            Ok(())
        }
    }

    #[test]
    fn delayed_input_requires_the_selected_foreground_window() {
        let settings = Arc::new(Mutex::new(Settings {
            foreground: 7,
            ..Settings::default()
        }));
        let (output, received) = mpsc::channel();
        let watcher = Watcher::with_host(RecordingHost {
            settings: settings.clone(),
            output,
        });
        let wait = |predicate: &dyn Fn(&Settings) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(2);
            while !predicate(&watcher.settings()) {
                assert!(Instant::now() < deadline);
                thread::sleep(Duration::from_millis(1));
            }
        };
        wait(&|s| s.foreground == 7);
        settings.lock().unwrap().foreground = 9;
        watcher.send(7, Output::Text("stale".into())).unwrap();
        wait(&|s| s.error.is_some());
        assert!(received.try_recv().is_err());
        watcher.send(9, Output::Text("current".into())).unwrap();
        assert!(
            matches!(received.recv_timeout(Duration::from_secs(1)).unwrap(),Output::Text(text) if text=="current")
        );
        wait(&|s| s.error.is_none());
        settings.lock().unwrap().own_process = true;
        let super_key = chord(&[], 125);
        watcher.send(9, Output::Keys(super_key.clone())).unwrap();
        assert!(
            matches!(received.recv_timeout(Duration::from_secs(1)).unwrap(), Output::Keys(keys) if keys == super_key)
        );
        wait(&|s| s.own_process && s.error.is_none());
        watcher.send(0, Output::Text("unavailable".into())).unwrap();
        wait(&|s| s.error.is_some());
        assert!(received.try_recv().is_err());
    }
    /// 送ったキーを記録し、`fail` が立っている間は送信を失敗させるホスト。
    struct Keys {
        sent: mpsc::Sender<Vec<(u16, bool)>>,
        fail: Arc<AtomicBool>,
        foreground: u64,
    }
    impl Host for Keys {
        fn settings(&mut self) -> Settings {
            Settings {
                foreground: self.foreground,
                ..Settings::default()
            }
        }
        fn send(&mut self, output: Output) -> io::Result<()> {
            if self.fail.load(Ordering::Acquire) {
                return Err(io::Error::other("rejected"));
            }
            if let Output::Keys(keys) = output {
                let _ = self
                    .sent
                    .send(keys.iter().map(|k| (k.code, k.down)).collect());
            }
            Ok(())
        }
    }

    /// 送ったキー（コードと押下か）を受け取る側。
    type Sent = mpsc::Receiver<Vec<(u16, bool)>>;

    fn keys_watcher() -> (Watcher, Sent, Arc<AtomicBool>) {
        let (sent, received) = mpsc::channel();
        let fail = Arc::new(AtomicBool::new(false));
        let watcher = Watcher::with_host(Keys {
            sent,
            fail: fail.clone(),
            foreground: 7,
        });
        (watcher, received, fail)
    }

    #[test]
    fn a_shared_modifier_is_released_only_by_its_last_holder() {
        let (watcher, sent, _) = keys_watcher();
        let (left, right) = (watcher.hold(&[29], 0), watcher.hold(&[29, 42], 0));
        assert!(left.press());
        assert_eq!(sent.try_recv().unwrap(), [(29, true)]);
        assert!(right.press());
        assert_eq!(
            sent.try_recv().unwrap(),
            [(42, true)],
            "押している Ctrl は送り直さない"
        );
        left.release();
        assert!(
            sent.try_recv().is_err(),
            "もう一方が Ctrl を押している間は離さない"
        );
        // 仮想キーの組み合わせも、押したままの Ctrl・Shift を離さない。
        watcher.send(7, Output::Keys(chord(&[29], 30))).unwrap();
        assert_eq!(
            sent.recv_timeout(Duration::from_secs(1)).unwrap(),
            [(30, true), (30, false)]
        );
        right.release();
        assert_eq!(sent.try_recv().unwrap(), [(42, false), (29, false)]);
        drop(right);
        thread::sleep(Duration::from_millis(50));
        assert!(sent.try_recv().is_err(), "離した後の破棄では送らない");
    }

    #[test]
    fn a_rejected_press_reports_failure_and_holds_nothing() {
        let (watcher, sent, fail) = keys_watcher();
        let held = watcher.hold(&[29], 0);
        fail.store(true, Ordering::Release);
        assert!(!held.press());
        // 一部だけ押せたかもしれないので、離せるようになったら離し直す。
        fail.store(false, Ordering::Release);
        assert_eq!(
            sent.recv_timeout(Duration::from_secs(2)).unwrap(),
            [(29, false)]
        );
        held.release();
        assert!(sent.try_recv().is_err(), "保持していないキーは離さない");
        // 離せずに残っているキーがあれば、ふだんの入力の前に離し、離せなければその入力を送らない。
        let held = watcher.hold(&[29], 0);
        fail.store(true, Ordering::Release);
        assert!(!held.press());
        watcher.send(7, Output::Text("late".into())).unwrap();
        thread::sleep(Duration::from_millis(50));
        fail.store(false, Ordering::Release);
        watcher.send(7, Output::Keys(chord(&[], 30))).unwrap();
        let first = sent.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(first, [(29, false)], "先に離す");
        assert_eq!(
            sent.recv_timeout(Duration::from_secs(2)).unwrap(),
            [(30, true), (30, false)]
        );
        // 破棄するだけでも離す。
        let held = watcher.hold(&[56], 0);
        assert!(held.press());
        assert_eq!(sent.try_recv().unwrap(), [(56, true)]);
        drop(held);
        assert_eq!(
            sent.recv_timeout(Duration::from_secs(1)).unwrap(),
            [(56, false)]
        );
    }

    #[test]
    fn a_rejected_release_is_sent_again_until_it_succeeds() {
        let (watcher, sent, fail) = keys_watcher();
        let held = watcher.hold(&[29], 0);
        assert!(held.press());
        assert_eq!(sent.try_recv().unwrap(), [(29, true)]);
        fail.store(true, Ordering::Release);
        assert!(!held.release(), "離せなかったことを返す");
        // 離せないまま次に押す保持者は、Ctrl を押し直して確かめ、その保持者が離すときに離す。
        let next = watcher.hold(&[29], 0);
        assert!(!next.press(), "押し直せなければ失敗する");
        fail.store(false, Ordering::Release);
        assert!(next.press());
        // 押し直す前に、監視スレッドの送り直しで一度離していることもある。
        let pressed: Vec<_> = sent.try_iter().collect();
        assert_eq!(pressed.last(), Some(&vec![(29, true)]), "{pressed:?}");
        assert!(next.release());
        assert_eq!(sent.try_recv().unwrap(), [(29, false)]);
        // 次の保持者がいなくても、監視スレッドが送り直す。
        let held = watcher.hold(&[42], 0);
        assert!(held.press());
        assert_eq!(sent.try_recv().unwrap(), [(42, true)]);
        fail.store(true, Ordering::Release);
        assert!(!held.release());
        fail.store(false, Ordering::Release);
        assert_eq!(
            sent.recv_timeout(Duration::from_secs(2)).unwrap(),
            [(42, false)]
        );
    }

    #[test]
    fn modifiers_wait_for_their_window_to_come_to_the_front() {
        let (watcher, sent, _) = keys_watcher();
        // 入力先（7）のウィンドウ向けなら押す。
        let held = watcher.hold(&[29], 7);
        assert!(held.press());
        assert_eq!(sent.try_recv().unwrap(), [(29, true)]);
        assert!(held.release());
        sent.try_recv().unwrap();
        // 別のウィンドウ（8）が入力先にならないまま待ちきれば、押さずに失敗する。
        let started = Instant::now();
        let held = watcher.hold(&[29], 8);
        assert!(!held.press());
        assert!(started.elapsed() >= FOREGROUND_WAIT);
        assert!(
            sent.try_recv().is_err(),
            "前面でないウィンドウにはキーを送らない"
        );
        assert!(held.release());
        assert!(sent.try_recv().is_err());
    }

    #[test]
    fn a_new_hold_releases_keys_left_by_an_earlier_one_first() {
        let (watcher, sent, fail) = keys_watcher();
        let ctrl = watcher.hold(&[29], 0);
        assert!(ctrl.press());
        sent.try_recv().unwrap();
        fail.store(true, Ordering::Release);
        assert!(!ctrl.release());
        // 離せないまま別の修飾キー（Shift）を押そうとしても、Ctrl を離せるまでは押さない。
        let shift = watcher.hold(&[42], 0);
        assert!(!shift.press());
        fail.store(false, Ordering::Release);
        let shift = watcher.hold(&[42], 0);
        assert!(shift.press());
        let sent: Vec<_> = sent.try_iter().collect();
        assert_eq!(
            sent.last(),
            Some(&vec![(42, true)]),
            "Ctrl を離してから Shift を押す: {sent:?}"
        );
        assert!(sent.contains(&vec![(29, false)]), "{sent:?}");
    }

    #[test]
    fn a_cancelled_hold_is_not_pressed_late() {
        let mut holders = Holders::default();
        assert_eq!(holders.to_press(&[29, 29, 42]), [29, 42]);
        holders.add(1, vec![29]);
        assert_eq!(holders.to_press(&[29, 42]), [42]);
        assert!(
            holders.remove(2).is_empty(),
            "押していない保持者の解放は何もしない"
        );
        assert_eq!(holders.remove(1), [29]);
        // 時間切れで取り消した押下は、監視スレッドが後で受け取っても押さない。
        let (watcher, sent, _) = keys_watcher();
        let (done, result) = mpsc::channel();
        watcher
            .commands
            .send(Command::Hold {
                id: 99,
                keys: vec![29],
                target: 0,
                cancelled: Arc::new(AtomicBool::new(true)),
                done,
            })
            .unwrap();
        assert!(!result.recv_timeout(Duration::from_secs(1)).unwrap());
        assert!(sent.try_recv().is_err());
    }

    #[test]
    fn chord_releases_in_reverse_order_without_duplicates() {
        assert_eq!(
            chord(&[29, 42], 30),
            vec![
                KeyEvent {
                    code: 29,
                    down: true
                },
                KeyEvent {
                    code: 42,
                    down: true
                },
                KeyEvent {
                    code: 30,
                    down: true
                },
                KeyEvent {
                    code: 30,
                    down: false
                },
                KeyEvent {
                    code: 42,
                    down: false
                },
                KeyEvent {
                    code: 29,
                    down: false
                }
            ]
        );
        assert_eq!(chord(&[15], 15).len(), 2);
        let caps = chord(&[58], 30);
        assert_eq!(
            caps.iter().map(|e| (e.code, e.down)).collect::<Vec<_>>(),
            [
                (58, true),
                (58, false),
                (30, true),
                (30, false),
                (58, true),
                (58, false)
            ]
        );
    }
}
