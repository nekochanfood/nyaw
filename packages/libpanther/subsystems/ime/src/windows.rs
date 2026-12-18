//! Windows: 同梱の変換エンジンを子プロセスとして起動し、標準入出力で話す。OS の IME と、利用者がインストールした変換エンジンには
//! 関わらない。
//!
//! 日本語は mozc（[`mozc`]）、中国語と韓国語は Rime と libhangul（[`panther`]）を使う。どちらも使うときまで起動しない。

use std::{
    fs::File,
    io::{Read, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

use super::{
    Backend, Choice, Dictionary, Engine, Key, Learning, Mode, OFF, ON, Outcome, Reading, Result,
    Settings, Store, Word,
};

mod mozc;
mod panther;

/// 応答を待つ上限。初めて使うときの、辞書の読み込みも含む。
const CALL_TIMEOUT: Duration = Duration::from_secs(5);
/// 起動してから最初の応答を待つ時間の上限。PC の負荷が高いと、起動に時間がかかる。
const START_TIMEOUT: Duration = Duration::from_secs(30);
/// 終了を頼んでから、強制的に終了させるまでの時間。エンジンは終了するときに学習した内容を書き出す。
const STOP_TIMEOUT: Duration = Duration::from_secs(2);
/// 応答を待つ間に、[`Program::stop`] を見る間隔。
const POLL: Duration = Duration::from_millis(20);
/// 応答の大きさの上限。候補は多くても数百なので、これより大きければ壊れている。
const MAX_OUTPUT: u32 = 16 << 20;

fn engine(id: &str, name: &str, language: &str) -> Engine {
    Engine {
        id: id.into(),
        name: name.into(),
        language: language.into(),
        letters: "",
    }
}

/// `lock` は、学習した内容の保存先のロック（`crate::lock`）。mozc は保存先に自分のロックを取るので、渡さない。
pub(crate) fn backend(dir: &Path, stop: &Arc<AtomicBool>, _: &File) -> Result<Box<dyn Backend>> {
    let mut engines = Engines::new(dir, stop.clone())?;
    // エンジンを同梱していないビルドは、起動しなかったことにする（呼び出し側がロックをすぐ外す。一覧を返しただけで持ち
    // 続けると、同じ保存先を使うほかのプロセスが、変換も学習の消去もできない）。
    if engines.engines()?.is_empty() {
        return Err("no input method engine is bundled".into());
    }
    Ok(Box::new(engines))
}

/// 好みの項目（[`Choice`]）の定義。
struct Preference {
    id: &'static str,
    name: &'static str,
    /// 選べる値の ID と名前。空なら、オンとオフの項目。
    values: &'static [(&'static str, &'static str)],
    default: &'static str,
}

const fn switch(id: &'static str, name: &'static str, on: bool) -> Preference {
    Preference {
        id,
        name,
        values: &[],
        default: if on { ON } else { OFF },
    }
}

impl Preference {
    /// `value` は、この項目で選べる値。
    fn accepts(&self, value: &str) -> bool {
        match self.values {
            [] => [ON, OFF].contains(&value),
            values => values.iter().any(|(id, _)| *id == value),
        }
    }

    /// `engine` の今の値。設定を読めなければ（`store` が `None`）既定値にするが、学習を止めていたかもしれないので、
    /// 学習はしない。
    fn current<'a>(&self, store: Option<&'a Store>, engine: &str) -> &'a str {
        match store {
            Some(store) => self.value(store, engine),
            None if (engine, self.id) == (mozc::ENGINE, mozc::LEARNING) => "off",
            None => self.default,
        }
    }

    /// `engine` の、保存してある値（無いか、選べない値なら既定値）。
    fn value<'a>(&self, store: &'a Store, engine: &str) -> &'a str {
        let saved = store.option(engine, self.id).filter(|v| self.accepts(v));
        saved.unwrap_or(self.default)
    }
}

fn preferences(engine: &str) -> &'static [Preference] {
    match engine {
        mozc::ENGINE => &mozc::PREFERENCES,
        _ => panther::engine(engine).map_or(&[], |e| e.preferences),
    }
}

