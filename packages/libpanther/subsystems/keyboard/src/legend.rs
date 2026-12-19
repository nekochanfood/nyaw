//! キートップの刻印（[`Legend`]）、アイコンで表すキー（[`KeyIcon`]）、修飾キーの状態（[`Latch`]）。
//!
//! 刻印は役割ごとに分けて返し、どこに置くかは UI が決める。各役割は、各国の配列の刻印の慣習に合わせて選ぶ。
//!
//! - **主（`main`）**: 今の修飾キーの状態で押すと入力される文字（[`Keyboard::label`]）。
//! - **Shift（`shift`）**: Shift を切り替えると入力される文字。英字の大文字と小文字のように、大きさだけが違う対は省く
//!   （どの配列のキーボードも、英字・キリル文字・ギリシャ文字は片方だけを刻印する）。テンキーは持たない。
//! - **角（`corner`）**: テンキーの、主と違うもう一方の状態（Num Lock の有無）の字。ふつうは移動の機能（`7` のキーの
//!   `Home`）だが、通常の水準が文字を入力する配列ではその文字（`fr(mac)` の小数点キーの `,`）。テンキーの主は、
//!   Num Lock と修飾キーの状態によらず数字。
//! - **AltGr（`alt_gr`）**: 第 3 水準（AltGr）で入力される文字。ISO 配列のキーボードがキーの右下に刻印するもの。
//! - **別の文字体系（`script`、`script_shift`）**: 配列が入力する文字とは別に、その国のキーボードが併記する文字体系。
//!   日本語の配列（`jp`）はかな（かな入力の配列なら英字）、ラテン文字以外の配列（キリル文字、ギリシャ文字、アラビア文字など）は
//!   US 配列の英字。`script_shift` は、その文字体系で Shift を切り替えた文字（小書きのかななど）。

use kbvm::{GroupIndex, Keycode, Keysym, ModifierMask, lookup::LookupTable};
use std::collections::BTreeMap;

use crate::Keyboard;

/// キートップの刻印。[`Keyboard::legend`] が返す。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Legend {
    /// 今の状態で入力される文字（キーの名前）。
    pub main: String,
    /// Shift を切り替えたときの文字。
    pub shift: Option<String>,
    /// 今の状態に AltGr を加えたときの文字（ふつうは第 3 水準、Shift 中は第 4 水準）。AltGr が効いている間は主に出るため、
    /// 持たない。
    pub alt_gr: Option<String>,
    /// 併記する別の文字体系の文字（かな、英字）。
    pub script: Option<String>,
    /// 併記する文字体系で Shift を切り替えた文字。
    pub script_shift: Option<String>,
    /// キーボードが別の文字体系を併記する、テンキー以外のキーか。刻印の配置をキーボード全体で揃えるため、
    /// 併記する字の無いキーにも立つ（Shift の字を、併記する字のあるキーと同じ位置に置く）。
    pub scripted: bool,
    /// テンキーの角に寄せる字。ふつうは移動の機能（`Home` 等）だが、通常の水準が文字を入力する配列では
    /// その文字（`fr(mac)` の小数点キーの `,`）。
    pub corner: Option<String>,
    /// 主（`main`）が移動の機能（矢印キー）の矢印か。同じ矢印でも、字として入力する矢印（de の `AD06` の AltGr の
    /// `←` 等）とは描き方を分けるために使う。
    pub moves: bool,
}

impl Legend {
    /// 主のほかに、刻印する文字があるか。
    pub fn has_extras(&self) -> bool {
        self.shift.is_some()
            || self.alt_gr.is_some()
            || self.script.is_some()
            || self.script_shift.is_some()
            || self.corner.is_some()
    }
}

/// 併記する文字体系。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    /// かな（日本語の配列）。XKB のかなはカタカナのため、刻印はひらがなに直す（JIS のキーボードの刻印）。
    Kana,
    /// 英字（かな入力の配列と、ラテン文字以外の配列）。
    Latin,
    /// ハングルの字母（韓国語の配列）。XKB の配列にはハングルの割り当てが無いため、韓国のキーボードの刻印の
    /// 標準である 2 ボル式（KS X 5002）の表から引く。
    Hangul,
}

/// 併記する文字体系の、配列の文字の表。
pub(crate) struct ScriptTable {
    /// XKB の配列の表（かな・英字）。ハングルは持たない。
    pub table: Option<LookupTable>,
    /// ハングルの表（evdev のキー番号 → (字母, Shift の字母)）。
    pub hangul: BTreeMap<u32, (&'static str, &'static str)>,
    pub script: Script,
}

/// 2 ボル式（KS X 5002）の配列。英字キー（[`LETTER_KEYS`] の順）ごとの字母と、Shift で打つ字母（濃音・複母音）。
pub(crate) const HANGUL: [(&str, &str); 26] = [
    ("ㅂ", "ㅃ"),
    ("ㅈ", "ㅉ"),
    ("ㄷ", "ㄸ"),
    ("ㄱ", "ㄲ"),
    ("ㅅ", "ㅆ"),
    ("ㅛ", "ㅛ"),
    ("ㅕ", "ㅕ"),
    ("ㅑ", "ㅑ"),
    ("ㅐ", "ㅒ"),
    ("ㅔ", "ㅖ"),
    ("ㅁ", "ㅁ"),
    ("ㄴ", "ㄴ"),
    ("ㅇ", "ㅇ"),
    ("ㄹ", "ㄹ"),
    ("ㅎ", "ㅎ"),
    ("ㅗ", "ㅗ"),
    ("ㅓ", "ㅓ"),
    ("ㅏ", "ㅏ"),
    ("ㅣ", "ㅣ"),
    ("ㅋ", "ㅋ"),
    ("ㅌ", "ㅌ"),
    ("ㅊ", "ㅊ"),
    ("ㅍ", "ㅍ"),
    ("ㅠ", "ㅠ"),
    ("ㅜ", "ㅜ"),
    ("ㅡ", "ㅡ"),
];

/// 文字ではなくアイコンで表すキー。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyIcon {
    Tab,
    CapsLock,
    Shift,
    Backspace,
    Enter,
    /// アプリケーション（コンテキストメニュー）キー。
    Menu,
    /// 半角/全角キー。
    ZenkakuHankaku,
}

/// 修飾キーとロックキーの状態。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Latch {
    /// 効いていない。
    #[default]
    Off,
    /// 次の 1 打だけ効く（Shift の単押し、Ctrl・Alt など）。
    Once,
    /// 解除するまで効き続ける（Shift の二度押し、Caps Lock・Num Lock・Scroll Lock）。
    Locked,
}

/// そのまま刻印しても見えない文字。制御文字と空白と、Unicode の Default_Ignorable_Code_Point（ゼロ幅の結合子、方向の制御、
/// 異体字セレクタ、モンゴル文字の自由異体字セレクタ・母音分離記号、ソフトハイフンなど）。出さない。
fn invisible(c: char) -> bool {
    c.is_control()
        || c.is_whitespace()
        || matches!(
            c,
            '\u{00AD}'
                | '\u{034F}'
                | '\u{061C}'
                | '\u{115F}'..='\u{1160}'
                | '\u{17B4}'..='\u{17B5}'
                | '\u{180B}'..='\u{180F}'
                | '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{3164}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{FEFF}'
                | '\u{FFA0}'
                | '\u{FFF0}'..='\u{FFF8}'
                | '\u{1BCA0}'..='\u{1BCA3}'
                | '\u{1D173}'..='\u{1D17A}'
                | '\u{E0000}'..='\u{E0FFF}'
        )
}

