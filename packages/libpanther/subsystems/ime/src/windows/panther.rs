//! 中国語の Rime と韓国語の libhangul を載せた `panther-ime.exe`（`engines/main.cc`。通信の形式もそこに書いてある）。

use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

use super::Program;
use crate::{Backend, Engine, Key, Outcome, Result, Segment, State};

/// 実行ファイルの場所。アプリの実行ファイルの隣に置く（`build.rs`）。
pub(super) const PROGRAM: &str = "panther-ime/panther-ime.exe";

/// 使えるエンジンの ID、名前、言語。Rime の入力方式は、`engines/default.custom.yaml` と揃える。
pub(super) const ENGINES: [(&str, &str, &str); 4] = [
    ("rime:pinyin_simp", "拼音 (Rime)", "zh-Hans"),
    ("rime:bopomofo_tw", "注音 (Rime)", "zh-Hant"),
    ("rime:cangjie5", "倉頡 (Rime)", "zh-Hant"),
    ("hangul", "두벌식 (libhangul)", "ko"),
];

pub(super) struct Panther {
    pub(super) program: Program,
}

impl Panther {
    /// 起動し、学習した内容を `dir` に置く。
    pub(super) fn start(program: &Path, dir: &Path, stop: Arc<AtomicBool>) -> Result<Self> {
        let program = Program::start(program, &dir.join("panther"), stop)?;
        Ok(Self { program })
    }

    fn call(&mut self, request: &str) -> Result<Outcome> {
        outcome(&self.program.call(request.as_bytes())?)
    }
}

impl Backend for Panther {
    fn engines(&mut self) -> Result<Vec<Engine>> {
        Ok(ENGINES
            .map(|(id, name, language)| super::engine(id, name, language))
            .into())
    }

    fn begin(&mut self, engine: &str) -> Result<()> {
        // 始められなかった（rime.dll を読み込めない、入力方式が無いなど）ときは、打鍵をそのまま入れずに知らせる
        match self.call(&format!("begin {engine}"))?.used {
            true => Ok(()),
            false => Err(format!("cannot begin {engine}").into()),
        }
    }

    fn key(&mut self, key: Key) -> Result<Outcome> {
        let modifiers = [key.shift, key.control, key.alt, key.super_key];
        let modifiers: u32 = (0..).zip(modifiers).map(|(i, m)| u32::from(m) << i).sum();
        self.call(&format!("key {} {modifiers}", key.keysym))
    }

    fn select(&mut self, index: usize) -> Result<Outcome> {
        self.call(&format!("select {index}"))
    }

    fn more(&mut self) -> Result<Outcome> {
        self.call("more")
    }

    fn end(&mut self) -> Result<()> {
        self.call("end").map(drop)
    }
}

/// 応答の行（名前、空白、値）を読む。
fn outcome(reply: &[u8]) -> Result<Outcome> {
    let mut outcome = Outcome::default();
    let State {
        preedit,
        candidates,
        selected,
        more,
    } = &mut outcome.state;
    for line in str::from_utf8(reply)?.lines() {
        let (name, value) = line.split_once(' ').ok_or("a broken reply")?;
        match name {
            "used" => outcome.used = true,
            "commit" => outcome.commit = value.into(),
            "text" | "focused" => preedit.push(Segment {
                text: value.into(),
                focused: name == "focused",
            }),
            "candidate" => candidates.push(value.into()),
            "selected" => *selected = Some(value.parse()?),
            "more" => *more = true,
            _ => return Err(format!("an unknown reply: {name}").into()),
        }
    }
    *selected = selected.filter(|&i| i < candidates.len());
    Ok(outcome)
}

#[cfg(test)]
mod tests;
