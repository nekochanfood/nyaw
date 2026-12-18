//! Linux: fcitx5 と D-Bus で話す。デスクトップの fcitx5 には接続しない。接続すると、変換エンジンの選択と変換中の状態を
//! ほかのアプリと共有してしまい、デスクトップ側の入力が変わるためである。このアプリ専用の D-Bus（`dbus-daemon`）と
//! fcitx5 を起動し、設定と辞書も専用の場所に置く。

use std::{
    fs::File,
    io::{BufRead, BufReader},
    os::{
        fd::{AsRawFd, RawFd},
        unix::process::CommandExt,
    },
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, Weak,
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc::{self, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use zbus::{
    Message,
    blocking::{Connection, MessageIterator, connection::Builder, fdo::DBusProxy},
    export::serde::Serialize,
    message::Type,
    zvariant::{DynamicType, OwnedObjectPath, OwnedValue},
};

use super::{Backend, Engine, Interrupted, Key, Outcome, Result, Segment, State, keysym};

const SERVICE: &str = "org.fcitx.Fcitx5";
const CONTROLLER: (&str, &str) = ("/controller", "org.fcitx.Fcitx.Controller1");
const METHODS: (&str, &str) = (
    "/org/freedesktop/portal/inputmethod",
    "org.fcitx.Fcitx.InputMethod1",
);
const CONTEXT: &str = "org.fcitx.Fcitx.InputContext1";
/// fcitx5 が応答するまで待つ上限。変換エンジンを初めて使うときの、辞書の読み込みも含む。
const CALL_TIMEOUT: Duration = Duration::from_secs(5);
/// fcitx5 が起動するまで待つ上限。
const START_TIMEOUT: Duration = Duration::from_secs(30);
/// 終了を頼んでから、強制的に終了させるまでの時間。fcitx5 は終了するときに辞書を書き出す。
const STOP_TIMEOUT: Duration = Duration::from_secs(2);
/// fcitx5 を終了させた後、D-Bus（`dbus-daemon`）を強制的に終了させるまでの時間。D-Bus は書き出すものを持たない。fcitx5 の
/// [`STOP_TIMEOUT`] と合わせて、[`Ime`](super::Ime) の待つ 3 秒に収める。
const BUS_STOP_TIMEOUT: Duration = Duration::from_millis(500);
/// 起動を待つ間と、応答を待つ呼び出しの間に、[`Ime`](super::Ime) のドロップ（`stop`）と起動の期限を見る間隔。
const STOP_POLL: Duration = Duration::from_millis(20);

/// fcitx5 に伝える、このアプリができること（fcitx の `CapabilityFlag`）。変換中の文字列（書式付き）と候補を自分で表示し、
/// 打鍵の結果を打鍵の返答の中で受け取る。
const CAPABILITIES: u64 = 1 << 1 | 1 << 4 | 1 << 37 | 1 << 39;
/// 変換の対象になっている文節の書式（fcitx の `TextFormatFlag::HighLight`）。
const HIGHLIGHT: i32 = 1 << 4;

/// 使わないアドオン。表示とほかのアプリの入力の受け付けは要らない。`cloudpinyin` は、打った字を外部のサーバーへ送る。
/// 変換エンジンは利用者が入れたものを使うので、使うものではなく使わないものを並べる。
const DISABLED: &str = "classicui,clipboard,cloudpinyin,fcitx4frontend,ibusfrontend,imselector,\
kimpanel,notificationitem,notifications,virtualkeyboard,wayland,waylandim,xcb,xim";

/// fcitx5 のキー操作（Ctrl+Space での切り替えなど）を無くす設定。エンジンは、このアプリが選ぶ。
const CONFIG: &str = "[Hotkey]
TriggerKeys=
AltTriggerKeys=
EnumerateForwardKeys=
EnumerateBackwardKeys=
EnumerateGroupForwardKeys=
EnumerateGroupBackwardKeys=
ActivateKeys=
DeactivateKeys=
TogglePreedit=
";

type Text = Vec<(String, i32)>;
/// `UpdateClientSideUI`: 変換中の文字列とカーソル、上下の補足、候補（番号と文字列）、選んでいる候補、並べる向き、
/// 前と次のページの有無。
type Panel = (
    Text,
    i32,
    Text,
    Text,
    Vec<(String, String)>,
    i32,
    i32,
    bool,
    bool,
);

/// 起動の結果。ワーカー（[`Fcitx::start`]）と見張りのスレッド（[`watch`]）のうち、先に決めた方だけが起動中から変える。
struct Start {
    state: AtomicU8,
    deadline: Instant,
}

impl Start {
    const STARTING: u8 = 0;
    const STARTED: u8 = 1;
    const LATE: u8 = 2;

    fn new(deadline: Instant) -> Arc<Self> {
        Arc::new(Self {
            state: AtomicU8::new(Self::STARTING),
            deadline,
        })
    }

    /// 起動を終える前に期限を過ぎたら、起動に失敗したことにして `true` を返す。起動を終えていれば `false`。
    fn expire(&self) -> bool {
        if Instant::now() <= self.deadline {
            return false;
        }
        let late = self.state.compare_exchange(
            Self::STARTING,
            Self::LATE,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
        matches!(late, Ok(_) | Err(Self::LATE))
    }

    fn late(&self) -> bool {
        self.state.load(Ordering::Acquire) == Self::LATE
    }

    /// 期限を過ぎていなければ、起動を終えたことにして `true` を返す。
    fn finish(&self) -> bool {
        let started = self.state.compare_exchange(
            Self::STARTING,
            Self::STARTED,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
        started.is_ok() || self.state.load(Ordering::Acquire) == Self::STARTED
    }
}

/// 起動したプロセス。ドロップすると終了させる。終了を頼むスレッド（[`watch`]）と共有する。
struct Process {
    child: Arc<Mutex<Child>>,
    /// 起動の期限を過ぎて失敗したら、終了を頼まずに強制的に終了させる。
    start: Option<Arc<Start>>,
    /// ドロップで終了を頼んでから、強制的に終了させるまでの時間。
    grace: Duration,
}

impl Process {
    /// `command` を起動する。このアプリが落ちたときは、カーネルが終了させる。ドロップでは終了を頼み、`grace` のうちに
    /// 終わらなければ強制的に終了させる。`start` の期限を過ぎて起動に失敗したら、ドロップで待たずに強制的に終了させる。
    fn spawn(
        command: &mut Command,
        start: Option<Arc<Start>>,
        grace: Duration,
    ) -> std::io::Result<Self> {
        // SAFETY: fork した子で exec の前に、非同期シグナル安全な prctl だけを呼ぶ。
        unsafe {
            command.pre_exec(
                || match libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) {
                    0 => Ok(()),
                    _ => Err(std::io::Error::last_os_error()),
                },
            )
        };
        command.stdin(Stdio::null()).stderr(Stdio::null());
        command.spawn().map(|child| Self {
            child: Arc::new(Mutex::new(child)),
            start,
            grace,
        })
    }

    fn child(&self) -> MutexGuard<'_, Child> {
        lock(&self.child)
    }

    fn running(&self) -> bool {
        matches!(self.child().try_wait(), Ok(None))
    }
}

/// `command` で起動する子が終了するまで、`file` を開いたまま持つ番のプロセスを、子の子として残す。子が終了するまで、
/// ファイルのロックは外れない。
///
/// 子自身には渡さない。渡すと、子の起動したプロセスにも引き継がれ（fcitx5 は、デスクトップと共有する mozc_server を
/// 起動することがある）、子が終了してもロックが外れない。番のプロセスは、ほかのファイルをすべて閉じ、子が終了すると
/// （`PR_SET_PDEATHSIG`）終了する。
fn share(command: &mut Command, file: &File) {
    let fd = file.as_raw_fd();
    // SAFETY: fork した子で exec の前に、非同期シグナル安全な関数（getpid、fork）だけを呼ぶ。`keep` も同じ。
    unsafe {
        command.pre_exec(move || {
            let parent = libc::getpid();
            match libc::fork() {
                -1 => Err(std::io::Error::last_os_error()),
                0 => keep(fd, parent),
                _ => Ok(()),
            }
        })
    };
}

/// 番のプロセス: `fd` のほかのファイルを閉じ、親（`parent`）が終了するまで待って終了する。
///
/// # Safety
///
/// [`share`] が fork した番のプロセスで呼ぶ。非同期シグナル安全な関数とシステムコールだけを呼ぶ。
unsafe fn keep(fd: RawFd, parent: libc::pid_t) -> ! {
    unsafe {
        // 開いたままにすると、ほかのファイルも親の代わりに持ち続ける（exec の失敗を伝える管を閉じず、起動が終わらないなど）。
        close_except(fd);
        if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 || libc::getppid() != parent {
            libc::_exit(0);
        }
        loop {
            libc::pause();
        }
    }
}

/// `fd` のほかのファイルをすべて閉じる。`close_range`（Linux 5.9 以降）が無ければ、開いているファイルの一覧
/// （`/proc/self/fd`）を読んで閉じる。一覧も読めなければ、番号の順に 1 つずつ閉じる。
///
/// # Safety
///
/// ほかのスレッドの無い、fork した子で呼ぶ。
unsafe fn close_except(fd: RawFd) {
    let fd = fd as libc::c_uint;
    // SAFETY: 引数は数だけで、メモリを渡さない。
    let range = |first: libc::c_uint, last: libc::c_uint| unsafe {
        first > last || libc::syscall(libc::SYS_close_range, first, last, 0 as libc::c_uint) == 0
    };
    if (fd == 0 || range(0, fd - 1))
        && (fd == libc::c_uint::MAX || range(fd + 1, libc::c_uint::MAX))
    {
        return;
    }
    // 上限の数は、すでに開いているファイルの番号の上限ではない（上限を下げても、それより大きい番号のファイルは開いたまま）。
    // SAFETY: 呼び出し元と同じく、fork した子で呼ぶ。
    if unsafe { close_listed(fd as RawFd) } {
        return;
    }
    // SAFETY: 呼び出し元と同じく、fork した子で呼ぶ。
    unsafe { close_numbered(fd as RawFd) };
}

/// `keep` のほかのファイルを、番号の順に 1 つずつ閉じる。番号は、開ける数の上限と、Linux が既定で許す番号の上限
/// （`fs.nr_open` の既定の 1048576）の大きい方まで試す。上限を下げても、それより大きい番号のファイルは開いたままのためである。
///
/// # Safety
///
/// ほかのスレッドの無い、fork した子で呼ぶ。
unsafe fn close_numbered(keep: RawFd) {
    const NR_OPEN: libc::rlim_t = 1 << 20;
    // SAFETY: `rlimit` は、すべて 0 でも正しい値で、`getrlimit` が書き込む。
    let mut limit: libc::rlimit = unsafe { std::mem::zeroed() };
    let max = match unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } {
        0 => limit.rlim_cur.max(limit.rlim_max).max(NR_OPEN),
        _ => NR_OPEN,
    }
    .min(libc::c_int::MAX as libc::rlim_t) as libc::c_int;
    for other in (0..max).filter(|&other| other != keep) {
        // SAFETY: 閉じるだけで、閉じたファイルは使わない。
        unsafe { libc::close(other) };
    }
}

/// 開いているファイルの一覧（`/proc/self/fd`）を読み、`keep` のほかのファイルをすべて閉じる。一覧を読めなければ `false`。
///
/// # Safety
///
/// ほかのスレッドの無い、fork した子で呼ぶ。非同期シグナル安全なシステムコールだけを呼び、メモリを確保しない。
unsafe fn close_listed(keep: RawFd) -> bool {
    // SAFETY: 終端の 0 を持つ文字列を渡す。
    let dir = unsafe {
        libc::open(
            c"/proc/self/fd".as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
        )
    };
    if dir < 0 {
        return false;
    }
    let mut buf = [0u8; 4096];
    // 読みながら閉じると一覧が変わるので、閉じるものが無くなるまで、初めから読み直す。
    loop {
        // SAFETY: 引数は数だけで、メモリを渡さない。
        if unsafe { libc::lseek(dir, 0, libc::SEEK_SET) } < 0 {
            // SAFETY: 自分で開いたファイルを閉じる。
            unsafe { libc::close(dir) };
            return false;
        }
        let mut closed = false;
        loop {
            // SAFETY: `buf` の長さまでだけ書き込む。
            let n =
                unsafe { libc::syscall(libc::SYS_getdents64, dir, buf.as_mut_ptr(), buf.len()) };
            if n <= 0 {
                if n < 0 {
                    // SAFETY: 自分で開いたファイルを閉じる。
                    unsafe { libc::close(dir) };
                    return false;
                }
                break;
            }
            // `linux_dirent64` は、長さ（16 バイト目から 2 バイト）、種類（18 バイト目）、名前（19 バイト目から、0 で終わる）。
            let mut at = 0;
            while at + 19 < n as usize {
                let len = u16::from_ne_bytes([buf[at + 16], buf[at + 17]]) as usize;
                // 壊れた長さでは、読むのをやめる（fork した子では panic させない）。
                if len < 20 || at + len > n as usize {
                    break;
                }
                let name = buf[at + 19..at + len]
                    .split(|&b| b == 0)
                    .next()
                    .unwrap_or(&[]);
                at += len;
                let mut other: RawFd = 0;
                if name.is_empty() || !name.iter().all(u8::is_ascii_digit) {
                    continue;
                }
                for digit in name {
                    other = other
                        .saturating_mul(10)
                        .saturating_add(RawFd::from(digit - b'0'));
                }
                if other != keep && other != dir {
                    // SAFETY: 閉じるだけで、閉じたファイルは使わない。
                    unsafe { libc::close(other) };
                    closed = true;
                }
            }
        }
        if !closed {
            break;
        }
    }
    // SAFETY: 自分で開いたファイルを閉じる。
    unsafe { libc::close(dir) };
    true
}

fn lock(child: &Mutex<Child>) -> MutexGuard<'_, Child> {
    child.lock().unwrap_or_else(PoisonError::into_inner)
}

