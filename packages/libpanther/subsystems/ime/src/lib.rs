//! 文字の変換（IME）。アプリの中の入力欄に打った字を変換エンジンへ渡し、変換中の文字列と候補、確定した文字列を返す。
//! OS の IME やほかのアプリの入力には関わらない。
//!
//! 変換エンジンは OS ごとに異なる（[`Backend`] の実装）。Linux では、このアプリ専用に起動した fcitx5 を使う。Windows では、
//! 同梱の mozc（日本語）、Rime（中国語）、libhangul（韓国語）を使う。
//! エンジンとのやり取りはワーカースレッドが行い、呼び出し側は [`Command`] を送り、[`Event`] を後で受け取る。

use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread,
    time::{Duration, Instant},
};

pub mod keysym;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

/// 変換エンジン（日本語の mozc、中国語の拼音など）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Engine {
    /// エンジンの ID（設定に保存し、[`Command::Begin`] に渡す）。OS ごとに異なる。
    pub id: String,
    pub name: String,
    /// 変換先の言語（`ja`、`zh-Hans`、`ko`）。
    pub language: String,
}

/// エンジンに渡す打鍵。物理キーは含めないので、キーの並びを持たない入力（フリックなど）からも作れる。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Key {
    /// 修飾キーを反映した X11 の keysym（[`keysym`]）。文字のキーは [`keysym::of_char`] で得る。
    pub keysym: u32,
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub super_key: bool,
    /// 呼び出し側が打鍵ごとに付ける番号。エンジンが使わなかった打鍵を [`Update::unused`] で返すときに使う。
    pub serial: u64,
}

/// ワーカーへの依頼。送った順に処理する。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// 使えるエンジンを調べる（[`Event::Engines`] を返す）。
    List,
    /// 入力 `session` を始め、以後の打鍵をエンジン `engine` で変換する。前の入力の変換中の文字列は捨てる。
    Begin {
        session: u64,
        engine: String,
    },
    Key(Key),
    /// [`State::candidates`] の、位置 `index` の候補を選ぶ。`serial` は [`Key::serial`] と共通の番号。
    Select {
        index: usize,
        serial: u64,
    },
    /// 続きの候補を読み足す（[`State::more`]）。
    More,
    /// 入力を終え、変換中の文字列を捨てる。以後の打鍵は、次の [`Command::Begin`] まで変換しない。
    End,
    /// エンジンを終了し、このアプリに保存した学習の内容を消す。変換中の文字列は確定する。以後の打鍵は、次の
    /// [`Command::Begin`] まで変換しない。
    Forget,
}

/// 変換中の文字列の一部。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub text: String,
    /// 変換の対象になっている文節。
    pub focused: bool,
}

/// 変換の状態。何も変換していなければ、すべて空になる。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    pub preedit: Vec<Segment>,
    pub candidates: Vec<String>,
    /// 選んでいる候補の位置。予測の候補のように、まだ選んでいなければ `None`。
    pub selected: Option<usize>,
    /// [`Command::More`] で読み足せる候補がある。
    pub more: bool,
}

impl State {
    /// 変換中の文字列。
    pub fn text(&self) -> String {
        self.preedit.iter().map(|s| s.text.as_str()).collect()
    }
}

/// 依頼を 1 つ処理した結果。変換中は、依頼が無くてもエンジンが後から変えた結果（打った後に進む変換など）が届く。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Update {
    /// [`Command::Begin`] の番号。入力欄を移った後に届いた古い結果を捨てるのに使う。
    pub session: u64,
    /// 確定した文字列。入力欄へ入れる。
    pub commit: String,
    /// 打鍵か候補の選択の結果なら、その番号（[`Key::serial`]）。どこまで結果が届いたかが分かる。
    pub serial: Option<u64>,
    /// エンジンが使わなかった打鍵の [`Key::serial`]。`commit` を入れた後に、呼び出し側が処理する。
    pub unused: Option<u64>,
    pub state: State,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// 使えるエンジン。エンジンを起動できなければ空になる。
    Engines(Vec<Engine>),
    Update(Update),
    /// [`Command::Forget`] で、学習の内容を消せなかった。
    ForgetFailed,
}

