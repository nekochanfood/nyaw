//! nyaw のキーボードの一覧（[`preferences::Keyboards`]）に足せるものと、その呼び方。言語ごとに、その言語で使う XKB の配列と、
//! それで打った字を変換するエンジンの組を出す。
use super::{ime, pad::Script, system_keyboard};
use gpui::{App, SharedString};
use kernel::subsystems::{
    ime::{Engine, Registered},
    keyboard::{Database, Layout},
};
use preferences::{KeyboardForm, Keyboards, LanguageKeyboard};
use std::{collections::BTreeMap, sync::OnceLock};

/// 配列のデータベース。読み込み終えるまでは `None`。
fn database() -> Option<&'static Database> {
    #[cfg(not(test))]
    {
        kernel::subsystems::keyboard::loaded()
    }
    #[cfg(test)]
    {
        super::view::database().as_ref().ok()
    }
}

/// XKB の言語（ISO 639-3）の、一覧での言語のコード。ISO 639-1 の 2 文字のコードがあればそれにする。中国語は文字体系で
/// 分ける（`locales/GUIDELINES.md`）。
fn language_code(layout: &Layout, iso639_3: &str) -> String {
    // 注音の刻印を持つ配列（`tw`）は、XKB の一覧では中国語になっていない。
    match (layout.name.as_str(), iso639_3) {
        ("tw", "fox") | ("hk", "zho") => return "zh-Hant".into(),
        (_, "zho") => return "zh-Hans".into(),
        _ => {}
    }
    isolang::Language::from_639_3(iso639_3)
        .and_then(|l| l.to_639_1())
        .unwrap_or(iso639_3)
        .into()
}

/// 言語のコードの、表示言語での名前（`locales/<言語>/language-names.toml`）。無ければ英語の名前、それも無ければ
/// その言語での名前。
pub fn language_name(code: &str, cx: &App) -> SharedString {
    let lang = i18n::current(cx);
    translated(code, lang)
        .or_else(|| translated(code, i18n::Lang::SOURCE))
        .or_else(|| english(code).map(SharedString::new_static))
        .unwrap_or_else(|| language_autonym(code))
}

/// 言語のコードの、表示言語 `lang` での名前。
fn translated(code: &str, lang: i18n::Lang) -> Option<SharedString> {
    i18n::name(lang, "language", code).map(SharedString::new_static)
}

/// 言語のコードの、ISO 639 の英語の名前。
fn english(code: &str) -> Option<&'static str> {
    let iso = code.split('-').next().unwrap_or(code);
    let language =
        isolang::Language::from_639_1(iso).or_else(|| isolang::Language::from_639_3(iso));
    language.map(|l| l.to_name())
}

/// 言語のコードの、その言語での名前。分からなければ英語の名前、それも無ければコード。
pub fn language_autonym(code: &str) -> SharedString {
    match code {
        "zh-Hans" => return "简体中文".into(),
        "zh-Hant" => return "繁體中文".into(),
        _ => {}
    }
    match isolang::Language::from_639_1(code).or_else(|| isolang::Language::from_639_3(code)) {
        Some(l) => l.to_autonym().unwrap_or(l.to_name()).into(),
        None => SharedString::new(code),
    }
}

/// 足せるキーボードを、言語ごとにまとめたもの。
pub struct LanguageEntry {
    pub code: String,
    /// 変換しないキーボード。変換するものは [`language_keyboards`] が足す。
    keyboards: Vec<LanguageKeyboard>,
    /// 検索に使う文字列（[`searchable`]）。どの表示言語での名前、その言語での名前、英語の名前、コード。
    search: String,
}

impl LanguageEntry {
    /// 検索の文字列 `query` に合うか（空ならすべて合う）。表示言語によらず、どの表示言語の名前でも探せる。
    pub fn matches(&self, query: &str) -> bool {
        self.search.contains(searchable(query.trim()).as_str())
    }
}

/// 検索で比べる形。英字は小文字に、ひらがなはカタカナにする（「どいつ」で「ドイツ語」が見つかる）。
fn searchable(text: &str) -> String {
    let katakana = |c: char| match c {
        // ひらがなとカタカナは、同じ順に 0x60 だけ離れて並ぶ。
        'ぁ'..='ゖ' => char::from_u32(c as u32 + 0x60).unwrap_or(c),
        _ => c,
    };
    text.to_lowercase().chars().map(katakana).collect()
}

