//! 日本語の変換エンジン `panther-mozc.exe`（`mozc/`）。1往復は、Mozc の protobuf のメッセージ `Input` を送り、`Output` を
//! 受け取る。使う項目が少ないので、protobuf は自分で読み書きする（[`put`] と [`Fields`]）。

use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

use super::{Preference, Program, switch};
use crate::{Backend, Engine, Key, Mode, ON, Outcome, Result, Segment, State, Store, Word, keysym};

/// 実行ファイルの名前。アプリの実行ファイルの隣に置く（手元では `build.rs`、リリースでは CI がビルドする）。
pub(super) const PROGRAM: &str = "panther-mozc.exe";
pub(super) const ENGINE: &str = "mozc";

/// `Input.type`
mod input {
    pub const CREATE_SESSION: u64 = 1;
    pub const DELETE_SESSION: u64 = 2;
    pub const SEND_KEY: u64 = 3;
    pub const SEND_COMMAND: u64 = 5;
    pub const SET_CONFIG: u64 = 7;
}
/// 学習するかの好み。
pub(super) const LEARNING: &str = "learning";

/// 好みの項目。`TAGS` の同じ位置が `Config` の項目の番号で、`values` の順が Mozc の列挙の番号になる。
pub(super) const PREFERENCES: [Preference; 8] = [
    Preference {
        id: "punctuation",
        name: "Punctuation",
        values: &[
            ("ja", "、。"),
            ("latin", "，．"),
            ("ja-latin", "、．"),
            ("latin-ja", "，。"),
        ],
        default: "ja",
    },
    Preference {
        id: "symbols",
        name: "Brackets and middle dot",
        values: &[
            ("corner-dot", "「」・"),
            ("square-slash", "［］／"),
            ("corner-slash", "「」／"),
            ("square-dot", "［］・"),
        ],
        default: "corner-dot",
    },
    Preference {
        id: "space",
        name: "Space",
        values: &[
            ("auto", "Follow the input mode"),
            ("full", "Full width"),
            ("half", "Half width"),
        ],
        default: "auto",
    },
    Preference {
        id: LEARNING,
        name: "Learning",
        values: &[
            ("on", "Learn"),
            ("read-only", "Use but do not add"),
            ("off", "Do not use"),
        ],
        default: "on",
    },
    switch("suggest-history", "Suggest from history", true),
    switch("suggest-dictionary", "Suggest from the dictionary", true),
    switch("realtime", "Convert while typing", true),
    switch("emoji", "Convert to emoji", false),
];
const TAGS: [u64; PREFERENCES.len()] = [45, 46, 47, 50, 100, 101, 102, 89];

/// 単語の種類と、`UserDictionary.PosType` の番号。活用するものは、語幹だけを登録する決まりが分かりにくいので出さない。
pub(super) const KINDS: [(u64, &str); 13] = [
    (1, "noun"),
    (4, "proper-noun"),
    (5, "person"),
    (6, "family-name"),
    (7, "first-name"),
    (8, "organization"),
    (9, "place"),
    (10, "noun-suru"),
    (11, "noun-na"),
    (14, "symbol"),
    (15, "emoticon"),
    (2, "abbreviation"),
    (44, "suppression"),
];

/// ユーザーの辞書のファイル。Mozc は起動するときに読む。
const DICTIONARY: &str = "user_dictionary.db";

/// 単語を Mozc の `UserDictionaryStorage` にする。
fn storage(words: &[Word]) -> Vec<u8> {
    let mut dictionary = Vec::new();
    put(&mut dictionary, 1, 1);
    put_bytes(&mut dictionary, 3, b"panther");
    for word in words {
        let kind = KINDS.iter().find(|(_, id)| *id == word.kind);
        let mut entry = Vec::new();
        put_bytes(&mut entry, 1, word.reading.as_bytes());
        put_bytes(&mut entry, 2, word.text.as_bytes());
        put(&mut entry, 5, kind.map_or(1, |(number, _)| *number));
        put_bytes(&mut dictionary, 4, &entry);
    }
    let mut storage = Vec::new();
    put_bytes(&mut storage, 2, &dictionary);
    storage
}

/// `SessionCommand.type`
const SUBMIT_CANDIDATE: u64 = 7;
const UNDO: u64 = 9;
/// `KeyEvent.SpecialKey` の、変換を始めるキー。
const KEY_ON: u64 = 2;