/// `engine` の辞書（単語は空）と、その保存に使うエンジンの ID。
pub(crate) fn dictionary(engine: &str) -> Option<(&'static str, Dictionary)> {
    let (key, reading, kinds) = match engine {
        mozc::ENGINE => (mozc::ENGINE, Reading::Kana, &mozc::KINDS[..]),
        _ => {
            let engine = panther::engine(engine)?;
            (engine.id, engine.reading?, &[][..])
        }
    };
    let dictionary = Dictionary {
        reading,
        kinds: kinds.iter().map(|(_, id)| (*id).into()).collect(),
        words: Vec::new(),
    };
    Some((key, dictionary))
}

/// fcitx5 は Linux だけで使う。
pub(crate) fn registered() -> Vec<super::Registered> {
    Vec::new()
}

pub(crate) fn learned_together(_: &str) -> bool {
    false
}

pub(crate) fn pad_digits(engine: &str) -> bool {
    engine == panther::PINYIN
}

pub(crate) fn learning(dir: &Path, engine: &str) -> Learning {
    match learned(dir, Some(engine)).is_ok_and(|learned| !learned.is_empty()) {
        true => Learning::Own,
        false => Learning::Unknown,
    }
}

/// `word` を、`key` の辞書に書けるか。このエンジンの辞書には、登録できる単語はすべて書ける。
pub(crate) fn writable(_: &str, _: &Word) -> bool {
    true
}

/// `engine`（`None` ならすべてのエンジン）が学習した内容の置き場。`dir` は設定の保存先。
pub(crate) fn learned(dir: &Path, engine: Option<&str>) -> Result<Vec<PathBuf>> {
    let learned = match engine {
        None => &[mozc::ENGINE, panther::PROFILE][..],
        Some(mozc::ENGINE) => &[mozc::ENGINE],
        Some(engine) => panther::engine(engine).map_or(&[][..], |e| e.learned),
    };
    Ok(learned.iter().map(|path| dir.join(path)).collect())
}

/// 同梱のエンジン。実行ファイルごとに 1 つのプロセスを使う。
pub(crate) struct Engines {
    /// アプリの実行ファイルのある場所。
    programs: PathBuf,
    /// 学習した内容の保存先。
    dir: PathBuf,
    stop: Arc<AtomicBool>,
    mozc: Option<mozc::Mozc>,
    panther: Option<panther::Panther>,
    /// 始めている入力のエンジン。
    current: Option<Process>,
    /// 12 キーから打つ（[`Backend::set_pad`]）。
    pad: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Process {
    Mozc,
    Panther,
}

impl Engines {
    /// 学習した内容を `dir` に置く。`stop` が立つと、応答を待っている途中でも `Err` を返す。
    pub(crate) fn new(dir: &Path, stop: Arc<AtomicBool>) -> Result<Self> {
        let program = std::env::current_exe()?;
        let mut programs = program.parent().ok_or("no program directory")?;
        // 試験の実行ファイルは target/<profile>/deps にあり、build.rs は target/<profile> に置く。配布版では探さない
        let missing = |dir: &Path| {
            [mozc::PROGRAM, panther::PROGRAM]
                .iter()
                .all(|p| !dir.join(p).exists())
        };
        if cfg!(debug_assertions)
            && programs.file_name().is_some_and(|n| n == "deps")
            && missing(programs)
        {
            programs = programs.parent().unwrap_or(programs);
        }
        Ok(Self::at(programs, dir, stop))
    }

    fn at(programs: &Path, dir: &Path, stop: Arc<AtomicBool>) -> Self {
        Self {
            programs: programs.into(),
            dir: dir.into(),
            stop,
            mozc: None,
            panther: None,
            current: None,
            pad: false,
        }
    }

    fn current(&mut self) -> Option<&mut dyn Backend> {
        match self.current? {
            Process::Mozc => self.mozc.as_mut().map(|b| b as _),
            Process::Panther => self.panther.as_mut().map(|b| b as _),
        }
    }

