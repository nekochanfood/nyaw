//! 見た目の確認用: nyaw の入力欄のキーボード（候補欄、広げた候補、地球儀の一覧を開いた状態）と、設定のキーボードの画面、キーボードの一覧、足す言語、
//! 足すキーボード、変換エンジンの設定、ユーザー辞書の各画面を、ダーク（英語）とライト（日本語）で実 GPU で描画し、`target/tmp/look-keyboards-*.bmp` に書き出す。
//! 一覧を開くとキーボードの画像が変わることだけを検査する。

use std::{cell::RefCell, rc::Rc, time::Duration};

use design::Mode;
use gpui::{AppContext, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput, point, px};
use kernel::subsystems::ime::{
    Choice, Command, Dictionary, Engine, Event, Learning, Mode as InputMode, OFF, ON, Reading,
    Segment, State, Update, Word,
};
use preferences::{KeyboardForm, LanguageKeyboard};
use settings::{Category, Page, Settings};
use ui::{PanelControl, Shell, capture, keyboard, open_panel_window};

use crate::look::save;

fn xkb(language: &str, layout: &str) -> LanguageKeyboard {
    LanguageKeyboard {
        language: language.into(),
        engine: None,
        form: KeyboardForm::Xkb {
            layout: layout.into(),
            variant: String::new(),
        },
    }
}

/// パネルの縁からキーの並びと候補欄までと、候補欄の高さ（px）。
const INSET: f32 = design::components::PANEL_MARGIN + design::spacing::LG;
const BAR: f32 = design::components::BUTTON_HEIGHT;

/// 地球儀のキー（F12 の右）の中心（px）。
fn globe() -> gpui::Point<gpui::Pixels> {
    let top = INSET + BAR + design::spacing::SM;
    point(px(INSET + 13.5 * 64.), px(top + 0.5 * 64.))
}

/// 入力欄を選んだことにし、変換エンジンから届いた状態として `state` を出させる。
fn convert(window: gpui::AnyWindowHandle, state: State, cx: &mut gpui::App) {
    let requests = cx.update_window(window, |_, window, cx| {
        let focus = cx.focus_handle();
        keyboard::focus_input(0, &focus, window, cx);
        std::mem::take(&mut cx.default_global::<PanelControl>().requests)
    });
    let requests = requests.unwrap();
    // 前の欄の入力を終える要求には、エンジンの代わりに終えたと答える。答えるまで、前の欄は後から届く結果を待ち、その間の
    // キー入力を後回しにする。
    thread_local!(static LAST: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) });
    for request in &requests {
        if let (kernel::Request::Ime(Command::End { serial }), Some(session)) =
            (request, LAST.get())
        {
            let ended = Update {
                session,
                serial: Some(*serial),
                ended: true,
                ..Update::default()
            };
            ui::Nyaw.ime_event(Event::Update(ended), cx);
        }
    }
    let session = requests.into_iter().rev().find_map(|r| match r {
        kernel::Request::Ime(Command::Begin { session, .. }) => Some(session),
        _ => None,
    });
    let session = session.expect("the engine did not start");
    LAST.set(Some(session));
    let update = Update {
        session,
        state,
        ..Update::default()
    };
    // 候補のある間はひらがな、無い間は直接入力の刻印を撮る。
    let mode = InputMode {
        script: 'あ',
        direct: update.state.candidates.is_empty(),
    };
    ui::Nyaw.ime_event(Event::Mode(Some(mode)), cx);
    ui::Nyaw.ime_event(Event::Update(update), cx);
    cx.refresh_windows();
}

fn kanji() -> State {
    let words = [
        "漢字",
        "感じ",
        "幹事",
        "監事",
        "完治",
        "寛治",
        "カンジ",
        "かんじ",
        "換字",
        "莞爾",
        "ｶﾝｼﾞ",
        "kanji",
        "ＫＡＮＪＩ",
        "かんじの長い候補は省略せずに並べる",
    ];
    let words: Vec<_> = words.iter().cycle().take(90).collect();
    // 説明（Mozc の annotation）は、候補の右下に小さく出る。
    let note = |w: &str| match w {
        "ｶﾝｼﾞ" => "半角",
        "ＫＡＮＪＩ" => "全角",
        "莞爾" => "にっこり笑う",
        _ => "",
    };
    State {
        preedit: vec![Segment {
            text: "漢字".into(),
            focused: true,
        }],
        candidates: words.iter().map(|w| w.to_string()).collect(),
        notes: words.iter().map(|w| note(w).to_owned()).collect(),
        selected: Some(1),
        more: false,
        cursor: None,
        listing: true,
    }
}

/// 変換エンジンの設定。翻訳のある項目と、エンジンが付けた名前のまま出す項目を混ぜる。
fn engine_settings() -> kernel::subsystems::ime::Settings {
    let choice = |id: &str, value: &str, values: &[(&str, &str)]| Choice {
        id: id.into(),
        name: id.into(),
        value: value.into(),
        values: values
            .iter()
            .map(|(v, n)| (v.to_string(), n.to_string()))
            .collect(),
    };
    let word = |text: &str, reading: &str, kind: &str| Word {
        text: text.into(),
        reading: reading.into(),
        kind: kind.into(),
    };
    kernel::subsystems::ime::Settings {
        engine: "mozc".into(),
        options: vec![
            choice("punctuation", "ja", &[("ja", "、。"), ("latin", "，．")]),
            choice("learning", "on", &[("on", "On"), ("off", "Off")]),
            choice("suggest-history", ON, &[]),
            choice("Page Size", OFF, &[]),
        ],
        dictionary: Some(Dictionary {
            reading: Reading::Kana,
            kinds: vec!["noun".into(), "person".into()],
            words: vec![
                word("猫缶", "ねこかん", "noun"),
                word("根古谷", "ねごや", "person"),
            ],
        }),
        learning: Learning::Own,
        learned_together: false,
        failed: false,
        unavailable: false,
    }
}