/// 1 回の呼び出しの結果（[`Update`] のうち、エンジンが決めるもの）。
#[derive(Debug, Default, PartialEq, Eq)]
struct Outcome {
    commit: String,
    /// 打鍵をエンジンが使った。
    used: bool,
    state: State,
}

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// エンジンとのやり取り。どの呼び出しもワーカースレッドから行い、結果が出るまで戻らない。`Err` はエンジンを続けて使えない
/// 異常（落ちた、応答しない）を表し、呼び出し側は実装を破棄して、次に必要になったときに起動し直す。
trait Backend {
    fn engines(&mut self) -> Result<Vec<Engine>>;
    /// `engine` に切り替え、変換中の文字列を捨てる。
    fn begin(&mut self, engine: &str) -> Result<()>;
    fn key(&mut self, key: Key) -> Result<Outcome>;
    fn select(&mut self, index: usize) -> Result<Outcome>;
    fn more(&mut self) -> Result<Outcome>;
    /// 前の呼び出しの後に、エンジンが自分で変えた結果。変わっていなければ `None`。
    fn poll(&mut self) -> Result<Option<Outcome>> {
        Ok(None)
    }
    /// 変換中の文字列を捨てる。
    fn end(&mut self) -> Result<()>;
}

/// 変換中に [`Backend::poll`] を呼ぶ間隔。
const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// エンジンが終了するのを待つ時間の上限。
const STOP_TIMEOUT: Duration = Duration::from_secs(3);