/// 表示言語での名前の順に並べた、足せる言語の一覧。表示言語の名前が無く英語の名前で出すものは、英字で書かない表示言語
/// では後に置く（かなや漢字の名前の間に英字の名前が混ざらないようにする）。
pub fn languages_by_name(cx: &App) -> Vec<(&'static LanguageEntry, SharedString)> {
    let lang = i18n::current(cx);
    let latin_last = !lang.native_name().is_ascii();
    let mut named: Vec<_> = languages()
        .iter()
        .map(|l| {
            let untranslated = translated(&l.code, lang).is_none();
            (l, language_name(&l.code, cx), latin_last && untranslated)
        })
        .collect();
    named.sort_by_cached_key(|(_, name, last)| (*last, name.to_lowercase()));
    named.into_iter().map(|(l, name, _)| (l, name)).collect()
}

/// 足せる言語の一覧（コードの順）。配列のデータベースを読み込み終えるまでは空。
pub fn languages() -> &'static [LanguageEntry] {
    static LANGUAGES: OnceLock<Vec<LanguageEntry>> = OnceLock::new();
    let Some(db) = database() else { return &[] };
    LANGUAGES.get_or_init(|| {
        let mut by_code = BTreeMap::<String, Vec<LanguageKeyboard>>::new();
        for layout in &db.layouts {
            for language in &layout.languages {
                let code = language_code(layout, language);
                let keyboard = xkb(&code, layout);
                let keyboards = by_code.entry(code).or_default();
                if !keyboards.contains(&keyboard) {
                    keyboards.push(keyboard);
                }
            }
        }
        by_code
            .into_iter()
            .map(|(code, keyboards)| {
                let english = english(&code).unwrap_or_default();
                let names = i18n::Lang::ALL
                    .into_iter()
                    .filter_map(|l| translated(&code, l));
                let names: Vec<_> = names.map(|n| n.to_string()).collect();
                let search = [names.join("\n"), language_autonym(&code).into()];
                let search = searchable(&format!("{}\n{english}\n{code}", search.join("\n")));
                LanguageEntry {
                    code,
                    keyboards,
                    search,
                }
            })
            .collect()
    })
}

/// 言語 `code` のキーボードとして足せるもの。変換エンジンがあれば、その言語の標準の配列と US 配列で打って変換するものを先に出す。
pub fn language_keyboards(code: &str, cx: &mut App) -> Vec<LanguageKeyboard> {
    let engines = ime::engines(cx).unwrap_or_default();
    let Some(entry) = languages().iter().find(|l| l.code == code) else {
        return Vec::new();
    };
    let us = xkb(code, &Layout::new("us", ""));
    let standard = entry.keyboards.iter().find(|k| is_standard(k));
    let forms: Vec<_> = standard.into_iter().chain([&us]).collect();
    let engines = engines.iter().filter(|e| e.language == code);
    let mut keyboards: Vec<LanguageKeyboard> = Vec::new();
    for engine in engines {
        let pads = twelve_keys(code, Some(engine));
        for form in forms.iter().copied().chain(&pads) {
            let keyboard = converted_by(engine, form);
            if !keyboards.contains(&keyboard) {
                keyboards.push(keyboard);
            }
        }
    }
    keyboards.extend(entry.keyboards.iter().cloned());
    keyboards.extend(twelve_keys(code, None));
    keyboards
}

/// 言語 `code` を変換エンジン `engine` で打つ 12 キー。12 キーで打たない言語とエンジンでは空。
fn twelve_keys(code: &str, engine: Option<&Engine>) -> Vec<LanguageKeyboard> {
    // フリックだけで打つものは、続けて押しても字が替わらない。天地人と拼音には、フリックでは打てない字がある。
    let forms: &[bool] = match Script::of(code, engine) {
        Some(Script::Kana) => &[false, true],
        Some(_) => &[false],
        None => &[],
    };
    let keyboards = forms.iter().map(|&flick| LanguageKeyboard {
        language: code.into(),
        engine: None,
        form: KeyboardForm::TwelveKey { flick },
    });
    keyboards.collect()
}

/// 12 キーの項目か。
pub(super) fn is_twelve_key(keyboard: &LanguageKeyboard) -> bool {
    matches!(keyboard.form, KeyboardForm::TwelveKey { .. })
}

/// キーボード `keyboard` の変換エンジン。変換しないキーボードか、エンジンを使えなければ `None`。
pub fn engine_of(keyboard: &LanguageKeyboard, cx: &mut App) -> Option<Engine> {
    let id = keyboard.engine.as_ref()?;
    let engines = ime::engines(cx).unwrap_or_default();
    engines.iter().find(|e| e.id == *id).cloned()
}

