//! 文字の変換（IME）。アプリの中の入力欄に打った字を変換エンジンへ渡し、変換中の文字列と候補、確定した文字列を返す。
//! OS の IME やほかのアプリの入力には関わらない。
//!
//! 変換エンジンは OS ごとに異なる（[`Backend`] の実装）。Linux では、このアプリ専用に起動した fcitx5 を使う。Windows では、
//! 同梱の Mozc（日本語）、Rime（中国語）、libhangul（韓国語）を使う。
//! エンジンとのやり取りはワーカースレッドが行い、呼び出し側は [`Command`] を送り、[`Event`] を後で受け取る。

use std::{
    fmt,
    fs::{File, OpenOptions, TryLockError},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

pub mod desktop;
pub mod keysym;
mod letters;
mod settings;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(not(any(target_os = "linux", windows)))]
mod other;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(not(any(target_os = "linux", windows)))]
use other as platform;
#[cfg(windows)]
use windows as platform;

use settings::Store;
pub use settings::{Choice, Dictionary, Edit, Learning, OFF, ON, Reading, Settings, Word};

/// 変換エンジン（日本語の Mozc、中国語の拼音など）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Engine {
    /// エンジンの ID（設定に保存し、[`Command::Begin`] に渡す）。OS ごとに異なる。
    pub id: String,
    pub name: String,
    /// 変換先の言語（`ja`、`zh-Hans`、`ko`）。
    pub language: String,
    /// キーから受け取る字母（ハングル、注音など）。`<打つ字>=<字母>` を空白で区切って並べる。打った字をそのまま受け取る
    /// エンジン（ローマ字や拼音）では空。
    pub letters: &'static str,
}

/// ユーザーがデスクトップの入力メソッドに登録している項目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registered {
    /// 変換エンジン（[`Engine::id`]）。配列だけの項目では `None`。
    pub engine: Option<String>,
    /// 使う XKB の配列の名前と変種。
    pub layout: (String, String),
}

/// ユーザーがデスクトップの fcitx5 に登録しているキーボードと変換エンジン。登録の順に並べる。設定のファイルを読むだけで、変えない。
/// fcitx5 を使っていないか、読めなければ空。
pub fn registered() -> Vec<Registered> {
    platform::registered()
}

/// エンジンに渡すキー入力。物理キーは含めないので、キーの並びを持たない入力（フリックなど）からも作れる。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Key {
    /// 修飾キーを反映した X11 の keysym（[`keysym`]）。文字のキーは [`keysym::of_char`] で得る。
    pub keysym: u32,
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub super_key: bool,
    /// 呼び出し側がキー入力ごとに付ける番号。エンジンが使わなかったキー入力を [`Update::unused`] で返すときに使う。
    pub serial: u64,
}

/// ワーカーへの要求。送った順に処理する。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// 使えるエンジンを調べる（[`Event::Engines`] を返す）。
    List,
    /// 入力 `session` を始め、以後のキー入力をエンジン `engine` で変換する。前の入力の変換中の文字列は捨てる。
    Begin {
        session: u64,
        engine: String,
        /// この入力で打った字を、エンジンに覚えさせない（[`desktop::Field::private`]）。
        private: bool,
    },
    Key(Key),
    /// [`State::candidates`] の、位置 `index` の候補を選ぶ。`serial` は [`Key::serial`] と共通の番号。
    ///
    /// `candidate` には、選んだときに表示していた候補の文字列を渡す。先に送ったキー入力で一覧が変わり、その位置の候補が
    /// 違っていれば、選ばずに今の状態を返す。古い一覧から選んだ位置で、別の候補を確定しないためである。
    Select {
        index: usize,
        candidate: String,
        serial: u64,
    },
    /// 続きの候補を読み足す（[`State::more`]）。
    More,
    /// 入力を終え、変換中の文字列を捨てる。以後のキー入力は、次の [`Command::Begin`] まで変換しない。
    ///
    /// 終える前に、エンジンが後から変えた結果（[`Update::serial`] の無いもの）があれば、それを届けてから、`serial` を
    /// 付けた [`Update::ended`] を届ける。呼び出し側は、それを受け取ってから変換中の文字列を入力欄へ入れれば、後から
    /// 届いた結果を失わない。`serial` は [`Key::serial`] と共通の番号。
    End {
        serial: u64,
    },
    /// エンジンを終了し、このアプリに保存した学習の内容を、すべてのエンジンについて消す。変換中の文字列は確定する。以後の
    /// キー入力は、次の [`Command::Begin`] まで変換しない。
    Forget,
    /// [`Command::Forget`] に加えて、ユーザーの辞書に登録した単語も、すべてのエンジンについて消す。変換の好みは残す。
    /// 結果は [`Event::Forgot`] で届く。
    Reset,
    /// エンジン `engine` の設定を調べる（[`Event::Settings`] を返す）。
    Settings {
        engine: String,
    },
    /// エンジン `engine` の設定を変える。変えた後の設定が [`Event::Settings`] で届く。変換中の文字列と以後のキー入力の扱いは
    /// [`Command::Forget`] と同じ。
    Edit {
        engine: String,
        edit: Edit,
    },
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
    /// 候補の説明（Mozc の「今日の日付」、漢字の意味など）。`candidates` と同じ位置の候補のもので、無い候補は空。
    /// 説明を出さないエンジンでは、候補より短い（空の）こともある。
    pub notes: Vec<String>,
    /// 選んでいる候補の位置。予測の候補のように、まだ選んでいなければ `None`。
    pub selected: Option<usize>,
    /// [`Command::More`] で読み足せる候補がある。
    pub more: bool,
    /// 変換中の文字列（[`State::text`]）の中の、カーソルの位置（バイト単位）。エンジンが通知しなければ `None`。
    pub cursor: Option<usize>,
    /// エンジンが候補の一覧を開いている。Mozc は、変換しただけでは開かず、もう一度スペースを押すと開く。ほかのエンジンでは、
    /// 候補があるあいだ開いている。
    pub listing: bool,
}

