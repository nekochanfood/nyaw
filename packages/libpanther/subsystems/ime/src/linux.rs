//! Linux: fcitx5 と D-Bus で話す。デスクトップの fcitx5 には接続しない。接続すると、変換エンジンの選択と変換中の状態を
//! ほかのアプリと共有してしまい、デスクトップ側の入力が変わるためである。このアプリ専用の D-Bus（`dbus-daemon`）と
//! fcitx5 を起動し、設定と辞書も専用の場所に置く。

use std::{
    collections::HashMap,
    fs::File,
    io::{BufRead, BufReader},
    os::{
        fd::{AsRawFd, RawFd},
        unix::process::CommandExt,
    },
    path::{Path, PathBuf},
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
    MatchRule, Message,
    blocking::{Connection, MessageIterator, connection::Builder, fdo::DBusProxy},
    export::serde::Serialize,
    fdo::RequestNameFlags,
    message::Type,
    zvariant::{DynamicType, OwnedObjectPath, OwnedValue, Value},
};

use super::{
    Backend, Choice, Dictionary, Engine, Interrupted, Key, Learning, Mode, OFF, ON, Outcome,
    Reading, Registered, Result, Segment, Settings, State, Store, Word, keysym, letters,
};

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
/// 終了を要求してから、強制的に終了させるまでの時間。fcitx5 は終了するときに辞書を書き出す。
const STOP_TIMEOUT: Duration = Duration::from_secs(2);
/// fcitx5 を終了させた後、D-Bus（`dbus-daemon`）を強制的に終了させるまでの時間。D-Bus は書き出すものを持たない。fcitx5 の
/// [`STOP_TIMEOUT`] と合わせて、[`Ime`](super::Ime) の待つ3秒に収める。
const BUS_STOP_TIMEOUT: Duration = Duration::from_millis(500);
/// 起動を待つ間と、応答を待つ呼び出しの間に、[`Ime`](super::Ime) のドロップ（`stop`）と起動の期限を見る間隔。
const STOP_POLL: Duration = Duration::from_millis(20);

/// fcitx5 に伝える、このアプリができること（fcitx の `CapabilityFlag`）。変換中の文字列（書式付き）と候補を自分で表示し、
/// キー入力の結果をキー入力の返答の中で受け取る。
const CAPABILITIES: u64 = 1 << 1 | 1 << 4 | 1 << 37 | 1 << 39;
/// 打った字を覚えないよう求める（fcitx の `CapabilityFlag::Sensitive`）。
const SENSITIVE: u64 = 1 << 36;
/// 変換の対象になっている文節の書式（fcitx の `TextFormatFlag::HighLight`）。
const HIGHLIGHT: i32 = 1 << 4;

/// 入力モードを受け取るために、専用の D-Bus の中で名乗る名前。fcitx5 の `kimpanel` は、この名前の持ち主がいるときだけ、
/// 使っているエンジンの様子を [`STATUS`] から通知する。候補の表示は、今までどおり入力コンテキストに届く。
const PANEL: &str = "org.kde.impanel";
const STATUS: (&str, &str) = ("/kimpanel", "org.kde.kimpanel.inputmethod");

/// 候補の字と説明を分けたまま通知する fcitx5 のアドオン（`fcitx/panther.cpp`）。`build.rs` が実行ファイルの隣に置く。
/// fcitx5 は字と説明をつなげて送るので、このアドオンが無ければ、説明は字と一緒に出る。
const ADDON: &str = "fcitx5-panther";
/// アドオンが通知するシグナル（候補ごとに字、説明、間に空白を挟むか）。
const CANDIDATES: (&str, &str) = ("/candidates", "panther.Candidates");

/// 使わないアドオン。表示とほかのアプリの入力の受け付けは要らない。`cloudpinyin` は、打った字を外部のサーバーへ送る。
/// 変換エンジンはユーザーが入れたものを使うので、使うものではなく使わないものを並べる。
const DISABLED: &str = "classicui,clipboard,cloudpinyin,fcitx4frontend,ibusfrontend,imselector,\
notificationitem,notifications,virtualkeyboard,wayland,waylandim,xcb,xim";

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

/// fcitx5 が自分で出す候補のウィンドウや、使わないアドオンの設定。このアプリの表示は変わらないので、好みの項目に出さない。
const HIDDEN: [&str; 18] = [
    "BackspaceBehaviorOnPrediction",
    "Candidate Layout",
    "CandidateLayout",
    "CandidateLayoutHint",
    "CloudPinyinAnimation",
    "CloudPinyinEnabled",
    "ExpandMode",
    "InputState",
    "Interface",
    "KeepCloudPinyinPlaceHolder",
    "ModifySurroundingText",
    "PreeditCursorPositionAtBeginning",
    "PreeditMode",
    "ShowShuangpinMode",
    "SurroundingText",
    "SwitchInputMethodBehavior",
    "UseKeypadAsSelection",
    "Vertical",
];

/// 辞書と学習した内容を、ホームフォルダーの決まった場所に置くエンジン。デスクトップのほかのアプリと共有する。
const SHARED: [&str; 4] = ["anthy", "chewing", "meltype", "mozc"];

/// 設定の保存先からの、fcitx5 のデータの置き場。
const DATA: &str = "fcitx5/data";

type Text = Vec<(String, i32)>;
/// アドオンが通知する候補: 字、説明、間に空白を挟むか。
type Shown = (String, String, bool);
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

