//! XKB の配列（テキスト）の読み取りと加工（Linux）。配列から文字のキーと段を引き、配列に無い文字の割り当てを足す。
//! 表示サーバーへの接続を持たない純粋な処理で、OS キーボードの送信（`desktop`）と nyaw の中のコンポジタ（`compositor`）が使う。

use std::collections::HashMap;

use super::{KeyEvent, chord};

/// XKB の配列（テキスト）をコンパイルする。読めなければ `None`。
pub fn compile(keymap: &str) -> Option<xkbcommon::xkb::Keymap> {
    use xkbcommon::xkb;
    xkb::Keymap::new_from_string(
        &xkb::Context::new(xkb::CONTEXT_NO_FLAGS),
        keymap.to_owned(),
        xkb::KEYMAP_FORMAT_TEXT_V1,
        xkb::KEYMAP_COMPILE_NO_FLAGS,
    )
}

/// 標準の US 配列の文字列。コンポジタの配列に `Ctrl` や `v` が無いときに一時的に上げる用
/// （キーが数個だけの配列では、GTK の入力欄が `Ctrl+V` の割り当てに気付けないことがある）。
pub fn us_keymap() -> Option<String> {
    use xkbcommon::xkb;
    let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    // None は XKB_DEFAULT_OPTIONS を継承するため、明示的に空のオプションを指定する。
    let keymap =
        xkb::Keymap::new_from_names(&context, "evdev", "pc105", "us", "", Some(String::new()), 0)?;
    Some(keymap.get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1))
}

/// 文字の keysym（X11 の `keysymdef.h`）。Latin-1 はそのままの値、それ以外は Unicode の keysym。
pub fn keysym(c: char) -> u32 {
    match c as u32 {
        cp @ (0x20..=0x7e | 0xa0..=0xff) => cp,
        cp => 0x0100_0000 | cp,
    }
}

/// 配列での文字の位置（keysym → evdev のキーコードと段）。
pub struct Layout(HashMap<u32, (u16, u32)>);

impl Layout {
    /// XKB の配列（テキスト）から、最初の配列の各キーの段 0〜3 の文字を引けるようにする。同じ文字は低い段を優先する。
    pub fn parse(keymap: &str) -> Option<Self> {
        use xkbcommon::xkb;
        let keymap = compile(keymap)?;
        let mut found: HashMap<u32, (u16, u32)> = HashMap::new();
        for raw in keymap.min_keycode().raw().max(8)..=keymap.max_keycode().raw() {
            let key = xkb::Keycode::new(raw);
            for level in 0..keymap.num_levels_for_key(key, 0).min(4) {
                for sym in keymap.key_get_syms_by_level(key, 0, level) {
                    let place = ((raw - 8) as u16, level);
                    found
                        .entry(sym.raw())
                        .and_modify(|p| {
                            if level < p.1 {
                                *p = place
                            }
                        })
                        .or_insert(place);
                }
            }
        }
        Some(Self(found))
    }

    pub fn find(&self, keysym: u32) -> Option<(u16, u32)> {
        self.0.get(&keysym).copied()
    }
}

/// 段 `level` の文字を出す押下と解放（段 1 は Shift、段 2 は AltGr、段 3 は両方）。
pub fn level_tap(code: u16, level: u32) -> Vec<KeyEvent> {
    let mut held = Vec::new();
    if level & 1 != 0 {
        held.push(42);
    }
    if level & 2 != 0 {
        held.push(100);
    }
    chord(&held, code)
}

/// `chars` をキーコード 9 から順に割り当てた配列（文字列の送信用。wtype と同じ作り）。
pub fn text_keymap(chars: &[char]) -> String {
    let mut keycodes = String::new();
    let mut symbols = String::new();
    for (i, c) in chars.iter().enumerate() {
        keycodes.push_str(&format!("<K{i}> = {};\n", i + 9));
        symbols.push_str(&format!("key <K{i}> {{[ U{:04X} ]}};\n", *c as u32));
    }
    format!(
        "xkb_keymap {{\nxkb_keycodes \"(unnamed)\" {{\nminimum = 8;\nmaximum = {};\n{keycodes}}};\n\
         xkb_types \"(unnamed)\" {{ include \"complete\" }};\n\
         xkb_compatibility \"(unnamed)\" {{ include \"complete\" }};\n\
         xkb_symbols \"(unnamed)\" {{\n{symbols}}};\n}};\n",
        (chars.len() + 9).max(255)
    )
}