impl State {
    /// 変換中の文字列。
    pub fn text(&self) -> String {
        self.preedit.iter().map(|s| s.text.as_str()).collect()
    }
}

/// 日本語の変換エンジンの入力モード。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mode {
    /// 変換するときに入る文字の種類を表す字（`あ`、`ア`、`ｱ`、`A`、`Ａ`）。直接入力の間は、戻ったときの種類。
    pub script: char,
    /// 打った字を変換せずにそのまま入れる（半角/全角キーで切り替える）。
    pub direct: bool,
}

/// 要求を1つ処理した結果。変換中は、要求が無くてもエンジンが後から変えた結果（打った後に進む変換など）が届く。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Update {
    /// [`Command::Begin`] の番号。入力欄を移った後に届いた古い結果を捨てるのに使う。
    pub session: u64,
    /// 確定した文字列。入力欄へ入れる。
    pub commit: String,
    /// キー入力か候補の選択の結果なら、その番号（[`Key::serial`]）。どこまで結果が届いたかが分かる。
    pub serial: Option<u64>,
    /// エンジンが使わなかったキー入力の [`Key::serial`]。`commit` を入れた後に、呼び出し側が処理する。
    pub unused: Option<u64>,
    pub state: State,
    /// [`Command::End`] への応答。このセッションの結果は、これより後には届かない。`state` は使わない（前に届いた
    /// 状態のまま）。
    pub ended: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// 使えるエンジン。エンジンを起動できなければ空になる。
    Engines(Vec<Engine>),
    Update(Update),
    /// 始めている入力のモードが変わった。モードの無いエンジンに替えたか、エンジンが止まれば `None`。入力を始めなおしても、
    /// 前と同じなら届かない。
    Mode(Option<Mode>),
    /// [`Command::Forget`] か [`Command::Reset`] を処理した。`failed` なら、消せなかった。消せたときも届くので、前の失敗の表示を消せる。
    Forgot {
        failed: bool,
    },
    /// [`Command::Settings`] か [`Command::Edit`] の結果。
    Settings(Settings),
}

/// 1回の呼び出しの結果（[`Update`] のうち、エンジンが決めるもの）。
#[derive(Debug, Default, PartialEq, Eq)]
struct Outcome {
    commit: String,
    /// キー入力をエンジンが使った。
    used: bool,
    state: State,
}

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;

/// キー入力の結果は受け取ったが、その後でエンジンが応答しなくなった（[`Backend::key`] の `Err`）。受け取った分は返す。
#[derive(Debug)]
struct Interrupted {
    commit: String,
    used: bool,
    /// キー入力の結果に含まれていた、変換中の文字列。含まれていなければ `None`（前の表示のまま）。
    preedit: Option<String>,
}

impl fmt::Display for Interrupted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the engine stopped after answering the key")
    }
}

impl std::error::Error for Interrupted {}

/// エンジンとのやり取り。どの呼び出しもワーカースレッドから行い、結果が出るまで戻らない。`Err` はエンジンを続けて使えない
/// 異常（落ちた、応答しない）を表し、呼び出し側は実装を破棄して（[`Backend::recovers`] を除く）、次に必要になったときに
/// 再起動する。
trait Backend {
    /// エンジンがまだ動いている。終了していれば、ワーカーは次の `Begin` で再起動する。
    fn alive(&mut self) -> bool {
        true
    }
    fn engines(&mut self) -> Result<Vec<Engine>>;
    /// 次の `begin` から、打った字を覚えないか。何も覚えないエンジンは、何もしなくてよい。
    fn set_private(&mut self, _: bool) {}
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
    /// 始めている入力のモード。モードの無いエンジンでは `None`。
    fn mode(&self) -> Option<Mode> {
        None
    }
    /// `engine` の設定。
    fn settings(&mut self, engine: &str) -> Result<Settings> {
        Ok(Settings {
            engine: engine.into(),
            ..Settings::default()
        })
    }
    /// `engine` の好み `id` を `value` にする。変換中の文字列は捨て、次の `begin` から変わればよい。`Err` は、変えられなかった
    /// ことを表す（エンジンは続けて使う）。
    fn set(&mut self, engine: &str, id: &str, value: &str) -> Result<()> {
        Err(format!("{engine} cannot set {id} to {value}").into())
    }
    /// `Err` を返した後も使える。いくつかのエンジンを別々のプロセスで動かす実装は、異常のあったプロセスだけを捨て、ほかの
    /// エンジンを使い続ける（次に使うときに、捨てたものを再起動する）。
    fn recovers(&mut self) -> bool {
        false
    }
    /// エンジンを終了し（学習した内容を書き出し終えるまで待つ）、持っていた [`lock`] を返す。
    fn release(self: Box<Self>) -> Option<File> {
        None
    }
}

