//! キートップの刻印（[`Legend`]）、アイコンで表すキー（[`KeyIcon`]）、修飾キーの状態（[`Latch`]）。
//!
//! 刻印は役割ごとに分けて返し、どこに置くかは UI が決める。各役割は、各国の配列の刻印の慣習に合わせて選ぶ。
//!
//! - **主（`main`）**: 今の修飾キーの状態で押すと入力される文字（[`Keyboard::label`]）。
//! - **Shift（`shift`）**: Shift を切り替えると入力される文字。英字の大文字と小文字のように、大きさだけが違う対は省く
//!   （どの配列のキーボードも、英字・キリル文字・ギリシャ文字は片方だけを刻印する）。テンキーでは、Shift（と NumLock）で
//!   切り替わる数字と移動の機能の組（`7` と `Home`）。
//! - **AltGr（`alt_gr`）**: 第 3 水準（AltGr）で入力される文字。ISO 配列のキーボードがキーの右下に刻印するもの。
//! - **別の文字体系（`script`、`script_shift`）**: 配列が入力する文字とは別に、その国のキーボードが併記する文字体系。
//!   日本語の配列（`jp`）はかな（かな入力の配列なら英字）、ラテン文字以外の配列（キリル文字、ギリシャ文字、アラビア文字など）は
//!   US 配列の英字。`script_shift` は、その文字体系で Shift を切り替えた文字（小書きのかななど）。

use kbvm::{GroupIndex, Keycode, Keysym, ModifierMask, lookup::LookupTable};

use crate::Keyboard;

/// キートップの刻印。[`Keyboard::legend`] が返す。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Legend {
    /// 今の状態で入力される文字（キーの名前）。
    pub main: String,
    /// Shift を切り替えたときの文字（テンキーは数字と移動の機能のもう一方）。
    pub shift: Option<String>,
    /// 第 3 水準（AltGr）の文字。AltGr が効いている間は主に出るため、持たない。
    pub alt_gr: Option<String>,
    /// 併記する別の文字体系の文字（かな、英字）。
    pub script: Option<String>,
    /// 併記する文字体系で Shift を切り替えた文字。
    pub script_shift: Option<String>,
    /// キーボードが別の文字体系を併記する、テンキー以外のキーか。刻印の配置をキーボード全体で揃えるため、
    /// 併記する字の無いキーにも立つ（Shift の字を、併記する字のあるキーと同じ位置に置く）。
    pub scripted: bool,
}

impl Legend {
    /// 主のほかに、刻印する文字があるか。
    pub fn has_extras(&self) -> bool {
        self.shift.is_some()
            || self.alt_gr.is_some()
            || self.script.is_some()
            || self.script_shift.is_some()
    }
}

/// 併記する文字体系。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    /// かな（日本語の配列）。XKB のかなはカタカナのため、刻印はひらがなに直す（JIS のキーボードの刻印）。
    Kana,
    /// 英字（かな入力の配列と、ラテン文字以外の配列）。
    Latin,
}

/// 併記する文字体系の、配列の文字の表。
pub(crate) struct ScriptTable {
    pub table: LookupTable,
    pub script: Script,
}

/// 文字ではなくアイコンで表すキー。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyIcon {
    Tab,
    CapsLock,
    Shift,
    Backspace,
    Enter,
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

/// 書式文字（ゼロ幅の結合子、方向の制御など）。刻印しても見えないため出さない。
fn invisible(c: char) -> bool {
    c.is_control()
        || c.is_whitespace()
        || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}')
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
        "belowdot" => ".",
        "hook" => "ˀ",
        "horn" => "◌̛",
        "stroke" => "/",
        "psili" | "abovecomma" => "᾿",
        "dasia" | "abovereversedcomma" => "῾",
        "doublegrave" => "◌̏",
        "belowring" => "˳",
        "belowmacron" => "ˍ",
        "belowcircumflex" => "‸",
        "belowtilde" => "˷",
        "belowbreve" => "˘",
        "belowdiaeresis" => "¨",
        "invertedbreve" => "◌̑",
        "belowcomma" => ",",
        "currency" => "¤",
        "greek" => "µ",
        "hamza" => "ء",
        "lowline" => "_",
        "aboveverticalline" => "ˈ",
        "belowverticalline" => "ˌ",
        "longsolidusoverlay" => "/",
        "a" => "a",
        "e" => "e",
        "i" => "i",
        "o" => "o",
        "u" => "u",
        "small_schwa" => "ə",
        "capital_schwa" => "Ə",
        _ => "◌",
    })
}

/// 記号 1 つの刻印。文字を入力しない記号（修飾キー、移動キーなど）は `None`。
pub(crate) fn glyph(symbol: Keysym) -> Option<String> {
    if let Some(dead) = symbol.name().and_then(dead_glyph) {
        return Some(dead.into());
    }
    symbol.char().filter(|c| !invisible(*c)).map(String::from)
}

