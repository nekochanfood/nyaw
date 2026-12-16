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
fn next_visits_every_language_and_wraps() {
    let mut l = Language::ALL[0];
    for expected in Language::ALL.into_iter().skip(1).chain([Language::ALL[0]]) {
        l = l.next();
        assert_eq!(l, expected);
    }
}
