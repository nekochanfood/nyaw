//! 12 キーの各キーに並ぶ字と、変換エンジンに渡す打鍵。
use kernel::subsystems::ime::{self, Engine, keysym};

/// 12 キーで打つ字の種類。言語と変換エンジンで決まる。
// ponytail: 12 キーで打つ習慣のある言語だけを載せる。ほかの言語は XKB の配列で打つ。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::keyboard) enum Script {
    Kana,
    /// 天地人。子音は同じキーを続けて押して選び、母音は ㅣ・ㆍ・ㅡ を組み合わせる。
    Hangul,
    /// 拼音の数字（abc は 2、wxyz は 9）。字を選ばずに、エンジンが読みを当てる。
    Pinyin,
}

/// 1 キー。
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Cell {
    /// 中央、左、上、右、下の字。
    pub(super) flick: [Option<char>; 5],
    /// 続けて押したときに順に替わる字。
    pub(super) cycle: Vec<char>,
    /// キーに出す字。無ければ `flick` を出す。
    pub(super) label: Option<&'static str>,
    pub(super) role: Role,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Role {
    #[default]
    Type,
    /// 続けて押している間は打たずに字だけを見せ、決まってから打つ（[`Script::Hangul`] の子音）。終声が 2 つ重なる字は、
    /// 決まった子音でだけ組み立てられる（많 の ㅎ の途中の ㅅ を打つと、만 が先に確定する）。
    Hold,
    /// 天地人の母音の部品。
    Vowel(char),
    /// 直前の字を、小書き、濁音、半濁音に替える。
    Voice,
}

/// キーの面。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Face {
    /// 言語の字。
    Main,
    /// 英字（12 キーではなく QWERTY に並べる）。
    Latin,
    Digits,
}

/// 数字の面。1 から 9 まで、`*`、`0`、`#` のキー。
const DIGITS: [&str; 12] = [
    "1@/:&",
    "2$¥€£",
    "3%^~`",
    "4<>[]",
    "5=_|\\",
    "6{}°§",
    "7\"'()",
    "8;«»",
    "9!?",
    "*×÷",
    "0+-",
    "#.,",
];

/// 英字の面の、キーの 3 つの段。
pub(super) const QWERTY: [&str; 3] = ["qwertyuiop", "asdfghjkl", "zxcvbnm"];

impl Script {
    /// 言語 `language` を、変換エンジン `engine`（無ければ変換しない）で打つときの字。12 キーで打てなければ `None`。
    pub(in crate::keyboard) fn of(language: &str, engine: Option<&Engine>) -> Option<Self> {
        match engine {
            _ if language == "ja" => Some(Self::Kana),
            Some(e) if ime::pad_hangul(e) => Some(Self::Hangul),
            Some(e) if ime::pad_digits(&e.id) => Some(Self::Pinyin),
            _ => None,
        }
    }

    /// 面 `face` のキー。1 から 9 まで、`*`、`0`、`#` の順。[`Face::Latin`] は [`QWERTY`] の順。
    pub(super) fn cells(self, face: Face) -> Vec<Cell> {
        match (face, self) {
            // 数字は、続けて押せば同じ字が並ぶ。ほかの字はフリックで打つ。
            (Face::Digits, _) => DIGITS
                .map(|keys| Cell {
                    cycle: keys.chars().take(1).collect(),
                    ..cell(keys)
                })
                .into(),
            // 上の段は、上へのフリックで数字を打つ。
            (Face::Latin, _) => {
                let digits = "1234567890".chars().map(Some).chain([None; 16]);
                let letters = QWERTY.iter().flat_map(|row| row.chars());
                let keys = letters.zip(digits).map(|(c, digit)| Cell {
                    flick: [Some(c), None, digit, None, None],
                    cycle: vec![c],
                    ..Cell::default()
                });
                keys.collect()
            }
            (Face::Main, Self::Kana) => {
                let key = |flick: &str, more: &str| Cell {
                    cycle: flick.chars().chain(more.chars()).collect(),
                    ..cell(flick)
                };
                vec![
                    key("あいうえお", "ぁぃぅぇぉ"),
                    cell("かきくけこ"),
                    cell("さしすせそ"),
                    key("たちつてと", "っ"),
                    cell("なにぬねの"),
                    cell("はひふへほ"),
                    cell("まみむめも"),
                    Cell {
                        cycle: "やゆよゃゅょ「」".chars().collect(),
                        ..cell("や「ゆ」よ")
                    },
                    cell("らりるれろ"),
                    special(Role::Voice, "小゛゜"),
                    key("わをんー〜", "ゎ"),
                    cell("、。？！"),
                ]
            }
            (Face::Main, Self::Hangul) => {
                let hold = |s| Cell {
                    role: Role::Hold,
                    ..cell(s)
                };
                vec![
                    special(Role::Vowel('I'), "ㅣ"),
                    special(Role::Vowel('D'), "ㆍ"),
                    special(Role::Vowel('E'), "ㅡ"),
                    hold("ㄱㅋㄲ"),
                    hold("ㄴㄹ"),
                    hold("ㄷㅌㄸ"),
                    hold("ㅂㅍㅃ"),
                    hold("ㅅㅎㅆ"),
                    hold("ㅈㅊㅉ"),
                    cell("!~"),
                    hold("ㅇㅁ"),
                    cell(".,?"),
                ]
            }
            (Face::Main, Self::Pinyin) => {
                let key = |c, label| Cell {
                    label: Some(label),
                    ..cell(c)
                };
                vec![
                    key("'", "分词"),
                    key("2", "abc"),
                    key("3", "def"),
                    key("4", "ghi"),
                    key("5", "jkl"),
                    key("6", "mno"),
                    key("7", "pqrs"),
                    key("8", "tuv"),
                    key("9", "wxyz"),
                    cell("！"),
                    cell("？"),
                    cell("，。"),
                ]
            }
        }
    }