/// 起動の結果。ワーカー（[`Fcitx::start`]）と監視スレッド（[`watch`]）のうち、先に決めた方だけが起動中から変える。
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

/// 起動したプロセス。ドロップすると終了させる。終了を要求するスレッド（[`watch`]）と共有する。
struct Process {
    child: Arc<Mutex<Child>>,
    /// 起動の期限を過ぎて失敗したら、終了を要求せずに強制的に終了させる。
    start: Option<Arc<Start>>,
    /// ドロップで終了を要求してから、強制的に終了させるまでの時間。
    grace: Duration,
}

impl Process {
    /// `command` を起動する。このアプリが落ちたときは、カーネルが終了させる。ドロップでは終了を要求し、`grace` のうちに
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
/// （`/proc/self/fd`）を読んで閉じる。一覧も読めなければ、番号の順に1つずつ閉じる。
///
/// # Safety
///
/// ほかのスレッドの無い、fork した子で呼ぶ。
unsafe fn close_except(fd: RawFd) {
    let fd = fd as libc::c_uint;
    // SAFETY: 引数は数だけで、メモリーを渡さない。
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

/// `keep` のほかのファイルを、番号の順に1つずつ閉じる。番号は、開ける数の上限と、Linux が既定で許す番号の上限
/// （`fs.nr_open` の既定の1048576）の大きい方まで試す。上限を下げても、それより大きい番号のファイルは開いたままのためである。
///
/// # Safety
///
/// ほかのスレッドの無い、fork した子で呼ぶ。
unsafe fn close_numbered(keep: RawFd) {
    const NR_OPEN: libc::rlim_t = 1 << 20;
    // SAFETY: `rlimit` は、すべて0でも正しい値で、`getrlimit` が書き込む。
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
/// ほかのスレッドの無い、fork した子で呼ぶ。非同期シグナル安全なシステムコールだけを呼び、メモリーを確保しない。
unsafe fn close_listed(keep: RawFd) -> bool {
    // SAFETY: 終端の0を持つ文字列を渡す。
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
    // 読みながら閉じると一覧が変わるので、閉じるものが無くなるまで、初めから再読み込みする。
    loop {
        // SAFETY: 引数は数だけで、メモリーを渡さない。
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
            // `linux_dirent64` は、長さ（16バイト目から2バイト）、種類（18バイト目）、名前（19バイト目から、0で終わる）。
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

/// まだ終了していなければ、終了を要求する（SIGTERM）。終了していれば `false`。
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

/// 終了を要求し、`limit` のうちに終了しなければ強制的に終了させる。fcitx5 が応答していなくても（SIGTERM は fcitx5 の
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
/// - `stop` が立ったら、fcitx5 に終了を要求し、[`STOP_TIMEOUT`] のうちに終わらなければ強制的に終了させる。続けて D-Bus にも
///   終了を要求し、[`BUS_STOP_TIMEOUT`] のうちに終わらなければ強制的に終了させる。D-Bus との接続（認証を含む）を待っている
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

/// `lock` は、学習した内容の保存先のロック（`crate::lock`）。fcitx5 にも引き継ぎ、アプリが落ちても fcitx5 が学習を書き出し
/// 終えるまでロックを残す。
pub(crate) fn backend(dir: &Path, stop: &Arc<AtomicBool>, lock: &File) -> Result<Box<dyn Backend>> {
    Ok(Box::new(Fcitx::start(dir, stop.clone(), Some(lock))?))
}

/// 単語を登録できるのは拼音だけ（双拼と共有する）。ほかのエンジンには、共通の登録の方法が無い。
pub(crate) fn dictionary(engine: &str) -> Option<(&'static str, Dictionary)> {
    let dictionary = Dictionary {
        reading: Reading::Letters,
        kinds: Vec::new(),
        words: Vec::new(),
    };
    PINYIN.contains(&engine).then_some(("pinyin", dictionary))
}

/// 保存先（[`DATA`]）に、学習した内容だけを置くフォルダーを持つエンジン。
const OWN_DATA: [&str; 3] = ["kkc", "pinyin", "skk"];

/// 辞書と学習した内容を共有するエンジン。
const PINYIN: [&str; 2] = ["pinyin", "shuangpin"];

pub(crate) fn learned_together(engine: &str) -> bool {
    PINYIN.contains(&engine)
}

pub(crate) fn learning(dir: &Path, engine: &str) -> Learning {
    // 学習した内容は、エンジンが終了するまで書かれないことがある。学習すると分かっているものは、まだ無くても消せるようにする。
    if SHARED.contains(&engine) {
        Learning::Shared
    } else if ["kkc", "pinyin", "rime", "shuangpin", "skk"].contains(&engine)
        || learned(dir, Some(engine)).is_ok_and(|learned| learned.iter().any(|p| p.exists()))
    {
        Learning::Own
    } else {
        Learning::Unknown
    }
}

/// `engine`（`None` ならすべてのエンジン）が学習した内容の置き場。`dir` は設定の保存先。
/// 置き場を調べられなければ `Err`（消し残しを、消せたことにしない）。
pub(crate) fn learned(dir: &Path, engine: Option<&str>) -> Result<Vec<PathBuf>> {
    let data = dir.join(DATA);
    Ok(match engine {
        None => vec![data],
        Some("shuangpin") => vec![data.join("pinyin")],
        // 入力方式ごとの辞書（`build`）は、再生成するのに時間がかかるので残す。
        Some("rime") => {
            let files = match std::fs::read_dir(data.join("rime")) {
                Ok(files) => files,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
                Err(e) => return Err(e.into()),
            };
            let mut paths = Vec::new();
            for file in files {
                let path = file?.path();
                if path.extension().is_some_and(|e| e == "userdb") || path.ends_with("sync") {
                    paths.push(path);
                }
            }
            paths
        }
        // 名前は呼び出し側が選ぶので、保存先の外や、ほかのエンジンの置き場（`table` など）を指す名前は断る。
        Some(engine)
            if engine.is_empty()
                || engine == "table"
                || !engine
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') =>
        {
            return Err(format!("{engine:?} is not an engine that learns").into());
        }
        // 自分の置き場を持つエンジン。
        Some(engine) if OWN_DATA.contains(&engine) => vec![data.join(engine)],
        // 表形式のエンジン（五筆など）は、`table` にエンジンごとのファイルを置く。保存先の中のほかのもの（句読点の設定など）は、
        // エンジンの名前と同じでも消さない。
        Some(engine) => vec![
            data.join(format!("table/{engine}.history")),
            data.join(format!("table/{engine}.user.dict")),
        ],
    })
}

/// 設定の項目: ID、型、名前、既定値、補足（選べる値など）。
type Field = (String, String, String, OwnedValue, Fields);
type Fields = HashMap<String, OwnedValue>;

fn fields(value: &OwnedValue) -> Fields {
    value
        .try_clone()
        .ok()
        .and_then(|v| v.try_into().ok())
        .unwrap_or_default()
}

fn string(value: &OwnedValue) -> Option<String> {
    Some(value.downcast_ref::<&str>().ok()?.to_owned())
}

/// `GetConfig` の値 `values` と、その説明の `name` の部分から、オンとオフの項目と、値を選ぶ項目を取り出す。入れ子の設定
/// （Anthy など）の ID は `/` でつなぐ。
fn choices(values: &Fields, types: &[(String, Vec<Field>)], name: &str, path: &str) -> Vec<Choice> {
    let described = types.iter().filter(|(n, _)| n == name);
    let shown = described
        .flat_map(|(_, fields)| fields)
        .filter(|(id, ..)| !HIDDEN.contains(&id.as_str()));
    shown
        .flat_map(|(id, kind, label, default, notes)| {
            let value = values.get(id).unwrap_or(default);
            if types.iter().any(|(n, _)| n == kind) && kind != name {
                return choices(&fields(value), types, kind, &format!("{path}{id}/"));
            }
            // 選べる値は、0から始まる番号をキーにして並ぶ。
            let list = |note| {
                let list = notes.get(note).map(fields).unwrap_or_default();
                let items = (0..).map_while(|i: usize| string(list.get(&i.to_string())?));
                items.collect::<Vec<_>>()
            };
            let ids = list("Enum");
            if kind != "Boolean" && ids.is_empty() {
                return Vec::new();
            }
            let names = list("EnumI18n");
            let named = ids.into_iter().enumerate();
            vec![Choice {
                id: format!("{path}{id}"),
                name: label.clone(),
                value: string(value).unwrap_or_default(),
                values: named
                    .map(|(i, id)| (id.clone(), names.get(i).cloned().unwrap_or(id)))
                    .collect(),
            }]
        })
        .collect()
}

pub(crate) struct Fcitx {
    /// 設定の保存先。
    dir: PathBuf,
    /// 登録した単語を、拼音の辞書に書き出せた。書けなければ、登録や削除が fcitx5 に届いていないので、拼音と双拼の設定を
    /// `failed` にする。
    phrases: bool,
    bus: Connection,
    messages: MessageIterator,
    context: OwnedObjectPath,
    /// 使っているエンジン。選べなかったときは空で、キー入力をどれも使わない。
    engine: String,
    /// fcitx5 に伝えてある [`CAPABILITIES`]。覚えない入力では [`SENSITIVE`] も付ける。
    capabilities: u64,
    preedit: Text,
    /// `preedit` の中のカーソルの位置（バイト単位）。無ければ負。
    cursor: i32,
    mode: Option<Mode>,
    panel: Panel,
    /// アドオンが最後に通知した候補（[`candidates`]）。
    words: Vec<Shown>,
    /// 最後の呼び出しの間に `panel` が届いた。
    panel_changed: bool,
    /// 設定などを調べる呼び出しの間に届いた、確定した文字列と、表示の変化。まだ返していないので、次の呼び出しで返す。
    late: String,
    late_changed: bool,
    late_panel: bool,
    /// 読み込んだページの候補（候補が無くても1ページある）と、fcitx5 が今見せているページ。
    pages: Vec<Vec<(String, String)>>,
    page: usize,
    /// 読み込んだ最後のページの後に、まだ候補がある。
    more: bool,
    /// ドロップすると、[`watch`] のスレッドが終わる。
    _watch: Sender<()>,
    // 宣言の順にドロップする。fcitx5 は、D-Bus より先に終了させる。
    _fcitx: Process,
    _daemon: Process,
}

/// `word` を、`key` の辞書に書けるか。書けない単語は、登録するときに断る。
pub(crate) fn writable(key: &str, word: &Word) -> bool {
    // fcitx5 は引用符を外した後、`#` で始まる字を動的な句として読み、`#` を外して `$` の変数を展開する。`$` を含むと元の字の
    // まま残せないので、拼音の辞書には書けない。
    key != "pinyin" || !(word.text.starts_with('#') && word.text.contains('$'))
}

/// fcitx5 の拼音の辞書（`customphrase`）の1行。書けない単語（[`writable`]）は `None`。
fn custom_phrase(word: &Word) -> Option<String> {
    if !writable("pinyin", word) {
        logger::warn!("a word starting with # and containing $ cannot be written for fcitx5");
        return None;
    }
    // `#` で始まる単語は `#` をもう1つ付けて、fcitx5 に外された後に元の字が残るようにする。
    let text = match word.text.starts_with('#') {
        true => format!("#{}", word.text),
        false => word.text.clone(),
    };
    // 先頭の字で特別な意味になることがあるので、いつも引用符で囲む。
    let text = text.replace('\\', "\\\\").replace('"', "\\\"");
    Some(format!("{},1=\"{text}\"\n", word.reading))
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
        let store = Store::load_or_default(dir);
        let phrases = store.words("pinyin").iter();
        let phrases = phrases.filter_map(custom_phrase);
        // 書けなくても、拼音の辞書を使わないエンジンは使えるので起動する。拼音と双拼の設定で通知する。
        let phrases = os::replace_private_file(
            &dir.join(DATA).join("pinyin/customphrase"),
            phrases.collect::<String>(),
        )
        .inspect_err(|e| logger::warn!("cannot write the pinyin dictionary for fcitx5", error = e))
        .is_ok();
        // 書けなくても、説明が字と一緒に出るだけなので起動する。
        if let Err(e) = place_addon(&dir.join(DATA)) {
            logger::warn!("cannot place the candidate addon for fcitx5", error = e);
        }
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
        // アドレスを出さずに止まった `dbus-daemon` を待ち続けないよう、別のスレッドで読む。終了させれば、読み取りも終わる。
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
            .env("FCITX_DATA_HOME", dir.join(DATA))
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
        names
            .request_name(PANEL.try_into()?, RequestNameFlags::DoNotQueue.into())
            .map_err(|e| why(e.into()))?;
        let status = MatchRule::builder()
            .msg_type(Type::Signal)
            .path(STATUS.0)?
            .interface(STATUS.1)?
            .member("UpdateProperty")?
            .build();
        names.add_match_rule(status).map_err(|e| why(e.into()))?;
        let words = MatchRule::builder()
            .msg_type(Type::Signal)
            .path(CANDIDATES.0)?
            .interface(CANDIDATES.1)?
            .member("Update")?
            .build();
        names.add_match_rule(words).map_err(|e| why(e.into()))?;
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
            dir: dir.into(),
            phrases,
            bus,
            messages,
            context,
            engine: String::new(),
            capabilities: CAPABILITIES,
            preedit: Text::new(),
            cursor: -1,
            mode: None,
            panel: Panel::default(),
            words: Vec::new(),
            panel_changed: false,
            late: String::new(),
            late_changed: false,
            late_panel: false,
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
        // fcitx5 は好みを保存できなかったことを知らせないので、変えた好みは `settings.json` にも保存してあり、起動のたびに
        // 渡し直す。渡せない好み（外したエンジンのもの）は飛ばす。
        for (engine, id, value) in store.options() {
            if let Err(e) = this.configure(engine, id, value) {
                logger::warn!(
                    "cannot restore an input method preference",
                    engine = engine,
                    id = id,
                    error = e
                );
            }
            late()?;
        }
        // 監視スレッドが先に期限切れを決めていたら、終了させた fcitx5 を返さない。
        if !start.finish() {
            return Err("fcitx5 did not start in time".into());
        }
        Ok(this)
    }

    /// `engine` の好み `id`（入れ子の項目は `/` でつなぐ）を `value` にする。渡さなかった項目は、今の値のままになる。
    fn configure(&mut self, engine: &str, id: &str, value: &str) -> Result<()> {
        let value = id.rsplit('/').fold(Value::from(value), |value, id| {
            Value::from(HashMap::from([(id, value)]))
        });
        self.control("SetConfig", &(config_uri(engine), value))?;
        Ok(())
    }

    fn control<B: Serialize + DynamicType>(&mut self, method: &str, body: &B) -> Result<Message> {
        let (path, interface) = CONTROLLER;
        let reply = self
            .bus
            .call_method(Some(SERVICE), path, Some(interface), method, body)?;
        // 届いたメッセージはキューにもたまり、あふれると受信が止まるので、この返答まで取り出す。その間に届いた変化は、
        // 捨てずに次の呼び出しで返す。
        let serial = reply.header().reply_serial();
        let before = self.state();
        let panel_changed = std::mem::replace(&mut self.panel_changed, false);
        let mut late = std::mem::take(&mut self.late);
        let received = loop {
            let message = match self.messages.next().ok_or("the bus closed") {
                Ok(Ok(message)) => message,
                Ok(Err(e)) => break Err(e.into()),
                Err(e) => break Err(e.into()),
            };
            let header = message.header();
            match header.message_type() {
                Type::Signal => {
                    if let Err(e) = self.signal(&message, &mut late) {
                        break Err(e);
                    }
                }
                Type::MethodReturn if header.reply_serial() == serial => break Ok(reply),
                _ => {}
            }
        };
        self.late = late;
        self.late_changed |= self.state() != before;
        self.late_panel |= std::mem::replace(&mut self.panel_changed, panel_changed);
        received
    }

    /// 入力コンテキストのメソッドを呼び、その結果がすべて届くまで待つ。確定した文字列と、fcitx5 がキー入力を使ったかを返す。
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
            // キー入力の返答は届いている。表示は揃わないが、確定した文字列とキー入力を使ったかは返す。
            Err(e) if method == "ProcessKeyEventBatch" => {
                logger::warn!("fcitx5 stopped after answering a key", error = e);
                // 前の呼び出しの間に届いて、まだ返していない確定も、キー入力の結果より先に返す。
                let mut commit = std::mem::take(&mut self.late);
                let (used, preedit) = key_reply(&reply, &mut commit)?;
                let preedit = preedit.map(|(text, _)| text.into_iter().map(|(t, _)| t).collect());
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
        // 前の呼び出しの間に届いて、まだ返していない変化も、この呼び出しの結果にする。
        self.late_changed = false;
        self.panel_changed = std::mem::take(&mut self.late_panel);
        let (mut commit, mut used) = (std::mem::take(&mut self.late), false);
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
                        (self.preedit, self.cursor) = preedit;
                    }
                }
                _ => {}
            }
        }
        Ok((commit, used))
    }