/// `engine` の設定のうち、エンジンを動かさずに分かるものと `options` をまとめる。保存した設定のファイルが読めなければ、
/// 登録した単語が無いように見せず、`failed` にする。
fn describe(dir: &Path, engine: &str, options: Vec<Choice>) -> Settings {
    let store = Store::load(dir)
        .inspect_err(|e| logger::warn!("cannot read the input method settings", error = e));
    Settings {
        engine: engine.into(),
        options,
        dictionary: platform::dictionary(engine).map(|(key, dictionary)| Dictionary {
            words: store.as_ref().map_or(&[][..], |s| s.words(key)).to_vec(),
            ..dictionary
        }),
        learning: platform::learning(dir, engine),
        learned_together: platform::learned_together(engine),
        failed: store.is_err(),
        unavailable: false,
    }
}

/// 設定のファイルと学習した内容を、`dir` の中で変える。エンジンが終了しているときに呼ぶ。`engine` が `None` なら、すべての
/// エンジンを対象にする（[`Edit::Forget`] と [`Edit::Reset`] だけ）。
fn change(dir: &Path, engine: Option<&str>, edit: &Edit) -> Result<()> {
    match (edit, engine) {
        (Edit::Reset, None) => {
            Store::clear_words(dir)?;
            change(dir, None, &Edit::Forget)
        }
        (Edit::Add(word) | Edit::Remove(word), Some(engine)) => {
            let (key, dictionary) =
                platform::dictionary(engine).ok_or("the engine has no dictionary")?;
            if let Edit::Remove(word) = edit {
                return Store::remove(dir, key, word);
            }
            let word = dictionary.word(&word.text, &word.reading, &word.kind);
            // エンジンの辞書に書けない単語は、登録できたように見せない（失敗を画面に通知する）。
            let word = word.filter(|w| platform::writable(key, w));
            Store::add(dir, key, word.ok_or("the word cannot be registered")?)
        }
        (Edit::Forget, engine) => {
            // 画面が消せると示したエンジンだけ（ワーカーがエンジンに照会して確認する）。ほかの ID では、学習でないものを
            // 消し得る。学習するかを選べる表形式のエンジン（Linux の五筆など）は、まだ学習した内容が無くても画面が消せると
            // 示す（エンジンに照会して分かる）。置き場が名前で決まるエンジンは、置き場に何も無ければ、消すものも無い
            // （`learning` が `Own` でないのは、置き場に何も無いとき）。置き場を持たない ID と共有するエンジンは断る。
            if let Some(engine) = engine {
                let own = match platform::learning(dir, engine) {
                    Learning::Own => true,
                    Learning::Unknown => {
                        // `learning` は、調べられない置き場も何も無いとみなす。調べられなければ、消せたことにしない。
                        let learned = platform::learned(dir, Some(engine))?;
                        let mut left = false;
                        for path in &learned {
                            left |= path.try_exists()?;
                        }
                        if !learned.is_empty() && !left {
                            return Ok(());
                        }
                        left
                    }
                    _ => false,
                };
                if !own {
                    return Err(format!("{engine:?} has no learning of its own").into());
                }
            }
            let learned = platform::learned(dir, engine)?;
            // エンジンが自分でもロックを取る保存先（Windows の同梱のエンジン）は、アプリが落ちた後もエンジンが学習を書き出して
            // いることがある。書き出し終えるまで、どれも消さない。ロックのファイルは残す（開いたまま消すと、フォルダーを
            // 消せない）。1つのエンジンの学習だけを消すときは、学習がその保存先の中にあるので、学習を含むフォルダーも調べる。
            let mut saving: Vec<(PathBuf, File)> = Vec::new();
            for path in &learned {
                for at in path
                    .ancestors()
                    .take_while(|at| at.starts_with(dir) && *at != dir)
                {
                    let engine_lock = at.join(ENGINE_LOCK);
                    if !saving.iter().any(|(held, _)| held == at)
                        && at.is_dir()
                        && engine_lock.try_exists()?
                    {
                        saving.push((at.to_path_buf(), lock_file(&engine_lock)?));
                    }
                }
            }
            for learned in &learned {
                if saving.iter().any(|(path, _)| path == learned) {
                    for inner in std::fs::read_dir(learned)? {
                        let inner = inner?.path();
                        if inner.file_name() != Some(ENGINE_LOCK.as_ref()) {
                            remove(&inner)?;
                        }
                    }
                    continue;
                }
                match remove(learned) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                    _ => {}
                }
            }
            Ok(())
        }
        _ => Err("the engine changes this setting itself".into()),
    }
}

