use super::*;

#[test]
fn every_language_round_trips_through_its_code() {
    for l in Language::ALL {
        assert_eq!(Language::from_code(l.code()), Some(l));
        assert!(!l.native_name().is_empty());
    }
    assert_eq!(Language::from_code("no-such-language"), None);
}

#[test]
fn the_default_is_the_source_language() {
    assert_eq!(Language::default(), Language::SOURCE);
    assert_eq!(Language::SOURCE.code(), "en");
}

#[test]
fn locale_tags_resolve_by_longest_code_or_alias_prefix() {
    for tag in ["zh-Hans", "zh-Hans-CN", "zh-CN", "zh-SG", "zh-cn"] {
        assert_eq!(Language::from_locale(tag), Some(Language::ZH_HANS), "{tag}");
    }
    for tag in [
        "zh-Hant",
        "zh-Hant-TW",
        "zh_TW.UTF-8",
        "zh-TW",
        "zh-HK",
        "zh-MO",
    ] {
        assert_eq!(Language::from_locale(tag), Some(Language::ZH_HANT), "{tag}");
    }
    assert_eq!(Language::from_locale("zh"), None);
    assert_eq!(Language::from_locale("ja-JP"), Some(Language::JA));
    assert_eq!(Language::from_locale("en-GB"), Some(Language::EN));
    assert_eq!(Language::from_locale("C.UTF-8"), None);
    assert_eq!(Language::from_locale("fr-FR"), None);
    assert_eq!(Language::EN.font_families(), ["Inter"]);
    assert_eq!(
        Language::ZH_HANS.font_families(),
        ["Inter Latin", "Noto Sans SC"]
    );
    assert_eq!(
        Language::ZH_HANT.font_families(),
        ["Inter Latin", "Noto Sans TC"]
    );
    assert!(Language::JA.font_families().is_empty());
}

#[test]
fn next_visits_every_language_and_wraps() {
    let mut l = Language::ALL[0];
    for expected in Language::ALL.into_iter().skip(1).chain([Language::ALL[0]]) {
        l = l.next();
        assert_eq!(l, expected);
    }
}