/// まだ終了していなければ、終了を頼む（SIGTERM）。終了していれば `false`。
fn terminate(child: &mut Child) -> bool {
    if !matches!(child.try_wait(), Ok(None)) {
        return false;
    }
    // SAFETY: ロックの中で、終了をまだ回収していない（`try_wait` が `None` を返した）自分の子を指すので、PID は再利用されて
    // いない。
    unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGTERM) };
    true
}

impl Drop for Process {
    fn drop(&mut self) {
        // 起動の期限を過ぎたら、辞書を書き出す猶予を待たない。
        if self.start.as_ref().is_some_and(|start| start.late()) {
            let mut child = self.child();
            if matches!(child.try_wait(), Ok(None)) {
                let _ = child.kill();
                let _ = child.wait();
            }
            return;
        }
        if !terminate(&mut self.child()) {
            return;
        }
        let deadline = Instant::now() + self.grace;
        while self.running() {
            if Instant::now() > deadline {
                let mut child = self.child();
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

/// まだ終了していなければ、強制的に終了させる（SIGKILL）。
fn kill(child: &Weak<Mutex<Child>>) {
    if let Some(child) = child.upgrade() {
        let mut child = lock(&child);
        // `try_wait` が終了を回収していなければ、PID は再利用されていない。
        if matches!(child.try_wait(), Ok(None)) {
            let _ = child.kill();
        }
    }
}

/// 終了を頼み、`limit` のうちに終了しなければ強制的に終了させる。fcitx5 が応答していなくても（SIGTERM は fcitx5 の
/// イベントループで処理される）、この時間で終わる。
fn stop_within(child: &Weak<Mutex<Child>>, limit: Duration) {
    let Some(strong) = child.upgrade() else {
        return;
    };
    if !terminate(&mut lock(&strong)) {
        return;
    }
    drop(strong);
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
        match child.upgrade() {
            Some(child) if matches!(lock(&child).try_wait(), Ok(None)) => {}
            // 終了したか、[`Process`] のドロップが後を引き受けた。
            _ => return,
        }
    }
    kill(child);
}

/// 応答を待っている途中でも、待っている呼び出しを戻す。終了した fcitx5 を待っていた呼び出しは D-Bus（`dbus-daemon`）から
/// エラーで返り、閉じた D-Bus を待っていた呼び出しも戻るので、ワーカーは [`CALL_TIMEOUT`] を待たずに次へ進める。
///
/// - `stop` が立ったら、fcitx5 に終了を頼み、[`STOP_TIMEOUT`] のうちに終わらなければ強制的に終了させる。続けて D-Bus にも
///   終了を頼み、[`BUS_STOP_TIMEOUT`] のうちに終わらなければ強制的に終了させる。D-Bus との接続（認証を含む）を待っている
///   呼び出しも、これで戻る。
/// - 起動を終える前に `start` の期限を過ぎたら、起動をあきらめて fcitx5 と D-Bus を強制的に終了させる。
///
/// 返した送信側をドロップすると（[`Fcitx`] をドロップすると）、見るのをやめる。
fn watch(
    daemon: &Process,
    fcitx: &Process,
    stop: Arc<AtomicBool>,
    start: Arc<Start>,
) -> std::io::Result<Sender<()>> {
    let (daemon, fcitx) = (Arc::downgrade(&daemon.child), Arc::downgrade(&fcitx.child));
    let (alive, dropped) = mpsc::channel::<()>();
    thread::Builder::new()
        .name("ime-stop".into())
        .spawn(move || {
            while let Err(RecvTimeoutError::Timeout) = dropped.recv_timeout(STOP_POLL) {
                if stop.load(Ordering::Relaxed) {
                    stop_within(&fcitx, STOP_TIMEOUT);
                    stop_within(&daemon, BUS_STOP_TIMEOUT);
                    return;
                }
                if start.expire() {
                    kill(&fcitx);
                    kill(&daemon);
                    return;
                }
            }
        })?;
    Ok(alive)
}

pub(crate) struct Fcitx {
    bus: Connection,
    messages: MessageIterator,
    context: OwnedObjectPath,
    /// 使っているエンジン。選べなかったときは空で、打鍵をどれも使わない。
    engine: String,
    preedit: Text,
    panel: Panel,
    /// 最後の呼び出しの間に `panel` が届いた。
    panel_changed: bool,
    /// 読み込んだページの候補（候補が無くても 1 ページある）と、fcitx5 が今見せているページ。
    pages: Vec<Vec<String>>,
    page: usize,
    /// 読み込んだ最後のページの後に、まだ候補がある。
    more: bool,
    /// ドロップすると、[`watch`] のスレッドが終わる。
    _watch: Sender<()>,
    // 宣言の順にドロップする。fcitx5 は、D-Bus より先に終了させる。
    _fcitx: Process,
    _daemon: Process,
}

impl Fcitx {
    /// 設定と辞書を `dir` に置く fcitx5 を起動する。`stop` が立つと、起動や応答を待っている途中でも fcitx5 を終了させ、
    /// 待っている呼び出しを `Err` で戻す。
    ///
    /// `lock` は、fcitx5 が終了するまで番のプロセスにも持たせる（[`share`]。[`crate::lock`] のロックは、開いたファイルを
    /// 閉じるまで外れない）。このアプリが落ちると fcitx5 は終了を頼まれて学習を書き出すので、書き出し終えて終了するまで、
    /// 次に起動したアプリにロックを取らせない。
    pub(crate) fn start(dir: &Path, stop: Arc<AtomicBool>, lock: Option<&File>) -> Result<Self> {
        let config = dir.join("fcitx5/config");
        os::write_file(&config.join("config"), CONFIG)?;
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty());
        let runtime = runtime.unwrap_or_else(|| "/tmp".into());
        // アドレスの読み取りも含めて、起動を待つ上限にする。
        let start = Start::new(Instant::now() + START_TIMEOUT);
        // 期限を過ぎたかドロップされたら、起動に失敗したことにする（ドロップで子を終了させ、期限を過ぎたときは待たずに強制的に
        // 終了させる）。応答を待っている呼び出しは、`watch` が子を終了させて期限のうちに戻す。
        let late = || {
            if stop.load(Ordering::Relaxed) {
                Err("the input method is stopping")
            } else if start.expire() {
                Err("fcitx5 did not start in time")
            } else {
                Ok(())
            }
        };
        let daemon = Process::spawn(
            Command::new("dbus-daemon")
                .args(["--session", "--nofork", "--nopidfile", "--print-address=1"])
                .arg(format!(
                    "--address=unix:tmpdir={}",
                    runtime.to_string_lossy()
                ))
                .stdout(Stdio::piped()),
            Some(start.clone()),
            BUS_STOP_TIMEOUT,
        )
        .map_err(|e| format!("dbus-daemon: {e}"))?;
        let stdout = daemon.child().stdout.take();
        let stdout = stdout.ok_or("dbus-daemon has no output")?;
        // アドレスを出さずに止まった dbus-daemon を待ち続けないよう、別のスレッドで読む。終了させれば、読み取りも終わる。
        let (sender, lines) = mpsc::channel();
        thread::Builder::new()
            .name("ime-dbus".into())
            .spawn(move || {
                let mut address = String::new();
                let read = BufReader::new(stdout).read_line(&mut address);
                let _ = sender.send(read.map(|_| address));
            })?;
        let address = loop {
            match lines.recv_timeout(STOP_POLL) {
                Ok(read) => break read?,
                Err(RecvTimeoutError::Timeout) => late()?,
                Err(RecvTimeoutError::Disconnected) => {
                    return Err("dbus-daemon did not print its address".into());
                }
            }
        };
        let address = address.trim();
        let mut command = Command::new("fcitx5");
        command
            .args(["-D", "--keep", "--disable", DISABLED])
            .env("DBUS_SESSION_BUS_ADDRESS", address)
            .env("FCITX_CONFIG_HOME", &config)
            .env("FCITX_DATA_HOME", dir.join("fcitx5/data"))
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .stdout(Stdio::null());
        if let Some(lock) = lock {
            share(&mut command, lock);
        }
        let fcitx = Process::spawn(&mut command, Some(start.clone()), STOP_TIMEOUT)
            .map_err(|e| format!("fcitx5: {e}"))?;
        let watching = watch(&daemon, &fcitx, stop.clone(), start.clone())?;
        // `watch` が子を終了させて呼び出しが戻ったときは、呼び出しのエラーではなく、その理由を返す。
        type Error = Box<dyn std::error::Error + Send + Sync>;
        let why = |e: Error| -> Error {
            match late() {
                Err(late) => late.into(),
                Ok(()) => e,
            }
        };
        let bus = Builder::address(address)?
            .method_timeout(CALL_TIMEOUT)
            // 受け取り手が待っていない間に届くシグナルで、受信が止まらないようにする。
            .max_queued(1024)
            .build()
            .map_err(|e| why(e.into()))?;
        let names = DBusProxy::new(&bus)?;
        while !names
            .name_has_owner(SERVICE.try_into()?)
            .map_err(|e| why(e.into()))?
        {
            if !fcitx.running() {
                return Err("fcitx5 did not start".into());
            }
            late()?;
            thread::sleep(Duration::from_millis(10));
        }
        late()?;
        let messages = MessageIterator::from(&bus);
        let program = [("program", os::app().id), ("display", os::app().id)];
        let reply = bus
            .call_method(
                Some(SERVICE),
                METHODS.0,
                Some(METHODS.1),
                "CreateInputContext",
                &(&program[..],),
            )
            .map_err(|e| why(e.into()))?;
        let (context, _): (OwnedObjectPath, Vec<u8>) = reply.body().deserialize()?;
        late()?;
        let mut this = Self {
            bus,
            messages,
            context,
            engine: String::new(),
            preedit: Text::new(),
            panel: Panel::default(),
            panel_changed: false,
            pages: vec![Vec::new()],
            page: 0,
            more: false,
            _watch: watching,
            _fcitx: fcitx,
            _daemon: daemon,
        };
        this.call("SetCapability", &(CAPABILITIES,)).map_err(why)?;
        late()?;
        this.call("FocusIn", &()).map_err(why)?;
        late()?;
        // 見張りのスレッドが先に期限切れを決めていたら、終了させた fcitx5 を返さない。
        if !start.finish() {
            return Err("fcitx5 did not start in time".into());
        }
        Ok(this)
    }

    fn control<B: Serialize + DynamicType>(&mut self, method: &str, body: &B) -> Result<Message> {
        let (path, interface) = CONTROLLER;
        let reply = self
            .bus
            .call_method(Some(SERVICE), path, Some(interface), method, body)?;
        // 届いたメッセージはキューにもたまり、あふれると受信が止まるので、この返答まで取り出す。
        let serial = reply.header().reply_serial();
        loop {
            let message = self.messages.next().ok_or("the bus closed")??;
            let header = message.header();
            match header.message_type() {
                Type::Signal => self.signal(&message, &mut String::new())?,
                Type::MethodReturn if header.reply_serial() == serial => return Ok(reply),
                _ => {}
            }
        }
    }

    /// 入力コンテキストのメソッドを呼び、その結果がすべて届くまで待つ。確定した文字列と、fcitx5 が打鍵を使ったかを返す。
    ///
    /// 候補の表示は、メソッドの返答の後にシグナルで届く。fcitx5 は、表示の更新を次の呼び出しより先に処理するため、何もしない
    /// メソッドをもう一度呼び、その返答までに届いたメッセージを受信した順に処理すれば、結果が揃う。
    fn call<B: Serialize + DynamicType>(
        &mut self,
        method: &str,
        body: &B,
    ) -> Result<(String, bool)> {
        let reply =
            self.bus
                .call_method(Some(SERVICE), &self.context, Some(CONTEXT), method, body)?;
        let (path, interface) = METHODS;
        let last = match self
            .bus
            .call_method(Some(SERVICE), path, Some(interface), "Version", &())
        {
            Ok(last) => last,
            // 打鍵の返答は届いている。表示は揃わないが、確定した文字列と打鍵を使ったかは返す。
            Err(e) if method == "ProcessKeyEventBatch" => {
                logger::warn!("fcitx5 stopped after answering a key", error = e);
                let mut commit = String::new();
                let (used, preedit) = key_reply(&reply, &mut commit)?;
                let preedit = preedit.map(|text| text.into_iter().map(|(t, _)| t).collect());
                return Err(Interrupted {
                    commit,
                    used,
                    preedit,
                }
                .into());
            }
            Err(e) => return Err(e.into()),
        };
        let (reply, last) = (reply.header().reply_serial(), last.header().reply_serial());
        self.panel_changed = false;
        let (mut commit, mut used) = (String::new(), false);
        loop {
            let message = self.messages.next().ok_or("the bus closed")??;
            let header = message.header();
            match header.message_type() {
                Type::Signal => self.signal(&message, &mut commit)?,
                Type::MethodReturn if header.reply_serial() == last => break,
                Type::MethodReturn
                    if header.reply_serial() == reply && method == "ProcessKeyEventBatch" =>
                {
                    let (consumed, preedit) = key_reply(&message, &mut commit)?;
                    used = consumed;
                    if let Some(preedit) = preedit {
                        self.preedit = preedit;
                    }
                }
                _ => {}
            }
        }
        Ok((commit, used))
    }

    fn signal(&mut self, message: &Message, commit: &mut String) -> Result<()> {
        let header = message.header();
        if header.path().map(|p| p.as_str()) != Some(self.context.as_str()) {
            return Ok(());
        }
        let body = message.body();
        match header.member().map(|m| m.as_str()) {
            Some("CommitString") => commit.push_str(&body.deserialize::<String>()?),
            Some("UpdateFormattedPreedit") => self.preedit = body.deserialize::<(Text, i32)>()?.0,
            Some("UpdateClientSideUI") => {
                self.panel = body.deserialize()?;
                self.panel_changed = true;
            }
            _ => {}
        }
        Ok(())
    }

    /// 届いている表示を、新しい候補の一覧の 1 ページ目にする。
    fn restart_pages(&mut self) {
        self.pages = vec![candidates(&self.panel)];
        self.page = 0;
        self.more = self.panel.8;
    }

    /// 打鍵 `key` の後に届いた表示を、候補の一覧に反映する。選んでいる候補が前後のページへ移っただけなら、読み込んだページを
    /// 残す。そうでなければ、新しい候補の一覧として読みなおす。
    fn follow_page(&mut self, key: Key) {
        let shown = candidates(&self.panel);
        let known = self.pages.iter().position(|page| *page == shown);
        let forward = matches!(
            key.keysym,
            keysym::SPACE | keysym::DOWN | keysym::TAB | keysym::PAGE_DOWN
        );
        if let Some(page) = known.filter(|_| !shown.is_empty()) {
            self.page = page;
        } else if forward && self.panel.7 && self.page + 1 == self.pages.len() {
            self.pages.push(shown);
            self.page += 1;
            self.more = self.panel.8;
        } else {
            self.restart_pages();
        }
    }

    /// `page` 番目のページを fcitx5 に表示させる。
    fn turn(&mut self, page: usize) -> Result<()> {
        while self.page != page {
            let forward = self.page < page;
            self.call(if forward { "NextPage" } else { "PrevPage" }, &())?;
            if !self.panel_changed {
                return Err("the candidate page did not change".into());
            }
            self.page = if forward {
                self.page + 1
            } else {
                self.page - 1
            };
        }
        Ok(())
    }

    fn state(&self) -> State {
        // 変換中の文字列を、入力欄ではなく候補の窓に出すエンジンもある。
        let preedit = if self.preedit.is_empty() {
            &self.panel.0
        } else {
            &self.preedit
        };
        let before: usize = self.pages[..self.page].iter().map(Vec::len).sum();
        State {
            preedit: preedit
                .iter()
                .filter(|(text, _)| !text.is_empty())
                .map(|(text, format)| Segment {
                    text: text.clone(),
                    focused: format & HIGHLIGHT != 0,
                })
                .collect(),
            candidates: self.pages.concat(),
            // 候補が無いときも、位置は 0 で届く。
            selected: usize::try_from(self.panel.5)
                .ok()
                .filter(|&i| i < self.pages[self.page].len())
                .map(|i| before + i),
            more: self.more,
        }
    }

    fn press(&mut self, key: Key) -> Result<(String, bool)> {
        let state = u32::from(key.shift)
            | u32::from(key.control) << 2
            | u32::from(key.alt) << 3
            | u32::from(key.super_key) << 6;
        // キーコードは 0 にする。渡すと、fcitx5 が自分の配列で文字に直すことがある。
        self.call(
            "ProcessKeyEventBatch",
            &(key.keysym, 0u32, state, false, 0u32),
        )
    }
}

/// `ProcessKeyEventBatch` の返答を読む。確定した文字列を `commit` に足し、打鍵を使ったかと、返答に含まれていた
/// 変換中の文字列を返す。
fn key_reply(message: &Message, commit: &mut String) -> Result<(bool, Option<Text>)> {
    let (events, mut used): (Vec<(u32, OwnedValue)>, bool) = message.body().deserialize()?;
    let mut preedit = None;
    for (kind, value) in events {
        match kind {
            0 => commit.push_str(&String::try_from(value)?),
            1 => preedit = Some(<(Text, i32)>::try_from(value)?.0),
            // 打ったキーをエンジンがアプリへ渡し直した。使わなかった打鍵として扱う。
            2 => used = false,
            _ => {}
        }
    }
    Ok((used, preedit))
}

/// 候補の文字列。番号（`1.`）は、押して選ぶので使わない。
fn candidates(panel: &Panel) -> Vec<String> {
    panel.4.iter().map(|(_, t)| t.trim().to_owned()).collect()
}

/// fcitx の言語（`zh_CN`）を、画面で使う言語のコードにする。言語を決めていないエンジンは `None`。
fn language(code: &str) -> Option<String> {
    Some(match code {
        "zh_CN" | "zh_SG" | "zh" => "zh-Hans".into(),
        "zh_TW" | "zh_HK" | "zh_MO" => "zh-Hant".into(),
        _ => {
            let language = code.split(['_', '-', '@', '.']).next()?;
            let known = !language.is_empty() && language.chars().all(|c| c.is_ascii_lowercase());
            known.then(|| language.to_owned())?
        }
    })
}

impl Backend for Fcitx {
    fn engines(&mut self) -> Result<Vec<Engine>> {
        type Entry = (String, String, String, String, String, String, bool);
        let reply = self.control("AvailableInputMethods", &())?;
        let entries: Vec<Entry> = reply.body().deserialize()?;
        Ok(entries
            .into_iter()
            // `keyboard-*` は配列だけの項目で、変換しない。
            .filter(|(id, ..)| !id.starts_with("keyboard-"))
            .filter_map(|(id, name, native, _, _, code, _)| {
                Some(Engine {
                    id,
                    name: if native.is_empty() { name } else { native },
                    language: language(&code)?,
                })
            })
            .collect())
    }

    fn begin(&mut self, engine: &str) -> Result<()> {
        if self.engine != engine {
            let group = self.control("CurrentInputMethodGroup", &())?;
            let group: String = group.body().deserialize()?;
            let items = [("keyboard-us", ""), (engine, "")];
            self.control("SetInputMethodGroupInfo", &(group, "us", &items[..]))?;
            self.control("SetCurrentIM", &(engine,))?;
            let current = self.control("CurrentInputMethod", &())?;
            let current: String = current.body().deserialize()?;
            self.engine = if current == engine {
                current
            } else {
                logger::warn!("the input method engine is missing", engine = engine);
                String::new()
            };
        }
        self.end()
    }

    fn key(&mut self, key: Key) -> Result<Outcome> {
        if self.engine.is_empty() {
            return Ok(Outcome::default());
        }
        let (commit, used) = self.press(key)?;
        if self.panel_changed {
            self.follow_page(key);
        }
        Ok(Outcome {
            commit,
            used,
            state: self.state(),
        })
    }

    fn select(&mut self, index: usize) -> Result<Outcome> {
        let (mut page, mut at) = (0, index);
        while let Some(candidates) = self.pages.get(page)
            && at >= candidates.len()
        {
            at -= candidates.len();
            page += 1;
        }
        let mut commit = String::new();
        // 画面が古い一覧を見せている間に選ばれた、今は無い候補は選ばない。
        if page < self.pages.len() {
            self.turn(page)?;
            commit = self.call("SelectCandidate", &(at as i32,))?.0;
            // mozc は、候補を選んでも変換中のままにする。文節が 1 つなら、ほかに選ぶものは無いので確定する。
            if self.engine == "mozc" && commit.is_empty() && self.state().preedit.len() == 1 {
                let enter = Key {
                    keysym: keysym::RETURN,
                    ..Key::default()
                };
                commit = self.press(enter)?.0;
            }
            self.restart_pages();
        }
        Ok(Outcome {
            commit,
            used: true,
            state: self.state(),
        })
    }

    fn more(&mut self) -> Result<Outcome> {
        if self.more {
            let (page, selected) = (self.page, self.panel.5);
            self.turn(self.pages.len() - 1)?;
            self.call("NextPage", &())?;
            if self.panel_changed {
                self.pages.push(candidates(&self.panel));
                self.page += 1;
            }
            self.more = self.panel_changed && self.panel.8;
            // ページを送ると、選んでいる候補をそのページの先頭に変えるエンジンがある（mozc、拼音）。読む前に選んでいた
            // 候補へ、エンジンの選択も戻す。mozc は自分のキー（↓）で、ほかは fcitx5 の候補を移すキー（Tab）で動かす。
            self.turn(page)?;
            let next = match self.engine.as_str() {
                "mozc" => keysym::DOWN,
                _ => keysym::TAB,
            };
            while self.panel.5 < selected {
                let before = self.panel.5;
                self.press(Key {
                    keysym: next,
                    ..Key::default()
                })?;
                if self.panel.5 <= before {
                    break;
                }
            }
        }
        Ok(Outcome {
            commit: String::new(),
            used: true,
            state: self.state(),
        })
    }

    fn poll(&mut self) -> Result<Option<Outcome>> {
        let before = self.state();
        // 同じ設定を渡す呼び出しは何も変えないので、その返答までに届いていたシグナルだけを受け取れる。
        let (commit, _) = self.call("SetCapability", &(CAPABILITIES,))?;
        if self.panel_changed {
            self.follow_page(Key::default());
        }
        let state = self.state();
        Ok((!commit.is_empty() || state != before).then_some(Outcome {
            commit,
            used: true,
            state,
        }))
    }

    fn end(&mut self) -> Result<()> {
        self.call("Reset", &())?;
        self.preedit.clear();
        self.panel = Panel::default();
        self.restart_pages();
        Ok(())
    }
}

#[cfg(test)]
mod tests;
