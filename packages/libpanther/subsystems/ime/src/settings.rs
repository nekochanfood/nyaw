//! エンジンごとの設定: 変換の好み、ユーザーの辞書、学習した内容。
//!
//! 辞書の単語と、変えた好みは、`settings.json`（[`Store`]）に保存し、エンジンの起動や入力の開始のときに渡す。好みは、
//! エンジン自身が保存するもの（Linux の fcitx5）も保存する。fcitx5 は保存に失敗しても通知しないので、起動のたびに渡し直す。
//! エンジンの学習とは別に置くので、学習した内容を消しても残る。

use std::{collections::BTreeMap, path::Path};

use serde::{Deserialize, Serialize};

use crate::Result;

/// エンジン `engine` で設定できること。設定できないものは空になる。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    pub engine: String,
    pub options: Vec<Choice>,
    /// ユーザーの辞書。単語を登録できないエンジンでは `None`。
    pub dictionary: Option<Dictionary>,
    pub learning: Learning,
    /// 学習した内容をほかのエンジンと共有していて、[`Edit::Forget`] で、そのエンジンが学習した内容も消える。
    pub learned_together: bool,
    /// 前の要求（単語の登録、好みの変更、学習の消去）を反映できなかったか、保存した設定を読めなかった。ほかの値は、
    /// 今の設定のまま。
    pub failed: bool,
    /// エンジンを起動できず、設定を調べられなかった。`options` と `dictionary` は空で、`failed` とは別に通知する
    /// （前の要求は、保存できていることがある）。
    pub unavailable: bool,
}

/// 変換の好みの1項目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// エンジンの中で項目を区別する ID。
    pub id: String,
    /// 画面に出す名前（翻訳が無いときに使う）。
    pub name: String,
    /// 今の値。オンとオフの項目では [`ON`] か [`OFF`]、そうでなければ `values` の ID。
    pub value: String,
    /// 選べる値の ID と名前。空なら、オンとオフの項目。
    pub values: Vec<(String, String)>,
}

pub const ON: &str = "True";
pub const OFF: &str = "False";

/// ユーザーの辞書。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dictionary {
    pub reading: Reading,
    /// 単語の種類（品詞）の ID。選べないエンジンでは空。
    pub kinds: Vec<String>,
    pub words: Vec<Word>,
}

/// 辞書の単語。
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Word {
    pub text: String,
    /// 変換の元になる字（[`Reading`]）。
    pub reading: String,
    /// [`Dictionary::kinds`] の1つ。選べないエンジンでは空。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
}

/// 単語の読みに使う字。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reading {
    /// ひらがな。カタカナはひらがなに直す。記号や英数字も使える。
    Kana,
    /// 打つ英字（拼音、倉頡のキー）。
    Letters,
    /// 注音符号。大千式の配列のキーの字は、注音符号に直す。
    Zhuyin,
}

/// 大千式の配列のキーと、注音符号。
const ZHUYIN: (&str, &str) = (
    "1qaz2wsxedcrfv5tgbyhnujm8ik,9ol.0p;/-6347",
    "ㄅㄆㄇㄈㄉㄊㄋㄌㄍㄎㄏㄐㄑㄒㄓㄔㄕㄖㄗㄘㄙㄧㄨㄩㄚㄛㄜㄝㄞㄟㄠㄡㄢㄣㄤㄥㄦˊˇˋ˙",
);

/// `c` を、`from` の同じ位置にある `to` の字に直す。
fn translate(c: char, from: &str, to: &str) -> Option<char> {
    to.chars().nth(from.chars().position(|f| f == c)?)
}

/// 注音符号を、打つキーの字に直す。
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn zhuyin_keys(reading: &str) -> String {
    let key = |c| translate(c, ZHUYIN.1, ZHUYIN.0).unwrap_or(c);
    reading.chars().map(key).collect()
}

/// 単語と読みの長さの上限（UTF-8 のバイト数）。Mozc の上限と同じ。
const MAX_BYTES: usize = 300;

impl Reading {
    /// 打った字を読みに直す。読みに使えない字があれば `None`。
    fn normalize(self, text: &str) -> Option<String> {
        let typed = text.chars().filter(|c| !c.is_whitespace());
        typed
            .map(|c| match self {
                Self::Kana => match c {
                    // カタカナとひらがなは、同じ順に 0x60 だけ離れて並ぶ。
                    'ァ'..='ヶ' => char::from_u32(c as u32 - 0x60),
                    '!'..='~' | 'ぁ'..='ゖ' | '゛' | '゜' | '・' | 'ー' | '、' | '。' => {
                        Some(c)
                    }
                    '「'..='』' | '〜' => Some(c),
                    _ => None,
                },
                Self::Letters => c.is_ascii_alphabetic().then(|| c.to_ascii_lowercase()),
                Self::Zhuyin => match ZHUYIN.1.contains(c) {
                    true => Some(c),
                    false => translate(c.to_ascii_lowercase(), ZHUYIN.0, ZHUYIN.1),
                },
            })
            .collect()
    }
}