/// 見えない文字の略号。結合の仕方や向き、改行を変える字で、各国のキーボードや Unicode の符号表と同じ名前で刻印する。
fn invisible_name(c: char) -> Option<&'static str> {
    Some(match c {
        '\u{00A0}' => "NBSP",
        '\u{00AD}' => "SHY",
        '\u{034F}' => "CGJ",
        '\u{061C}' => "ALM",
        '\u{1680}' => "Space",
        '\u{180B}' => "FVS1",
        '\u{180C}' => "FVS2",
        '\u{180D}' => "FVS3",
        '\u{180E}' => "MVS",
        '\u{200B}' => "ZWSP",
        '\u{200C}' => "ZWNJ",
        '\u{200D}' => "ZWJ",
        '\u{200E}' => "LRM",
        '\u{200F}' => "RLM",
        '\u{202A}' => "LRE",
        '\u{202B}' => "RLE",
        '\u{202C}' => "PDF",
        '\u{202D}' => "LRO",
        '\u{202E}' => "RLO",
        // 正式な略号（NNBSP）は、キー間隔が広いと読める大きさで収まらない。
        '\u{202F}' => "NNBS",
        '\u{2060}' => "WJ",
        '\u{2066}' => "LRI",
        '\u{2067}' => "RLI",
        '\u{2068}' => "FSI",
        '\u{2069}' => "PDI",
        _ => return None,
    })
}

/// デッドキーの刻印（結合する記号の、単独で書ける形）。
fn dead_glyph(name: &str) -> Option<&'static str> {
    Some(match name.strip_prefix("dead_")? {
        "grave" => "`",
        "acute" => "´",
        "circumflex" => "^",
        "tilde" | "perispomeni" => "~",
        "macron" => "¯",
        "breve" => "˘",
        "abovedot" => "˙",
        "diaeresis" => "¨",
        "abovering" => "˚",
        "doubleacute" => "˝",
        "caron" => "ˇ",
        "cedilla" => "¸",
        "ogonek" => "˛",
        "iota" => "ͺ",
        "belowdot" => "◌̣",
        "hook" => "ˀ",
        "horn" => "◌̛",
        "stroke" => "◌̸",
        "psili" | "abovecomma" => "᾿",
        "dasia" | "abovereversedcomma" => "῾",
        "doublegrave" => "◌̏",
        "belowring" => "˳",
        "belowmacron" => "ˍ",
        "belowcircumflex" => "‸",
        "belowtilde" => "˷",
        "belowbreve" => "◌̮",
        "belowdiaeresis" => "◌̤",
        "invertedbreve" => "◌̑",
        "belowcomma" => "◌̦",
        "currency" => "¤",
        "greek" => "µ",
        "hamza" => "ء",
        "lowline" => "_",
        "aboveverticalline" => "ˈ",
        "belowverticalline" => "ˌ",
        "longsolidusoverlay" => "◌̸",
        "a" => "a",
        "e" => "e",
        "i" => "i",
        "o" => "o",
        "u" => "u",
        "A" => "A",
        "E" => "E",
        "I" => "I",
        "O" => "O",
        "U" => "U",
        "small_schwa" => "ə",
        "capital_schwa" => "Ə",
        _ => "◌",
    })
}

/// デッドキーの、結合する記号を点線の丸に付けた形。単独で書ける形（[`dead_glyph`]）が同じキーのほかの水準の字
/// （tw の `TLDE` の `grave` と AltGr の `dead_grave`）と重なるときだけ、こちらで見分ける。
fn dead_mark(name: &str) -> Option<&'static str> {
    Some(match name.strip_prefix("dead_")? {
        "grave" => "◌̀",
        "acute" => "◌́",
        "circumflex" => "◌̂",
        "tilde" | "perispomeni" => "◌̃",
        "macron" => "◌̄",
        "breve" => "◌̆",
        "abovedot" => "◌̇",
        "diaeresis" => "◌̈",
        "abovering" => "◌̊",
        "doubleacute" => "◌̋",
        "caron" => "◌̌",
        "cedilla" => "◌̧",
        "ogonek" => "◌̨",
        "hook" => "◌̉",
        "lowline" => "◌̲",
        _ => return None,
    })
}

/// テンキーの数値を入力する側の記号（`KP_0`〜`KP_9`、小数点、区切り記号）か。
fn keypad_number(symbol: Keysym) -> bool {
    symbol
        .name()
        .and_then(|n| n.strip_prefix("KP_"))
        .is_some_and(|d| {
            matches!(d, "Decimal" | "Separator")
                || (d.len() == 1 && d.as_bytes()[0].is_ascii_digit())
        })
}

/// 移動の機能（矢印キーとテンキーの矢印）の記号か。
fn moves(symbol: Keysym) -> bool {
    matches!(
        symbol.name(),
        Some("Left" | "Right" | "Up" | "Down" | "KP_Left" | "KP_Right" | "KP_Up" | "KP_Down")
    )
}

/// 記号 1 つの刻印。文字を入力しない記号（修飾キー、移動キーなど）は `None`。
pub(crate) fn glyph(symbol: Keysym) -> Option<String> {
    if let Some(dead) = symbol.name().and_then(dead_glyph) {
        return Some(dead.into());
    }
    let c = symbol.char()?;
    match invisible(c) {
        true => invisible_name(c).map(String::from),
        false => Some(c.into()),
    }
}

/// 大きさだけが違う対（`a` と `A`、`ф` と `Ф`）。`b` の小文字が `a` の対も含める（`ß` の大文字は `SS` だが、`ẞ` の
/// 小文字は `ß`）。`b` の大文字が `a` になるだけの字は別の字とみなす（de の `I` のキーの AltGr と Shift の `ı`）。
fn case_pair(a: &str, b: &str) -> bool {
    a != b && (a.to_uppercase() == b || a.to_lowercase() == b || b.to_lowercase() == a)
}

/// 同じキーの Shift の有無の水準どうしで、大きさだけが違う対か。[`case_pair`] に加えて、トルコ語の大文字・小文字の
/// 対（tr の `ı` と `I`、`i` と `İ`）も対にする。同じキーの Shift で入れ替わるなら、別の字ではなく大文字・小文字の組。
/// 点の有無が違う `ı` と `İ`（tr(us) の `I` のキー）は別の字。
fn shift_pair(a: &str, b: &str) -> bool {
    case_pair(a, b) || matches!((a, b), ("ı", "I") | ("I", "ı") | ("i", "İ") | ("İ", "i"))
}

/// カタカナをひらがなに直す（長音符などのほかの文字はそのまま）。
pub fn hiragana(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'ァ'..='ヶ' | 'ヽ' | 'ヾ' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
            _ => c,
        })
        .collect()
}

/// 水準 `mods` の割り当てがデッドキー 1 つだけなら、その記号の名前（`dead_grave` 等）。
fn dead_name(
    table: &LookupTable,
    group: GroupIndex,
    mods: ModifierMask,
    key: Keycode,
) -> Option<&'static str> {
    let mut symbols = table.lookup(group, mods, key).into_iter();
    let name = symbols.next()?.keysym().name()?;
    (symbols.next().is_none() && name.starts_with("dead_")).then_some(name)
}

fn glyphs(
    table: &LookupTable,
    group: GroupIndex,
    mods: ModifierMask,
    key: Keycode,
) -> Option<String> {
    let text: String = table
        .lookup(group, mods, key)
        .into_iter()
        .filter_map(|s| glyph(s.keysym()))
        .collect();
    (!text.is_empty()).then_some(text)
}

/// ラテン文字の範囲（基本ラテン、ラテン 1 補助、拡張 A・B、追加拡張）。
fn latin(c: char) -> bool {
    c.is_ascii_alphabetic() || matches!(c, '\u{00C0}'..='\u{024F}' | '\u{1E00}'..='\u{1EFF}')
}

/// 英字の段（Q〜P、A〜L、Z〜M）の主の文字の過半がラテン文字以外の文字体系か。英字を併記するかを決める。
pub(crate) fn non_latin(table: &LookupTable, keys: impl IntoIterator<Item = Keycode>) -> bool {
    let (mut other, mut letters) = (0, 0);
    for key in keys {
        let text = glyphs(table, GroupIndex::ZERO, ModifierMask::NONE, key).unwrap_or_default();
        for c in text.chars().filter(|c| c.is_alphabetic()) {
            letters += 1;
            if !latin(c) {
                other += 1;
            }
        }
    }
    letters > 0 && other * 2 > letters
}

