//! Windows: 同梱の変換エンジン `panther-mozc.exe`（`mozc/`）を子プロセスとして起動し、標準入出力で話す。OS の IME と、
//! 利用者がインストールした Google 日本語入力などには関わらない。
//!
//! 1 往復は、mozc の protobuf のメッセージ `Input` を送り、`Output` を受け取る。どちらも先頭に 4 バイトの長さが付く。
//! 使う項目が少ないので、protobuf は自分で読み書きする（[`put`] と [`Fields`]）。

use std::{
    io::{Read, Write},
    os::windows::process::CommandExt,
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

use super::{Backend, Engine, Key, Outcome, Result, Segment, State, keysym};

/// 実行ファイルの名前。アプリの実行ファイルの隣に置く（手元では `build.rs`、リリースでは CI がビルドする）。
const PROGRAM: &str = "panther-mozc.exe";
const ENGINE: &str = "mozc";
/// 応答を待つ上限。起動した直後の、辞書の読み込みも含む。
const CALL_TIMEOUT: Duration = Duration::from_secs(5);
/// 起動してから最初の応答を待つ時間の上限。PC の負荷が高いと、起動に時間がかかる。
const START_TIMEOUT: Duration = Duration::from_secs(30);
/// 終了を頼んでから、強制的に終了させるまでの時間。mozc は終了するときに学習した内容を書き出す。
const STOP_TIMEOUT: Duration = Duration::from_secs(2);
/// 応答を待つ間に、[`Mozc::stop`] を見る間隔。
const POLL: Duration = Duration::from_millis(20);
/// 応答の大きさの上限。候補は多くても数百なので、これより大きければ壊れている。
const MAX_OUTPUT: u32 = 16 << 20;

/// `Input.type`
mod input {
    pub const CREATE_SESSION: u64 = 1;
    pub const DELETE_SESSION: u64 = 2;
    pub const SEND_KEY: u64 = 3;
    pub const SEND_COMMAND: u64 = 5;
    pub const SET_CONFIG: u64 = 7;
}
/// `SessionCommand.type`
const SUBMIT_CANDIDATE: u64 = 7;
const UNDO: u64 = 9;
/// `KeyEvent.SpecialKey` の、変換を始めるキー。
const ON: u64 = 2;

pub(crate) struct Mozc {
    child: Child,
    /// 閉じると、mozc は学習した内容を書き出して終了する。
    stdin: Option<ChildStdin>,
    outputs: Receiver<Vec<u8>>,
    /// 始めている入力。
    session: Option<u64>,
    /// 次の応答を待つ時間の上限。
    timeout: Duration,
    /// [`crate::Ime`] をドロップした。応答を待つのをやめ、すぐに終了へ移る（辞書を書き出す時間を残す）。
    stop: Arc<AtomicBool>,
    state: State,
    /// [`State::candidates`] の、mozc での番号。
    ids: Vec<u64>,
}

impl Mozc {
    /// 実行ファイルの隣の mozc を起動し、学習した内容を `dir` に置く。
    /// `stop` が立つと、応答を待っている途中でも `Err` を返す。
    pub(crate) fn start(dir: &Path, stop: Arc<AtomicBool>) -> Result<Self> {
        let exe = std::env::current_exe()?;
        let mut program = exe.with_file_name(PROGRAM);
        // 試験の実行ファイルは target/<profile>/deps にあり、build.rs は target/<profile> に置く。配布版では探さない
        let deps = exe
            .parent()
            .filter(|d| d.file_name().is_some_and(|n| n == "deps"));
        if let Some(bin) = deps
            .and_then(Path::parent)
            .filter(|_| cfg!(debug_assertions) && !program.exists())
        {
            program = bin.join(PROGRAM);
        }
        Self::spawn(&program, &dir.join(ENGINE), stop)
    }

    fn spawn(program: &Path, profile: &Path, stop: Arc<AtomicBool>) -> Result<Self> {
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
        let mut stdout = child.stdout.take().ok_or("mozc has no output")?;
        let (sender, outputs) = mpsc::channel();
        let mut this = Self {
            child,
            stdin,
            outputs,
            session: None,
            timeout: START_TIMEOUT,
            stop,
            state: State::default(),
            ids: Vec::new(),
        };
        // パイプの読み取りには時間の上限を付けられないので、別のスレッドで読む。mozc が終了すると、このスレッドも終わる。
        thread::Builder::new()
            .name("ime-mozc".into())
            .spawn(move || {
                while let Ok(output) = read(&mut stdout) {
                    if sender.send(output).is_err() {
                        break;
                    }
                }
            })?;
        // 候補に番号を付けて見せないので、数字のキーで候補を選ぶ機能は切る（`Config.selection_shortcut`）。
        let mut config = Vec::new();
        put(&mut config, 52, 0);
        let mut body = Vec::new();
        put_bytes(&mut body, 5, &config);
        this.call(input::SET_CONFIG, &body)?;
        Ok(this)
    }

    /// `Input` を送り、`Output` を待つ。`body` は、種類とセッションの番号を除いた `Input` の中身。
    fn call(&mut self, kind: u64, body: &[u8]) -> Result<Vec<u8>> {
        let mut message = Vec::new();
        put(&mut message, 1, kind);
        if let Some(session) = self.session {
            put(&mut message, 2, session);
        }
        message.extend_from_slice(body);
        let mut framed = u32::try_from(message.len())?.to_le_bytes().to_vec();
        framed.extend_from_slice(&message);
        // 停止を頼まれたら、次の依頼を送らない（標準入力を閉じて終了させる）
        self.stopping()?;
        let stdin = self.stdin.as_mut().ok_or("mozc is stopped")?;
        stdin.write_all(&framed)?;
        stdin.flush()?;
        let output = self.answer()?;
        // 応答を受け取る間に頼まれたときも、成功にしない
        self.stopping()?;
        self.timeout = CALL_TIMEOUT;
        for field in Fields(&output) {
            if let (11, Value::Number(code @ 1..)) = field? {
                return Err(format!("mozc failed with the error code {code}").into());
            }
        }
        Ok(output)
    }

    /// [`Mozc::stop`] が立っていれば `Err`。
    fn stopping(&self) -> Result<()> {
        match self.stop.load(Ordering::Relaxed) {
            true => Err("the input method is stopping".into()),
            false => Ok(()),
        }
    }

    /// 応答を待つ。[`Mozc::stop`] が立てば、待つのをやめる。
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

    /// `call` の応答を、変換の結果として読む。
    fn convert(&mut self, kind: u64, body: &[u8]) -> Result<Outcome> {
        let output = self.call(kind, body)?;
        let (outcome, ids) = outcome(&output)?;
        self.state = outcome.state.clone();
        self.ids = ids;
        Ok(outcome)
    }

    /// 何もせず、今の状態を返す。
    fn unchanged(&self) -> Outcome {
        Outcome {
            state: self.state.clone(),
            ..Outcome::default()
        }
    }

    fn special(&mut self, key: u64) -> Result<Outcome> {
        let mut event = Vec::new();
        put(&mut event, 3, key);
        let mut body = Vec::new();
        put_bytes(&mut body, 3, &event);
        self.convert(input::SEND_KEY, &body)
    }
}

impl Drop for Mozc {
    fn drop(&mut self) {
        self.stdin = None;
        let deadline = Instant::now() + STOP_TIMEOUT;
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

impl Backend for Mozc {
    fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn engines(&mut self) -> Result<Vec<Engine>> {
        // 終了したエンジンを一覧に出さない。ワーカーは一覧を空にし、次の `Begin` まで起動し直さない
        if !self.alive() {
            return Err("mozc has exited".into());
        }
        Ok(vec![Engine {
            id: ENGINE.into(),
            name: "Mozc".into(),
            language: "ja".into(),
        }])
    }

    fn begin(&mut self, engine: &str) -> Result<()> {
        self.end()?;
        if engine != ENGINE {
            logger::warn!("the input method engine is missing", engine = engine);
            return Ok(());
        }
        // 入力ごとに作り直すので、前の入力欄の文脈と、無変換キーなどで替えた文字の種類は残らない。
        let output = self.call(input::CREATE_SESSION, &[])?;
        for field in Fields(&output) {
            if let (1, Value::Number(id)) = field? {
                self.session = Some(id);
            }
        }
        if self.session.is_none() {
            return Err("mozc did not start a session".into());
        }
        self.special(ON).map(drop)
    }

    fn key(&mut self, key: Key) -> Result<Outcome> {
        match event(key) {
            Some(event) if self.session.is_some() => {
                let mut body = Vec::new();
                put_bytes(&mut body, 3, &event);
                self.convert(input::SEND_KEY, &body)
            }
            _ => Ok(self.unchanged()),
        }
    }

    fn select(&mut self, index: usize) -> Result<Outcome> {
        let Some(&id) = self.ids.get(index) else {
            return Ok(self.unchanged());
        };
        // 変換の対象の文節までを確定する。後ろに文節が残れば、続けて変換できる。
        let mut command = Vec::new();
        put(&mut command, 1, SUBMIT_CANDIDATE);
        put(&mut command, 2, id);
        let mut body = Vec::new();
        put_bytes(&mut body, 4, &command);
        self.convert(input::SEND_COMMAND, &body)
    }

    /// mozc は候補を一度にすべて返すので、続きは無い。
    fn more(&mut self) -> Result<Outcome> {
        Ok(self.unchanged())
    }

    fn end(&mut self) -> Result<()> {
        (self.state, self.ids) = Default::default();
        if self.session.is_some() {
            self.call(input::DELETE_SESSION, &[])?;
            self.session = None;
        }
        Ok(())
    }
}

/// 打鍵を mozc の `KeyEvent` にする。mozc に無いキーは `None`。
fn event(key: Key) -> Option<Vec<u8>> {
    // Windows キーとの組み合わせは、mozc では表せない。
    if key.super_key {
        return None;
    }
    let mut event = Vec::new();
    let mut shift = key.shift;
    if let Some(special) = special(key.keysym) {
        put(&mut event, 3, special);
    } else {
        let c = keysym::to_char(key.keysym)?;
        if c.is_ascii() {
            put(&mut event, 1, c as u64);
            // Shift は文字に反映されている。
            shift &= key.control || key.alt;
        } else {
            put_bytes(&mut event, 5, c.encode_utf8(&mut [0; 4]).as_bytes());
            shift = false;
        }
    }
    for (pressed, modifier) in [(key.control, 1), (key.alt, 2), (shift, 4)] {
        if pressed {
            put(&mut event, 4, modifier);
        }
    }
    Some(event)
}

/// 文字でないキーの、mozc の `SpecialKey` の番号。
fn special(keysym: u32) -> Option<u64> {
    Some(match keysym {
        keysym::SPACE => 4,
        keysym::RETURN => 5,
        keysym::LEFT => 6,
        keysym::RIGHT => 7,
        keysym::UP => 8,
        keysym::DOWN => 9,
        keysym::ESCAPE => 10,
        0xffff => 11, // Delete
        keysym::BACKSPACE => 12,
        0xff23 => 13,          // 変換
        0xff22 => 14,          // 無変換
        0xff25 | 0xff27 => 15, // ひらがな、カタカナ/ひらがな
        0xff50 => 16,          // Home
        0xff57 => 17,          // End
        keysym::TAB => 18,
        0xffbe..=0xffc9 => 19 + u64::from(keysym - 0xffbe), // F1 から F12
        0xff55 => 31,                                       // Page Up
        0xff56 => 32,                                       // Page Down
        0xff30 => 46,                                       // 英数
        0xffb0..=0xffb9 => 47 + u64::from(keysym - 0xffb0), // テンキーの 0 から 9
        0xffaa => 57,                                       // テンキーの *
        0xffab => 58,                                       // テンキーの +
        0xff8d => 59,                                       // テンキーの Enter
        0xffad => 60,                                       // テンキーの -
        0xffae => 61,                                       // テンキーの .
        0xffaf => 62,                                       // テンキーの /
        0xff2a => 65,                                       // 半角/全角
        0xff26 => 67,                                       // カタカナ
        _ => return None,
    })
}

/// `Output` から、変換の結果と、候補の番号を読む。
fn outcome(output: &[u8]) -> Result<(Outcome, Vec<u64>)> {
    let mut outcome = Outcome::default();
    let mut ids = Vec::new();
    let mut undo = false;
    for field in Fields(output) {
        match field? {
            (3, Value::Number(consumed)) => outcome.used = consumed != 0,
            // Result.value
            (4, Value::Bytes(result)) => outcome.commit = text(result, 2)?,
            (5, Value::Bytes(preedit)) => {
                for field in Fields(preedit) {
                    let (2, Value::Bytes(segment)) = field? else {
                        continue;
                    };
                    let mut focused = false;
                    for field in Fields(segment) {
                        if let (3, Value::Number(annotation)) = field? {
                            focused = annotation == 2;
                        }
                    }
                    outcome.state.preedit.push(Segment {
                        text: text(segment, 4)?,
                        focused,
                    });
                }
            }
            // Callback.session_command。確定の取り消し（UNDO）は、確定した字をアプリが消せるときの依頼なので、応じない。
            (18, Value::Bytes(callback)) => {
                for field in Fields(callback) {
                    if let (1, Value::Bytes(command)) = field? {
                        for field in Fields(command) {
                            undo |= matches!(field?, (1, Value::Number(UNDO)));
                        }
                    }
                }
            }
            // 候補の窓（candidate_window）は 1 ページ分なので、すべての候補（all_candidate_words）を使う。
            (14, Value::Bytes(list)) => {
                for field in Fields(list) {
                    match field? {
                        (1, Value::Number(index)) => {
                            outcome.state.selected = usize::try_from(index).ok();
                        }
                        (2, Value::Bytes(candidate)) => {
                            let mut id = 0;
                            for field in Fields(candidate) {
                                if let (1, Value::Number(value)) = field? {
                                    id = value;
                                }
                            }
                            ids.push(id);
                            outcome.state.candidates.push(text(candidate, 4)?);
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    outcome.used &= !undo;
    let count = outcome.state.candidates.len();
    outcome.state.selected = outcome.state.selected.filter(|&i| i < count);
    Ok((outcome, ids))
}

/// メッセージの文字列の項目 `tag`。無ければ空。
fn text(message: &[u8], tag: u64) -> Result<String> {
    let mut text = String::new();
    for field in Fields(message) {
        match field? {
            (t, Value::Bytes(bytes)) if t == tag => text = str::from_utf8(bytes)?.to_owned(),
            _ => {}
        }
    }
    Ok(text)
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

fn put_varint(to: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        to.push(value as u8 | 0x80);
        value >>= 7;
    }
    to.push(value as u8);
}

/// 数の項目を書く。
fn put(to: &mut Vec<u8>, tag: u64, value: u64) {
    put_varint(to, tag << 3);
    put_varint(to, value);
}

/// 文字列か、入れ子のメッセージの項目を書く。
fn put_bytes(to: &mut Vec<u8>, tag: u64, value: &[u8]) {
    put_varint(to, tag << 3 | 2);
    put_varint(to, value.len() as u64);
    to.extend_from_slice(value);
}

#[derive(Debug, PartialEq, Eq)]
enum Value<'a> {
    Number(u64),
    /// 文字列、入れ子のメッセージ、グループ（中身）。
    Bytes(&'a [u8]),
}

/// protobuf のメッセージの項目（番号と値）を、先頭から順に読む。
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn varint(&mut self) -> Option<u64> {
        let mut value = 0;
        for shift in (0..64).step_by(7) {
            let (&byte, rest) = self.0.split_first()?;
            self.0 = rest;
            value |= u64::from(byte & 0x7f) << shift;
            if byte < 0x80 {
                return Some(value);
            }
        }
        None
    }

    fn take(&mut self, size: u64) -> Option<&'a [u8]> {
        let (value, rest) = self.0.split_at_checked(usize::try_from(size).ok()?)?;
        self.0 = rest;
        Some(value)
    }

    /// 項目を 1 つ読む。グループの終わりの印なら、値は `None`。
    fn field(&mut self) -> Option<(u64, Option<Value<'a>>)> {
        let key = self.varint()?;
        let tag = key >> 3;
        let value = match key & 7 {
            0 => Value::Number(self.varint()?),
            1 => Value::Bytes(self.take(8)?),
            2 => {
                let size = self.varint()?;
                Value::Bytes(self.take(size)?)
            }
            3 => Value::Bytes(self.group(tag)?),
            4 => return Some((tag, None)),
            5 => Value::Bytes(self.take(4)?),
            _ => return None,
        };
        Some((tag, Some(value)))
    }

    /// グループ `tag` の中身。長さは書かれていないので、終わりの印まで読み進める。
    fn group(&mut self, tag: u64) -> Option<&'a [u8]> {
        let start = self.0;
        loop {
            let size = start.len() - self.0.len();
            if let (end, None) = self.field()? {
                return (end == tag).then(|| &start[..size]);
            }
        }
    }
}

impl<'a> Iterator for Fields<'a> {
    type Item = Result<(u64, Value<'a>)>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.0.is_empty() {
            return None;
        }
        Some(match self.field() {
            Some((tag, Some(value))) => Ok((tag, value)),
            _ => {
                self.0 = &[];
                Err("mozc sent a broken message".into())
            }
        })
    }
}

#[cfg(test)]
mod tests;