    fn signal(&mut self, message: &Message, commit: &mut String) -> Result<()> {
        let header = message.header();
        if header.path().map(|p| p.as_str()) == Some(STATUS.0) {
            if let Ok(status) = message.body().deserialize::<String>() {
                self.mode = mode(&status, self.mode);
            }
            return Ok(());
        }
        if header.path().map(|p| p.as_str()) == Some(CANDIDATES.0) {
            if let Ok(words) = message.body().deserialize() {
                self.words = words;
            }
            return Ok(());
        }
        if header.path().map(|p| p.as_str()) != Some(self.context.as_str()) {
            return Ok(());
        }
        let body = message.body();
        match header.member().map(|m| m.as_str()) {
            Some("CommitString") => commit.push_str(&body.deserialize::<String>()?),
            Some("UpdateFormattedPreedit") => {
                (self.preedit, self.cursor) = body.deserialize::<(Text, i32)>()?;
            }
            Some("UpdateClientSideUI") => {
                self.panel = body.deserialize()?;
                self.panel_changed = true;
            }
            _ => {}
        }
        Ok(())
    }

    /// 届いている表示を、新しい候補の一覧の1ページ目にする。
    fn restart_pages(&mut self) {
        self.pages = vec![candidates(&self.engine, &self.panel, &self.words)];
        self.page = 0;
        self.more = self.panel.8;
    }

