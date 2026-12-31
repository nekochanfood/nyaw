//! 画面の文言の多言語対応。対応言語は [`Lang`]（一覧は `locales/languages.json`）。
//!
//! 文言は言語ごとの定義表（ルートの `locales/<言語>/app.toml`。テスト画面の文言は `testing.toml`）に配置し、キー（`testing.title` のような `.` 区切り。TOML のテーブルがそのまま区切りとなる）で参照する。
//! 画面は `render` で [`t`] / [`tf`] を呼び出す。言語は GPUI のグローバル [`Lang`] で、切り替えると全ウィンドウが再描画される
//! （`ui::sync_panel` が設定から反映する）。定義表に存在しないキーは翻訳の元の言語にフォールバックし、そこにも存在しなければキーそのものを返す。
//!
//! キーは `i18n::t(cx, "…")` / `i18n::tf(cx, "…", …)` の第2引数に文字列リテラルで直接記述する。テストがソースを走査して、
//! 使用されているキーがすべての言語の定義表に存在するかを検証する。

use std::collections::{BTreeMap, HashMap};
use std::fmt::Display;
use std::sync::OnceLock;

use gpui::{App, SharedString};

/// 画面の言語。一覧は `locales/languages.json`（[`languages`] クレート）にある。
pub use languages::Language as Lang;

/// 現在の言語のグローバル。
#[derive(Clone, Copy)]
struct Current(Lang);

impl gpui::Global for Current {}

/// 現在の言語（グローバルが未設定なら翻訳の元の言語）。
pub fn current(cx: &App) -> Lang {
    cx.try_global::<Current>().map(|c| c.0).unwrap_or_default()
}

/// 現在の言語を切り替える（全ウィンドウが再描画される）。
pub fn set_current(cx: &mut App, lang: Lang) {
    cx.set_global(Current(lang));
}

include!(concat!(env!("OUT_DIR"), "/sources.rs"));

type Table = HashMap<String, &'static str>;

/// 言語の定義表（キー → 文言）。初回参照時に埋め込みの TOML をパースする。
fn table(lang: Lang) -> &'static Table {
    static TABLES: OnceLock<Vec<Table>> = OnceLock::new();
    &TABLES.get_or_init(|| Lang::ALL.into_iter().map(parse).collect())[lang.index()]
}

/// TOML のネストされたテーブルを `.` 区切りのキーにフラット化する。文言は解放しない（プロセスの存続期間中使用する）。
fn parse(lang: Lang) -> Table {
    let mut out = Table::new();
    fn walk(prefix: &str, t: &toml::Table, out: &mut Table) {
        for (k, v) in t {
            let key = if prefix.is_empty() {
                k.clone()
            } else {
                format!("{prefix}.{k}")
            };
            match v {
                toml::Value::Table(t) => walk(&key, t, out),
                toml::Value::String(s) => {
                    let text = Box::leak(s.clone().into_boxed_str());
                    if out.insert(key.clone(), text).is_some() {
                        panic!("{key}: defined in more than one file");
                    }
                }
                other => panic!("{key}: a message must be a string, got {other}"),
            }
        }
    }
    for source in SOURCES[lang.index()] {
        let root: toml::Table = source
            .parse()
            .unwrap_or_else(|e| panic!("locales/{} is not valid TOML: {e}", lang.code()));
        walk("", &root, &mut out);
    }
    out
}

/// 言語の名前の表（`table` と、その中の名前 → 訳）。初回参照時に埋め込みの TOML をパースする。
fn names(lang: Lang) -> &'static HashMap<(&'static str, String), &'static str> {
    static NAMED: OnceLock<Vec<HashMap<(&'static str, String), &'static str>>> = OnceLock::new();
    &NAMED.get_or_init(|| {
        Lang::ALL
            .into_iter()
            .map(|lang| {
                let mut out = HashMap::new();
                for (table, source) in NAMES[lang.index()] {
                    let root: toml::Table = source.parse().unwrap_or_else(|e| {
                        panic!(
                            "locales/{}/{table} names are not valid TOML: {e}",
                            lang.code()
                        )
                    });
                    for (key, value) in root {
                        let toml::Value::String(name) = value else {
                            panic!("{table}.{key}: a name must be a string");
                        };
                        out.insert((*table, key), &*Box::leak(name.into_boxed_str()));
                    }
                }
                out
            })
            .collect()
    })[lang.index()]
}

/// 名前の表 `table`（`language`: 言語のコード → 言語の名前、`keyboard`: XKB の配列の説明 → 訳）での、`lang` の名前。
/// 訳が無ければ `None`。名前の表は `locales/` の生成スクリプトが作り、言語によって訳の数が違う（キーを揃えない）ので、
/// 文言の表（[`get`]）とは分けている。
pub fn name(lang: Lang, table: &str, key: &str) -> Option<&'static str> {
    let table = ["language", "keyboard"].into_iter().find(|t| *t == table)?;
    names(lang).get(&(table, key.to_owned())).copied()
}

