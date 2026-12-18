//! 中国語の Rime と韓国語の libhangul を載せた `panther-ime.exe`（`engines/main.cc`。通信の形式もそこに書いてある）。

use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

use super::{Preference, Program, switch};
use crate::{
    Backend, Engine, Key, ON, Outcome, Reading, Result, Segment, State, Store, letters,
    settings::zhuyin_keys,
};

/// 実行ファイルの場所。アプリの実行ファイルの隣に置く（`build.rs`）。
pub(super) const PROGRAM: &str = "panther-ime/panther-ime.exe";

/// 学習した内容の置き場（設定の保存先からの相対）。
pub(super) const PROFILE: &str = "panther";

/// `panther-ime.exe` に載せたエンジン。
pub(super) struct Bundled {
    pub(super) id: &'static str,
    name: &'static str,
    language: &'static str,
    /// 好みの項目。Rime のオンとオフの項目の ID は、入力方式の `switches` の名前と揃える。
    pub(super) preferences: &'static [Preference],
    /// 辞書の読み。`None` なら、単語を登録できない。
    pub(super) reading: Option<Reading>,
    /// 学習した内容（設定の保存先からの相対）。Rime では、入力方式が使う辞書の名前になる。
    pub(super) learned: &'static [&'static str],
}

/// あいまい音。別の入力方式（`engines/pinyin_simp_fuzzy.schema.yaml`）に切り替える。
const FUZZY: &str = "fuzzy";
/// 字形。選んだ値と同じ名前の、Rime の項目だけをオンにする。
const CHARSET: &str = "charset";
/// 韓国語の配列。値は libhangul での ID。
const LAYOUT: &str = "layout";

const FULL_SHAPE: Preference = switch("full_shape", "Full-width letters and digits", false);
const ASCII_PUNCT: Preference = switch("ascii_punct", "Western punctuation", false);

/// 12 キーの数字でも打てる拼音のエンジン。
pub(super) const PINYIN: &str = "rime:pinyin_simp";

/// 使えるエンジン。Rime の入力方式は、`engines/default.custom.yaml` と揃える。
pub(super) const ENGINES: [Bundled; 4] = [
    Bundled {
        id: PINYIN,
        name: "拼音 (Rime)",
        language: "zh-Hans",
        preferences: &[
            switch(FUZZY, "Fuzzy pinyin", false),
            FULL_SHAPE,
            ASCII_PUNCT,
        ],
        reading: Some(Reading::Letters),
        learned: &["panther/rime/pinyin_simp.userdb"],
    },
    Bundled {
        id: "rime:bopomofo_tw",
        name: "注音 (Rime)",
        language: "zh-Hant",
        preferences: &[
            Preference {
                id: CHARSET,
                name: "Characters",
                values: &[
                    ("zh_hant_tw", "臺灣字形"),
                    ("zh_hant_hk", "香港字形"),
                    ("zh_hant", "傳統漢字"),
                    ("zh_hans", "简化字"),
                ],
                default: "zh_hant_tw",
            },
            FULL_SHAPE,
            ASCII_PUNCT,
        ],
        reading: Some(Reading::Zhuyin),
        learned: &["panther/rime/terra_pinyin.userdb"],
    },
    Bundled {
        id: "rime:cangjie5",
        name: "倉頡 (Rime)",
        language: "zh-Hant",
        preferences: &[
            switch("simplification", "Simplified characters", false),
            switch("extended_charset", "Rare characters", false),
            FULL_SHAPE,
            ASCII_PUNCT,
        ],
        reading: Some(Reading::Letters),
        learned: &["panther/rime/cangjie5.userdb"],
    },
    Bundled {
        id: "hangul",
        name: "한글 (libhangul)",
        language: "ko",
        preferences: &[Preference {
            id: LAYOUT,
            name: "Layout",
            values: &[
                ("2", "두벌식"),
                ("3f", "세벌식 최종"),
                ("39", "세벌식 390"),
                ("3s", "세벌식 순아래"),
                ("32", "세벌식 두벌배열"),
                ("ahn", "안마태"),
                ("ro", "로마자"),
            ],
            default: "2",
        }],
        reading: None,
        learned: &[],
    },
];

pub(super) fn engine(id: &str) -> Option<&'static Bundled> {
    const { &ENGINES }.iter().find(|e| e.id == id)
}

/// 使えるエンジン。ハングルの字母は、`store` に保存した打ち方で決まる。
pub(super) fn engines(store: &Store) -> impl Iterator<Item = Engine> {
    let listed = const { &ENGINES }.iter();
    listed.map(|e| Engine {
        letters: e.letters(store),
        ..super::engine(e.id, e.name, e.language)
    })
}