pub(super) struct Mozc {
    pub(super) program: Program,
    /// 起動するときに、登録した単語を Mozc の辞書に書けた。
    pub(super) dictionary: bool,
    /// 始めている入力。
    session: Option<u64>,
    state: State,
    /// [`State::candidates`] の、Mozc での番号。
    ids: Vec<u64>,
    mode: Option<Mode>,
    /// 起動するときに渡した設定（Mozc の `Config`）。
    config: Vec<u8>,
    /// 次の入力を覚えないか。Mozc に渡してある設定がどちらかは `told`。
    private: bool,
    told: bool,
}

impl Mozc {
    /// `program` の Mozc を起動し、`dir` に保存した設定を渡す。学習した内容も `dir` に置く。
    pub(super) fn start(program: &Path, dir: &Path, stop: Arc<AtomicBool>) -> Result<Self> {
        let store = Store::load(dir)
            .inspect_err(|e| logger::warn!("cannot read the input method settings", error = e))
            .ok();
        let profile = dir.join(ENGINE);
        // 辞書を書けなくても、変換は使えるようにする（登録した単語が無いだけ）。設定の画面には失敗を通知する。前の辞書は
        // 消す（消した単語を候補に出さない）。前の辞書も消せなければ、起動しない。
        let path = profile.join(DICTIONARY);
        let words = store.as_ref().map_or(&[][..], |s| s.words(ENGINE));
        let dictionary = match os::replace_private_file(&path, storage(words)) {
            Ok(()) => true,
            Err(e) => {
                logger::warn!("cannot write the dictionary for mozc", error = e);
                match std::fs::remove_file(&path) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                    _ => false,
                }
            }
        };
        let mut this = Self {
            program: Program::start(program, &profile, stop)?,
            dictionary,
            session: None,
            state: State::default(),
            ids: Vec::new(),
            mode: None,
            config: Vec::new(),
            private: false,
            told: false,
        };
        // 候補に番号を付けて見せないので、数字のキーで候補を選ぶ機能は切る（`Config.selection_shortcut`）。
        let mut config = Vec::new();
        put(&mut config, 52, 0);
        for (preference, tag) in PREFERENCES.iter().zip(TAGS) {
            let value = preference.current(store.as_ref(), ENGINE);
            let at = preference.values.iter().position(|(id, _)| *id == value);
            put(
                &mut config,
                tag,
                at.map_or(u64::from(value == ON), |i| i as u64),
            );
        }
        this.config = config;
        this.configure()?;
        Ok(this)
    }

    /// 設定を渡す。覚えない入力では、`Config.incognito_mode` も立てる。
    fn configure(&mut self) -> Result<()> {
        let mut config = self.config.clone();
        put(&mut config, 20, u64::from(self.private));
        let mut body = Vec::new();
        put_bytes(&mut body, 5, &config);
        self.call(input::SET_CONFIG, &body)?;
        self.told = self.private;
        Ok(())
    }

    /// `Input` を送り、`Output` を待つ。`body` は、種類とセッションの番号を除いた `Input` の内容。
    fn call(&mut self, kind: u64, body: &[u8]) -> Result<Vec<u8>> {
        let mut message = Vec::new();
        put(&mut message, 1, kind);
        if let Some(session) = self.session {
            put(&mut message, 2, session);
        }
        message.extend_from_slice(body);
        let output = self.program.call(&message)?;
        for field in Fields(&output) {
            if let (11, Value::Number(code @ 1..)) = field? {
                return Err(format!("mozc failed with the error code {code}").into());
            }
        }
        Ok(output)
    }

    /// `call` の応答を、変換の結果として読む。
    fn convert(&mut self, kind: u64, body: &[u8]) -> Result<Outcome> {
        let output = self.call(kind, body)?;
        let (outcome, ids) = outcome(&output)?;
        self.state = outcome.state.clone();
        self.ids = ids;
        self.mode = mode(&output)?.or(self.mode);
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

impl Backend for Mozc {
    fn engines(&mut self) -> Result<Vec<Engine>> {
        Ok(vec![super::engine(ENGINE, "Mozc", "ja")])
    }

    fn set_private(&mut self, private: bool) {
        self.private = private;
    }

    fn begin(&mut self, engine: &str) -> Result<()> {
        self.end()?;
        debug_assert_eq!(engine, ENGINE);
        if self.told != self.private {
            self.configure()?;
        }
        // 入力ごとに再生成するので、前の入力欄の文脈と、無変換キーなどで替えた文字の種類は残らない。
        let output = self.call(input::CREATE_SESSION, &[])?;
        for field in Fields(&output) {
            if let (1, Value::Number(id)) = field? {
                self.session = Some(id);
            }
        }
        if self.session.is_none() {
            return Err("mozc did not start a session".into());
        }
        self.special(KEY_ON).map(drop)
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

    fn mode(&self) -> Option<Mode> {
        self.mode
    }

    /// Mozc は候補を一度にすべて返すので、続きは無い。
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

/// キー入力を Mozc の `KeyEvent` にする。Mozc に無いキーは `None`。
fn event(key: Key) -> Option<Vec<u8>> {
    // Windows キーとの組み合わせは、Mozc では表せない。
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

/// 文字でないキーの、Mozc の `SpecialKey` の番号。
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
        0xffb0..=0xffb9 => 47 + u64::from(keysym - 0xffb0), // テンキーの0から9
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

/// `Output.status` から、入力モードを読む。
fn mode(output: &[u8]) -> Result<Option<Mode>> {
    let mut found = None;
    for field in Fields(output) {
        let (13, Value::Bytes(status)) = field? else {
            continue;
        };
        let (mut active, mut mode) = (0, 0);
        for field in Fields(status) {
            match field? {
                (1, Value::Number(value)) => active = value,
                (2, Value::Number(value)) => mode = value,
                _ => {}
            }
        }
        // Mozc の `CompositionMode`。直接入力の間も、戻ったときの種類が入っている。
        let script = match mode {
            1 => 'あ',
            2 => 'ア',
            3 => 'A',
            4 => 'Ａ',
            5 => 'ｱ',
            _ => continue,
        };
        found = Some(Mode {
            script,
            direct: active == 0,
        });
    }
    Ok(found)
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
                // カーソルの位置は文字数で届くので、文字列がそろってからバイト単位に直す。
                let mut cursor = None;
                for field in Fields(preedit) {
                    let segment = match field? {
                        (1, Value::Number(at)) => {
                            cursor = usize::try_from(at).ok();
                            continue;
                        }
                        (2, Value::Bytes(segment)) => segment,
                        _ => continue,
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
                let text = outcome.state.text();
                outcome.state.cursor =
                    cursor.map(|at| text.char_indices().nth(at).map_or(text.len(), |(i, _)| i));
            }
            // `Callback.session_command`。確定の取り消し（UNDO）は、確定した字をアプリが消せるときの要求なので、応じない。
            (18, Value::Bytes(callback)) => {
                for field in Fields(callback) {
                    if let (1, Value::Bytes(command)) = field? {
                        for field in Fields(command) {
                            undo |= matches!(field?, (1, Value::Number(UNDO)));
                        }
                    }
                }
            }
            // `Output.candidates`（候補のウィンドウ）。届いたら、一覧を開いている。
            (6, Value::Bytes(_)) => outcome.state.listing = true,
            // 候補のウィンドウ（`candidate_window`）は1ページ分なので、すべての候補（`all_candidate_words`）を使う。
            (14, Value::Bytes(list)) => {
                for field in Fields(list) {
                    match field? {
                        (1, Value::Number(index)) => {
                            outcome.state.selected = usize::try_from(index).ok();
                        }
                        (2, Value::Bytes(candidate)) => {
                            let (mut id, mut note) = (0, String::new());
                            for field in Fields(candidate) {
                                match field? {
                                    (1, Value::Number(value)) => id = value,
                                    // annotation.description（「今日の日付」「[全]」など）
                                    (5, Value::Bytes(annotation)) => note = text(annotation, 3)?,
                                    _ => {}
                                }
                            }
                            ids.push(id);
                            outcome.state.candidates.push(text(candidate, 4)?);
                            outcome.state.notes.push(note);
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
    /// 文字列、入れ子のメッセージ、グループ（内容）。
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

    /// 項目を1つ読む。グループの終わりの印なら、値は `None`。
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

    /// グループ `tag` の内容。長さは書かれていないので、終わりの印まで読み進める。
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