    /// キー入力 `key` の後に届いた表示を、候補の一覧に反映する。選んでいる候補が前後のページへ移っただけなら、読み込んだページを
    /// 残す。そうでなければ、新しい候補の一覧として読みなおす。
    fn follow_page(&mut self, key: Key) {
        let shown = candidates(&self.engine, &self.panel, &self.words);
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

    /// `page` 番目のページを fcitx5 に表示させる。その間に確定した文字列は `commit` に足す（途中で失敗しても残る）。
    fn turn(&mut self, page: usize, commit: &mut String) -> Result<()> {
        while self.page != page {
            let forward = self.page < page;
            *commit += &self
                .call(if forward { "NextPage" } else { "PrevPage" }, &())?
                .0;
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

    /// 設定などを調べる呼び出しの間に届いて、まだ返していない変化を、候補の一覧に反映する。確定した文字列と、変化があったかを
    /// 返す。
    fn take_late(&mut self) -> (String, bool) {
        let changed = self.late_changed || self.late_panel || !self.late.is_empty();
        if std::mem::take(&mut self.late_panel) {
            self.follow_page(Key::default());
        }
        self.late_changed = false;
        (std::mem::take(&mut self.late), changed)
    }

    /// 候補の次のページを読み足し、選んでいた候補に戻す。その間に確定した文字列は `commit` に足す。
    fn read_more(&mut self, commit: &mut String) -> Result<()> {
        let (page, selected) = (self.page, self.panel.5);
        self.turn(self.pages.len() - 1, commit)?;
        *commit += &self.call("NextPage", &())?.0;
        if self.panel_changed {
            self.pages
                .push(candidates(&self.engine, &self.panel, &self.words));
            self.page += 1;
        }
        self.more = self.panel_changed && self.panel.8;
        // ページを送ると、選んでいる候補をそのページの先頭に変えるエンジンがある（Mozc、拼音）。読む前に選んでいた
        // 候補へ、エンジンの選択も戻す。Mozc は自分のキー（↓）で、ほかは fcitx5 の候補を移すキー（Tab）で動かす。
        self.turn(page, commit)?;
        let next = match self.engine.as_str() {
            "mozc" => keysym::DOWN,
            _ => keysym::TAB,
        };
        while self.panel.5 < selected {
            let before = self.panel.5;
            *commit += &self
                .press(Key {
                    keysym: next,
                    ..Key::default()
                })?
                .0;
            if self.panel.5 <= before {
                break;
            }
        }
        Ok(())
    }

    fn state(&self) -> State {
        // 変換中の文字列を、入力欄ではなく候補のウィンドウに出すエンジンもある。
        let (preedit, cursor) = if self.preedit.is_empty() {
            (&self.panel.0, self.panel.1)
        } else {
            (&self.preedit, self.cursor)
        };
        let before: usize = self.pages[..self.page].iter().map(Vec::len).sum();
        let shown = self.pages.concat();
        let listing = !self.pages[self.page].is_empty();
        // hangul は、組み立てている音節をいつも強調して送る。変換の対象になるのは、漢字の候補を出している間だけ。
        let converts = self.engine != "hangul" || listing;
        State {
            preedit: preedit
                .iter()
                .filter(|(text, _)| !text.is_empty())
                .map(|(text, format)| Segment {
                    text: text.clone(),
                    focused: converts && format & HIGHLIGHT != 0,
                })
                .collect(),
            candidates: shown.iter().map(|(text, _)| text.clone()).collect(),
            notes: shown.into_iter().map(|(_, note)| note).collect(),
            // 候補が無いときも、位置は0で届く。
            selected: usize::try_from(self.panel.5)
                .ok()
                .filter(|&i| i < self.pages[self.page].len())
                .map(|i| before + i),
            more: self.more,
            cursor: caret(preedit, cursor),
            listing,
        }
    }

    fn press(&mut self, key: Key) -> Result<(String, bool)> {
        let state = u32::from(key.shift)
            | u32::from(key.control) << 2
            | u32::from(key.alt) << 3
            | u32::from(key.super_key) << 6;
        // キーコードは0にする。渡すと、fcitx5 が自分の配列で文字に直すことがある。
        self.call(
            "ProcessKeyEventBatch",
            &(key.keysym, 0u32, state, false, 0u32),
        )
    }
}

/// `ProcessKeyEventBatch` の返答を読む。確定した文字列を `commit` に足し、キー入力を使ったかと、返答に含まれていた
/// 変換中の文字列とカーソルの位置を返す。
fn key_reply(message: &Message, commit: &mut String) -> Result<(bool, Option<(Text, i32)>)> {
    let (events, mut used): (Vec<(u32, OwnedValue)>, bool) = message.body().deserialize()?;
    let mut preedit = None;
    for (kind, value) in events {
        match kind {
            0 => commit.push_str(&String::try_from(value)?),
            1 => preedit = Some(<(Text, i32)>::try_from(value)?),
            // 打ったキーをエンジンがアプリへ渡し直した。使わなかったキー入力として扱う。
            2 => used = false,
            _ => {}
        }
    }
    Ok((used, preedit))
}

/// 変換中の文字列 `preedit` の中の、次に打つ字の入る位置。fcitx5 は、何も変換していないときは0を、変換の対象があるときは
/// その先頭（候補のウィンドウを出す位置）を送る。どちらも字の入る位置ではないので、分からないことにする。
/// 何も変換していないときに位置を返すと、[`State`] が空にならず、変換していない間もエンジンを問い合わせ続ける。
fn caret(preedit: &Text, cursor: i32) -> Option<usize> {
    let cursor = usize::try_from(cursor).ok()?;
    let mut start = 0;
    for (text, format) in preedit {
        if start == cursor && format & HIGHLIGHT != 0 {
            return None;
        }
        start += text.len();
    }
    (start > 0).then_some(cursor)
}

/// `kimpanel` の `UpdateProperty`（`/Fcitx/im:名前:アイコン:説明:menu,label=字`）から読んだ入力モード。日本語でない
/// エンジンでは `None`。直接入力の間は戻ったときの種類が届かないので、前（`before`）の種類のままにする。
fn mode(status: &str, before: Option<Mode>) -> Option<Mode> {
    let mut parts = status.strip_prefix("/Fcitx/im:")?.split(':');
    let icon = parts.nth(1)?;
    // Mozc の字はモードによらず「あ」なので、アイコンの名前で判別する。ほかのエンジンは字がモードを表す。
    let script = match icon.rsplit_once("fcitx_mozc_").map(|(_, mode)| mode) {
        Some("hiragana") => 'あ',
        Some("katakana_full") => 'ア',
        Some("katakana_half") => 'ｱ',
        Some("alpha_half") => 'A',
        Some("alpha_full") => 'Ａ',
        Some("direct") => {
            return Some(Mode {
                script: before.map_or('あ', |m| m.script),
                direct: true,
            });
        }
        _ => match status.rsplit_once("label=")?.1 {
            "A" => {
                return before.map(|mode| Mode {
                    direct: true,
                    ..mode
                });
            }
            "あ" => 'あ',
            "ア" => 'ア',
            _ => return None,
        },
    };
    Some(Mode {
        script,
        direct: false,
    })
}

/// 候補の字と説明。番号（`1.`）は、押して選ぶので使わない。fcitx5 は字と説明をつなげて送るので、アドオンが通知した字と説明を
/// つなぐと届いた文字列になるときだけ分ける。アドオンが無いか、知らせが別の更新のものなら、分けずに字として出す。
/// 字の2行目からの用例（Mozc）は出さない。`fcitx5-mozc` は Mozc の説明を `[説明]` で包んで、複数なら空白でつなぐので、
/// Windows（Mozc から直に受け取る）と同じ説明になるよう、この包みを外す。
fn candidates(engine: &str, panel: &Panel, words: &[Shown]) -> Vec<(String, String)> {
    let unwrap = |note: &str| match engine {
        "mozc" => note
            .strip_prefix('[')
            .and_then(|n| n.strip_suffix(']'))
            .map_or_else(|| note.to_owned(), |n| n.replace("] [", " ")),
        _ => note.to_owned(),
    };
    let first = |text: &str| {
        text.trim()
            .lines()
            .next()
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    panel
        .4
        .iter()
        .enumerate()
        .map(|(i, (_, shown))| match words.get(i) {
            Some((text, note, space))
                if *shown
                    == match note.is_empty() {
                        true => text.clone(),
                        false => [text.as_str(), if *space { " " } else { "" }, note].concat(),
                    } =>
            {
                (first(text), unwrap(note.trim()))
            }
            _ => (first(shown), String::new()),
        })
        .collect()
}

/// 実行ファイルの隣に置いたファイル `name`。
pub(crate) fn beside_exe(name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let beside = exe.parent()?;
    // テストの実行ファイルは `target/<profile>/deps` か `target/<profile>/build/<crate>/<hash>/out` にあり、`build.rs` は
    // target/<profile> に置く。配布版では探さない
    let profile = beside
        .ancestors()
        .find(|dir| dir.file_name().is_some_and(|n| n == "deps" || n == "build"))
        .and_then(Path::parent)
        .filter(|_| cfg!(debug_assertions));
    [Some(beside), profile]
        .into_iter()
        .flatten()
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}

/// 候補の字と説明を分けるアドオンを、fcitx5 のデータの置き場 `data` に登録する（アドオンの設定は、ライブラリーを絶対パスで
/// 指す）。アドオンが無ければ、前に登録したものを消す。
fn place_addon(data: &Path) -> std::io::Result<()> {
    let conf = data.join("addon").join("panther.conf");
    let Some(library) = beside_exe(&format!("{ADDON}.so")) else {
        return match std::fs::remove_file(&conf) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    };
    // fcitx5 は `Library` に `.so` を付けて探す。
    let library = library.with_extension("");
    os::write_file(
        &conf,
        &format!(
            "[Addon]\nName=panther\nCategory=Module\nLibrary={}\nType=SharedLibrary\nOnDemand=False\n\n\
             [Addon/Dependencies]\n0=dbus\n",
            library.display()
        ),
    )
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

pub(crate) fn registered() -> Vec<Registered> {
    let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    let home = set("FCITX_CONFIG_HOME").map(PathBuf::from).or_else(|| {
        let config = set("XDG_CONFIG_HOME").map(PathBuf::from);
        let config = config.or_else(|| Some(PathBuf::from(set("HOME")?).join(".config")))?;
        Some(config.join("fcitx5"))
    });
    let profile = home.map(|home| std::fs::read_to_string(home.join("profile")));
    match profile {
        Some(Ok(profile)) => read_profile(&profile),
        _ => Vec::new(),
    }
}

/// fcitx5 の `profile` に登録してある項目。グループの順、グループの中の順に並べ、同じものは1つにする。
fn read_profile(profile: &str) -> Vec<Registered> {
    // 配列は `us`、変種は `us-intl` のように書く。
    let layout = |name: &str| {
        let (layout, variant) = name.split_once('-').unwrap_or((name, ""));
        (layout.to_owned(), variant.to_owned())
    };
    let mut found: Vec<Registered> = Vec::new();
    // グループの標準の配列（`Default Layout`）と、読んでいる項目の `Name` と `Layout`。
    let (mut standard, mut name, mut own, mut in_item) = ("us", "", "", false);
    for line in profile.lines().map(str::trim).chain(["["]) {
        if line.starts_with('[') {
            // 読んでいた項目が終わった。fcitx5 は、空の値をコメントにして書く（`# Layout=`）。
            if !name.is_empty() {
                let own = if own.is_empty() { standard } else { own };
                let item = match name.strip_prefix("keyboard-") {
                    Some(keyboard) => Registered {
                        engine: None,
                        layout: layout(keyboard),
                    },
                    None => Registered {
                        engine: Some(name.into()),
                        layout: layout(own),
                    },
                };
                if !found.contains(&item) {
                    found.push(item);
                }
            }
            (name, own, in_item) = ("", "", line.contains("/Items/"));
            continue;
        }
        match line.split_once('=') {
            Some(("Default Layout", value)) if !in_item && !value.is_empty() => standard = value,
            Some(("Name", value)) if in_item => name = value,
            Some(("Layout", value)) if in_item => own = value,
            _ => {}
        }
    }
    found
}

/// エンジン `id` がキーから受け取る字母。`hangul` は、ハングルの今の打ち方のもの。注音は標準の並び（大千式）のもの。
fn letters(id: &str, hangul: &'static str) -> &'static str {
    match id {
        "hangul" => hangul,
        "chewing" | "zhuyin" => letters::ZHUYIN,
        _ if id.starts_with("cangjie") || id.starts_with("quick") => letters::CANGJIE,
        _ => "",
    }
}

/// fcitx5-hangul の打ち方（`Keyboard`）の字母。
fn hangul_letters(keyboard: &str) -> &'static str {
    match keyboard {
        "Dubeolsik" => letters::DUBEOLSIK,
        "Sebeolsik Final" => letters::SEBEOLSIK_FINAL,
        "Sebeolsik 390" => letters::SEBEOLSIK_390,
        "Sebeolsik Noshift" => letters::SEBEOLSIK_NOSHIFT,
        "Sebeolsik Dubeol Layout" => letters::SEBEOLSIK_DUBEOL,
        "Ahnmatae" => letters::AHNMATAE,
        _ => "",
    }
}

impl Backend for Fcitx {
    fn engines(&mut self) -> Result<Vec<Engine>> {
        type Entry = (String, String, String, String, String, String, bool);
        let reply = self.control("AvailableInputMethods", &())?;
        let entries: Vec<Entry> = reply.body().deserialize()?;
        // ハングルの打ち方は、fcitx5 の設定で変えられる。
        let hangul = match entries.iter().any(|(id, ..)| id == "hangul") {
            true => self.settings("hangul")?.options,
            false => Vec::new(),
        };
        let hangul = hangul.into_iter().find(|o| o.id == "Keyboard");
        let hangul = hangul.map_or(letters::DUBEOLSIK, |o| hangul_letters(&o.value));
        Ok(entries
            .into_iter()
            // `keyboard-*` は配列だけの項目で、変換しない。
            .filter(|(id, ..)| !id.starts_with("keyboard-"))
            .filter_map(|(id, name, native, _, _, code, _)| {
                Some(Engine {
                    letters: letters(&id, hangul),
                    id,
                    name: if native.is_empty() { name } else { native },
                    language: language(&code)?,
                })
            })
            .collect())
    }

    fn set_private(&mut self, private: bool) {
        self.capabilities = CAPABILITIES | if private { SENSITIVE } else { 0 };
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
        self.call("SetCapability", &(self.capabilities,))?;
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
        // 呼び出し側が確認した一覧は、遅れて届いた変化より前のもの。選ばずに今の状態を返し、一覧を再描画させる。
        let (late, changed) = self.take_late();
        if changed {
            return Ok(Outcome {
                commit: late,
                used: true,
                state: self.state(),
            });
        }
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
            self.turn(page, &mut commit)?;
            commit += &self.call("SelectCandidate", &(at as i32,))?.0;
            // Mozc は、候補を選んでも変換中のままにする。文節が1つなら、ほかに選ぶものは無いので確定する。
            if self.engine == "mozc" && commit.is_empty() && self.state().preedit.len() == 1 {
                let enter = Key {
                    keysym: keysym::RETURN,
                    ..Key::default()
                };
                commit += &self.press(enter)?.0;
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
        // 遅れて届いた変化は、読み足す前に一覧へ反映する。途中の呼び出しで確定した文字列も、捨てずに返す。
        let (mut commit, _) = self.take_late();
        if self.more
            && let Err(e) = self.read_more(&mut commit)
        {
            // 途中で止まっても、それまでに確定した文字列は返す。
            return Err(match e.downcast::<Interrupted>() {
                Ok(partial) => Interrupted {
                    commit: commit + &partial.commit,
                    ..*partial
                },
                Err(_) if !commit.is_empty() => Interrupted {
                    commit,
                    used: true,
                    preedit: None,
                },
                Err(e) => return Err(e),
            }
            .into());
        }
        Ok(Outcome {
            commit,
            used: true,
            state: self.state(),
        })
    }

    fn poll(&mut self) -> Result<Option<Outcome>> {
        let before = self.state();
        let held = self.late_changed;
        // 同じ設定を渡す呼び出しは何も変えないので、その返答までに届いていたシグナルだけを受け取れる。
        let (commit, _) = self.call("SetCapability", &(self.capabilities,))?;
        if self.panel_changed {
            self.follow_page(Key::default());
        }
        let state = self.state();
        Ok(
            (!commit.is_empty() || held || state != before).then_some(Outcome {
                commit,
                used: true,
                state,
            }),
        )
    }

    fn end(&mut self) -> Result<()> {
        self.call("Reset", &())?;
        self.preedit.clear();
        self.cursor = -1;
        self.panel = Panel::default();
        self.restart_pages();
        Ok(())
    }

    fn mode(&self) -> Option<Mode> {
        self.mode
    }

    fn settings(&mut self, engine: &str) -> Result<Settings> {
        let options = match self.control("GetConfig", &(config_uri(engine),)) {
            Ok(reply) => {
                let body = reply.body();
                let (values, types): (OwnedValue, Vec<(String, Vec<Field>)>) =
                    body.deserialize()?;
                let root = types.first().map_or("", |(name, _)| name);
                choices(&fields(&values), &types, root, "")
            }
            // 設定の無いエンジンでは、呼び出しがエラーになる。
            Err(e) if matches!(e.downcast_ref(), Some(zbus::Error::MethodError(..))) => Vec::new(),
            Err(e) => return Err(e),
        };
        let mut settings = super::describe(&self.dir, engine, options);
        settings.failed |= !self.phrases && dictionary(engine).is_some();
        // 学習するかを選べる表形式のエンジンは、まだ何も学習していなくても、学習すると分かる。
        if settings.learning == Learning::Unknown
            && settings.options.iter().any(|o| o.id == "Learning")
        {
            settings.learning = Learning::Own;
        }
        Ok(settings)
    }

    /// fcitx5 も自分で保存するが、保存できなくても知らせないので、`settings.json` にも保存し、次に起動したときに渡し直す
    /// （[`Fcitx::start`]）。`settings.json` に保存できなければ、次に起動したときに戻るかもしれないので `Err` を返す。
    fn set(&mut self, engine: &str, id: &str, value: &str) -> Result<()> {
        self.end()?;
        let now = self.settings(engine)?.options;
        let allowed = now.iter().find(|c| c.id == id).is_some_and(|c| {
            c.values.iter().any(|(id, _)| id == value)
                || c.values.is_empty() && [ON, OFF].contains(&value)
        });
        if !allowed {
            return Err(format!("{engine} cannot set {id} to {value}").into());
        }
        self.configure(engine, id, value)?;
        // 拼音と双拼は、fcitx5 の中で同じ設定（`pinyin.conf`）を変える。双拼だけの項目は拼音の側に保存していない。
        let together: &[&str] = if PINYIN.contains(&engine) {
            &PINYIN
        } else {
            &[]
        };
        Store::set_together(&self.dir, engine, together, id, value)
    }
}

fn config_uri(engine: &str) -> String {
    format!("fcitx://config/inputmethod/{engine}")
}

#[cfg(test)]
mod tests;
