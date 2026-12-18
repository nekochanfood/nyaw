//! 見た目の確認用: nyaw の入力欄のキーボード（地球儀のキーと、その一覧を開いた状態）と、設定のキーボードの一覧、足す言語、
//! 足すキーボードの各画面を、ダーク（英語）とライト（日本語）で実 GPU で描画し、`target/tmp/look-keyboards-*.bmp` に書き出す。
//! 一覧を開くとキーボードの絵が変わることだけを検査する。

use std::{cell::RefCell, rc::Rc, time::Duration};

use design::Mode;
use gpui::{AppContext, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput, point, px};
use preferences::{KeyboardForm, LanguageKeyboard};
use settings::{Category, Page, Settings};
use ui::{PanelControl, capture, keyboard, open_panel_window};

use crate::look::save;

fn xkb(language: &str, layout: &str) -> LanguageKeyboard {
    LanguageKeyboard {
        language: language.into(),
        form: KeyboardForm::Xkb {
            layout: layout.into(),
            variant: String::new(),
        },
    }
}

/// 地球儀のキー（左の Super）の中心（px）。
fn globe() -> gpui::Point<gpui::Pixels> {
    const INSET: f32 = design::components::PANEL_MARGIN + design::spacing::LG;
    point(px(INSET + 1.9 * 64.), px(INSET + 5.5 * 64.))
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
            let list = [xkb("en", "us"), xkb("ja", "jp"), xkb("de", "de")];
            *k = k.clone().with(list);
        });
        keyboard::show_keyboard(0, keyboard::KeyboardMode::Transient, cx);
        let spec = cx.default_global::<PanelControl>().spawns.pop().unwrap();
        let keys = open_panel_window(cx, spec.resolution(), |window, cx| {
            let view = spec.build(1, window, cx);
            cx.new(|_| ui::PanelRoot::new(view))
        })
        .expect("cannot open panel window");
        let mut windows: Vec<(&str, gpui::AnyWindowHandle)> = vec![("keys", keys.into())];
        for (name, page) in [
            ("list", Page::Keyboards),
            ("languages", Page::AddKeyboard),
            ("forms", Page::AddKeyboardForm),
        ] {
            let window = open_panel_window(cx, settings::PX, move |_, cx| {
                let view = cx.new(|_| {
                    let mut settings = Settings::new(0);
                    settings.category = Category::Input;
                    settings.adding.language = "ja".into();
                    settings.pages.push(page);
                    settings
                });
                cx.new(|_| ui::PanelRoot::new(view.into()))
            })
            .expect("cannot open panel window");
            windows.push((name, window.into()));
        }
        // 最後に、地球儀のキーを押して一覧を開いたキーボードを撮る。
        windows.push(("keys-open", keys.into()));
        cx.spawn(async move |cx| {
            for (theme, mode, language) in [
                ("dark", Mode::Dark, i18n::Lang::EN),
                ("light", Mode::Light, i18n::Lang::JA),
            ] {
                cx.update(|cx| {
                    cx.set_global(mode);
                    i18n::set_current(cx, language);
                    cx.refresh_windows();
                });
                for &(name, window) in &windows {
                    let click = |cx: &mut gpui::AsyncApp| {
                        cx.update_window(window, |_, window, cx| {
                            let (position, button) = (globe(), MouseButton::Left);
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
                    if name == "keys-open" {
                        click(cx);
                    }
                    let mut last = None;
                    for _ in 0..8 {
                        cx.background_executor()
                            .timer(Duration::from_millis(100))
                            .await;
                        let frame = cx.update_window(window, |_, window, cx| capture(window, cx));
                        last = frame.expect("window is closed").ok();
                    }
                    // もう一度押すと、背面の板が受けて閉じる。
                    if name == "keys-open" {
                        click(cx);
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
    assert_eq!(shots.len(), 10);
    for (name, frame) in &shots {
        save(frame, &format!("target/tmp/look-keyboards-{name}.bmp"));
    }
    for theme in 0..2 {
        let [closed, open] = [theme * 5, theme * 5 + 4].map(|i| &shots[i].1.rgba);
        assert!(closed != open, "the keyboard list does not open");
    }
}