/// `lang` での `key` の文言。定義表に存在しなければ `None`。
pub fn get(lang: Lang, key: &str) -> Option<&'static str> {
    table(lang).get(key).copied()
}

#[cfg(feature = "test-support")]
fn overrides() -> &'static std::sync::RwLock<HashMap<String, &'static str>> {
    static OVERRIDES: OnceLock<std::sync::RwLock<HashMap<String, &'static str>>> = OnceLock::new();
    OVERRIDES.get_or_init(Default::default)
}

/// どの言語でも `key` を `text` として返す（テスト用。次に再描画したときから反映される）。
#[cfg(feature = "test-support")]
pub fn set_override(key: &str, text: &'static str) {
    overrides().write().unwrap().insert(key.to_owned(), text);
}

/// `lang` で `key` を参照する。存在しなければ翻訳の元の言語にフォールバックし、それも存在しなければキーそのものを返す。
pub fn translate(lang: Lang, key: &str) -> SharedString {
    #[cfg(feature = "test-support")]
    if let Some(text) = overrides().read().unwrap().get(key) {
        return SharedString::new_static(text);
    }
    match get(lang, key).or_else(|| get(Lang::SOURCE, key)) {
        Some(s) => SharedString::new_static(s),
        None => SharedString::from(key.to_owned()),
    }
}

/// 現在の言語で `key` を参照する。
pub fn t(cx: &App, key: &str) -> SharedString {
    translate(current(cx), key)
}

/// 現在の言語で `key` を参照し、`{name}` を `args` の値で置換する。
pub fn tf(cx: &App, key: &str, args: &[(&str, &dyn Display)]) -> SharedString {
    fill(&t(cx, key), args).into()
}

/// 時計に出す今の時刻。時計はどれもこれで時刻を得る（[`set_now`] で決まった時刻に固定できる）。
pub fn now() -> chrono::DateTime<chrono::Local> {
    #[cfg(feature = "test-support")]
    if let Some(at) = *fixed_now().read().unwrap() {
        return at;
    }
    chrono::Local::now()
}

#[cfg(feature = "test-support")]
fn fixed_now() -> &'static std::sync::RwLock<Option<chrono::DateTime<chrono::Local>>> {
    static NOW: OnceLock<std::sync::RwLock<Option<chrono::DateTime<chrono::Local>>>> =
        OnceLock::new();
    NOW.get_or_init(Default::default)
}

/// [`now`] を今日の `(時, 分, 秒)` に固定する。`None` で実際の時刻に戻す（テスト用。次に再描画したときから反映される）。
#[cfg(feature = "test-support")]
pub fn set_now(at: Option<(u32, u32, u32)>) {
    use chrono::Timelike;
    let fixed = at.and_then(|(h, m, s)| {
        let now = chrono::Local::now().with_nanosecond(0)?;
        now.with_hour(h)?.with_minute(m)?.with_second(s)
    });
    assert!(at.is_none() || fixed.is_some(), "not a time of day: {at:?}");
    *fixed_now().write().unwrap() = fixed;
}

/// 現在の言語での日付（書式は文言の `common.date`。chrono の書式で、曜日のみ `{weekday}` で翻訳する）。
pub fn date(cx: &App, now: chrono::DateTime<chrono::Local>) -> String {
    use chrono::{Datelike, Weekday};
    let weekday = match now.weekday() {
        Weekday::Sun => "weekday.sun",
        Weekday::Mon => "weekday.mon",
        Weekday::Tue => "weekday.tue",
        Weekday::Wed => "weekday.wed",
        Weekday::Thu => "weekday.thu",
        Weekday::Fri => "weekday.fri",
        Weekday::Sat => "weekday.sat",
    };
    let format = tf(cx, "common.date", &[("weekday", &t(cx, weekday))]);
    now.format(&format).to_string()
}

/// 曜日の無い短い日付（書式は `common.date_short`）。文字盤の狭い所に出す。
pub fn date_short(cx: &App, now: chrono::DateTime<chrono::Local>) -> String {
    now.format(&t(cx, "common.date_short")).to_string()
}

fn fill(template: &str, args: &[(&str, &dyn Display)]) -> String {
    let mut s = template.to_owned();
    for (name, value) in args {
        s = s.replace(&format!("{{{name}}}"), &value.to_string());
    }
    s
}

/// いずれかの言語の定義表に存在するキー（ソート済み）。ローカライズの確認画面が一覧表示に使用する。
pub fn keys() -> Vec<&'static str> {
    let mut all = BTreeMap::new();
    for lang in Lang::ALL {
        for k in table(lang).keys() {
            all.insert(k.as_str(), ());
        }
    }
    all.into_keys().collect()
}

/// `lang` の定義表に存在しないキー（他の言語には存在するもの）。
pub fn missing(lang: Lang) -> Vec<&'static str> {
    keys()
        .into_iter()
        .filter(|k| get(lang, k).is_none())
        .collect()
}