impl Dictionary {
    /// 打った字から、登録できる単語を作る。空の欄、長すぎる字、読みに使えない字があれば `None`。
    pub fn word(&self, text: &str, reading: &str, kind: &str) -> Option<Word> {
        let word = Word {
            text: text.trim().into(),
            reading: self.reading.normalize(reading)?,
            kind: kind.into(),
        };
        let fits = |s: &str| !s.is_empty() && s.len() <= MAX_BYTES && !s.contains(char::is_control);
        let known = match self.kinds.is_empty() {
            true => kind.is_empty(),
            false => self.kinds.contains(&word.kind),
        };
        (fits(&word.text) && fits(&word.reading) && known).then_some(word)
    }
}

/// エンジンの学習の保存先。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Learning {
    /// 学習しないか、どこに保存するかが分からない。
    #[default]
    Unknown,
    /// このアプリだけのもの。[`Edit::Forget`] で消せる。
    Own,
    /// デスクトップのほかのアプリと共有する。辞書も共有するので、このアプリからは変えない。
    Shared,
}

/// エンジンの設定の変更。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit {
    /// [`Choice`] `id` の値を変える。
    Set {
        id: String,
        value: String,
    },
    Add(Word),
    Remove(Word),
    /// このエンジンが学習した内容を消す。
    Forget,
    /// すべてのエンジンの、学習した内容と登録した単語を消す（[`crate::Command::Reset`]。エンジンごとには使えない）。
    Reset,
}

/// 保存する設定。エンジンの ID（辞書を共有するエンジンは、その代表の ID）ごとに持つ。
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Store(BTreeMap<String, Saved>);

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    options: BTreeMap<String, String>,
    words: Vec<Word>,
}

pub(crate) const FILE: &str = "settings.json";