/// デスクトップの入力メソッドの項目 `registered` に当たるキーボード。使えないエンジンと、知らない配列の項目は除く。
pub fn registered_keyboards(registered: &[Registered], cx: &mut App) -> Vec<LanguageKeyboard> {
    let engines = ime::engines(cx).unwrap_or_default();
    let display = i18n::current(cx).code();
    let Some(db) = database() else {
        return Vec::new();
    };
    let layout = |name: &str, variant: &str| {
        let mut layouts = db.layouts.iter();
        layouts.find(|l| l.name == name && l.variant == variant)
    };
    let mut keyboards = Vec::new();
    for item in registered {
        let of_item = layout(&item.layout.0, &item.layout.1);
        let keyboard = match &item.engine {
            Some(id) => engines.iter().find(|e| e.id == *id).and_then(|engine| {
                let layout = of_item.or_else(|| layout("us", ""))?;
                Some(converted_by(engine, &xkb(&engine.language, layout)))
            }),
            None => of_item.and_then(|layout| {
                // いくつもの言語で使う配列は、表示言語のものがあればそれにする。
                let codes = || layout.languages.iter().map(|l| language_code(layout, l));
                let code = codes().find(|c| c == display).or_else(|| codes().next())?;
                Some(xkb(&code, layout))
            }),
        };
        if let Some(keyboard) = keyboard
            && !keyboards.contains(&keyboard)
        {
            keyboards.push(keyboard);
        }
    }
    keyboards
}

fn converted_by(engine: &Engine, keyboard: &LanguageKeyboard) -> LanguageKeyboard {
    LanguageKeyboard {
        engine: Some(engine.id.clone()),
        ..keyboard.clone()
    }
}

/// 言語の標準の配列（変種の無いもの）か。
fn is_standard(keyboard: &LanguageKeyboard) -> bool {
    matches!(&keyboard.form, KeyboardForm::Xkb { variant, .. } if variant.is_empty())
}

fn xkb(language: &str, layout: &Layout) -> LanguageKeyboard {
    LanguageKeyboard {
        language: language.into(),
        engine: None,
        form: KeyboardForm::Xkb {
            layout: layout.name.clone(),
            variant: layout.variant.clone(),
        },
    }
}

/// キーボードの種類の名前（一覧の 2 行目）。配列の名前と、変換するなら変換エンジンの名前。
pub fn form_name(keyboard: &LanguageKeyboard, cx: &mut App) -> SharedString {
    let layout = layout_name(keyboard, i18n::current(cx));
    let Some(id) = &keyboard.engine else {
        return layout;
    };
    let engines = ime::engines(cx).unwrap_or_default();
    let engine = engines.iter().find(|e| e.id == *id);
    let engine = engine.map_or(id.as_str(), |e| e.name.as_str());
    format!("{layout} · {engine}").into()
}

/// 配列の、`lang` での名前。XKB の配列では、XKB の一覧での名前（英語）を、xkeyboard-config に訳があれば訳す。
fn layout_name(keyboard: &LanguageKeyboard, lang: i18n::Lang) -> SharedString {
    let (layout, variant) = match &keyboard.form {
        KeyboardForm::Xkb { layout, variant } => (layout, variant),
        KeyboardForm::TwelveKey { flick: true } => {
            return i18n::translate(lang, "keyboard.twelve_key_flick");
        }
        KeyboardForm::TwelveKey { flick: false } => {
            return i18n::translate(lang, "keyboard.twelve_key");
        }
    };
    let known = database().and_then(|db| {
        db.layouts
            .iter()
            .find(|l| l.name == *layout && l.variant == *variant)
    });
    match known {
        Some(layout) => i18n::name(lang, "keyboard", &layout.description).map_or_else(
            || layout.description.clone().into(),
            SharedString::new_static,
        ),
        None if variant.is_empty() => layout.clone().into(),
        None => format!("{layout} / {variant}").into(),
    }
}

/// 項目 `keyboard` の XKB の配列。12 キーでは `None`。
pub(super) fn layout(keyboard: &LanguageKeyboard) -> Option<Layout> {
    match &keyboard.form {
        KeyboardForm::Xkb { layout, variant } => Some(Layout::new(layout, variant)),
        KeyboardForm::TwelveKey { .. } => None,
    }
}