/// 変換中に [`Backend::poll`] を呼ぶ間隔。
const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// 学習した内容と設定の保存先。
pub fn data_dir() -> Option<PathBuf> {
    os::config_dir().map(|d| d.join("ime"))
}

/// エンジンが終了するのを待つ時間の上限。
const STOP_TIMEOUT: Duration = Duration::from_secs(3);

/// 変換のワーカー。ドロップすると、起動したエンジンを終了し、辞書を書き出し終えるまで待つ（[`STOP_TIMEOUT`] まで）。
pub struct Ime {
    commands: Sender<Command>,
    events: Receiver<Event>,
    worker: Option<thread::JoinHandle<()>>,
    /// ドロップした。ワーカーは、残っている要求を処理せずにエンジンを終了する。
    stop: Arc<AtomicBool>,
    /// ワーカーに届かなかった要求に、エンジンが無いときと同じ結果を返すための送信側。
    fallback: Sender<Event>,
    /// 始めている入力（[`Command::Begin`]）。ワーカーに届かなかった要求の結果に付ける。
    session: Mutex<Option<u64>>,
}

impl Drop for Ime {
    fn drop(&mut self) {
        // 未処理の要求よりも、エンジンの終了（辞書の書き出し）を先にする。
        self.stop.store(true, Ordering::Relaxed);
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
        Self::start_at(data_dir())
    }

    /// [`Ime::start`] と同じだが、学習した内容と設定をユーザーの設定の保存先ではなく `dir` に置く。テストで、ユーザーの学習や
    /// 辞書を使ったり変えたりしないようにする。
    pub fn start_in(dir: PathBuf) -> Self {
        Self::start_at(Some(dir))
    }

    fn start_at(dir: Option<PathBuf>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let started = dir.clone();
        Self::spawn_with(
            stop,
            move || {
                locked(
                    started.as_deref().ok_or("no configuration directory")?,
                    &stopping,
                )
            },
            move |engine, edit, held| {
                let dir = dir.as_deref().ok_or("no configuration directory")?;
                change_alone(dir, engine, edit, held)
            },
        )
    }

    #[cfg(test)]
    fn spawn(
        start: impl FnMut() -> Result<Box<dyn Backend>> + Send + 'static,
        change: impl FnMut(Option<&str>, &Edit, Option<File>) -> Result<()> + Send + 'static,
    ) -> Self {
        Self::spawn_with(Arc::new(AtomicBool::new(false)), start, change)
    }

    /// `stop` は、ドロップしたときに立てる。エンジンに渡すと、応答を待っている途中でも終了に移れる。
    fn spawn_with(
        stop: Arc<AtomicBool>,
        start: impl FnMut() -> Result<Box<dyn Backend>> + Send + 'static,
        change: impl FnMut(Option<&str>, &Edit, Option<File>) -> Result<()> + Send + 'static,
    ) -> Self {
        let (commands, received) = mpsc::channel();
        let (sender, events) = mpsc::channel();
        let fallback = sender.clone();
        let stopping = stop.clone();
        // 起動できなければ、受信側ごと捨てられ、要求は `send` がその場で返す。
        let worker = thread::Builder::new()
            .name("ime".into())
            .spawn(move || run(start, change, received, sender, &stopping));
        Self {
            commands,
            events,
            worker: worker
                .inspect_err(|e| logger::warn!("cannot start the input method worker", error = e))
                .ok(),
            stop,
            fallback,
            session: Mutex::new(None),
        }
    }

    /// エンジンを使わず、`Sender` に送った [`Event`] をそのまま返す（E2E・サンプル用）。要求は `Receiver` に届く。
    /// [`Command::End`] には、[`Update::ended`] をすぐに返す。
    pub fn fixed() -> (Self, Receiver<Command>, Sender<Event>) {
        let (commands, received) = mpsc::channel();
        let (sender, events) = mpsc::channel();
        let ime = Self {
            commands,
            events,
            worker: None,
            stop: Arc::new(AtomicBool::new(false)),
            fallback: sender.clone(),
            session: Mutex::new(None),
        };
        (ime, received, sender)
    }