/// 英字の段の物理キーの名前（[`non_latin`] が調べる）。
pub(crate) const LETTER_KEYS: [&str; 26] = [
    "AD01", "AD02", "AD03", "AD04", "AD05", "AD06", "AD07", "AD08", "AD09", "AD10", "AC01", "AC02",
    "AC03", "AC04", "AC05", "AC06", "AC07", "AC08", "AC09", "AB01", "AB02", "AB03", "AB04", "AB05",
    "AB06", "AB07",
];

impl Keyboard {
    /// 物理的なテンキー（キーの名前が `KP` で始まる）のうち、修飾キーを押していない状態か Num Lock 中にテンキーの記号を
    /// 入力するキー。de(neo) の `AC07` は Num Lock の水準で `KP_4` を入力するが、文字のキーなので含めない。
    fn keypad(&self, key: Keycode) -> bool {
        let physical = self
            .keys
            .iter()
            .any(|(name, k)| name.starts_with("KP") && *k == key);
        physical
            && [ModifierMask::NONE, ModifierMask::NUM_LOCK]
                .into_iter()
                .any(|mods| {
                    self.lookup
                        .lookup(self.components.group, mods, key)
                        .into_iter()
                        .next()
                        .and_then(|s| s.keysym().name())
                        .is_some_and(|n| n.starts_with("KP_"))
                })
    }

    /// キー `code` の刻印。文字を入力しないキー（修飾キー、移動キーなど）は主にキーの名前を持ち、ほかの水準に字が
    /// あるときだけ Shift と AltGr の字も持つ。
    pub fn legend(&self, code: u16) -> Legend {
        let key = Keycode::from_evdev(u32::from(code));
        let (group, mods) = (self.components.group, self.components.mods);
        let shifted = ModifierMask(mods.0 ^ ModifierMask::SHIFT.0);
        let kana = |text: String, script: bool| {
            let kana_main = self.layout.kana_input();
            if (script
                && self
                    .script
                    .as_ref()
                    .is_some_and(|s| s.script == Script::Kana))
                || (!script && kana_main)
            {
                hiragana(&text)
            } else {
                text
            }
        };
        // 併記する配列では、テンキー以外のどのキーにも立てる（無地のスペースキーや、どの水準にも字の無いキーも）。
        let mut legend = Legend {
            main: kana(self.label(code), false),
            scripted: self.script.is_some() || !self.letters.is_empty(),
            ..Legend::default()
        };
        // テンキー（Num Lock キーを含む）には併記の配置を立てない。
        if self
            .keys
            .iter()
            .any(|(name, k)| *k == key && (name.starts_with("KP") || name == "NMLK"))
        {
            legend.scripted = false;
        }
        // スペースキーは無地にする。キーコードで判定するので、通常時に別の字を入力する配列（ゾンカ語の `bt` はツェク）や
        // AltGr 中の字にも左右されない。
        if self.code("SPCE") == Some(code) {
            legend.main.clear();
            return legend;
        }
        // テンキーは、修飾キーの状態によらない刻印にする。AltGr 中に別の字を入力する配列でも、今の水準に字が無くても
        // （de(neo) の第 5 水準の `KPEQ`）、キーの見た目は変えない。
        // 判定は修飾キーを押していない状態と Num Lock 中の字で行う（fr(mac) の小数点キーは、Num Lock を外すと
        // テンキーの記号ではない `comma` を入力する）。
        // 物理的なテンキー（キーの名前が `KP` で始まる）に限る。de(neo) の `AC07` は Num Lock の水準で `KP_4` を
        // 入力するが、文字のキーなので今の字を刻印する。
        if self.keypad(key) {
            // テンキーは、刻印のとおり Num Lock の状態によらず数字（小数点と区切り記号を含む）を主に、移動の機能を角に刻印する。
            // ふつうは Num Lock 中の字が数字だが、Num Lock で数字と移動の機能が入れ替わる配列（de(neo) の `KP7` は
            // 修飾キーを押していない状態で `KP_7`、Num Lock 中に `KP_Home`）もあるため、記号の役割で選ぶ。
            let symbol = |mods: u32| {
                self.lookup
                    .lookup(group, ModifierMask(mods), key)
                    .into_iter()
                    .next()
                    .map(|s| s.keysym())
            };
            let (mut main, mut corner) = (
                symbol(ModifierMask::NUM_LOCK.0),
                symbol(ModifierMask::NONE.0),
            );
            // 片方にしか字の無いキー（de(neo) の `KPEQ` は修飾キーを押していない状態の `KP_Equal` だけ）は、その字を
            // 主にする。
            if (!main.is_some_and(keypad_number) && corner.is_some_and(keypad_number))
                || main.is_none()
            {
                std::mem::swap(&mut main, &mut corner);
            }
            let label = |symbol: Option<Keysym>| {
                symbol
                    .map(|s| (Self::symbol_label(s), moves(s)))
                    .filter(|(label, _)| !label.is_empty())
            };
            if let Some((digit, arrow)) = label(main) {
                legend.main = digit;
                legend.moves = arrow;
            }
            legend.corner = label(corner)
                .map(|(nav, _)| nav)
                .filter(|nav| *nav != legend.main);
            return legend;
        }
        // 今の水準の字。`NoSymbol` の水準は kbvm が字の列から除くので、列が空でも、ほかの水準に字があれば刻印する
        // （fi の `AE01` は AltGr で `NoSymbol`、AltGr と Shift で `¡`）。どの水準にも字の無いキーは名前だけ。
        let first = self.symbols(code).first().copied();
        legend.moves = first.is_some_and(moves);
        if first.is_none() {
            let level3 = ModifierMask(mods.0 ^ ModifierMask::MOD5.0);
            let others = [
                shifted,
                level3,
                ModifierMask(level3.0 ^ ModifierMask::SHIFT.0),
            ];
            if others.into_iter().all(|mods| {
                self.lookup
                    .lookup(group, mods, key)
                    .into_iter()
                    .next()
                    .is_none()
            }) {
                return legend;
            }
        }
        // 今の水準が文字を入力しないキー（Tab・Enter 等の制御文字、修飾キー）は主に名前を刻印する。ほかの水準に
        // 字があれば、Shift と AltGr の字は刻印する（lv(apostrophe) の `AC11` は AltGr のラッチで、Shift で `"`、
        // AltGr で `'`）。Tab や Enter は、ほかの水準も制御文字なので名前だけになる。主の字が見えない文字（ゼロ幅の
        // 結合子など）のキーと、今の水準に割り当てが無いだけのキー（fr(mac) の `AE01` は AltGr で `VoidSymbol`）も、
        // Shift と AltGr の字は刻印する。
        let empty = first.is_none_or(|f| matches!(f.name(), Some("VoidSymbol" | "NoSymbol")));
        let character = first.is_some_and(|f| {
            f.name().and_then(dead_glyph).is_some() || f.char().is_some_and(|c| !c.is_control())
        });
        let named = !character && !empty;
        // 今の水準がデッドキーで、その字が同じキーのほかの水準の別の記号と重なるなら、主も結合する記号の形にする（tw の
        // `TLDE` は AltGr 中に `dead_grave` で、AltGr を外すと `grave`）。補助の字と同じ見分け方で、AltGr を押す前と後で
        // 見え方がそろう。
        if let Some(own) = dead_name(&self.lookup, group, mods, key) {
            let level3 = ModifierMask(mods.0 ^ ModifierMask::MOD5.0);
            let others = [
                shifted,
                level3,
                ModifierMask(level3.0 ^ ModifierMask::SHIFT.0),
            ];
            let clash = others.into_iter().any(|at| {
                dead_name(&self.lookup, group, at, key) != Some(own)
                    && glyphs(&self.lookup, group, at, key).map(|t| kana(t, false))
                        == Some(legend.main.clone())
            });
            if clash && let Some(mark) = dead_mark(own) {
                legend.main = mark.into();
            }
        }
        let main = legend.main.clone();
        let differs = |text: &String, others: &[&Option<String>]| {
            *text != main
                && !case_pair(&main, text)
                && others.iter().all(|o| o.as_deref() != Some(text.as_str()))
        };
        // デッドキーの字が、同じキーの別の記号（デッドキーではない字や、別のデッドキー）の刻印と重なって消えるなら、
        // 結合する記号の形（`◌̀` 等）で刻印する（tw の `TLDE` は `grave` と AltGr の `dead_grave`）。
        let dead = |at: ModifierMask| dead_name(&self.lookup, group, at, key);
        let marked =
            |at: ModifierMask, text: &String, levels: &[(ModifierMask, Option<&String>)]| {
                let own = dead(at)?;
                levels
                    .iter()
                    .any(|&(other, shown)| shown == Some(text) && dead(other) != Some(own))
                    .then(|| dead_mark(own))
                    .flatten()
                    .map(String::from)
            };
        legend.shift = glyphs(&self.lookup, group, shifted, key)
            .map(|t| kana(t, false))
            .and_then(|t| {
                if differs(&t, &[]) && !shift_pair(&main, &t) {
                    Some(t)
                } else {
                    marked(shifted, &t, &[(mods, Some(&main))])
                }
            });
        if mods.0 & ModifierMask::MOD5.0 == 0 {
            let level3 = ModifierMask(mods.0 | ModifierMask::MOD5.0);
            let keep = |t: &String, shift: &Option<String>| {
                differs(t, &[shift]) && !shift.as_deref().is_some_and(|s| case_pair(s, t))
            };
            legend.alt_gr = glyphs(&self.lookup, group, level3, key)
                .map(|t| kana(t, false))
                .and_then(|t| {
                    if keep(&t, &legend.shift) {
                        Some(t)
                    } else {
                        marked(
                            level3,
                            &t,
                            &[(mods, Some(&main)), (shifted, legend.shift.as_ref())],
                        )
                        .filter(|m| keep(m, &legend.shift))
                    }
                });
        }
        // 併記する文字体系の字は、文字を入力するキーにだけ刻印する。
        if named {
            return legend;
        }
        if !self.letters.is_empty() {
            // 変換エンジンは Caps Lock を見ないので、Caps Lock を除いた今の水準（AltGr を含む）で、Shift の有無だけを
            // 変えて字母を決める。エンジンが受け取るのは打った字なので、刻印の形ではなく入力する字で引き、字を入力
            // しないデッドキー（`dead_circumflex` の刻印の `^` 等）は引かない。
            let base = mods.0 & !(ModifierMask::LOCK.0 | ModifierMask::SHIFT.0);
            let letter = |shift: bool| {
                let level = ModifierMask(base | if shift { ModifierMask::SHIFT.0 } else { 0 });
                let typed = self
                    .lookup
                    .lookup(group, level, key)
                    .into_iter()
                    .map(|s| s.keysym())
                    .map(|k| {
                        k.name()
                            .is_none_or(|n| !n.starts_with("dead_"))
                            .then(|| k.char())
                            .flatten()
                    })
                    .collect::<Option<String>>()
                    .filter(|t| !t.is_empty())?;
                let mut letters = self.letters.split(' ').filter_map(|l| {
                    let rest = l.strip_prefix(typed.as_str())?;
                    rest.strip_prefix('=').filter(|letter| !letter.is_empty())
                });
                letters.next().map(String::from)
            };
            let shift = mods.0 & ModifierMask::SHIFT.0 != 0;
            legend.script = letter(shift);
            legend.script_shift = letter(!shift).filter(|t| legend.script.as_ref() != Some(t));
            return legend;
        }
        if let Some((plain, shifted)) = self
            .script
            .as_ref()
            .and_then(|s| s.hangul.get(&key.to_evdev()))
        {
            let (now, other) = if mods.0 & ModifierMask::SHIFT.0 != 0 {
                (*shifted, *plain)
            } else {
                (*plain, *shifted)
            };
            legend.script = Some(now.to_string());
            legend.script_shift = Some(other.to_string()).filter(|t| t != now);
        } else if let Some(script) = &self.script
            && let Some(table) = &script.table
        {
            legend.script = glyphs(table, group, mods, key)
                .map(|t| kana(t, true))
                .filter(|t| differs(t, &[&legend.shift, &legend.alt_gr]));
            legend.script_shift = glyphs(table, group, shifted, key)
                .map(|t| kana(t, true))
                .filter(|t| {
                    differs(t, &[&legend.shift, &legend.alt_gr, &legend.script])
                        && !legend.script.as_deref().is_some_and(|s| case_pair(s, t))
                        && !legend.shift.as_deref().is_some_and(|s| case_pair(s, t))
                });
        }
        legend
    }