    /// 面を切り替えるキーに出す、言語の字の面の名前。
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Kana => "あ",
            Self::Hangul => "가",
            Self::Pinyin => "拼",
        }
    }

    /// 字 `c` を打つために、変換エンジンに順に渡す keysym。空なら、字をそのまま渡す。
    pub(super) fn engine_keys(self, c: char) -> Vec<u32> {
        let table = match self {
            // ponytail: ローマ字で渡す。デスクトップと設定を共有する mozc を「かな入力」にしていると、別の字になる。
            Self::Kana => ROMAJI,
            Self::Hangul => DUBEOLSIK,
            Self::Pinyin => PINYIN_MARKS,
        };
        let mut rows = table.split(' ');
        let keys = rows.find_map(|row| row.strip_prefix(c)?.strip_prefix('='));
        let keys = keys.unwrap_or_default().chars();
        keys.map(keysym::of_char).collect()
    }
}

/// 字 `keys` の並ぶキー。`flick` には、中央、左、上、右、下の順に入る分だけを置く。
fn cell(keys: &str) -> Cell {
    let cycle: Vec<char> = keys.chars().collect();
    Cell {
        flick: std::array::from_fn(|i| cycle.get(i).copied()),
        cycle,
        ..Cell::default()
    }
}

/// 字を打つ代わりに `role` の働きをするキー。
fn special(role: Role, label: &'static str) -> Cell {
    Cell {
        label: Some(label),
        role,
        ..Cell::default()
    }
}

const ROMAJI: &str = "あ=a い=i う=u え=e お=o ぁ=xa ぃ=xi ぅ=xu ぇ=xe ぉ=xo ゔ=vu か=ka き=ki く=ku け=ke こ=ko \
が=ga ぎ=gi ぐ=gu げ=ge ご=go さ=sa し=si す=su せ=se そ=so ざ=za じ=zi ず=zu ぜ=ze ぞ=zo た=ta ち=ti つ=tu て=te と=to \
だ=da ぢ=di づ=du で=de ど=do っ=xtu な=na に=ni ぬ=nu ね=ne の=no は=ha ひ=hi ふ=hu へ=he ほ=ho ば=ba び=bi ぶ=bu べ=be \
ぼ=bo ぱ=pa ぴ=pi ぷ=pu ぺ=pe ぽ=po ま=ma み=mi む=mu め=me も=mo や=ya ゆ=yu よ=yo ゃ=xya ゅ=xyu ょ=xyo ら=ra り=ri \
る=ru れ=re ろ=ro わ=wa ゎ=xwa を=wo ん=nn ー=- 〜=~ 、=, 。=. ？=? ！=! 「=[ 」=]";

/// 2 ボル式。
const DUBEOLSIK: &str = "ㄱ=r ㄲ=R ㄴ=s ㄷ=e ㄸ=E ㄹ=f ㅁ=a ㅂ=q ㅃ=Q ㅅ=t ㅆ=T ㅇ=d ㅈ=w ㅉ=W ㅊ=c ㅋ=z ㅌ=x ㅍ=v ㅎ=g \
ㅏ=k ㅐ=o ㅑ=i ㅒ=O ㅓ=j ㅔ=p ㅕ=u ㅖ=P ㅗ=h ㅛ=y ㅜ=n ㅠ=b ㅡ=m ㅣ=l";

const PINYIN_MARKS: &str = "，=, 。=. ？=? ！=!";

/// 天地人の部品（ㅣ は I、ㆍ は D、ㅡ は E）の並びで打つ母音を、2 ボル式で打てる字の並びで返す。続きを待つ ㆍ だけの並びは空、
/// どの母音にもならない並びは `None`。
pub(super) fn vowel(strokes: &str) -> Option<&'static str> {
    const VOWELS: &str = "D= DD= I=ㅣ ID=ㅏ IDD=ㅑ IDI=ㅐ IDDI=ㅒ DI=ㅓ DII=ㅔ DDI=ㅕ DDII=ㅖ DE=ㅗ DDE=ㅛ DEI=ㅗㅣ \
                          DEID=ㅗㅏ DEIDI=ㅗㅐ E=ㅡ ED=ㅜ EDD=ㅠ EDI=ㅜㅣ EDDI=ㅜㅓ EDDII=ㅜㅔ EI=ㅡㅣ";
    let mut rows = VOWELS.split(' ').filter_map(|row| row.split_once('='));
    rows.find(|(of, _)| *of == strokes).map(|(_, keys)| keys)
}

/// 小゛゜のキーで、字 `c` の次に替わる字。替わる字が無ければ `None`。
pub(super) fn voiced(c: char) -> Option<char> {
    const ROWS: &str = "あぁ いぃ うぅゔ えぇ おぉ かが きぎ くぐ けげ こご さざ しじ すず せぜ そぞ ただ ちぢ つっづ てで とど \
                        はばぱ ひびぴ ふぶぷ へべぺ ほぼぽ やゃ ゆゅ よょ わゎ";
    let row: Vec<char> = ROWS
        .split(' ')
        .find(|row| row.contains(c))?
        .chars()
        .collect();
    let at = row.iter().position(|&r| r == c)?;
    Some(row[(at + 1) % row.len()])
}