    /// 始めている入力のエンジンを呼ぶ。始めていなければ、何も変換しない。
    fn call(&mut self, call: impl FnOnce(&mut dyn Backend) -> Result<Outcome>) -> Result<Outcome> {
        let result = self.current().map_or_else(|| Ok(Outcome::default()), call);
        self.checked(result)
    }

    /// 両方のプロセスに終了を頼む。終了を待つのは 1 つずつなので、同じ期限で待つ（両方で Ime の待つ 3 秒に収める）。
    /// 期限は最初に頼んだ時に決め、後から延ばさない。
    fn ask_to_stop(&mut self) {
        let deadline = Instant::now() + STOP_TIMEOUT;
        let programs = [
            self.mozc.as_mut().map(|m| &mut m.program),
            self.panther.as_mut().map(|p| &mut p.program),
        ];
        for program in programs.into_iter().flatten() {
            program.stdin = None;
            program.deadline.get_or_insert(deadline);
        }
    }

    /// 始めている入力のエンジンが `Err` を返したら、そのプロセスだけを終了する（次に使うときに起動し直す）。ほかの
    /// プロセスは、使い続ける（[`Backend::recovers`]）。
    fn checked<T>(&mut self, result: Result<T>) -> Result<T> {
        if result.is_err() {
            // 止めるよう頼まれて返した `Err` なら、ほかのプロセスも続けて止める。先に両方へ同じ期限を決めておかないと、
            // 1 つずつ待つ時間が重なり、Ime の待つ時間を超える。
            if self.stop.load(Ordering::Relaxed) {
                self.ask_to_stop();
            }
            match self.current.take() {
                Some(Process::Mozc) => self.mozc = None,
                Some(Process::Panther) => self.panther = None,
                None => {}
            }
        }
        result
    }
}

impl Drop for Engines {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Engines {
    /// 動いているプロセスを終了させる。
    fn stop(&mut self) {
        self.ask_to_stop();
        (self.mozc, self.panther, self.current) = (None, None, None);
    }

    /// `process` だけを終了させる（次に使うときに起動し直す）。終了を待つ間に止めるよう頼まれたら（[`crate::Ime`] の
    /// ドロップ）、もう一方のプロセスにもすぐ終了を頼む。待つのを 1 つずつにすると、Ime の待つ 3 秒を超える。
    fn stop_one(&mut self, process: Process) {
        let program = match process {
            Process::Mozc => self.mozc.as_mut().map(|m| &mut m.program),
            Process::Panther => self.panther.as_mut().map(|p| &mut p.program),
        };
        if let Some(program) = program {
            program.stdin = None;
            let deadline = *program
                .deadline
                .get_or_insert_with(|| Instant::now() + STOP_TIMEOUT);
            while program.alive() && Instant::now() < deadline && !self.stop.load(Ordering::Relaxed)
            {
                thread::sleep(Duration::from_millis(10));
            }
        }
        if self.stop.load(Ordering::Relaxed) {
            self.ask_to_stop();
        }
        match process {
            Process::Mozc => self.mozc = None,
            Process::Panther => self.panther = None,
        }
        if self.current == Some(process) {
            self.current = None;
        }
    }
}

impl Backend for Engines {
    fn set_pad(&mut self, pad: bool) {
        self.pad = pad;
    }

    fn engines(&mut self) -> Result<Vec<Engine>> {
        let mut engines = Vec::new();
        if self.programs.join(mozc::PROGRAM).exists() {
            engines.push(engine(mozc::ENGINE, "Mozc", "ja"));
        }
        if self.programs.join(panther::PROGRAM).exists() {
            engines.extend(panther::engines(&Store::load_or_default(&self.dir)));
        }
        Ok(engines)
    }