    /// 文字ではなくアイコンで表すキー。
    pub fn icon(&self, code: u16) -> Option<KeyIcon> {
        // Shift を押している間に別の記号になる Shift のキー（de(neo) の左 Shift）も、Shift として刻印する。
        if self.is_shift(code) {
            return Some(KeyIcon::Shift);
        }
        // テンキーは修飾キーの状態によらない刻印にするので（[`Self::legend`]）、アイコンも修飾キーを押していない状態か
        // Num Lock 中の記号で決める（de(neo) の `KPEN` は、第 8 水準に字が無くても Enter のアイコン）。
        let key = Keycode::from_evdev(u32::from(code));
        let name = if self.keypad(key) {
            [ModifierMask::NONE, ModifierMask::NUM_LOCK]
                .into_iter()
                .find_map(|mods| {
                    let symbols = self.lookup.lookup(self.components.group, mods, key);
                    symbols.into_iter().next()?.keysym().name()
                })
        } else {
            self.symbol_name(code)
        };
        Some(match name? {
            "Tab" | "ISO_Left_Tab" => KeyIcon::Tab,
            // JIS 配列のこのキーは英数だが、Shift で Caps Lock になるため Caps Lock として刻印する。
            "Caps_Lock" | "Eisu_toggle" => KeyIcon::CapsLock,
            "Shift_L" | "Shift_R" => KeyIcon::Shift,
            "BackSpace" => KeyIcon::Backspace,
            "Return" | "KP_Enter" | "ISO_Enter" => KeyIcon::Enter,
            "Menu" => KeyIcon::Menu,
            "Zenkaku_Hankaku" | "Kanji" => KeyIcon::ZenkakuHankaku,
            _ => return None,
        })
    }

    /// 字のまま角に寄せて刻印するキー（Esc・修飾キー・Num Lock・JIS の無変換・変換・かな・韓国語の 한/영・한자）。アイコンのキーと同じ角・同じ色で描く。
    pub fn corner_label(&self, code: u16) -> Option<String> {
        match self.symbol_name(code)? {
            "Escape" | "Control_L" | "Control_R" | "Alt_L" | "Alt_R" | "Meta_L" | "Meta_R"
            | "Super_L" | "Super_R" | "Hyper_L" | "Hyper_R" | "ISO_Level3_Shift"
            | "Mode_switch" | "Num_Lock" | "Muhenkan" | "Henkan_Mode" | "Hiragana_Katakana"
            | "Hangul" | "Hangul_Hanja" => Some(self.label(code)),
            // AltGr のラッチ・ロックは、ほかの水準に刻印する字が無いときだけ名前を角に寄せる（ie(ogam_is434) の
            // `CAPS`）。字のあるキー（lv(apostrophe) の `AC11`）は、名前を主に Shift と AltGr の字を刻印する。
            "ISO_Level3_Latch" | "ISO_Level3_Lock" => {
                let legend = self.legend(code);
                (legend.shift.is_none()
                    && legend.alt_gr.is_none()
                    && legend.script.is_none()
                    && legend.script_shift.is_none())
                .then(|| self.label(code))
            }
            _ => None,
        }
    }

    /// 角の名前と同じ色・大きさで、下の中央に刻印するキーの名前。ファンクションキー（F1〜F35）と、矢印キーの上の
    /// 9 キー（PrtSc・ScrLk・Pause・Ins・Home・PgUp・Del・End・PgDn）。テンキーの移動の機能（`KP_Home` など）は含まない。
    /// キーの種類は修飾を除いた記号で見分け、名前は今の状態の記号から取る（jp で Alt を押すと PrtSc の位置に `Execute`）。
    pub fn bottom_label(&self, code: u16) -> Option<String> {
        let name = self.base_symbol_name(code)?;
        let function = name
            .strip_prefix('F')
            .and_then(|n| n.parse::<u8>().ok())
            .is_some_and(|n| (1..=35).contains(&n));
        let navigation = matches!(
            name,
            "Print"
                | "Sys_Req"
                | "Scroll_Lock"
                | "Pause"
                | "Break"
                | "Insert"
                | "Home"
                | "Prior"
                | "Delete"
                | "End"
                | "Next"
        );
        (function || navigation).then(|| self.label(code))
    }

