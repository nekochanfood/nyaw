//! フォアグラウンドのキー配列・IME 状態の監視と OS への入力送信。ディスク / IPC / ブロッキング処理は専用スレッドに閉じる。
//! Linux の送信先は表示サーバーとの接続を要するため `desktop` が [`Host`] を実装し、ここは配列の検出だけを持つ。
use std::{
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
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
    /// 入力先の IME がオフで、文字のキーを送ると、変換されずにそのまま入る。分かるのは Windows だけで、分からなければ `false`。
    pub plain_keys: bool,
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
    Send { target: u64, output: Output },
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
                            backend.send(output)
                        };
                        // 送った後の状態を取り直してから知らせ、その後で送り終えたことにする（送る間に、OS が送信を断った
                        // ことが分かることがある。呼び出し側は、送り終えたと見てから状態を読む）。
                        let mut updated = backend.settings();
                        last_error = result.err().map(|e| e.to_string());
                        updated.error = last_error.clone().or(updated.error);
                        *shared.lock().unwrap() = updated;
                        sending.fetch_sub(1, Ordering::AcqRel);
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