    fn begin(&mut self, engine: &str) -> Result<()> {
        // 前の入力の後に終了したプロセスは、ここで起動し直す（使ってから落ちたと分かるのを待たない）。
        if self.mozc.as_mut().is_some_and(|m| !m.program.alive()) {
            self.mozc = None;
        }
        if self.panther.as_mut().is_some_and(|p| !p.program.alive()) {
            self.panther = None;
        }
        // 前のエンジンを終えられなくても（そのプロセスは終了する）、次のエンジンは始める。
        if let Err(e) = self.end() {
            logger::warn!("the input method engine stopped", error = e);
        }
        // 止めるよう頼まれた後は、次のプロセスを起動しない（起動すると、その終了を Ime の待つ時間の後まで待つことになる）。
        if self.stop.load(Ordering::Relaxed) {
            self.ask_to_stop();
            return Err("the input method is stopping".into());
        }
        let process = if engine == mozc::ENGINE {
            Process::Mozc
        } else if panther::engine(engine).is_some() {
            Process::Panther
        } else {
            logger::warn!("the input method engine is missing", engine = engine);
            return Ok(());
        };
        // 起動できなければ、そのプロセスは無いまま（次の `begin` で起動し直す）。ほかのプロセスはそのまま使える。
        match process {
            Process::Mozc if self.mozc.is_none() => {
                let program = self.programs.join(mozc::PROGRAM);
                self.mozc = Some(mozc::Mozc::start(&program, &self.dir, self.stop.clone())?);
            }
            Process::Panther if self.panther.is_none() => {
                let program = self.programs.join(panther::PROGRAM);
                self.panther = Some(panther::Panther::start(
                    &program,
                    &self.dir,
                    self.stop.clone(),
                )?);
            }
            _ => {}
        }
        self.current = Some(process);
        if let Some(panther) = &mut self.panther {
            panther.set_pad(self.pad);
        }
        let begun = self.current().map_or(Ok(()), |b| b.begin(engine));
        self.checked(begun)
    }

    fn key(&mut self, key: Key) -> Result<Outcome> {
        self.call(|b| b.key(key))
    }

    fn select(&mut self, index: usize) -> Result<Outcome> {
        self.call(|b| b.select(index))
    }

    fn more(&mut self) -> Result<Outcome> {
        self.call(|b| b.more())
    }

    fn mode(&self) -> Option<Mode> {
        match self.current? {
            Process::Mozc => self.mozc.as_ref()?.mode(),
            Process::Panther => None,
        }
    }

    fn end(&mut self) -> Result<()> {
        let ended = self.current().map_or(Ok(()), |b| b.end());
        let ended = self.checked(ended);
        self.current = None;
        ended
    }

    fn settings(&mut self, engine: &str) -> Result<Settings> {
        let store = Store::load(&self.dir).ok();
        let named = |(id, name): &(&str, &str)| ((*id).to_owned(), (*name).to_owned());
        let options = preferences(engine).iter().map(|p| Choice {
            id: p.id.into(),
            name: p.name.into(),
            value: p.current(store.as_ref(), engine).into(),
            values: p.values.iter().map(named).collect(),
        });
        let mut settings = crate::describe(&self.dir, engine, options.collect());
        // 動いている mozc が、登録した単語を読めていない。
        settings.failed |=
            engine == mozc::ENGINE && self.mozc.as_ref().is_some_and(|m| !m.dictionary);
        Ok(settings)
    }

    /// 好みは、エンジンを起動するときか入力を始めるときに渡す。どちらでも変わるように、`engine` のプロセスを終了させる。
    /// ほかのプロセスは使い続ける（終了の期限を超えて、まだ書き出していない学習を失わないように）。
    fn set(&mut self, engine: &str, id: &str, value: &str) -> Result<()> {
        let preference = preferences(engine).iter().find(|p| p.id == id);
        if !preference.is_some_and(|p| p.accepts(value)) {
            return Err(format!("{engine} cannot set {id} to {value}").into());
        }
        Store::set(&self.dir, engine, id, value)?;
        self.stop_one(match engine {
            mozc::ENGINE => Process::Mozc,
            _ => Process::Panther,
        });
        Ok(())
    }

