//! 対応する言語。一覧はリポジトリのルートの `locales/languages.json` で、ビルド時に取り込む。
//! 言語を足すときは、このファイルではなく一覧に足す。

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// 画面の言語。一覧の中の位置を持つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Language(u8);

include!(concat!(env!("OUT_DIR"), "/languages.rs"));

impl Default for Language {
    fn default() -> Self {
        Self::SOURCE
    }
}

impl Language {
    /// 対応するすべての言語（一覧の順）。
    pub const ALL: [Language; ENTRIES.len()] = {
        let mut all = [Language(0); ENTRIES.len()];
        let mut i = 0;
        while i < all.len() {
            all[i] = Language(i as u8);
            i += 1;
        }
        all
    };

    /// 言語のコード（`en`、`ja`）。翻訳のディレクトリー名と設定の値になる。
    pub const fn code(self) -> &'static str {
        ENTRIES[self.0 as usize].0
    }

    /// その言語自身での名前（切り替えの一覧に出す。どの言語で表示中でも読めるようにする）。
    pub const fn native_name(self) -> &'static str {
        ENTRIES[self.0 as usize].1
    }

    /// 一覧の中の位置。言語ごとの表を引くのに使う。
    pub const fn index(self) -> usize {
        self.0 as usize
    }

    /// コードから。対応していない言語は `None`。
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.code() == code)
    }

    /// 次の言語（一覧の順。最後の次は最初）。
    pub fn next(self) -> Self {
        Self::ALL[(self.index() + 1) % Self::ALL.len()]
    }
}

impl fmt::Display for Language {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl Serialize for Language {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.code())
    }
}

impl<'de> Deserialize<'de> for Language {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let code = String::deserialize(deserializer)?;
        Self::from_code(&code)
            .ok_or_else(|| serde::de::Error::custom(format!("対応していない言語: {code}")))
    }
}

#[cfg(test)]
mod tests;