    /// 要求をワーカーへ送る（待たない）。ワーカーが動いていなければ、エンジンが無いときと同じ結果をすぐ返す。
    pub fn send(&self, command: Command) {
        let mut session = self.session.lock().unwrap_or_else(|e| e.into_inner());
        let ended = match &command {
            Command::Begin { session: id, .. } => session.replace(*id),
            Command::End { .. } => session.take(),
            _ => None,
        };
        let end = match &command {
            Command::End { serial } => Some(*serial),
            _ => None,
        };
        // サンプル（[`Ime::fixed`]）にはワーカーが無いので、入力を終えたことは自分で返す。
        let command = match self.commands.send(command) {
            Ok(()) if self.worker.is_some() => return,
            Ok(()) => match end {
                Some(serial) => Command::End { serial },
                None => return,
            },
            Err(mpsc::SendError(command)) => command,
        };
        let event = match &command {
            Command::List => Event::Engines(Vec::new()),
            Command::Forget | Command::Reset => Event::Forgot { failed: true },
            Command::Settings { engine } => Event::Settings(unavailable(engine)),
            // ワーカーに届かなかった変更は、反映できなかった。
            Command::Edit { engine, .. } => Event::Settings(Settings {
                failed: true,
                ..unavailable(engine)
            }),
            Command::Key(Key { serial, .. }) | Command::Select { serial, .. } => {
                let Some(session) = *session else {
                    return;
                };
                Event::Update(Update {
                    session,
                    serial: Some(*serial),
                    unused: matches!(command, Command::Key(_)).then_some(*serial),
                    ..Update::default()
                })
            }
            Command::End { serial } => {
                let Some(session) = ended else {
                    return;
                };
                Event::Update(Update {
                    session,
                    serial: Some(*serial),
                    ended: true,
                    ..Update::default()
                })
            }
            Command::Begin { .. } | Command::More => return,
        };
        let _ = self.fallback.send(event);
    }

    /// 前の呼び出しの後に届いた結果。
    pub fn take_events(&self) -> Vec<Event> {
        self.events.try_iter().collect()
    }
}

/// `engine` の設定を調べる。調べる間にエンジンが止まったら、その理由も返す。
fn ask(backend: &mut Option<Box<dyn Backend>>, engine: &str) -> (Settings, Option<Error>) {
    match backend.as_mut().map(|b| b.settings(engine)) {
        Some(Ok(settings)) => (settings, None),
        Some(Err(e)) => (unavailable(engine), Some(e)),
        None => (unavailable(engine), None),
    }
}

/// [`lock`] を取ってから、エンジンを起動する。取れなければ（ほかのプロセスが使っていれば）起動しない。
fn locked(dir: &Path, stop: &Arc<AtomicBool>) -> Result<Box<dyn Backend>> {
    let lock = lock(dir)?;
    let backend = platform::backend(dir, stop, &lock)?;
    Ok(Box::new(Locked {
        backend,
        _lock: lock,
    }))
}

/// エンジンに問い合わせられなかったときの、`engine` の設定。
fn unavailable(engine: &str) -> Settings {
    Settings {
        engine: engine.into(),
        unavailable: true,
        ..Settings::default()
    }
}

/// 学習した内容（`dir`）を使うプロセスを1つにするロックの、ファイルの名前。
const LOCK: &str = "lock";

/// `dir` に置く学習した内容を、このプロセスだけが使えるようにする。返したファイルを閉じるまでロックを持つ。
///
/// 同じユーザーがアプリを2つ起動すると、エンジンも2つ起動し、後から終了した方が、先に終了した方の書き出した内容を
/// 上書きする。そのため、後から起動した方は `Err` を返し、エンジンを起動しない（変換せずに入力する）。ロックは OS が
/// 管理するので、アプリが落ちたときも残らない。アプリが落ちた後もエンジンは学習を書き出すので、エンジンが終わるまでは
/// エンジンもロックを持つ（Linux では fcitx5 の子の番のプロセスがこのファイルを持ち、Windows では Mozc が保存先に自分のロックを取る）。
fn lock(dir: &Path) -> Result<File> {
    std::fs::create_dir_all(dir)?;
    lock_file(&dir.join(LOCK))
}

/// エンジンが保存先に自分で取るロックの、ファイルの名前（Windows の同梱のエンジン。`mozc/main.cc` と `engines/main.cc`）。
const ENGINE_LOCK: &str = "engine.lock";

/// ロックのファイル `path` を開き（無ければ作り）、待たずにロックする。ほかが持っていれば `Err`。
fn lock_file(path: &Path) -> Result<File> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => {
            Err("another process is using the input method engine".into())
        }
        Err(TryLockError::Error(e)) => Err(e.into()),
    }
}