    /// 固定（ロック）を点で示すキー（Shift・Caps Lock・JIS の英数・Num Lock・Scroll Lock）。点は消灯中も出す。
    pub fn has_lock_indicator(&self, code: u16) -> bool {
        self.is_shift(code)
            || matches!(
                self.symbol_name(code),
                Some(
                    "Shift_L"
                        | "Shift_R"
                        | "Caps_Lock"
                        | "Eisu_toggle"
                        | "Num_Lock"
                        | "Scroll_Lock"
                )
            )
    }

    /// 修飾キーとロックキーの状態。Shift は単押しで次の 1 打だけ（[`Latch::Once`]）、二度押しで固定（[`Latch::Locked`]）。
    /// ロックキーは、押したかどうかによらず、OS と同期したロックの状態でも固定になる。
    pub fn latch(&self, code: u16) -> Latch {
        // Shift のキーは、Shift を押している間の記号（de(neo) の左 Shift は `Caps_Lock`）によらず Shift の状態を返す。
        // Caps Lock として押したまま保持している Shift は、Caps Lock の状態を返す。
        if self.is_shift(code) && !self.is_held_as_caps(code) {
            return match (self.is_on(code), self.shift_once) {
                (false, _) => Latch::Off,
                (true, true) => Latch::Once,
                (true, false) => Latch::Locked,
            };
        }
        let locked = self.components.mods_locked.0;
        if self.is_held_as_caps(code) {
            return if locked & ModifierMask::LOCK.0 != 0 {
                Latch::Locked
            } else {
                Latch::Off
            };
        }
        let lock = match self.symbol_name(code) {
            Some("Caps_Lock" | "Eisu_toggle") => Some(locked & ModifierMask::LOCK.0 != 0),
            Some("Num_Lock") => Some(locked & ModifierMask::MOD2.0 != 0),
            Some("Scroll_Lock") => Some(self.is_on(code)),
            _ => None,
        };
        if let Some(lock) = lock {
            return if lock { Latch::Locked } else { Latch::Off };
        }
        if !self.is_on(code) {
            return Latch::Off;
        }
        Latch::Once
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Database, Layout};

    fn keyboard(name: &str, variant: &str) -> Keyboard {
        Database::bundled()
            .unwrap()
            .keyboard(&Layout::new(name, variant))
            .unwrap()
    }

    fn legend(keyboard: &Keyboard, key: &str) -> Legend {
        keyboard.legend(keyboard.code(key).unwrap())
    }

    #[test]
    fn latin_layouts_show_the_shift_and_alt_gr_characters() {
        let us = keyboard("us", "");
        assert_eq!(
            legend(&us, "AE01"),
            Legend {
                main: "1".into(),
                shift: Some("!".into()),
                ..Legend::default()
            }
        );
        // 英字は大文字・小文字の組を重ねて出さない。
        assert!(!legend(&us, "AC01").has_extras());
        // ISO のドイツ語配列: AltGr の字（第 3 水準）を併記する。
        let de = keyboard("de", "");
        let q = legend(&de, "AD01");
        assert_eq!((q.main.as_str(), q.alt_gr.as_deref()), ("q", Some("@")));
        let two = legend(&de, "AE02");
        assert_eq!(
            (two.shift.as_deref(), two.alt_gr.as_deref()),
            (Some("\""), Some("²"))
        );
        // デッドキーは、結合文字ではなく見える形で刻印する。
        assert_eq!(legend(&de, "TLDE").main, "^");
    }

    #[test]
    fn a_dead_key_does_not_look_like_the_plain_character_on_its_key() {
        // 下付きの点・コンマや斜線のデッドキーを `.` `,` `/` で刻印すると、同じキーの句読点と重なって消える。
        let tw = keyboard("tw", "");
        for (key, alt_gr) in [("AB08", "◌̦"), ("AB09", "◌̣")] {
            assert_eq!(legend(&tw, key).alt_gr.as_deref(), Some(alt_gr), "{key}");
        }
        let fi = keyboard("fi", "");
        assert_eq!(legend(&fi, "AB09").alt_gr.as_deref(), Some("◌̣"));
        // 同じキーのデッドキーではない字と重なるデッドキー（tw の `TLDE` の `grave` と AltGr の `dead_grave`、`AE06` の
        // Shift の `asciicircum` と AltGr の `dead_circumflex`）は、結合する記号の形で刻印する。
        for (key, alt_gr) in [("TLDE", "◌̀"), ("AE06", "◌̂")] {
            assert_eq!(legend(&tw, key).alt_gr.as_deref(), Some(alt_gr), "{key}");
        }
        // AltGr 中に主に出るデッドキーも同じ形にし、AltGr を外したときの字（`grave`）と見分ける。
        let mut held = keyboard("tw", "");
        held.click(held.code("RALT").unwrap());
        assert_eq!(legend(&held, "TLDE").main, "◌̀");
        // 重ならないデッドキーは、単独で書ける形のまま（de の `TLDE` の主字の `dead_circumflex`）。
        let de = keyboard("de", "");
        assert_eq!(legend(&de, "TLDE").main, "^");
        // 上と下に付く同じ記号（de(T3) の第 7 水準の `AD03` のブレーヴェと `AC03` の下付きのブレーヴェ）も見分ける。
        for (above, below) in [("breve", "belowbreve"), ("diaeresis", "belowdiaeresis")] {
            let glyph = |name: &str| dead_glyph(&format!("dead_{name}"));
            assert!(
                glyph(above).is_some() && glyph(above) != glyph(below),
                "{below}"
            );
        }
    }

    #[test]
    fn japanese_layouts_print_hiragana_like_jis_keycaps() {
        let jp = keyboard("jp", "");
        let e = legend(&jp, "AD03");
        assert_eq!(e.main, "e");
        assert_eq!(e.script.as_deref(), Some("い"));
        assert_eq!(e.script_shift.as_deref(), Some("ぃ"));
        let one = legend(&jp, "AE01");
        assert_eq!(
            (one.shift.as_deref(), one.script.as_deref()),
            (Some("!"), Some("ぬ"))
        );
        // かな入力の配列は、かなが主で英字を併記する。
        let kana = keyboard("jp", "kana");
        let e = legend(&kana, "AD03");
        assert_eq!(
            (e.main.as_str(), e.shift.as_deref(), e.script.as_deref()),
            ("い", Some("ぃ"), Some("e"))
        );
        // `jp(mac)` は `jp(kana)` を取り込む、かな入力の配列。
        let mac = keyboard("jp", "mac");
        let q = legend(&mac, "AD01");
        assert_eq!((q.main.as_str(), q.script.as_deref()), ("た", Some("q")));
        assert_eq!(hiragana("ヴァ"), "ゔぁ");
    }

    #[test]
    fn the_letters_of_an_engine_are_shown_beside_the_layout() {
        // 英字の場所が違う配列でも、打つ字に付いて動く。
        for (layout, variant) in [("us", ""), ("us", "dvorak"), ("kr", "")] {
            let mut k = keyboard(layout, variant);
            let plain = legend(&k, "AD01");
            k.set_letters("q=ㅂ Q=ㅃ '=ㅌ 1=ㅎ");
            let typed = legend(&k, "AD01");
            assert_eq!((&typed.main, &typed.shift), (&plain.main, &plain.shift));
            let letter = if variant == "dvorak" { "ㅌ" } else { "ㅂ" };
            assert_eq!(typed.script.as_deref(), Some(letter));
            assert!(typed.scripted && legend(&k, "AE01").script.as_deref() == Some("ㅎ"));
            assert_eq!(legend(&k, "AC01").script, None);
        }
        let mut us = keyboard("us", "");
        us.set_letters("q=ㅂ Q=ㅃ");
        assert_eq!(legend(&us, "AD01").script_shift.as_deref(), Some("ㅃ"));
        us.click(us.code("LFSH").unwrap());
        let shifted = legend(&us, "AD01");
        assert_eq!(shifted.script.as_deref(), Some("ㅃ"));
        assert_eq!(shifted.script_shift.as_deref(), Some("ㅂ"));
        // AltGr の水準では、AltGr で打つ字の字母を引く（`us(intl)` の `AD01` は AltGr で `ä`）。
        let mut intl = keyboard("us", "intl");
        intl.set_letters("q=ㅂ ä=ㅁ ^=ㅎ 6=ㅇ");
        assert_eq!(legend(&intl, "AD01").script.as_deref(), Some("ㅂ"));
        intl.click(intl.code("RALT").unwrap());
        assert_eq!(legend(&intl, "AD01").script.as_deref(), Some("ㅁ"));
        intl.click(intl.code("RALT").unwrap());
        // デッドキー（`AE06` の Shift の `dead_circumflex`）は字を入力しないので、刻印の `^` では引かない。
        let six = legend(&intl, "AE06");
        assert_eq!(
            (six.script.as_deref(), six.script_shift),
            (Some("ㅇ"), None)
        );
    }