/// 変換のワーカー。ドロップすると、起動したエンジンを終了し、辞書を書き出し終えるまで待つ（[`STOP_TIMEOUT`] まで）。
pub struct Ime {
    commands: Sender<Command>,
    events: Receiver<Event>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Drop for Ime {
    fn drop(&mut self) {
        // 送信側が無くなると、ワーカーは届いている依頼を処理してから終わる。
        self.commands = mpsc::channel().0;
        let deadline = Instant::now() + STOP_TIMEOUT;
        while self.worker.as_ref().is_some_and(|w| !w.is_finished()) {
            if Instant::now() > deadline {
                logger::warn!("the input method engine is still stopping");
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Ime {
    /// ワーカーを起動する。エンジンは、必要になるまで起動しない。
    pub fn start() -> Self {
        let dir = || Some(os::config_dir()?.join("ime"));
        Self::spawn(
            move || backend(dir().ok_or("no configuration directory")?),
            move || match dir().map(std::fs::remove_dir_all) {
                Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
                _ => Ok(()),
            },
        )
    }

    fn spawn(
        start: impl FnMut() -> Result<Box<dyn Backend>> + Send + 'static,
        forget: impl FnMut() -> Result<()> + Send + 'static,
    ) -> Self {
        let (commands, received) = mpsc::channel();
        let (sender, events) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("ime".into())
            .spawn(move || run(start, forget, received, sender));
        Self {
            commands,
            events,
            worker: worker
                .inspect_err(|e| logger::warn!("cannot start the input method worker", error = e))
                .ok(),
        }
    }

    /// エンジンを使わず、`Sender` に送った [`Event`] をそのまま返す（E2E・見本用）。依頼は `Receiver` に届く。
    pub fn fixed() -> (Self, Receiver<Command>, Sender<Event>) {
        let (commands, received) = mpsc::channel();
        let (sender, events) = mpsc::channel();
        let ime = Self {
            commands,
            events,
            worker: None,
        };
        (ime, received, sender)
    }

    /// 依頼をワーカーへ送る（待たない）。
    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    /// 前の呼び出しの後に届いた結果。
    pub fn take_events(&self) -> Vec<Event> {
        self.events.try_iter().collect()
    }
}

#[cfg(target_os = "linux")]
fn backend(dir: PathBuf) -> Result<Box<dyn Backend>> {
    Ok(Box::new(linux::Fcitx::start(&dir)?))
}

#[cfg(windows)]
fn backend(dir: PathBuf) -> Result<Box<dyn Backend>> {
    Ok(Box::new(windows::Engines::new(&dir)?))
}

#[cfg(not(any(target_os = "linux", windows)))]
fn backend(_: PathBuf) -> Result<Box<dyn Backend>> {
    Err("no input method engine for this system".into())
}

/// ワーカーの本体。[`Ime`] がドロップされるまで、依頼を順に処理する。
fn run(
    mut start: impl FnMut() -> Result<Box<dyn Backend>>,
    mut forget: impl FnMut() -> Result<()>,
    commands: Receiver<Command>,
    events: Sender<Event>,
) {
    let mut backend: Option<Box<dyn Backend>> = None;
    // 始めている入力と、最後に返した状態。
    let mut session: Option<u64> = None;
    let mut shown = State::default();
    loop {
        // 変換中だけ、依頼を待つ間にも、エンジンが後から変えた結果を受け取る。
        let received = match session.is_some() && shown != State::default() {
            true => commands.recv_timeout(POLL_INTERVAL),
            false => commands.recv().map_err(RecvTimeoutError::from),
        };
        let command = match received {
            Ok(command) => Some(command),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        // エンジンを起動するのは、一覧と入力の開始だけにする。落ちたエンジンを打鍵のたびに起動し直さない。
        if backend.is_none() && matches!(command, Some(Command::List | Command::Begin { .. })) {
            backend = start()
                .inspect_err(|e| logger::info!("input method engines are unavailable", error = e))
                .ok();
        }
        let typed = matches!(command, Some(Command::Key(_)));
        let serial = match &command {
            Some(Command::Key(Key { serial, .. }) | Command::Select { serial, .. }) => {
                Some(*serial)
            }
            _ => None,
        };
        let outcome = match (&mut backend, command) {
            (Some(b), None) => match b.poll().transpose() {
                None => continue,
                polled => polled,
            },
            (None, None) => None,
            (backend, Some(Command::List)) => {
                let listed = backend.as_mut().map(|b| b.engines()).transpose();
                let (engines, failed) = match listed {
                    Ok(engines) => (engines.unwrap_or_default(), None),
                    Err(e) => (Vec::new(), Some(Err(e))),
                };
                let _ = events.send(Event::Engines(engines));
                // 一覧を返せたときは、変換の状態は変わらない。
                if failed.is_none() {
                    continue;
                }
                failed
            }
            (
                backend,
                Some(Command::Begin {
                    session: id,
                    engine,
                }),
            ) => {
                session = Some(id);
                shown = State::default();
                backend
                    .as_mut()
                    .map(|b| b.begin(&engine).map(|()| Outcome::default()))
            }
            (backend, Some(Command::End)) => {
                session = None;
                backend
                    .as_mut()
                    .map(|b| b.end().map(|()| Outcome::default()))
            }
            (backend, Some(Command::Forget)) => {
                // エンジンは終了するときに学習した内容を書き出すので、終了してから消す。
                *backend = None;
                if let Err(e) = forget() {
                    logger::warn!("cannot delete the learned words", error = e);
                    let _ = events.send(Event::ForgetFailed);
                }
                Some(Ok(Outcome {
                    commit: shown.text(),
                    ..Outcome::default()
                }))
            }
            (Some(b), Some(Command::Key(key))) if session.is_some() => Some(b.key(key)),
            (Some(b), Some(Command::Select { index, .. })) if session.is_some() => {
                Some(b.select(index))
            }
            (Some(b), Some(Command::More)) if session.is_some() => Some(b.more()),
            _ => None,
        };
        let outcome = match outcome {
            Some(Ok(outcome)) => outcome,
            Some(Err(e)) => {
                logger::warn!("the input method engine stopped", error = e);
                backend = None;
                // 打った字を失わないよう、変換中の文字列はそのまま確定する。
                Outcome {
                    commit: std::mem::take(&mut shown).text(),
                    ..Outcome::default()
                }
            }
            None => Outcome::default(),
        };
        shown = outcome.state.clone();
        if let Some(session) = session {
            let _ = events.send(Event::Update(Update {
                session,
                commit: outcome.commit,
                serial,
                unused: serial.filter(|_| typed && !outcome.used),
                state: outcome.state,
            }));
        }
    }
}

#[cfg(test)]
mod tests;