impl Bundled {
    fn letters(&self, store: &Store) -> &'static str {
        match self.id {
            "rime:bopomofo_tw" => letters::ZHUYIN,
            "rime:cangjie5" => letters::CANGJIE,
            "hangul" => {
                let layout = self.preferences.iter().find(|p| p.id == LAYOUT);
                match layout.map_or("", |p| p.value(store, self.id)) {
                    "2" => letters::DUBEOLSIK,
                    "3f" => letters::SEBEOLSIK_FINAL,
                    "39" => letters::SEBEOLSIK_390,
                    "3s" => letters::SEBEOLSIK_NOSHIFT,
                    "32" => letters::SEBEOLSIK_DUBEOL,
                    "ahn" => letters::AHNMATAE,
                    _ => "",
                }
            }
            _ => "",
        }
    }
}

/// 入力を始める依頼。エンジンの名前の後に、Rime の項目の値を並べる。12 キー（`pad`）の拼音は数字で打つ入力方式に、韓国語は
/// 2 ボル式にする。
fn begin(engine: &Bundled, store: &Store, pad: bool) -> String {
    let (mut id, mut options) = (engine.id.to_owned(), String::new());
    for preference in engine.preferences {
        let value = preference.value(store, engine.id);
        match preference.id {
            FUZZY if value == ON => id += "_fuzzy",
            FUZZY => {}
            LAYOUT => id = format!("{id}:{}", if pad { "2" } else { value }),
            CHARSET => {
                for (name, _) in preference.values {
                    options += &format!(" {name}={}", u8::from(*name == value));
                }
            }
            name => options += &format!(" {name}={}", u8::from(value == ON)),
        }
    }
    if pad && engine.id == PINYIN {
        id += "_t9";
    }
    format!("begin {id}{options}")
}

/// Rime の辞書のファイルの中身（字、打つキー、優先度）。
fn phrases(reading: Reading, store: &Store, engine: &str) -> String {
    // 「# no comment」の後は、# で始まる行も単語として読む。
    let header = "# Rime table\n# coding: utf-8\n#@/db_type\ttabledb\n# no comment\n".to_owned();
    store.words(engine).iter().fold(header, |text, word| {
        let code = match reading {
            Reading::Zhuyin => zhuyin_keys(&word.reading),
            _ => word.reading.clone(),
        };
        text + &format!("{}\t{code}\t1\n", word.text)
    })
}

pub(super) struct Panther {
    pub(super) program: Program,
    store: Store,
    /// 12 キーから打つ（[`Backend::set_pad`]）。
    pad: bool,
}

impl Panther {
    /// 起動し、`dir` に保存した設定を渡す。学習した内容も `dir` に置く。
    pub(super) fn start(program: &Path, dir: &Path, stop: Arc<AtomicBool>) -> Result<Self> {
        let (store, profile) = (Store::load_or_default(dir), dir.join(PROFILE));
        for engine in const { &ENGINES } {
            if let (Some(reading), Some(schema)) = (engine.reading, engine.id.strip_prefix("rime:"))
            {
                // 名前は、入力方式の定義（`engines/*.custom.yaml`）と揃える。書けなくても起動は続ける。その入力方式で
                // 登録した単語が出ないだけで、ほかの入力方式（韓国語など）や変換そのものは使える。
                let file = profile.join(format!("rime/words_{schema}.txt"));
                if let Err(e) = os::replace_private_file(&file, phrases(reading, &store, engine.id))
                {
                    logger::warn!(
                        "cannot write the registered words",
                        error = e,
                        schema = schema
                    );
                }
            }
        }
        let program = Program::start(program, &profile, stop)?;
        Ok(Self {
            program,
            store,
            pad: false,
        })
    }

    fn call(&mut self, request: &str) -> Result<Outcome> {
        outcome(&self.program.call(request.as_bytes())?)
    }
}

impl Backend for Panther {
    fn engines(&mut self) -> Result<Vec<Engine>> {
        Ok(engines(&self.store).collect())
    }

    fn set_pad(&mut self, pad: bool) {
        self.pad = pad;
    }

    fn begin(&mut self, engine: &str) -> Result<()> {
        let found = self::engine(engine).ok_or("an unknown engine")?;
        // 始められなかった（rime.dll を読み込めない、入力方式が無いなど）ときは、打鍵をそのまま入れずに知らせる
        match self.call(&begin(found, &self.store, self.pad))?.used {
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
        notes,
        selected,
        more,
        cursor,
        listing,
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
            // 直前の候補の説明。
            "note" => {
                notes.resize(candidates.len().saturating_sub(1), String::new());
                notes.push(value.into());
            }
            "selected" => *selected = Some(value.parse()?),
            "more" => *more = true,
            "cursor" => *cursor = Some(value.parse()?),
            _ => return Err(format!("an unknown reply: {name}").into()),
        }
    }
    *selected = selected.filter(|&i| i < candidates.len());
    *listing = !candidates.is_empty();
    Ok(outcome)
}

#[cfg(test)]
mod tests;