    #[test]
    fn invisible_characters_are_shown_by_their_abbreviation() {
        let af = keyboard("af", "");
        let tilde = legend(&af, "TLDE");
        assert_eq!(tilde.shift.as_deref(), Some("÷"), "{tilde:?}");
        assert_eq!(tilde.main, "ZWJ", "{tilde:?}");
        // `il(biblical)` の `AE07` の AltGr は U+034F（書記素の結合子）。
        let biblical = keyboard("il", "biblical");
        let seven = legend(&biblical, "AE07");
        assert_eq!(seven.alt_gr.as_deref(), Some("CGJ"), "{seven:?}");
        // `cn(mon_trad)` の `AE11` の Shift は U+180E（モンゴル文字の母音分離記号）、`AC11` は自由異体字セレクタ。
        let mongolian = keyboard("cn", "mon_trad");
        let minus = legend(&mongolian, "AE11");
        assert_eq!(minus.shift.as_deref(), Some("MVS"), "{minus:?}");
        assert_eq!(legend(&mongolian, "AC11").main, "FVS1");
        // `ara` の `AD12` の Shift と AltGr は U+061C（アラビア文字の方向の記号）。
        let mut ara = keyboard("ara", "");
        ara.click(ara.code("LFSH").unwrap());
        let bracket = legend(&ara, "AD12");
        assert_eq!(bracket.alt_gr.as_deref(), Some("ALM"), "{bracket:?}");
        // `al(plisi)` の `AE11` の AltGr はソフトハイフン。
        let plisi = keyboard("al", "plisi");
        assert_eq!(legend(&plisi, "AE11").alt_gr.as_deref(), Some("SHY"));
        let us = keyboard("us", "");
        assert!(!legend(&us, "TAB").has_extras());
        assert!(!legend(&us, "RTRN").has_extras());
    }

    #[test]
    fn korean_layouts_print_the_dubeolsik_jamo_like_korean_keycaps() {
        let mut kr = keyboard("kr", "");
        let q = legend(&kr, "AD01");
        assert_eq!(
            (
                q.main.as_str(),
                q.script.as_deref(),
                q.script_shift.as_deref()
            ),
            ("q", Some("ㅂ"), Some("ㅃ"))
        );
        assert!(q.scripted);
        let k = legend(&kr, "AC08");
        assert_eq!(
            (k.script.as_deref(), k.script_shift.as_deref()),
            (Some("ㅏ"), None)
        );
        assert!(legend(&kr, "AE01").scripted);
        let shift = kr.code("LFSH").unwrap();
        kr.click(shift);
        let q = legend(&kr, "AD01");
        assert_eq!(
            (q.script.as_deref(), q.script_shift.as_deref()),
            (Some("ㅃ"), Some("ㅂ"))
        );
    }

    #[test]
    fn non_latin_layouts_show_the_latin_letter_of_the_key() {
        for (name, key, main) in [
            ("ru", "AC01", "ф"),
            ("gr", "AC01", "α"),
            ("il", "AC01", "ש"),
        ] {
            let keyboard = keyboard(name, "");
            let legend = legend(&keyboard, key);
            assert_eq!(legend.main, main, "{name}");
            assert_eq!(legend.script.as_deref(), Some("a"), "{name}");
        }
        // 併記する字の無いキー（数字の段）も配置を揃え、テンキーは揃えない。
        let ru = keyboard("ru", "");
        let one = legend(&ru, "AE01");
        assert!(one.scripted && one.script.is_none());
        assert!(!legend(&ru, "KP7").scripted);
        // 無地のスペースキーも、併記する配列なら立つ。
        let jp = keyboard("jp", "");
        assert!(legend(&jp, "SPCE").scripted && legend(&jp, "SPCE").main.is_empty());
        assert!(!legend(&jp, "KP7").scripted && !legend(&jp, "NMLK").scripted);
        let us = keyboard("us", "");
        assert!(!legend(&us, "SPCE").scripted && !legend(&us, "KP7").scripted);
        // ラテン文字の配列には併記しない。
        let fr = legend(&keyboard("fr", ""), "AC01");
        assert!(fr.script.is_none() && !fr.scripted);
    }

    #[test]
    fn keypad_keys_show_the_digit_whatever_num_lock_and_the_function_in_the_corner() {
        let mut us = keyboard("us", "");
        for numlock in [true, false] {
            us.sync_locks(false, numlock);
            for (key, digit, nav) in [
                ("KP7", "7", Some("Home")),
                ("KP9", "9", Some("PgUp")),
                ("KP3", "3", Some("PgDn")),
                ("KPDL", ".", Some("Del")),
                ("KP0", "0", Some("Ins")),
                ("KPDV", "/", None),
            ] {
                let l = legend(&us, key);
                assert_eq!(
                    (l.main.as_str(), l.corner.as_deref(), l.shift.as_deref()),
                    (digit, nav, None),
                    "{key} numlock={numlock}"
                );
            }
        }
    }

    #[test]
    fn a_keypad_key_whose_plain_level_is_not_a_keypad_symbol_keeps_its_legend() {
        // fr(mac) の小数点キーは、Num Lock を外すと `comma`、Num Lock 中は `KP_Decimal`。どちらでも同じ刻印にする。
        let mut mac = keyboard("fr", "mac");
        let mut seen = Vec::new();
        for numlock in [true, false] {
            mac.sync_locks(false, numlock);
            let l = legend(&mac, "KPDL");
            assert!(!l.scripted && l.shift.is_none(), "{l:?}");
            seen.push((l.main, l.corner));
        }
        assert_eq!(seen[0], seen[1]);
        // 角は通常の水準（`comma`）に従う。
        assert_eq!(seen[0], (".".to_owned(), Some(",".to_owned())));
    }

    #[test]
    fn case_pairs_include_the_capital_sharp_s_but_not_the_dotless_i() {
        assert!(case_pair("a", "A") && case_pair("A", "a"));
        assert!(case_pair("ß", "ẞ") && case_pair("ẞ", "ß"));
        assert!(!case_pair("I", "ı"));
        // tr の `ı` と `I`、`i` と `İ` は同じキーの Shift の対なので、どちらの状態でも重ねない。
        let mut tr = keyboard("tr", "");
        for shifted in [false, true] {
            for key in ["AD08", "AC11"] {
                let l = legend(&tr, key);
                assert_eq!(l.shift, None, "{key} shifted={shifted}: {l:?}");
            }
            tr.click(tr.code("LFSH").unwrap());
        }
        // tr(us) の `I` のキーは `ı` と `İ`。点の有無が違う別の字なので、Shift の字も刻印する。
        let tr_us = keyboard("tr", "us");
        let i = legend(&tr_us, "AD08");
        assert_eq!(
            (i.main.as_str(), i.shift.as_deref()),
            ("ı", Some("İ")),
            "{i:?}"
        );
        // de の `I` のキーは、Shift 中も AltGr と Shift の `ı` を刻印する。
        let mut de = keyboard("de", "");
        de.click(de.code("LFSH").unwrap());
        let i = legend(&de, "AD08");
        assert_eq!(
            (i.main.as_str(), i.alt_gr.as_deref()),
            ("I", Some("ı")),
            "{i:?}"
        );
    }