impl Store {
    /// `dir` に保存した設定。まだ無ければ空。
    pub(crate) fn load(dir: &Path) -> Result<Self> {
        match std::fs::read(dir.join(FILE)) {
            Ok(saved) => Ok(serde_json::from_slice(&saved)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    /// 起動するエンジンに渡す設定。読めなければ、何も設定していないものとして続ける。
    pub(crate) fn load_or_default(dir: &Path) -> Self {
        Self::load(dir)
            .inspect_err(|e| logger::warn!("cannot read the input method settings", error = e))
            .unwrap_or_default()
    }

    /// 設定を変えて保存する。読めないファイルは、上書きせずに `Err` を返す（登録した単語を失わない）。
    fn change(dir: &Path, engine: &str, change: impl FnOnce(&mut Saved)) -> Result<()> {
        let mut store = Self::load(dir)?;
        change(store.0.entry(engine.into()).or_default());
        store.save(dir)
    }

    fn save(&self, dir: &Path) -> Result<()> {
        os::replace_private_file(&dir.join(FILE), serde_json::to_vec_pretty(self)?)?;
        Ok(())
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn set(dir: &Path, engine: &str, id: &str, value: &str) -> Result<()> {
        Self::change(dir, engine, |saved| {
            saved.options.insert(id.into(), value.into());
        })
    }

    /// [`Self::set`] と同じだが、同じ設定を共有するほかのエンジン（`together`）にも同じ項目を保存してあれば、それも同じ
    /// 値にする（起動したときに、別のエンジンの ID で保存した古い値で上書きしない）。共有しない項目は、ほかのエンジンに
    /// 保存していないので変わらない。
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(crate) fn set_together(
        dir: &Path,
        engine: &str,
        together: &[&str],
        id: &str,
        value: &str,
    ) -> Result<()> {
        let mut store = Self::load(dir)?;
        let saved = store.0.entry(engine.into()).or_default();
        saved.options.insert(id.into(), value.into());
        for other in together.iter().filter(|&&other| other != engine) {
            if let Some(old) = store
                .0
                .get_mut(*other)
                .and_then(|saved| saved.options.get_mut(id))
            {
                *old = value.into();
            }
        }
        store.save(dir)
    }

    pub(crate) fn add(dir: &Path, engine: &str, word: Word) -> Result<()> {
        Self::change(dir, engine, |saved| {
            if !saved.words.contains(&word) {
                saved.words.push(word);
            }
        })
    }

    pub(crate) fn remove(dir: &Path, engine: &str, word: &Word) -> Result<()> {
        Self::change(dir, engine, |saved| saved.words.retain(|w| w != word))
    }

    /// すべてのエンジンの、登録した単語を消す。変換の好みは残す。
    pub(crate) fn clear_words(dir: &Path) -> Result<()> {
        let mut store = Self::load(dir)?;
        if store.0.values().all(|saved| saved.words.is_empty()) {
            return Ok(());
        }
        store.0.values_mut().for_each(|saved| saved.words.clear());
        store.save(dir)
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn option(&self, engine: &str, id: &str) -> Option<&str> {
        Some(self.0.get(engine)?.options.get(id)?)
    }

    /// 保存した好みを、エンジン、項目、値のタプルで返す。
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(crate) fn options(&self) -> impl Iterator<Item = (&str, &str, &str)> {
        self.0.iter().flat_map(|(engine, saved)| {
            let options = saved.options.iter();
            options.map(move |(id, value)| (engine.as_str(), id.as_str(), value.as_str()))
        })
    }

    pub(crate) fn words(&self, engine: &str) -> &[Word] {
        self.0.get(engine).map_or(&[], |saved| &saved.words)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readings_are_normalized_and_checked() {
        let word = |reading, kinds: &[&str], (text, typed, kind): (&str, &str, &str)| {
            let dictionary = Dictionary {
                reading,
                kinds: kinds.iter().map(|k| k.to_string()).collect(),
                words: Vec::new(),
            };
            dictionary.word(text, typed, kind).map(|w| w.reading)
        };
        let kana = |typed| word(Reading::Kana, &["noun"], ("猫", typed, "noun"));
        assert_eq!(kana(" ネコ ー").as_deref(), Some("ねこー"));
        assert_eq!(kana("@@").as_deref(), Some("@@"));
        assert_eq!(kana("猫"), None);
        assert_eq!(kana(""), None);
        assert_eq!(kana(&"あ".repeat(101)), None);
        assert_eq!(word(Reading::Kana, &["noun"], ("猫", "ねこ", "x")), None);
        assert_eq!(word(Reading::Kana, &["noun"], (" ", "ねこ", "noun")), None);
        let letters = |typed| word(Reading::Letters, &[], ("你好", typed, ""));
        assert_eq!(letters("Ni hao").as_deref(), Some("nihao"));
        assert_eq!(letters("ni3"), None);
        // 注音は、打つキーでも注音符号でも書ける。
        let zhuyin = |typed| word(Reading::Zhuyin, &[], ("你好", typed, ""));
        assert_eq!(zhuyin("su3cl3").as_deref(), Some("ㄋㄧˇㄏㄠˇ"));
        assert_eq!(zhuyin("ㄋㄧˇ ㄏㄠˇ").as_deref(), Some("ㄋㄧˇㄏㄠˇ"));
        assert_eq!(zhuyin_keys("ㄋㄧˇㄏㄠˇ"), "su3cl3");
        assert_eq!(ZHUYIN.0.chars().count(), ZHUYIN.1.chars().count());
    }

    /// 同じ設定を共有するエンジンに別々に保存した同じ項目は、後から変えた値にそろう（起動したときに古い値へ戻らない）。
    /// 共有するエンジンに保存していない項目は増やさない。
    #[test]
    fn a_shared_preference_keeps_the_latest_value_under_every_engine() {
        let dir = std::env::temp_dir().join(format!("ime-together-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let together = ["pinyin", "shuangpin"];
        Store::set_together(&dir, "shuangpin", &together, "Prediction", OFF).unwrap();
        Store::set_together(&dir, "shuangpin", &together, "ShuangpinProfile", "Ziranma").unwrap();
        Store::set_together(&dir, "pinyin", &together, "Prediction", ON).unwrap();
        Store::set_together(&dir, "x", &[], "Prediction", OFF).unwrap();
        let store = Store::load(&dir).unwrap();
        assert_eq!(
            store.options().collect::<Vec<_>>(),
            [
                ("pinyin", "Prediction", ON),
                ("shuangpin", "Prediction", ON),
                ("shuangpin", "ShuangpinProfile", "Ziranma"),
                ("x", "Prediction", OFF),
            ]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_store_survives_a_restart_and_is_never_replaced_when_unreadable() {
        let dir = std::env::temp_dir().join(format!("ime-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let word = |text: &str| Word {
            text: text.into(),
            reading: "a".into(),
            kind: String::new(),
        };
        assert!(Store::load(&dir).unwrap().words("x").is_empty());
        for text in ["a", "b", "a"] {
            Store::add(&dir, "x", word(text)).unwrap();
        }
        Store::set(&dir, "x", "wide", ON).unwrap();
        Store::remove(&dir, "x", &word("a")).unwrap();
        let store = Store::load(&dir).unwrap();
        assert_eq!(store.words("x"), [word("b")]);
        assert_eq!(store.option("x", "wide"), Some(ON));
        assert_eq!(store.option("y", "wide"), None);
        assert_eq!(store.options().collect::<Vec<_>>(), [("x", "wide", ON)]);
        std::fs::write(dir.join(FILE), "{").unwrap();
        assert!(Store::add(&dir, "x", word("c")).is_err());
        assert_eq!(std::fs::read(dir.join(FILE)).unwrap(), b"{");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
