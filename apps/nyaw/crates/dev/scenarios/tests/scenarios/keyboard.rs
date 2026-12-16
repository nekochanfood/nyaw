//! 表示されたキーをレーザーまたは novr ポインタで押下し、入力欄への文字入力を検証する。
use gpui::Context;
use kernel::subsystems::keyboard::{self, Database, KeyboardType, Layout};
use preferences::{KeyboardForm, LanguageKeyboard};
use settings::Settings;
use testing::KeyboardTest;
use testkit::{Driver, on_every_runtime};

fn screen(layout: &str, variant: &str, cx: &mut Context<KeyboardTest>) -> KeyboardTest {
    // 非同期ワーカーの処理速度に依存せず、固定のレイアウトから画面操作を開始する。
    let db = Database::load().unwrap();
    let layout = Layout::new(layout, variant);
    let keyboard = db.keyboard(&layout).unwrap();
    let view = KeyboardTest::new(0, cx);
    view.keyboard.update(cx, |view, cx| {
        view.source = ui::keyboard::LayoutSource::Fixed;
        view.select_layout(layout, cx);
        view.keyboard = Some(keyboard);
        view.loading = false;
        view.kind = KeyboardType::Compact;
    });
    view
}

fn normal_shift_and_standalone_tab(kit: &mut impl Driver<KeyboardTest>) {
    kit.click("keyboard-test-field")
        .scroll("keyboard-test-scroll", -30.);
    kit.click("key-AC01").click("key-LFSH").click("key-AC01");
    assert_eq!(kit.read(|view| view.text.clone()), "aA");
    kit.click("key-TAB");
    assert_eq!(kit.read(|view| view.text.clone()), "aA\t");
    kit.click("key-TAB");
    assert_eq!(kit.read(|view| view.text.clone()), "aA\t\t");
}
on_every_runtime!(
    normal_shift_and_standalone_tab,
    |_, cx| screen("us", "", cx),
    ui::install
);

#[gpui::test]
fn convert_keys_show_no_tooltip(cx: &mut gpui::TestAppContext) {
    let mut kit = scenarios::vr(cx, |_, cx| screen("jp", "", cx));
    kit.click("keyboard-test-field")
        .scroll("keyboard-test-scroll", -30.);
    kit.hand(kernel::Hand::Right).hover("key-HENK");
    kit.hand(kernel::Hand::Left).hover("key-MUHE");
    for hand in [kernel::Hand::Left, kernel::Hand::Right] {
        assert_eq!(
            kit.panel_control(|c| c.tooltip.get(&hand).map(|t| t.to_string())),
            None
        );
    }
}

fn altgr_matches_the_german_key_label(kit: &mut impl Driver<KeyboardTest>) {
    kit.click("keyboard-test-field")
        .scroll("keyboard-test-scroll", -30.);
    kit.click("key-RALT").click("key-AD01").click("key-RALT");
    assert_eq!(kit.read(|view| view.text.clone()), "@");
}
on_every_runtime!(
    altgr_matches_the_german_key_label,
    |_, cx| screen("de", "", cx),
    ui::install
);

fn dvorak_uses_the_chosen_variant(kit: &mut impl Driver<KeyboardTest>) {
    kit.click("keyboard-test-field")
        .scroll("keyboard-test-scroll", -30.);
    kit.click("key-AC01").click("key-AC02").click("key-AC03");
    assert_eq!(kit.read(|view| view.text.clone()), "aoe");
}
on_every_runtime!(
    dvorak_uses_the_chosen_variant,
    |_, cx| screen("us", "dvorak", cx),
    ui::install
);

fn japanese_kana_uses_jis_positions(kit: &mut impl Driver<KeyboardTest>) {
    kit.click("keyboard-test-field")
        .scroll("keyboard-test-scroll", -30.);
    kit.click("key-AD01").click("key-AD02").click("key-AD03");
    assert_eq!(kit.read(|view| view.text.clone()), "タテイ");
}
on_every_runtime!(
    japanese_kana_uses_jis_positions,
    |_, cx| screen("jp", "kana", cx),
    ui::install
);

fn xkb(language: &str, layout: &str, variant: &str) -> LanguageKeyboard {
    LanguageKeyboard {
        language: language.into(),
        form: KeyboardForm::Xkb {
            layout: layout.into(),
            variant: variant.into(),
        },
    }
}