    #[test]
    fn keypad_keys_put_the_digit_in_the_middle_even_where_num_lock_swaps_the_levels() {
        // de(neo) の `KP7` は、修飾キーを押していない状態で `KP_7`、第 5 水準（LSGT。Num Lock の代わり）で `KP_Home`。
        let mut neo = keyboard("de", "neo");
        let kp7 = neo.code("KP7").unwrap();
        for level5 in [false, true] {
            if level5 {
                neo.click(neo.code("LSGT").unwrap());
            }
            // 水準が実際に変わったことを先に確かめる。
            let want = if level5 { "KP_Home" } else { "KP_7" };
            assert_eq!(neo.symbol_name(kp7), Some(want));
            let seven = legend(&neo, "KP7");
            assert_eq!(
                (seven.main.as_str(), seven.corner.as_deref()),
                ("7", Some("Home")),
                "level5={level5} {seven:?}"
            );
            assert!(seven.has_extras());
            // 小数点キーも、区切り記号（`KP_Separator`）を中央に、`Del` を角に置く。
            let separator = legend(&neo, "KPDL");
            assert_eq!(separator.corner.as_deref(), Some("Del"), "{separator:?}");
            assert_ne!(separator.main, "Del", "{separator:?}");
            // `KPEQ` は修飾キーを押していない状態でだけ `KP_Equal` で、第 5 水準には字が無い。どちらでも `=` を中央に置く。
            let equal = legend(&neo, "KPEQ");
            assert_eq!(
                (equal.main.as_str(), equal.corner.as_deref()),
                ("=", None),
                "level5={level5} {equal:?}"
            );
        }
    }

    #[test]
    fn a_letter_key_with_a_keypad_level_still_shows_what_it_types() {
        // de(neo) の `AC07` は `n` を入力し、Num Lock の水準（第 4 水準）でだけ `KP_4` を入力する。
        let mut neo = keyboard("de", "neo");
        let n = legend(&neo, "AC07");
        assert_eq!((n.main.as_str(), n.corner.as_deref()), ("n", None), "{n:?}");
        neo.click(neo.code("LFSH").unwrap());
        assert_eq!(legend(&neo, "AC07").main, "N");
        // 物理的なテンキーは今までどおり。
        assert_eq!(legend(&neo, "KP7").main, "7");
    }

    #[test]
    fn capital_dead_vowels_are_shown_as_capitals() {
        // et の `AD03` は `dead_e`、Shift で `dead_E`。
        let mut et = keyboard("et", "");
        assert!(!legend(&et, "AD03").has_extras());
        et.click(et.code("LFSH").unwrap());
        assert_eq!(legend(&et, "AD03").main, "E");
    }

    #[test]
    fn a_modifier_key_still_shows_the_characters_on_its_other_levels() {
        // lv(apostrophe) の `AC11` は AltGr のラッチだが、Shift で `"`、AltGr で `'` を入力する。
        let lv = keyboard("lv", "apostrophe");
        let quote = legend(&lv, "AC11");
        assert_eq!(
            (
                quote.main.as_str(),
                quote.shift.as_deref(),
                quote.alt_gr.as_deref()
            ),
            ("AltGr", Some("\""), Some("'")),
            "{quote:?}"
        );
        // ほかの水準も制御文字のキーは名前だけ。
        let tab = legend(&lv, "TAB");
        assert!(!tab.has_extras(), "{tab:?}");
    }

    #[test]
    fn a_key_with_nothing_on_the_current_level_still_shows_its_other_levels() {
        // fr(mac) の `AE01` は AltGr で何も入力しないが、AltGr と Shift で `´` を入力する。
        let mut mac = keyboard("fr", "mac");
        mac.click(mac.code("RALT").unwrap());
        let one = legend(&mac, "AE01");
        assert!(one.main.is_empty(), "{one:?}");
        assert!(one.shift.is_some(), "{one:?}");
        // 制御文字のキーは、これまでどおり名前だけ。
        let tab = legend(&mac, "TAB");
        assert!(!tab.has_extras(), "{tab:?}");
        // fi の `AE01` は AltGr で `NoSymbol`（kbvm は字の列から除く）、AltGr と Shift で `¡` を入力する。
        let mut fi = keyboard("fi", "");
        fi.click(fi.code("RALT").unwrap());
        let one = legend(&fi, "AE01");
        assert!(one.shift.is_some(), "{one:?}");
    }

    #[test]
    fn the_keypad_enter_keeps_its_icon_on_every_level() {
        // de(neo) の `KPEN` は、第 8 水準（Caps と LSGT と Shift）では何も入力しない。刻印は通常時と同じ Enter のアイコン。
        let mut neo = keyboard("de", "neo");
        let enter = neo.code("KPEN").unwrap();
        assert_eq!(neo.icon(enter), Some(KeyIcon::Enter));
        for key in ["CAPS", "LSGT", "LFSH"] {
            neo.click(neo.code(key).unwrap());
        }
        assert_eq!(neo.symbol_name(enter), None);
        assert_eq!(neo.icon(enter), Some(KeyIcon::Enter));
    }

    #[test]
    fn alt_gr_does_not_change_the_space_and_keypad_legends() {
        // de(e1) は AltGr でノーブレークスペースを入力する。刻印は無地のまま、テンキーも数字と移動の機能のまま。
        let mut de = keyboard("de", "e1");
        de.click(de.code("RALT").unwrap());
        let space = legend(&de, "SPCE");
        assert!(space.main.is_empty() && !space.has_extras(), "{space:?}");
        let seven = legend(&de, "KP7");
        assert_eq!(
            (seven.main.as_str(), seven.corner.as_deref()),
            ("7", Some("Home"))
        );
    }

    #[test]
    fn navigation_keys_are_abbreviated_to_fit_their_keys() {
        let us = keyboard("us", "");
        for (key, label) in [
            ("INS", "Ins"),
            ("DELE", "Del"),
            ("PGUP", "PgUp"),
            ("PGDN", "PgDn"),
            ("PRSC", "PrtSc"),
            ("SCLK", "ScrLk"),
            ("NMLK", "NumLk"),
        ] {
            assert_eq!(us.label(us.code(key).unwrap()), label, "{key}");
        }
    }

    #[test]
    fn icons_replace_the_names_of_the_editing_and_shift_keys() {
        let us = keyboard("us", "");
        for (key, icon) in [
            ("TAB", KeyIcon::Tab),
            ("CAPS", KeyIcon::CapsLock),
            ("LFSH", KeyIcon::Shift),
            ("RTSH", KeyIcon::Shift),
            ("BKSP", KeyIcon::Backspace),
            ("RTRN", KeyIcon::Enter),
            ("KPEN", KeyIcon::Enter),
        ] {
            assert_eq!(us.icon(us.code(key).unwrap()), Some(icon), "{key}");
        }
        assert_eq!(us.icon(us.code("LCTL").unwrap()), None);
        for (layout, variant) in [
            ("us", ""),
            ("jp", ""),
            ("jp", "kana"),
            ("ru", ""),
            ("bt", ""),
        ] {
            let space = legend(&keyboard(layout, variant), "SPCE");
            assert!(
                space.main.is_empty() && !space.has_extras(),
                "{layout}({variant})"
            );
        }
        assert_eq!(us.icon(us.code("COMP").unwrap()), Some(KeyIcon::Menu));
        let jp = keyboard("jp", "");
        for (key, icon) in [
            ("CAPS", KeyIcon::CapsLock),
            ("TLDE", KeyIcon::ZenkakuHankaku),
        ] {
            assert_eq!(jp.icon(jp.code(key).unwrap()), Some(icon), "{key}");
        }
    }