/// [`change`] を、ほかのプロセスがエンジンを使っていないときだけ行う（[`lock`]）。使っている途中で変えると、そのエンジンが
/// 終了するときに書き出す内容で上書きされるためである。使っていれば、変えずに `Err` を返す。
///
/// 学習を消すとき、保存先そのものがほかの場所へのリンクなら、消さずに `Err` を返す。
///
/// `held` は、終了したエンジンが持っていたロック。外さずに引き継ぐ。外してから再取得すると、その間にほかのプロセスが
/// エンジンを使い、消すように要求した後に記録した内容まで消すことがあるためである。
fn change_alone(dir: &Path, engine: Option<&str>, edit: &Edit, held: Option<File>) -> Result<()> {
    let erases = matches!(edit, Edit::Forget | Edit::Reset);
    // まだ何も無ければ、消すものも無い（ロックのためにフォルダーを作らない）。調べられなかった（親を読めないなど）
    // ときは、消せたことにしない。
    if held.is_none() && erases && !dir.try_exists()? {
        return Ok(());
    }
    // 保存先そのものがほかの場所へのリンクなら、消さない。リンク先には、学習した内容ではないファイルもあり得るためである。
    if erases && std::fs::symlink_metadata(dir)?.file_type().is_symlink() {
        return Err(
            "the input method folder is a link to another place, so nothing was removed".into(),
        );
    }
    let _lock = match held {
        Some(lock) => lock,
        None => lock(dir)?,
    };
    change(dir, engine, edit)
}

fn remove(path: &Path) -> std::io::Result<()> {
    match path.is_dir() {
        true => std::fs::remove_dir_all(path),
        false => std::fs::remove_file(path),
    }
}

/// [`lock`] を持ったエンジン。ドロップすると、エンジンが終了して学習した内容を書き出してから、ロックを外す。
struct Locked {
    backend: Box<dyn Backend>,
    /// フィールドは宣言の順にドロップされるので、`backend` より後に置く。
    _lock: File,
}

impl Backend for Locked {
    fn alive(&mut self) -> bool {
        self.backend.alive()
    }
    fn engines(&mut self) -> Result<Vec<Engine>> {
        self.backend.engines()
    }
    fn set_private(&mut self, private: bool) {
        self.backend.set_private(private);
    }
    fn begin(&mut self, engine: &str) -> Result<()> {
        self.backend.begin(engine)
    }
    fn key(&mut self, key: Key) -> Result<Outcome> {
        self.backend.key(key)
    }
    fn select(&mut self, index: usize) -> Result<Outcome> {
        self.backend.select(index)
    }
    fn more(&mut self) -> Result<Outcome> {
        self.backend.more()
    }
    fn poll(&mut self) -> Result<Option<Outcome>> {
        self.backend.poll()
    }
    fn end(&mut self) -> Result<()> {
        self.backend.end()
    }
    fn mode(&self) -> Option<Mode> {
        self.backend.mode()
    }
    fn settings(&mut self, engine: &str) -> Result<Settings> {
        self.backend.settings(engine)
    }
    fn set(&mut self, engine: &str, id: &str, value: &str) -> Result<()> {
        self.backend.set(engine, id, value)
    }
    fn recovers(&mut self) -> bool {
        self.backend.recovers()
    }
    fn release(self: Box<Self>) -> Option<File> {
        let Self { backend, _lock } = *self;
        drop(backend);
        Some(_lock)
    }
}

/// `Err` を返したエンジンを捨てる。ほかのエンジンを使い続けられる実装（[`Backend::recovers`]）は残す。捨てたら `true`。
fn discard(backend: &mut Option<Box<dyn Backend>>, kept: &mut Option<File>) -> bool {
    if backend.as_mut().is_some_and(|b| b.recovers()) {
        return false;
    }
    stop_engine(backend, kept);
    true
}

/// 今のモードを、前に通知したものと比べ、変わっていれば [`Event::Mode`] で通知する。
fn report_mode(
    backend: &Option<Box<dyn Backend>>,
    mode: &mut Option<Mode>,
    events: &Sender<Event>,
) {
    let now = backend.as_ref().and_then(|b| b.mode());
    if std::mem::replace(mode, now) != now {
        let _ = events.send(Event::Mode(now));
    }
}

