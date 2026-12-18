//! nyaw のキーボードの一覧（[`preferences::Keyboards`]）に足せるものと、その呼び方。言語ごとに、その言語で使う XKB の配列を出す。
use super::system_keyboard;
use gpui::{App, SharedString};
use kernel::subsystems::keyboard::{Database, Layout};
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

/// 言語のコードの、その言語での名前。分からなければ英語の名前、それも無ければコード。
pub fn language_name(code: &str) -> SharedString {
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
    pub name: SharedString,
    pub keyboards: Vec<LanguageKeyboard>,
    /// 検索に使う文字列（小文字）。言語の名前、英語の名前、コード。
    search: String,
}

impl LanguageEntry {
    /// 検索の文字列 `query` に合うか（空ならすべて合う）。
    pub fn matches(&self, query: &str) -> bool {
        self.search.contains(query.trim().to_lowercase().as_str())
    }
}

/// 足せる言語の一覧（名前の順）。配列のデータベースを読み込み終えるまでは空。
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
        let mut languages: Vec<_> = by_code
            .into_iter()
            .map(|(code, keyboards)| {
                let name = language_name(&code);
                let iso = code.split('-').next().unwrap_or(&code);
                let english = isolang::Language::from_639_1(iso)
                    .or_else(|| isolang::Language::from_639_3(iso))
                    .map_or("", |l| l.to_name());
                let search = format!("{name}\n{english}\n{code}").to_lowercase();
                LanguageEntry {
                    code,
                    name,
                    keyboards,
                    search,
                }
            })
            .collect();
        languages.sort_by_cached_key(|l| l.name.to_lowercase());
        languages
    })
}

fn xkb(language: &str, layout: &Layout) -> LanguageKeyboard {
    LanguageKeyboard {
        language: language.into(),
        form: KeyboardForm::Xkb {
            layout: layout.name.clone(),
            variant: layout.variant.clone(),
        },
    }
}

/// キーボードの種類の名前（一覧の 2 行目）。XKB の配列は、XKB の一覧での名前。
pub fn form_name(keyboard: &LanguageKeyboard) -> SharedString {
    let KeyboardForm::Xkb { layout, variant } = &keyboard.form;
    let known = database().and_then(|db| {
        db.layouts
            .iter()
            .find(|l| l.name == *layout && l.variant == *variant)
    });
    match known {
        Some(layout) => layout.description.clone().into(),
        None if variant.is_empty() => layout.clone().into(),
        None => format!("{layout} / {variant}").into(),
    }
}

/// 項目 `keyboard` の XKB の配列。
pub(super) fn layout(keyboard: &LanguageKeyboard) -> Layout {
    let KeyboardForm::Xkb { layout, variant } = &keyboard.form;
    Layout::new(layout, variant)
}

/// nyaw のキーボードの一覧。まだ決めていなければ、OS の配列と画面の言語から作る。OS の配列が分かったときの一覧だけを保存するので、
/// その後に OS の配列を変えても一覧は変わらない。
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
    let first = stored.with(initial(db, system, language.code()));
    if system.is_some() {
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

/// 初めの一覧。OS の配列 `system` と、画面の言語 `display` の標準の配列。
fn initial(db: &Database, system: Option<&Layout>, display: &str) -> Vec<LanguageKeyboard> {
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
        (language_name(&k.language).into(), form_name(k).into())
    }

    #[test]
    fn every_layout_language_is_offered_under_its_own_name() {
        let find = |code: &str| languages().iter().find(|l| l.code == code).unwrap();
        let ja = find("ja");
        assert_eq!(&*ja.name, "日本語");
        assert!(ja.matches("日本") && ja.matches(" Japan") && ja.matches("JA"));
        assert!(!ja.matches("german") && ja.matches(""));
        let names: Vec<_> = ja
            .keyboards
            .iter()
            .map(named)
            .map(|(_, form)| form)
            .collect();
        assert!(names.contains(&"Japanese".into()), "{names:?}");
        assert!(names.contains(&"Japanese (Kana)".into()), "{names:?}");
        assert_eq!(&*find("zh-Hans").name, "简体中文");
        assert_eq!(&*find("zh-Hant").name, "繁體中文");
        // 1 つの配列を複数の言語で使うなら、どの言語にも出す。
        let shared = database().unwrap().layouts.iter();
        let shared = shared.filter(|l| l.languages.len() > 1).count();
        assert!(shared > 0);
        for l in languages() {
            assert!(!l.name.is_empty() && !l.keyboards.is_empty(), "{}", l.code);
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
            initial(db, system, display).iter().map(named).collect()
        };
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        let (en, ja) = (pair("English", "English (US)"), pair("日本語", "Japanese"));
        assert_eq!(list(os("us", ""), "ja"), [en.clone(), ja.clone()]);
        assert_eq!(list(os("jp", ""), "ja"), std::slice::from_ref(&ja));
        assert_eq!(list(os("jp", ""), "en"), [ja.clone(), en.clone()]);
        assert_eq!(list(None, "ja"), [ja]);
        assert_eq!(list(None, "en"), [en]);
    }
}