/// `base` の配列の、文字の無いキー（X11 で使えるキーコード 255 まで）に `extra` を 1 文字ずつ足した配列。
/// 空いたキーが足りなければ `None`。ほかのキーは変えないので、差し替えた後もそのまま使える。
pub fn extend_keymap(base: &str, extra: &[char]) -> Option<String> {
    use xkbcommon::xkb;
    let keymap = compile(base)?;
    let empty = |key: xkb::Keycode| {
        (0..keymap.num_layouts_for_key(key)).all(|layout| {
            (0..keymap.num_levels_for_key(key, layout))
                .all(|level| keymap.key_get_syms_by_level(key, layout, level).is_empty())
        })
    };
    let spare: Vec<u32> = (keymap.min_keycode().raw().max(8)..=keymap.max_keycode().raw().min(255))
        .filter(|&raw| empty(xkb::Keycode::new(raw)))
        .take(extra.len())
        .collect();
    if spare.len() < extra.len() {
        return None;
    }
    let mut keycodes = String::new();
    let mut symbols = String::new();
    for (i, (&raw, &c)) in spare.iter().zip(extra).enumerate() {
        let name = match keymap.key_get_name(xkb::Keycode::new(raw)) {
            Some(name) => name.to_owned(),
            None => {
                keycodes.push_str(&format!("\n<NY{i}> = {raw};"));
                format!("NY{i}")
            }
        };
        symbols.push_str(&format!("\nkey <{name}> {{[ {:#x} ]}};", keysym(c)));
    }
    // 各節の始まり（`xkb_keycodes "…" {`）の直後に足す。
    let after = |text: &str, section: &str| {
        let start = text.find(section)?;
        Some(start + text[start..].find('{')? + 1)
    };
    let mut out = base.to_owned();
    let at = after(&out, "xkb_symbols")?;
    out.insert_str(at, &symbols);
    let at = after(&out, "xkb_keycodes")?;
    out.insert_str(at, &keycodes);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn characters_become_keysyms() {
        assert_eq!(keysym('a'), 0x61);
        assert_eq!(keysym('é'), 0xe9);
        assert_eq!(keysym('あ'), 0x0100_3042);
        assert_eq!(keysym('€'), 0x0100_20ac);
    }

    /// 段 1 の文字は Shift 付き、段 2 は AltGr 付きで押す。配列は外部のデータを使わずに書く。

    #[test]
    fn layouts_find_the_key_and_level_of_each_character() {
        let keymap = r#"xkb_keymap {
            xkb_keycodes "t" { minimum = 8; maximum = 255; <AC01> = 38; <AE01> = 10; };
            xkb_types "t" {
                type "ONE_LEVEL" { modifiers = none; level_name[Level1] = "Any"; };
                type "TWO_LEVEL" { modifiers = Shift; map[Shift] = Level2;
                    level_name[Level1] = "Base"; level_name[Level2] = "Shift"; };
                type "ALPHABETIC" { modifiers = Shift; map[Shift] = Level2;
                    level_name[Level1] = "Base"; level_name[Level2] = "Caps"; };
                type "FOUR_LEVEL" { modifiers = Shift+Mod5; map[Shift] = Level2; map[Mod5] = Level3;
                    map[Shift+Mod5] = Level4; level_name[Level1] = "Base"; level_name[Level2] = "Shift";
                    level_name[Level3] = "AltGr"; level_name[Level4] = "Shift AltGr"; };
            };
            xkb_compatibility "t" { };
            xkb_symbols "t" {
                key <AC01> { [ a, A ] };
                key <AE01> { type = "FOUR_LEVEL", [ 1, exclam, onesuperior, exclamdown ] };
            };
        };"#;
        let layout = Layout::parse(keymap).expect("a valid keymap");
        assert_eq!(layout.find(u32::from(b'a')), Some((30, 0)));
        assert_eq!(layout.find(u32::from(b'A')), Some((30, 1)));
        assert_eq!(layout.find(u32::from(b'!')), Some((2, 1)));
        assert_eq!(layout.find(0xb9), Some((2, 2)));
        assert_eq!(layout.find(keysym('語')), None);
        let shifted: Vec<_> = level_tap(30, 1).iter().map(|k| (k.code, k.down)).collect();
        assert_eq!(shifted, [(42, true), (30, true), (30, false), (42, false)]);
        let altgr: Vec<_> = level_tap(2, 3).iter().map(|k| k.code).collect();
        assert_eq!(altgr, [42, 100, 2, 2, 100, 42]);
    }

    #[test]
    fn the_us_keymap_has_ctrl_and_v_at_the_standard_positions() {
        let Some(us) = us_keymap() else {
            eprintln!("skip: no XKB data");
            return;
        };
        let layout = Layout::parse(&us).unwrap();
        assert_eq!(layout.find(0xffe3), Some((29, 0)));
        assert_eq!(layout.find(u32::from('v')), Some((47, 0)));
    }

    #[test]
    fn text_keymaps_put_each_character_on_its_own_key() {
        let keymap = text_keymap(&['h', 'あ']);
        assert!(keymap.contains("<K0> = 9;") && keymap.contains("<K1> = 10;"));
        assert!(keymap.contains("key <K0> {[ U0068 ]};"));
        assert!(keymap.contains("key <K1> {[ U3042 ]};"));
        assert!(keymap.contains("include \"complete\""));
    }

    #[test]
    fn extended_keymaps_add_characters_on_spare_keys_only() {
        use xkbcommon::xkb;
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let Some(us) = xkb::Keymap::new_from_names(&context, "", "", "us", "", None, 0) else {
            eprintln!("skip: no XKB data");
            return;
        };
        let base = us.get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1);
        let extra = ['é', 'あ', '日', '😀'];
        let extended = extend_keymap(&base, &extra).expect("enough spare keys");
        let before = Layout::parse(&base).unwrap();
        let after = Layout::parse(&extended).unwrap();
        for c in extra {
            assert!(before.find(keysym(c)).is_none());
            let (code, level) = after.find(keysym(c)).unwrap_or_else(|| panic!("{c}"));
            assert_eq!(level, 0);
            assert!(code + 8 <= 255, "X11 can use the key of {c}");
        }
        // 配列にあった文字のキーは変わらない。
        for c in ['a', 'A', '1', '!', ' '] {
            assert_eq!(before.find(keysym(c)), after.find(keysym(c)), "{c}");
        }
        // 空いたキーより多ければ足せない。
        let many: Vec<char> = (0x3041..0x3041 + 300).filter_map(char::from_u32).collect();
        assert!(extend_keymap(&base, &many).is_none());
    }
}