pub fn main() {
    if !crate::common::should_run("look_keyboards") {
        return;
    }
    kernel::subsystems::keyboard::shared().as_ref().unwrap();
    let shots = Rc::new(RefCell::new(Vec::new()));
    let out = shots.clone();
    ui::application().run(move |cx| {
        ui::install(cx);
        design::font::install(cx);
        design::corner::install();
        preferences::edit_keyboards(cx, |k| {
            let mozc = LanguageKeyboard {
                engine: Some("mozc".into()),
                ..xkb("ja", "jp")
            };
            let list = [xkb("en", "us"), mozc, xkb("de", "de")];
            *k = k.clone().with(list);
            k.select(1);
        });
        let engine = Engine {
            letters: "",
            id: "mozc".into(),
            name: "Mozc".into(),
            language: "ja".into(),
        };
        ui::Nyaw.ime_event(Event::Engines(vec![engine]), cx);
        ui::Nyaw.ime_event(Event::Settings(engine_settings()), cx);
        keyboard::show_keyboard(0, keyboard::KeyboardMode::Transient, cx);
        let spec = cx.default_global::<PanelControl>().spawns.pop().unwrap();
        let keys = open_panel_window(cx, spec.resolution(), |window, cx| {
            let view = spec.build(1, window, cx);
            cx.new(|_| ui::PanelRoot::new(view))
        })
        .expect("cannot open panel window");
        let mut windows: Vec<(&str, gpui::AnyWindowHandle)> = vec![("keys", keys.into())];
        for (name, page) in [
            ("hub", Page::Keyboard),
            ("list", Page::Keyboards),
            ("languages", Page::AddKeyboard),
            ("forms", Page::AddKeyboardForm),
            ("engine", Page::Engine),
            ("words", Page::EngineWords),
        ] {
            let window = open_panel_window(cx, settings::PX, move |_, cx| {
                let view = cx.new(|_| {
                    let mut settings = Settings::new(0);
                    settings.category = Category::Input;
                    settings.adding.language = "ja".into();
                    settings.engine.id = "mozc".into();
                    settings.engine.name = "Mozc".into();
                    settings.pages.push(page);
                    settings
                });
                cx.new(|_| ui::PanelRoot::new(view.into()))
            })
            .expect("cannot open panel window");
            windows.push((name, window.into()));
        }
        // 同じキーボードで、候補のある状態、候補を広げた状態、地球儀の一覧を開いた状態を撮る。
        for name in ["candidates", "expanded", "keys-open"] {
            windows.push((name, keys.into()));
        }
        cx.spawn(async move |cx| {
            for (theme, mode, language) in [
                ("dark", Mode::Dark, i18n::Lang::EN),
                ("light", Mode::Light, i18n::Lang::JA),
            ] {
                cx.update(|cx| {
                    cx.set_global(design::Scheme::of(mode));
                    i18n::set_current(cx, language);
                    cx.refresh_windows();
                });
                for &(name, window) in &windows {
                    let click = |cx: &mut gpui::AsyncApp| {
                        cx.update_window(window, |_, window, cx| {
                            let button = MouseButton::Left;
                            let right = window.viewport_size().width - px(INSET + BAR / 2.);
                            let position = match name {
                                "expanded" => point(right, px(INSET + BAR / 2.)),
                                _ => globe(),
                            };
                            let down = MouseDownEvent {
                                position,
                                button,
                                click_count: 1,
                                ..Default::default()
                            };
                            let up = MouseUpEvent {
                                position,
                                button,
                                click_count: 1,
                                ..Default::default()
                            };
                            window.dispatch_event(PlatformInput::MouseDown(down), cx);
                            window.dispatch_event(PlatformInput::MouseUp(up), cx);
                        })
                        .unwrap();
                    };
                    match name {
                        "candidates" => cx.update(|cx| convert(window, kanji(), cx)),
                        "expanded" | "keys-open" => click(cx),
                        _ => {}
                    }
                    let mut last = None;
                    for _ in 0..8 {
                        cx.background_executor()
                            .timer(Duration::from_millis(100))
                            .await;
                        let frame = cx.update_window(window, |_, window, cx| capture(window, cx));
                        last = frame.expect("window is closed").ok();
                    }
                    // もう一度押して元に戻す（一覧は、背面の板が受けて閉じる）。
                    if matches!(name, "expanded" | "keys-open") {
                        click(cx);
                    }
                    if name == "expanded" {
                        cx.update(|cx| convert(window, State::default(), cx));
                        // 次の押下の前に再描画させる。直前に描画した UI ツリーで押下先が決まるため、広げた候補が残っていると、地球儀の
                        // キーではなく背面の板を押してしまう。
                        cx.background_executor()
                            .timer(Duration::from_millis(300))
                            .await;
                    }
                    out.borrow_mut()
                        .push((format!("{name}-{theme}"), last.expect("captured")));
                }
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    let shots = shots.take();
    assert_eq!(shots.len(), 20);
    for (name, frame) in &shots {
        save(frame, &format!("target/tmp/look-keyboards-{name}.bmp"));
    }
    for theme in 0..2 {
        // 1枚目が、何も開いていないキーボード。後の3枚は、候補か一覧を出したもの。
        let shots = &shots[theme * 10..][..10];
        for (name, shot) in &shots[7..] {
            assert!(shots[0].1.rgba != shot.rgba, "{name} changes nothing");
        }
    }
}