/// ワーカーの本体。[`Ime`] がドロップされるまで、要求を順に処理する。
fn run(
    mut start: impl FnMut() -> Result<Box<dyn Backend>>,
    mut change: impl FnMut(Option<&str>, &Edit, Option<File>) -> Result<()>,
    commands: Receiver<Command>,
    events: Sender<Event>,
    stop: &AtomicBool,
) {
    let mut backend: Option<Box<dyn Backend>> = None;
    // 始めている入力と、最後に返した状態。
    let mut session: Option<u64> = None;
    let mut shown = State::default();
    // 最後に通知した入力モード。
    let mut mode: Option<Mode> = None;
    // 使っていたエンジンが落ちた。次の `Begin` まで再起動しない。
    let mut failed = false;
    // 落ちたエンジンが持っていたロック（[`stop_engine`]）。エンジンを再起動するか、学習を消すまで持つ。
    let mut kept: Option<File> = None;
    loop {
        // 変換中だけ、要求を待つ間にも、エンジンが後から変えた結果を受け取る。
        let received = match session.is_some() && shown != State::default() {
            true => commands.recv_timeout(POLL_INTERVAL),
            false => commands.recv().map_err(RecvTimeoutError::from),
        };
        let command = match received {
            Ok(command) => Some(command),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if stop.load(Ordering::Relaxed) {
            return;
        }
        // エンジンを起動するのは、一覧、入力の開始、設定だけにする。落ちたエンジンをキー入力のたびに再起動しない。一覧は、
        // 落ちた後には再起動しない（起動を待つ間、後のキー入力の結果が遅れる）。1つのエンジンの学習を消すときも、
        // 消せるか（学習の置き場）をエンジンに照会するので、先に起動する。
        let starts = match &command {
            Some(Command::Begin { .. } | Command::Settings { .. }) => true,
            Some(Command::Edit { edit, .. }) => matches!(edit, Edit::Set { .. } | Edit::Forget),
            Some(Command::List) => !failed,
            _ => false,
        };
        // 入力の開始の前に終了していたエンジンは、その開始で再起動する（使ってから落ちたと分かるのを待たない）。
        if matches!(command, Some(Command::Begin { .. }))
            && backend.as_mut().is_some_and(|b| !b.alive())
        {
            logger::info!("the input method engine has exited");
            stop_engine(&mut backend, &mut kept);
        }
        let mut start = || {
            start()
                .inspect_err(|e| logger::info!("input method engines are unavailable", error = e))
                .ok()
        };
        if backend.is_none() && starts {
            failed = false;
            // 起動するエンジンが、自分でロックを再取得する。
            drop(kept.take());
            backend = start();
        }
        let typed = matches!(command, Some(Command::Key(_)));
        // 学習の消去と設定の変更も、入力を終える（確定した字を届けてから）。
        let ends = matches!(
            command,
            Some(Command::Forget | Command::Reset | Command::Edit { .. })
        );
        let serial = match &command {
            Some(Command::Key(Key { serial, .. }) | Command::Select { serial, .. }) => {
                Some(*serial)
            }
            _ => None,
        };
        // 学習の消去や設定の変更で入力を終える前に、エンジンが後から返した結果を受け取る（`End` と同じ）。そこで確定した
        // 文字列は、変換中の文字列より先に届ける。
        let mut late = String::new();
        if ends
            && session.is_some()
            && let Some(b) = backend.as_mut()
        {
            match b.poll() {
                Ok(Some(polled)) => {
                    late = polled.commit;
                    shown = polled.state;
                }
                Ok(None) => {}
                Err(e) => {
                    logger::warn!("the input method engine stopped", error = e);
                    failed |= discard(&mut backend, &mut kept);
                }
            }
        }
        // このあいだにエンジンを止めて再起動した（入力を始めていなくても、モードを通知し直す）。
        let mut restarted = false;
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
                    private,
                }),
            ) => {
                session = Some(id);
                shown = State::default();
                backend.as_mut().map(|b| {
                    b.set_private(private);
                    b.begin(&engine).map(|()| Outcome::default())
                })
            }
            (backend, Some(Command::End { serial })) => {
                let Some(ended) = session.take() else {
                    continue;
                };
                // エンジンが後から変えた結果を先に届けてから終える。
                let polled = match backend.as_mut().map(|b| b.poll()) {
                    Some(Ok(polled)) => polled,
                    Some(Err(e)) => {
                        logger::warn!("the input method engine stopped", error = e);
                        failed |= discard(backend, &mut kept);
                        None
                    }
                    None => None,
                };
                if let Some(outcome) = polled {
                    let _ = events.send(Event::Update(Update {
                        session: ended,
                        commit: outcome.commit,
                        state: outcome.state,
                        ..Update::default()
                    }));
                }
                if let Some(Err(e)) = backend.as_mut().map(|b| b.end()) {
                    logger::warn!("the input method engine stopped", error = e);
                    failed |= discard(backend, &mut kept);
                }
                shown = State::default();
                // エンジンが止まったなら、終えたことを通知する前に、モードが無くなったことを通知する。
                if backend.is_none() {
                    report_mode(backend, &mut mode, &events);
                }
                let _ = events.send(Event::Update(Update {
                    session: ended,
                    serial: Some(serial),
                    ended: true,
                    ..Update::default()
                }));
                continue;
            }
            (backend, Some(command @ (Command::Forget | Command::Reset))) => {
                let edit = match command {
                    Command::Reset => Edit::Reset,
                    _ => Edit::Forget,
                };
                // エンジンは終了するときに学習した内容を書き出すので、終了してから消す。ロックは外さずに引き継ぐ。
                let held = backend.take().and_then(Backend::release).or(kept.take());
                let forgot = change(None, &edit, held)
                    .inspect_err(|e| logger::warn!("cannot delete the learned words", error = e));
                let _ = events.send(Event::Forgot {
                    failed: forgot.is_err(),
                });
                Some(Ok(Outcome {
                    commit: shown.text(),
                    ..Outcome::default()
                }))
            }
            (backend, Some(Command::Settings { engine })) => {
                let (settings, stopped) = ask(backend, &engine);
                let _ = events.send(Event::Settings(settings));
                if stopped.is_none() {
                    continue;
                }
                stopped.map(Err)
            }
            (backend, Some(Command::Edit { engine, edit })) => {
                // 変換中の文字列は確定するので、エンジンにも残さない（好みを変えられなかったときも）。
                let mut stopped = false;
                // 学習は、画面が消せると示したのと同じ区分（エンジンに照会した学習の置き場）で消すかを決める。置き場が
                // 名前で決まるエンジンでは、ない ID も、置き場に何も無いだけに見えるためである。
                let learns = matches!(edit, Edit::Forget)
                    && ask(backend, &engine).0.learning == Learning::Own;
                let edited = match (&edit, &mut *backend) {
                    (Edit::Set { id, value }, Some(b)) => match b.end() {
                        Ok(()) => b.set(&engine, id, value),
                        Err(e) => {
                            stopped = true;
                            Err(e)
                        }
                    },
                    (Edit::Set { .. }, None) => Err("no engine".into()),
                    (Edit::Forget, _) if !learns => {
                        Err(format!("{engine:?} has no learning of its own").into())
                    }
                    _ => {
                        // エンジンは終了するときに学習した内容を書き出すので、終了してから変える。ロックは
                        // 外さずに引き継ぐ。
                        let held = backend.take().and_then(Backend::release).or(kept.take());
                        change(Some(&engine), &edit, held)
                    }
                }
                .inspect_err(|e| logger::warn!("cannot change the engine settings", error = e));
                if stopped {
                    discard(backend, &mut kept);
                }
                if backend.is_none() {
                    // 起動するエンジンが、自分でロックを再取得する。
                    drop(kept.take());
                    *backend = start();
                    restarted = true;
                }
                // 変更の成否と、その後にエンジンを再起動できたか（`unavailable`）は分けて返す。保存や消去は、
                // 再起動できなくても済んでいる。
                let (mut settings, stopped) = ask(backend, &engine);
                settings.failed |= edited.is_err();
                let _ = events.send(Event::Settings(settings));
                Some(match stopped {
                    Some(e) => Err(e),
                    None => Ok(Outcome {
                        commit: shown.text(),
                        ..Outcome::default()
                    }),
                })
            }
            (Some(b), Some(Command::Key(key))) if session.is_some() => Some(b.key(key)),
            (
                Some(b),
                Some(Command::Select {
                    index, candidate, ..
                }),
            ) if session.is_some() => {
                // 表示していた一覧と違えば選ばない。今の状態を返し、呼び出し側に一覧を再描画させる。
                if shown.candidates.get(index) == Some(&candidate) {
                    Some(b.select(index))
                } else {
                    Some(Ok(Outcome {
                        state: shown.clone(),
                        ..Outcome::default()
                    }))
                }
            }
            (Some(b), Some(Command::More)) if session.is_some() => Some(b.more()),
            _ => None,
        };
        let outcome = match outcome {
            Some(Ok(outcome)) => outcome,
            Some(Err(e)) => {
                logger::warn!("the input method engine stopped", error = e);
                failed |= discard(&mut backend, &mut kept);
                // キー入力の結果を受け取った後に止まったなら、その結果は使う。
                if let Some(partial) = e.downcast_ref::<Interrupted>() {
                    let preedit = partial.preedit.clone().unwrap_or_else(|| shown.text());
                    Outcome {
                        commit: format!("{}{preedit}", partial.commit),
                        used: partial.used,
                        ..Outcome::default()
                    }
                } else {
                    // 打った字を失わないよう、変換中の文字列はそのまま確定する。
                    Outcome {
                        commit: std::mem::take(&mut shown).text(),
                        ..Outcome::default()
                    }
                }
            }
            None => Outcome::default(),
        };
        let outcome = Outcome {
            commit: late + &outcome.commit,
            ..outcome
        };
        shown = outcome.state.clone();
        // 結果より先に通知し、結果を受け取った時点で、そのキー入力の後のモードが分かるようにする。入力を始めていない
        // ときも、エンジンが止まるか再起動したなら通知する（学習の消去や設定の変更、一覧での異常）。
        if session.is_some() || backend.is_none() || restarted {
            report_mode(&backend, &mut mode, &events);
        }
        if let Some(session) = session {
            let _ = events.send(Event::Update(Update {
                session,
                commit: outcome.commit,
                serial,
                unused: serial.filter(|_| typed && !outcome.used),
                state: outcome.state,
                ended: false,
            }));
        }
        if ends {
            session = None;
        }
    }
}

/// 止まったエンジンを終了させ、持っていたロックは `kept` に残す（[`Backend::release`]）。外すと、次にエンジンを再起動する
/// か学習を消すまでの間に、ほかのプロセスが同じ学習を使って書き出すことがあり、その後で消すと、そのプロセスが記録した
/// 内容まで消すためである。
fn stop_engine(backend: &mut Option<Box<dyn Backend>>, kept: &mut Option<File>) {
    if let Some(engine) = backend.take() {
        *kept = engine.release();
    }
}

#[cfg(test)]
mod tests;
