//! フォアグラウンドのキー配列・IME 状態の監視と OS への入力送信。ディスク / IPC / ブロッキング処理は専用スレッドに閉じる。
//! Linux の送信先は表示サーバーとの接続を要するため `desktop` が [`Host`] を実装し、ここは配列の検出だけを持つ。
use std::{
    collections::HashMap,
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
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
    /// 修飾キーを押したままにする（[`Held::press`]）。入力先を問わず送る（修飾キーの状態は OS 全体で 1 つのため）。
    /// `cancelled` が立っていれば押さない。押せたかを `done` に返す。
    Hold {
        id: u64,
        keys: Vec<u16>,
        cancelled: Arc<AtomicBool>,
        done: mpsc::Sender<bool>,
    },
    /// [`Command::Hold`] で押したキーを、ほかに押したままにしている保持者がいなければ離す。離し終えたら `done` に返す。
    Release {
        id: u64,
        done: Option<mpsc::Sender<()>>,
    },
}

/// 押下・解放の完了を待つ上限。監視スレッドが詰まっていても、配信のワーカーを止め続けない。
const HOLD_WAIT: Duration = Duration::from_millis(200);

/// 修飾キーを押したままにする間（[`Watcher::hold`]）。[`Self::press`] で押し、[`Self::release`] か破棄で離す。
/// 同じキーをほかの [`Held`] も押していれば、最後の保持者が離すまで OS では離さない。
pub struct Held {
    commands: mpsc::Sender<Command>,
    id: u64,
    keys: Vec<u16>,
    released: AtomicBool,
}

impl Held {
    /// 押して、OS への送信を待つ（直後のマウス入力に修飾が付くように）。送れなかったか、監視スレッドが詰まって
    /// [`HOLD_WAIT`] 内に終わらなければ `false`（そのときは遅れて押さないよう取り消し、押してしまっていれば離す）。
    pub fn press(&self) -> bool {
        let (done, result) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let command = Command::Hold {
            id: self.id,
            keys: self.keys.clone(),
            cancelled: cancelled.clone(),
            done,
        };
        if self.commands.send(command).is_err() {
            return false;
        }
        match result.recv_timeout(HOLD_WAIT) {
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
    pub fn release(&self) {
        if self.released.swap(true, Ordering::AcqRel) {
            return;
        }
        let (done, finished) = mpsc::channel();
        let command = Command::Release {
            id: self.id,
            done: Some(done),
        };
        if self.commands.send(command).is_ok() {
            let _ = finished.recv_timeout(HOLD_WAIT);
        }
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
}

impl Holders {
    /// `id` が `keys` を押す。OS でまだ押していないキー（送るべき押下）を返す。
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

    fn holds(&self, key: u16) -> bool {
        self.count.contains_key(&key)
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
                        // 遅延中に他のアプリへ切り替わった操作は送信しない。
                        // エミュレーターが入力先であっても、明示的な OS 入力は送信する。
                        let result = if target == 0 || target != settings.foreground {
                            Err(io::Error::other(
                                "OS input target changed or is unavailable",
                            ))
                        } else {
                            match without_held(output, &holders) {
                                Some(output) => backend.send(output),
                                None => Ok(()),
                            }
                        };
                        let mut updated = settings;
                        last_error = result.err().map(|e| e.to_string());
                        updated.error = last_error.clone().or(updated.error);
                        *shared.lock().unwrap() = updated;
                    }
                    Ok(Command::Hold {
                        id,
                        keys,
                        cancelled,
                        done,
                    }) => {
                        let pressed = if cancelled.load(Ordering::Acquire) {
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
                            }
                            result.is_ok()
                        };
                        let _ = done.send(pressed);
                    }
                    Ok(Command::Release { id, done }) => {
                        let release = holders.remove(id);
                        if !release.is_empty() {
                            last_error = backend
                                .send(Output::Keys(
                                    release
                                        .iter()
                                        .map(|&code| KeyEvent { code, down: false })
                                        .collect(),
                                ))
                                .err()
                                .map(|e| e.to_string());
                        }
                        if let Some(done) = done {
                            let _ = done.send(());
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        });
        Self { state, commands }
    }

    pub fn settings(&self) -> Settings {
        self.state.lock().unwrap().clone()
    }

    /// 修飾キー `keys`（evdev キーコード）を押したままにするための [`Held`]。
    pub fn hold(&self, keys: &[u16]) -> Held {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Held {
            commands: self.commands.clone(),
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            keys: keys.to_vec(),
            released: AtomicBool::new(false),
        }
    }

    pub fn send(&self, target: u64, output: Output) -> io::Result<()> {
        self.commands
            .send(Command::Send { target, output })
            .map_err(|_| io::Error::other("keyboard worker stopped"))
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

    fn keys_watcher() -> (Watcher, mpsc::Receiver<Vec<(u16, bool)>>, Arc<AtomicBool>) {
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
        let (left, right) = (watcher.hold(&[29]), watcher.hold(&[29, 42]));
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
        let held = watcher.hold(&[29]);
        fail.store(true, Ordering::Release);
        assert!(!held.press());
        fail.store(false, Ordering::Release);
        held.release();
        assert!(sent.try_recv().is_err(), "押せなかったキーは離さない");
        // 破棄するだけでも離す。
        let held = watcher.hold(&[56]);
        assert!(held.press());
        assert_eq!(sent.try_recv().unwrap(), [(56, true)]);
        drop(held);
        assert_eq!(
            sent.recv_timeout(Duration::from_secs(1)).unwrap(),
            [(56, false)]
        );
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