/// nyaw のキーボードの一覧。まだ決めていなければ、OS の配列と画面の言語から作る。OS の配列と変換エンジンが
/// 分かったときの一覧だけを保存するので、その後に OS の配列を変えても一覧は変わらない。
pub fn keyboards(cx: &mut App) -> Keyboards {
    let stored = preferences::keyboards(cx);
    if stored.current().is_some() {
        return stored;
    }
    let language = preferences::get(cx).language;
    let Some(db) = database() else {
        return stored.with([xkb(language.code(), &Layout::new("us", ""))]);
    };
    let system = system_keyboard(cx);
    let system = db.layouts.iter().find(|l| match &system.layout {
        Some((name, variant)) => l.name == *name && l.variant == *variant,
        None => Some(&l.description) == system.layout_description.as_ref(),
    });
    let engines = ime::engines(cx);
    let known = system.is_some() && engines.is_some();
    let engines = engines.unwrap_or_default();
    let first = stored.with(initial(db, system, &engines, language.code()));
    if known {
        preferences::edit_keyboards(cx, |k| *k = first.clone());
    }
    first
}

/// nyaw のキーボードの一覧（[`keyboards`]）を変える。
pub fn edit_keyboards(cx: &mut App, edit: impl FnOnce(&mut Keyboards)) {
    let now = keyboards(cx);
    preferences::edit_keyboards(cx, |k| {
        *k = now;
        edit(k);
    });
}

/// 同じ言語のエンジンが複数あるとき、初めの一覧で選ぶもの。
const PREFERRED_ENGINES: [&str; 4] = ["mozc", "pinyin", "chewing", "hangul"];

/// 初めの一覧。OS の配列 `system` と、画面の言語 `display` の標準の配列。どちらも、その言語の変換エンジンがあれば変換する。
fn initial(
    db: &Database,
    system: Option<&Layout>,
    engines: &[Engine],
    display: &str,
) -> Vec<LanguageKeyboard> {
    let mut list = initial_layouts(db, system, display);
    for keyboard in &mut list {
        let of_language = || engines.iter().filter(|e| e.language == keyboard.language);
        let engine = of_language()
            .find(|e| PREFERRED_ENGINES.contains(&e.id.as_str()))
            .or_else(|| of_language().next());
        if let Some(engine) = engine {
            *keyboard = converted_by(engine, keyboard);
        }
    }
    list
}