/// 文言中の `{name}` プレースホルダーの名前（ソート済み）。
#[cfg(test)]
fn placeholders(s: &str) -> Vec<&str> {
    let mut v: Vec<&str> = s
        .split('{')
        .skip(1)
        .filter_map(|p| p.split_once('}').map(|(name, _)| name))
        .collect();
    v.sort_unstable();
    v.dedup();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_has_every_key() {
        for lang in Lang::ALL {
            assert_eq!(missing(lang), Vec::<&str>::new(), "{}", lang.code());
        }
    }

    #[test]
    fn placeholders_match_across_languages() {
        for key in keys() {
            let source = placeholders(get(Lang::SOURCE, key).unwrap());
            for lang in Lang::ALL {
                assert_eq!(
                    placeholders(get(lang, key).unwrap()),
                    source,
                    "{key}: {{…}} differ in {}",
                    lang.code()
                );
            }
        }
    }

    #[test]
    fn falls_back_to_english_then_to_the_key() {
        assert_eq!(translate(Lang::JA, "common.close"), "閉じる");
        assert_eq!(translate(Lang::EN, "common.close"), "Close");
        assert_eq!(translate(Lang::JA, "no.such.key"), "no.such.key");
    }

    #[test]
    fn fill_replaces_named_placeholders() {
        assert_eq!(
            fill("{n} of {max} ({n})", &[("n", &3), ("max", &"10")]),
            "3 of 10 (3)"
        );
    }

    #[gpui::test]
    fn follows_the_global_language(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            assert_eq!(t(cx, "common.close"), "Close", "English until set");
            set_current(cx, Lang::JA);
            assert_eq!(t(cx, "common.close"), "閉じる");
            assert_eq!(tf(cx, "testing.clicked", &[("count", &2)]), "クリック2回");
        });
    }

    /// 日付は言語ごとの書式で組み、曜日も訳す。
    #[gpui::test]
    fn date_follows_the_language(cx: &mut gpui::TestAppContext) {
        use chrono::TimeZone;
        let thursday = chrono::Local
            .with_ymd_and_hms(2026, 11, 12, 9, 0, 0)
            .unwrap();
        cx.update(|cx| {
            assert_eq!(date(cx, thursday), "Thu 12 Nov");
            assert_eq!(date_short(cx, thursday), "12 Nov");
            set_current(cx, Lang::JA);
            assert_eq!(date(cx, thursday), "11月12日（木）");
            assert_eq!(date_short(cx, thursday), "11/12");
            set_current(cx, Lang::ZH_HANS);
            assert_eq!(date(cx, thursday), "11月12日（周四）");
            assert_eq!(date_short(cx, thursday), "11/12");
            set_current(cx, Lang::ZH_HANT);
            assert_eq!(date(cx, thursday), "11月12日（週四）");
            assert_eq!(date_short(cx, thursday), "11/12");
        });
    }

    /// ソースで使っているキー（`i18n::t(cx, "…")` / `i18n::tf(cx, "…", …)` / `i18n::translate(lang, "…")`）が、どの言語の表にもある。
    #[test]
    // ソースファイルを読むため、ファイル操作の制限（clippy.toml）を外す。
    #[allow(clippy::disallowed_methods)]
    fn keys_used_in_the_sources_exist() {
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut used = Vec::new();
        let mut stack = vec![crates.join("../src"), crates];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    // このクレートのテストはサンプルのキーを書いているので除く。
                    if !path.ends_with("target") && !path.ends_with("i18n") {
                        stack.push(path);
                    }
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let src = std::fs::read_to_string(&path).unwrap();
                    for key in used_keys(&src) {
                        used.push((path.clone(), key));
                    }
                }
            }
        }
        assert!(!used.is_empty(), "no i18n::t calls found");
        for (path, key) in used {
            for lang in Lang::ALL {
                assert!(
                    get(lang, &key).is_some(),
                    "{}: {key} is not in locales/{}/",
                    path.display(),
                    lang.code()
                );
            }
        }
    }

    /// `i18n::t(` / `i18n::tf(` / `i18n::translate(` の直後の最初の文字列リテラル（第2引数のキー）。
    fn used_keys(src: &str) -> Vec<String> {
        let mut keys = Vec::new();
        for call in ["i18n::t(", "i18n::tf(", "i18n::translate("] {
            for (at, _) in src.match_indices(call) {
                let rest = &src[at + call.len()..];
                let Some((_, key)) = rest.split_once(',') else {
                    continue;
                };
                let Some(key) = key.trim_start().strip_prefix('"') else {
                    continue;
                };
                if let Some(close) = key.find('"') {
                    keys.push(key[..close].to_owned());
                }
            }
        }
        keys
    }

    #[test]
    fn used_keys_reads_the_literal_after_cx() {
        let src = r#"let a = i18n::t(cx, "a.b"); let b = i18n::tf(window_cx, "c.d", &[("n", &1)]); let c = i18n::tf(cx, key, &[("pct", &1)]);"#;
        assert_eq!(used_keys(src), ["a.b", "c.d"]);
    }
}