    #[test]
    fn escape_modifiers_and_num_lock_are_labelled_in_the_corner() {
        let us = keyboard("us", "");
        for (key, label) in [
            ("ESC", "Esc"),
            ("LCTL", "Ctrl"),
            ("RCTL", "Ctrl"),
            ("LALT", "Alt"),
            ("LWIN", "Super"),
            ("NMLK", "NumLk"),
        ] {
            assert_eq!(
                us.corner_label(us.code(key).unwrap()).as_deref(),
                Some(label),
                "{key}"
            );
        }
        let de = keyboard("de", "");
        assert_eq!(
            de.corner_label(de.code("RALT").unwrap()).as_deref(),
            Some("AltGr")
        );
        for key in ["AC01", "TAB", "INS", "PGUP"] {
            assert_eq!(us.corner_label(us.code(key).unwrap()), None, "{key}");
        }
        // 1 水準だけの AltGr のロックは角に。ほかの水準に字のある AltGr のラッチは、字を刻印する経路のまま。
        let ogham = keyboard("ie", "ogam_is434");
        assert_eq!(
            ogham.corner_label(ogham.code("CAPS").unwrap()).as_deref(),
            Some("AltGr")
        );
        let lv = keyboard("lv", "apostrophe");
        let ac11 = lv.code("AC11").unwrap();
        assert_eq!(lv.corner_label(ac11), None);
        assert!(lv.legend(ac11).shift.is_some(), "{:?}", lv.legend(ac11));
    }

    #[test]
    fn shift_latches_once_then_locks_and_lock_keys_follow_the_lock_state() {
        let mut us = keyboard("us", "");
        let (shift, caps, ctrl) = (
            us.code("LFSH").unwrap(),
            us.code("CAPS").unwrap(),
            us.code("LCTL").unwrap(),
        );
        assert_eq!(us.latch(shift), Latch::Off);
        us.click(shift);
        assert_eq!(us.latch(shift), Latch::Once);
        us.click(shift);
        assert_eq!(us.latch(shift), Latch::Locked);
        us.click(shift);
        assert_eq!(us.latch(shift), Latch::Off);
        us.click(ctrl);
        assert_eq!(us.latch(ctrl), Latch::Once);
        us.reset();
        assert_eq!(us.latch(caps), Latch::Off);
        us.click(caps);
        assert_eq!(us.latch(caps), Latch::Locked);
        us.reset();
        us.sync_locks(true, false);
        assert_eq!(us.latch(caps), Latch::Locked);
        let num = us.code("NMLK").unwrap();
        us.reset();
        us.sync_locks(false, true);
        assert_eq!(us.latch(num), Latch::Locked);
        us.sync_locks(false, false);
        assert_eq!(us.latch(num), Latch::Off);
        // 仮想キーボードで切り替えたロックは、OS の値が変わらなくても、合わせ直すと OS に戻る。
        us.click(caps);
        us.sync_locks(false, false);
        assert_eq!(us.latch(caps), Latch::Locked);
        us.adopt_locks(false, false);
        assert_eq!(us.latch(caps), Latch::Off);
        let mut jp = keyboard("jp", "");
        let (eisu, shift) = (jp.code("CAPS").unwrap(), jp.code("LFSH").unwrap());
        jp.click(shift);
        jp.click(eisu);
        assert_eq!(jp.latch(eisu), Latch::Locked);
    }

    #[test]
    fn the_eisu_key_follows_the_system_caps_lock() {
        // JIS 配列の英数キーは Shift を押したときだけ Caps Lock になる。OS の Caps Lock に合わせるときも点が点き、
        // Shift は押されたまま残らない。
        let mut jp = keyboard("jp", "");
        let (eisu, shift, a) = (
            jp.code("CAPS").unwrap(),
            jp.code("LFSH").unwrap(),
            jp.code("AC01").unwrap(),
        );
        jp.sync_locks(true, false);
        assert_eq!(jp.latch(eisu), Latch::Locked);
        assert_eq!(jp.latch(shift), Latch::Off);
        assert_eq!(jp.label(a), "A");
        jp.sync_locks(false, false);
        assert_eq!(jp.latch(eisu), Latch::Off);
        assert_eq!(jp.label(a), "a");
        // 状態を戻しても（reset）OS のロックは保たれる。
        jp.sync_locks(true, false);
        jp.reset();
        assert_eq!(jp.latch(eisu), Latch::Locked); // 仮想キーボードの Shift+英数 で先にロックしてから OS が追い付いても、解除しない。
        let mut jp = keyboard("jp", "");
        jp.click(shift);
        jp.click(eisu);
        assert_eq!(jp.latch(eisu), Latch::Locked);
        jp.sync_locks(true, false);
        assert_eq!(jp.latch(eisu), Latch::Locked);
        let mut us = keyboard("us", "");
        let caps = us.code("CAPS").unwrap();
        us.click(caps);
        us.sync_locks(true, false);
        assert_eq!(us.latch(caps), Latch::Locked);
        // OS の別のロックだけが変わったときは、仮想キーボードで切り替えたロックを OS の値に戻さない。
        let mut us = keyboard("us", "");
        let num = us.code("NMLK").unwrap();
        us.click(caps);
        us.sync_locks(false, true);
        assert_eq!(us.latch(caps), Latch::Locked);
        assert_eq!(us.latch(num), Latch::Locked);
        // OS で Caps Lock が変わったときは、OS に合わせる。
        us.sync_locks(true, true);
        us.sync_locks(false, true);
        assert_eq!(us.latch(caps), Latch::Off);
    }

    #[test]
    fn the_keys_above_the_arrows_are_labelled_at_the_bottom_centre() {
        let us = keyboard("us", "");
        for (key, label) in [
            ("PRSC", "PrtSc"),
            ("SCLK", "ScrLk"),
            ("PAUS", "Pause"),
            ("INS", "Ins"),
            ("HOME", "Home"),
            ("PGUP", "PgUp"),
            ("DELE", "Del"),
            ("END", "End"),
            ("PGDN", "PgDn"),
        ] {
            let code = us.code(key).unwrap();
            assert_eq!(us.bottom_label(code).as_deref(), Some(label), "{key}");
            assert_eq!(us.icon(code), None, "{key}");
        }
        // テンキーの移動の機能は下の中央に置かない（数字を主に、機能を角に置く）。
        for key in ["KP7", "KP9", "KPDL", "KP0"] {
            assert_eq!(us.bottom_label(us.code(key).unwrap()), None, "{key}");
        }
    }

    #[test]
    fn a_key_whose_symbol_changes_with_alt_keeps_its_name_at_the_bottom() {
        let mut jp = keyboard("jp", "");
        let prsc = jp.code("PRSC").unwrap();
        assert_eq!(jp.bottom_label(prsc).as_deref(), Some("PrtSc"));
        jp.click(jp.code("LALT").unwrap());
        assert_eq!(jp.symbol_name(prsc), Some("Execute"));
        assert_eq!(jp.bottom_label(prsc), Some(jp.label(prsc)));
    }

    #[test]
    fn function_keys_and_lock_indicators() {
        let us = keyboard("us", "");
        assert_eq!(
            us.bottom_label(us.code("FK01").unwrap()).as_deref(),
            Some("F1")
        );
        assert_eq!(
            us.bottom_label(us.code("FK12").unwrap()).as_deref(),
            Some("F12")
        );
        for key in ["ESC", "AC01", "KP1"] {
            assert_eq!(us.bottom_label(us.code(key).unwrap()), None, "{key}");
        }
        for key in ["LFSH", "RTSH", "CAPS", "NMLK", "SCLK"] {
            assert!(us.has_lock_indicator(us.code(key).unwrap()), "{key}");
        }
        for key in ["LCTL", "LALT", "TAB", "AC01"] {
            assert!(!us.has_lock_indicator(us.code(key).unwrap()), "{key}");
        }
        let jp = keyboard("jp", "");
        assert!(jp.has_lock_indicator(jp.code("CAPS").unwrap()));
        for (key, label) in [("MUHE", "無変換"), ("HENK", "変換"), ("HKTG", "かな")] {
            assert_eq!(
                jp.corner_label(jp.code(key).unwrap()).as_deref(),
                Some(label),
                "{key}"
            );
        }
        let kr = keyboard("kr", "kr104");
        for (key, label) in [("RALT", "한/영"), ("RCTL", "한자")] {
            assert_eq!(
                kr.corner_label(kr.code(key).unwrap()).as_deref(),
                Some(label),
                "{key}"
            );
        }
    }
}