/// 大きさだけが違う対（`a` と `A`、`ф` と `Ф`）。
fn case_pair(a: &str, b: &str) -> bool {
    a != b && (a.to_uppercase() == b || a.to_lowercase() == b)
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
    /// キー `code` の刻印。文字を入力しないキー（修飾キー、移動キーなど）は主（キーの名前）だけを持つ。
    pub fn legend(&self, code: u16) -> Legend {
        let key = Keycode::from_evdev(u32::from(code));
        let (group, mods) = (self.components.group, self.components.mods);
        let shifted = ModifierMask(mods.0 ^ ModifierMask::SHIFT.0);
        let kana = |text: String, script: bool| {
            let kana_main = self.layout.name == "jp" && self.layout.variant == "kana";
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
        let mut legend = Legend {
            main: kana(self.label(code), false),
            ..Legend::default()
        };
        let Some(first) = self.symbols(code).first().copied() else {
            return legend;
        };
        legend.scripted = self.script.is_some();
        if first.name().is_some_and(|n| n.starts_with("KP_")) {
            legend.scripted = false;
            // テンキーは、刻印のとおり数字と移動の機能を併記する（NumLock で入れ替わる）。
            let numlock = ModifierMask(mods.0 ^ ModifierMask::NUM_LOCK.0);
            let other = self
                .lookup
                .lookup(group, numlock, key)
                .into_iter()
                .next()
                .map(|s| Self::symbol_label(s.keysym()))
                .filter(|other| !other.is_empty() && *other != legend.main);
            legend.shift = other;
            return legend;
        }
        if glyph(first).is_none() {
            return legend;
        }
        let main = legend.main.clone();
        let differs = |text: &String, others: &[&Option<String>]| {
            *text != main
                && !case_pair(&main, text)
                && others.iter().all(|o| o.as_deref() != Some(text.as_str()))
        };
        legend.shift = glyphs(&self.lookup, group, shifted, key)
            .map(|t| kana(t, false))
            .filter(|t| differs(t, &[]));
        if mods.0 & ModifierMask::MOD5.0 == 0 {
            let level3 = ModifierMask(mods.0 | ModifierMask::MOD5.0);
            legend.alt_gr = glyphs(&self.lookup, group, level3, key)
                .map(|t| kana(t, false))
                .filter(|t| {
                    differs(t, &[&legend.shift])
                        && !legend.shift.as_deref().is_some_and(|s| case_pair(s, t))
                });
        }
        if let Some(script) = &self.script {
            legend.script = glyphs(&script.table, group, mods, key)
                .map(|t| kana(t, true))
                .filter(|t| differs(t, &[&legend.shift, &legend.alt_gr]));
            legend.script_shift = glyphs(&script.table, group, shifted, key)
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
        Some(match self.symbol_name(code)? {
            "Tab" | "ISO_Left_Tab" => KeyIcon::Tab,
            "Caps_Lock" => KeyIcon::CapsLock,
            "Shift_L" | "Shift_R" => KeyIcon::Shift,
            "BackSpace" => KeyIcon::Backspace,
            "Return" | "KP_Enter" | "ISO_Enter" => KeyIcon::Enter,
            _ => return None,
        })
    }

    /// 修飾キーとロックキーの状態。Shift は単押しで次の 1 打だけ（[`Latch::Once`]）、二度押しで固定（[`Latch::Locked`]）。
    /// ロックキーは、押したかどうかによらず、OS と同期したロックの状態でも固定になる。
    pub fn latch(&self, code: u16) -> Latch {
        let locked = self.components.mods_locked.0;
        let lock = match self.symbol_name(code) {
            Some("Caps_Lock") => Some(locked & ModifierMask::LOCK.0 != 0),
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
        let shift = matches!(self.symbol_name(code), Some("Shift_L" | "Shift_R"));
        if shift && !self.shift_once {
            Latch::Locked
        } else {
            Latch::Once
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Database, Layout};

    fn keyboard(name: &str, variant: &str) -> Keyboard {
        Database::load()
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
        assert_eq!(hiragana("ヴァ"), "ゔぁ");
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
        // ラテン文字の配列には併記しない。
        let fr = legend(&keyboard("fr", ""), "AC01");
        assert!(fr.script.is_none() && !fr.scripted);
    }

    #[test]
    fn keypad_keys_show_both_the_digit_and_the_navigation_function() {
        let mut us = keyboard("us", "");
        us.sync_locks(false, true);
        let seven = legend(&us, "KP7");
        assert_eq!(
            (seven.main.as_str(), seven.shift.as_deref()),
            ("7", Some("Home"))
        );
        us.sync_locks(false, false);
        let home = legend(&us, "KP7");
        assert_eq!(
            (home.main.as_str(), home.shift.as_deref()),
            ("Home", Some("7"))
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
    }
}