/// nyaw の入力欄のキーボードは、nyaw のキーボードの一覧の配列で打ち、地球儀のキーで切り替える。OS キーボードの左の Super は
/// 地球儀にならない。
#[gpui::test]
fn the_globe_key_switches_between_the_registered_keyboards(cx: &mut gpui::TestAppContext) {
    keyboard::shared().as_ref().unwrap();
    let mut kit = scenarios::vr(cx, |_, cx| KeyboardTest::new(0, cx));
    kit.app(|cx| {
        preferences::edit_keyboards(cx, |k| {
            *k = k
                .clone()
                .with([xkb("en", "us", ""), xkb("en", "us", "dvorak")])
        })
    });
    kit.click("keyboard-test-field").step().step();
    kit.panel(1).step();
    assert!(kit.try_bounds("legend-globe").is_some());
    kit.click("key-AC02");
    assert_eq!(kit.panel(0).read(|view| view.text.clone()), "s");

    kit.panel(1).click("key-LWIN").settle();
    // 一覧を開いている間は、外側を押しても打たずに閉じる。
    kit.click("key-AC02").settle();
    assert!(kit.try_bounds("keyboard-list-1").is_none());
    kit.click("key-LWIN").settle();
    kit.click("keyboard-list-1").settle();
    assert_eq!(kit.app(|cx| preferences::keyboards(cx).selected()), 1);
    kit.panel(1).click("key-AC02");
    assert_eq!(kit.panel(0).read(|view| view.text.clone()), "so");

    // 次に入力欄を選んだときも、切り替えたキーボードで始まる。
    kit.panel(1).click("close-keyboard").step().step();
    kit.panel(0).click("keyboard-test-field").step().step();
    kit.panel(2).step().click("key-AC02");
    assert_eq!(kit.panel(0).read(|view| view.text.clone()), "soo");

    kit.panel(0).click("keyboard-os-toggle").step().step();
    kit.panel(3).step();
    assert!(kit.try_bounds("key-LWIN").is_some());
    assert!(kit.try_bounds("legend-globe").is_none());
}

/// 選んでいる項目の配列を読み込めなくても、US 配列で打て、地球儀のキーでほかの項目に切り替えられる。
#[gpui::test]
fn a_keyboard_that_cannot_load_leaves_the_globe_key(cx: &mut gpui::TestAppContext) {
    keyboard::shared().as_ref().unwrap();
    let mut kit = scenarios::vr(cx, |_, cx| KeyboardTest::new(0, cx));
    kit.app(|cx| {
        preferences::edit_keyboards(cx, |k| {
            *k = k
                .clone()
                .with([xkb("en", "missing", ""), xkb("en", "us", "dvorak")])
        })
    });
    kit.click("keyboard-test-field").step().step();
    kit.panel(1).step().click("key-AC02");
    assert_eq!(kit.panel(0).read(|view| view.text.clone()), "s");
    kit.panel(1).click("key-LWIN").settle();
    kit.click("keyboard-list-1").settle();
    kit.panel(1).click("key-AC02");
    assert_eq!(kit.panel(0).read(|view| view.text.clone()), "so");
}

/// 設定の一覧で、言語を検索して選び、その言語のキーボードを足す。足したものは「…」のメニューで並べ替えて外せる。
#[gpui::test]
fn settings_adds_moves_and_removes_keyboards(cx: &mut gpui::TestAppContext) {
    keyboard::shared().as_ref().unwrap();
    let mut kit = scenarios::vr(cx, |_, _| Settings::new(0));
    kit.app(|cx| {
        preferences::edit_keyboards(cx, |k| *k = k.clone().with([xkb("en", "us", "")]));
    });
    let list = |kit: &mut testkit::VrKit<'_, Settings>| {
        kit.app(|cx| preferences::keyboards(cx).list().to_vec())
    };
    kit.click("settings-input")
        .click("settings-keyboards")
        .settle();
    // 最後の 1 つには、操作のメニューが無い。
    assert!(kit.try_bounds("keyboard-row-0").is_some());
    assert!(kit.try_bounds("keyboard-menu-0").is_none());

    kit.click("keyboard-add").settle();
    kit.click("keyboard-search").step().step();
    for key in ["key-AC07", "key-AC01", "key-AD10", "key-AC01", "key-AB06"] {
        kit.panel(1).step().click(key);
    }
    kit.panel(0).settle();
    kit.click("language-ja").settle();
    let japanese = ui::keyboard::languages().iter().find(|l| l.code == "ja");
    let mut forms = japanese.unwrap().keyboards.iter();
    let i = forms.position(|k| *k == xkb("ja", "jp", "")).unwrap();
    kit.click(format!("keyboard-form-{i}").leak()).settle();
    assert_eq!(list(&mut kit), [xkb("en", "us", ""), xkb("ja", "jp", "")]);
    assert_eq!(kit.read(|s| s.pages.clone()), [settings::Page::Keyboards]);

    kit.click("keyboard-menu-1").settle();
    kit.click("keyboard-up-1").settle();
    assert_eq!(list(&mut kit), [xkb("ja", "jp", ""), xkb("en", "us", "")]);
    kit.click("keyboard-menu-0").settle();
    kit.click("keyboard-remove-0").settle();
    assert_eq!(list(&mut kit), [xkb("en", "us", "")]);
}