fn initial_layouts(db: &Database, system: Option<&Layout>, display: &str) -> Vec<LanguageKeyboard> {
    let of_system = system.map(|layout| {
        let language = layout.languages.first();
        let code = language.map_or_else(|| display.into(), |l| language_code(layout, l));
        xkb(&code, layout)
    });
    if of_system.as_ref().is_some_and(|k| k.language == display) {
        return of_system.into_iter().collect();
    }
    let us = Layout::new("us", "");
    let standard = db.layouts.iter().find(|l| {
        let mut languages = l.languages.iter();
        display != "en" && l.variant.is_empty() && languages.any(|c| language_code(l, c) == display)
    });
    let of_display = xkb(display, standard.unwrap_or(&us));
    of_system.into_iter().chain([of_display]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(k: &LanguageKeyboard) -> (String, String) {
        (
            language_autonym(&k.language).into(),
            layout_name(k, i18n::Lang::SOURCE).into(),
        )
    }

    #[test]
    fn layouts_are_named_in_the_display_language_when_translated() {
        let ja = &languages()
            .iter()
            .find(|l| l.code == "ja")
            .unwrap()
            .keyboards;
        let names: Vec<_> = ja.iter().map(|k| layout_name(k, i18n::Lang::JA)).collect();
        assert!(names.contains(&"日本語".into()) && names.contains(&"日本語 (かな)".into()));
        assert!(
            ja.iter()
                .any(|k| layout_name(k, i18n::Lang::SOURCE) == "Japanese")
        );
    }

    #[test]
    fn every_layout_language_is_offered_and_found_by_any_of_its_names() {
        let find = |code: &str| languages().iter().find(|l| l.code == code).unwrap();
        let ja = find("ja");
        assert!(ja.matches("日本") && ja.matches(" Japan") && ja.matches("JA"));
        assert!(!ja.matches("german") && ja.matches(""));
        // 表示言語によらず、どの表示言語の名前でも、その言語での名前でも探せる。ひらがなでカタカナの名前も探せる。
        let de = find("de");
        assert!(
            ["ドイツ", "どいつ", "German", "deutsch"]
                .iter()
                .all(|q| de.matches(q))
        );
        let names: Vec<_> = ja
            .keyboards
            .iter()
            .map(named)
            .map(|(_, form)| form)
            .collect();
        assert!(names.contains(&"Japanese".into()), "{names:?}");
        assert!(names.contains(&"Japanese (Kana)".into()), "{names:?}");
        assert_eq!(&*language_autonym("zh-Hans"), "简体中文");
        assert!(find("zh-Hant").matches("繁体中国語") && find("zh-Hant").matches("繁體中文"));
        // 1 つの配列を複数の言語で使うなら、どの言語にも出す。
        let shared = database().unwrap().layouts.iter();
        let shared = shared.filter(|l| l.languages.len() > 1).count();
        assert!(shared > 0);
        for l in languages() {
            assert!(!l.keyboards.is_empty(), "{}", l.code);
        }
    }

    #[test]
    fn the_first_list_has_the_os_layout_and_the_display_language() {
        let db = database().unwrap();
        let os = |name: &str, variant: &str| {
            let mut layouts = db.layouts.iter();
            layouts.find(|l| l.name == name && l.variant == variant)
        };
        let list = |system, display| -> Vec<_> {
            initial(db, system, &[], display)
                .iter()
                .map(named)
                .collect()
        };
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        let (en, ja) = (pair("English", "English (US)"), pair("日本語", "Japanese"));
        assert_eq!(list(os("us", ""), "ja"), [en.clone(), ja.clone()]);
        assert_eq!(list(os("jp", ""), "ja"), std::slice::from_ref(&ja));
        assert_eq!(list(os("jp", ""), "en"), [ja.clone(), en.clone()]);
        assert_eq!(list(None, "ja"), [ja]);
        assert_eq!(list(None, "en"), [en]);

        // 変換エンジンのある言語だけ、変換するキーボードにする。
        let engine = |id: &str, language: &str| Engine {
            letters: "",
            id: id.into(),
            name: id.into(),
            language: language.into(),
        };
        let engines = [engine("anthy", "ja"), engine("mozc", "ja")];
        let first = initial(db, os("us", ""), &engines, "ja");
        let used: Vec<_> = first.iter().map(|k| k.engine.as_deref()).collect();
        assert_eq!(used, [None, Some("mozc")]);
    }

    /// 一覧は、表示言語での名前の順に並ぶ。日本語では、日本語の名前が無く英語の名前で出すものを、かなや漢字の後に置く。
    #[gpui::test]
    fn languages_are_sorted_by_the_name_in_the_display_language(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let names = |cx: &App| -> Vec<String> {
                languages_by_name(cx)
                    .into_iter()
                    .map(|(_, n)| n.into())
                    .collect()
            };
            let at = |names: &[String], name: &str| names.iter().position(|n| n == name).unwrap();
            let en = names(cx);
            assert!(at(&en, "German") < at(&en, "Japanese"));
            assert!(en.is_sorted_by_key(|n| n.to_lowercase()));
            i18n::set_current(cx, i18n::Lang::JA);
            assert_eq!(&*language_name("de", cx), "ドイツ語");
            let ja = names(cx);
            assert!(at(&ja, "アイスランド語") < at(&ja, "ドイツ語"));
            // 日本語の名前が無いものは ISO 639 の英語の名前（英字で始まる）で出し、日本語の名前のあるもの（かなか漢字で
            // 始まる）の後に置く。
            let latin = |n: &String| n.starts_with(|c: char| c.is_ascii());
            let first = ja.iter().position(latin).unwrap();
            assert!(at(&ja, "日本語") < first);
            assert!(
                ja[..first]
                    .iter()
                    .all(|n| n.starts_with(|c: char| c >= '\u{3040}'))
            );
            assert!(ja[first..].iter().all(latin), "{:?}", &ja[first..]);
            assert_eq!(ja.len(), en.len());
        });
    }

    /// 変換エンジンは、その言語の標準の配列と US 配列の両方で使える。分かるまでは、変換しないキーボードだけを出す。
    #[gpui::test]
    fn engines_are_offered_on_the_standard_and_us_layouts(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let plain = language_keyboards("ja", cx);
            assert!(plain.iter().all(|k| k.engine.is_none()));
            let engine = Engine {
                letters: "",
                id: "mozc".into(),
                name: "Mozc".into(),
                language: "ja".into(),
            };
            ime::event(kernel::subsystems::ime::Event::Engines(vec![engine]), cx);
            let all = language_keyboards("ja", cx);
            assert_eq!(all[4..], plain);
            let names: Vec<_> = all[..4].iter().map(|k| form_name(k, cx)).collect();
            assert_eq!(
                names,
                [
                    "Japanese · Mozc",
                    "English (US) · Mozc",
                    "12-key · Mozc",
                    "12-key (flick only) · Mozc"
                ]
            );
            assert!(
                language_keyboards("de", cx)
                    .iter()
                    .all(|k| k.engine.is_none())
            );
        });
    }
}
