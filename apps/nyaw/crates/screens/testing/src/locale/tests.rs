use super::*;
use crate::test_util::*;
use preferences::Preference;

/// ローカライズ画面: 言語ボタンが切り替えを要求し、言語変更後にテキストが翻訳され幅も変化する。
#[gpui::test]
fn locale_screen_switches_language_and_text_follows(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| LocaleTest::new(0));
    cx.simulate_resize(gpui::size(px(1200.0), px(1000.0)));
    cx.run_until_parked();
    let width = |cx: &mut gpui::VisualTestContext| {
        cx.debug_bounds("locale-sample-button").unwrap().size.width
    };
    let english = width(cx);
    let c = cx.debug_bounds("lang-ja").unwrap().center();
    cx.simulate_click(c, Modifiers::none());
    let queued = cx.update(|_, cx| cx.global::<preferences::State>().changes.clone());
    assert_eq!(queued, [Preference::Language(Language::JA)]);
    // フレームループ（ui::sync_settings）の代わりに、設定とグローバル言語を直接反映する。
    cx.update(|window, cx| {
        cx.default_global::<preferences::State>().current.language = Language::JA;
        i18n::set_current(cx, i18n::Lang::JA);
        window.refresh();
    });
    cx.run_until_parked();
    assert_eq!(
        cx.update(|_, cx| i18n::t(cx, "testing.locale.sample_button")),
        "変更を保存"
    );
    assert_ne!(
        width(cx),
        english,
        "the button is laid out with the translation"
    );
}