    fn recovers(&mut self) -> bool {
        true
    }
}

/// エンジンのプロセス。依頼も応答も、先頭に 4 バイトの長さ（リトルエンディアン）が付く。
struct Program {
    child: Child,
    /// 閉じると、エンジンは学習した内容を書き出して終了する。
    stdin: Option<ChildStdin>,
    outputs: Receiver<Vec<u8>>,
    /// 次の応答を待つ時間の上限。
    timeout: Duration,
    /// [`crate::Ime`] をドロップした。応答を待つのをやめ、すぐに終了へ移る（辞書を書き出す時間を残す）。
    stop: Arc<AtomicBool>,
    /// 強制的に終了させる時刻。終了を頼んだ時に決める（無ければ、ドロップしてから [`STOP_TIMEOUT`] 後）。
    deadline: Option<Instant>,
}

impl Program {
    /// `program` を起動し、学習した内容を `profile` に置かせる。
    fn start(program: &Path, profile: &Path, stop: Arc<AtomicBool>) -> Result<Self> {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::fs::create_dir_all(profile)?;
        let mut child = Command::new(program)
            .arg(profile)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("{}: {e}", program.display()))?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let (sender, outputs) = mpsc::channel();
        let this = Self {
            child,
            stdin,
            outputs,
            timeout: START_TIMEOUT,
            stop,
            deadline: None,
        };
        let mut stdout = stdout.ok_or("the engine has no output")?;
        // パイプの読み取りには時間の上限を付けられないので、別のスレッドで読む。エンジンが終了すると、このスレッドも終わる。
        thread::Builder::new()
            .name("ime-engine".into())
            .spawn(move || {
                while let Ok(output) = read(&mut stdout) {
                    if sender.send(output).is_err() {
                        break;
                    }
                }
            })?;
        Ok(this)
    }

    /// まだ動いている。
    fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// 依頼を送り、応答を待つ。
    fn call(&mut self, message: &[u8]) -> Result<Vec<u8>> {
        let mut framed = u32::try_from(message.len())?.to_le_bytes().to_vec();
        framed.extend_from_slice(message);
        // 停止を頼まれたら、次の依頼を送らない（標準入力を閉じて終了させる）
        self.stopping()?;
        let stdin = self.stdin.as_mut().ok_or("the engine is stopped")?;
        stdin.write_all(&framed)?;
        stdin.flush()?;
        let output = self.answer()?;
        // 応答を受け取る間に頼まれたときも、成功にしない
        self.stopping()?;
        self.timeout = CALL_TIMEOUT;
        Ok(output)
    }

    /// [`Program::stop`] が立っていれば `Err`。
    fn stopping(&self) -> Result<()> {
        match self.stop.load(Ordering::Relaxed) {
            true => Err("the input method is stopping".into()),
            false => Ok(()),
        }
    }

    /// 応答を待つ。[`Program::stop`] が立てば、待つのをやめる。
    fn answer(&self) -> Result<Vec<u8>> {
        let deadline = Instant::now() + self.timeout;
        loop {
            self.stopping()?;
            let left = deadline.saturating_duration_since(Instant::now());
            match self.outputs.recv_timeout(left.min(POLL)) {
                Ok(output) => return Ok(output),
                Err(RecvTimeoutError::Timeout) if !left.is_zero() => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        self.stdin = None;
        let deadline = *self
            .deadline
            .get_or_insert_with(|| Instant::now() + STOP_TIMEOUT);
        while matches!(self.child.try_wait(), Ok(None)) {
            if Instant::now() > deadline {
                let _ = self.child.kill();
                let _ = self.child.wait();
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

/// 長さの付いた応答を 1 つ読む。
fn read(from: &mut impl Read) -> std::io::Result<Vec<u8>> {
    let mut size = [0; 4];
    from.read_exact(&mut size)?;
    let size = u32::from_le_bytes(size);
    if size > MAX_OUTPUT {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let mut output = vec![0; size as usize];
    from.read_exact(&mut output)?;
    Ok(output)
}

#[cfg(test)]
mod test;
