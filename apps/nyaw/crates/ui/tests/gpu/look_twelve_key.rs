//! 見た目の確認用: 12 キーの各面（かな、英字、数字、天地人、拼音、フリックの途中、地球儀の一覧、候補）を、ダーク（英語）と
//! ライト（日本語）で実 GPU で描画し、`target/tmp/look-twelve-key-*.bmp` に書き出す。キーを押すと絵が変わることだけを検査する。

use std::{cell::RefCell, rc::Rc, time::Duration};

use design::Mode;
use gpui::{AppContext, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput};
use gpui::{Pixels, Point, point, px};
use kernel::subsystems::ime::{Engine, Event};
use kernel::{Hand, Pose, vr};
use preferences::{KeyboardForm, LanguageKeyboard};
use ui::{PanelControl, Shell, capture, keyboard, open_panel_window};

use crate::look::save;

/// パネルの縁からキーの並びと候補欄までと、候補欄の高さ（px）。
const INSET: f32 = design::components::PANEL_MARGIN + design::spacing::LG;
const BAR: f32 = design::components::BUTTON_HEIGHT;

/// キーの並びの中の位置（1u）。
fn at(x: f32, y: f32) -> Point<Pixels> {
    let top = INSET + BAR + design::spacing::SM;
    point(px(INSET + x * 64.), px(top + y * 64.))
}

/// 右手のコントローラを、正面から左へ `yaw` 度だけ向ける。
fn aim(yaw: f32, cx: &mut gpui::App) {
    let raw = vr::RawController {
        hand: Hand::Right,
        profile: String::new(),
        model: String::new(),
        aim: Pose::new(vr::Vec3::ZERO, vr::Quat::from_rotation_y(yaw.to_radians())),
        inputs: Vec::new(),
    };
    let state = kernel::subsystems::input::map(&raw, None);
    cx.default_global::<PanelControl>().controllers = vec![state];
}

pub fn main() {
    if !crate::common::should_run("look_twelve_key") {
        return;
    }
    kernel::subsystems::keyboard::shared().as_ref().unwrap();
    let shots = Rc::new(RefCell::new(Vec::new()));
    let out = shots.clone();
    ui::application().run(move |cx| {
        ui::install(cx);
        design::font::install(cx);
        design::corner::install();
        let engines = [
            ("ja", "mozc", "Mozc"),
            ("ko", "hangul", "Hangul"),
            ("zh-Hans", "rime:pinyin_simp", "Pinyin"),
        ];
        preferences::edit_keyboards(cx, |k| {
            let list = engines.map(|(language, engine, _)| LanguageKeyboard {
                language: language.into(),
                engine: Some(engine.into()),
                form: KeyboardForm::TwelveKey { flick: false },
            });
            *k = k.clone().with(list);
        });
        let engines = engines.map(|(language, id, name)| Engine {
            letters: "",
            id: id.into(),
            name: name.into(),
            language: language.into(),
        });
        ui::Nyaw.ime_event(Event::Engines(engines.into()), cx);
        keyboard::show_keyboard(0, keyboard::KeyboardMode::Transient, cx);
        let spec = cx.default_global::<PanelControl>().spawns.pop().unwrap();
        let window = open_panel_window(cx, spec.resolution(), |window, cx| {
            let view = spec.build(1, window, cx);
            cx.new(|_| ui::PanelRoot::new(view))
        })
        .expect("cannot open panel window");
        // 名前、選ぶ項目、順に押す位置。`flick` は、コントローラを左へ回してから、離す前に撮る。
        let globe = at(0.75, 0.5);
        let mut steps = vec![
            ("kana", 0, vec![]),
            ("flick", 0, vec![at(3.75, 2.875)]),
            ("digits", 0, vec![at(0.75, 4.125)]),
            ("latin", 0, vec![at(0.75, 5.375)]),
            ("shift", 0, vec![at(0.5, 4.125)]),
            ("list", 0, vec![globe]),
            ("hangul", 1, vec![globe, at(1.7, 5.375)]),
            ("pinyin", 2, vec![]),
        ];
        // Linux のエンジンは 12 キーの拼音を受け取らない。字母の分からないハングルと同じ、英字の面になる。
        if !cfg!(windows) {
            steps.pop();
        }
        cx.spawn(async move |cx| {
            for (theme, mode, language) in [
                ("dark", Mode::Dark, i18n::Lang::EN),
                ("light", Mode::Light, i18n::Lang::JA),
            ] {
                cx.update(|cx| {
                    cx.set_global(mode);
                    i18n::set_current(cx, language);
                });
                for (name, item, presses) in &steps {
                    let send = |event: PlatformInput, cx: &mut gpui::AsyncApp| {
                        let sent = cx.update_window(window.into(), |_, window, cx| {
                            window.dispatch_event(event, cx);
                        });
                        sent.unwrap();
                    };
                    let button = MouseButton::Left;
                    let up = |position| MouseUpEvent {
                        position,
                        button,
                        click_count: 1,
                        ..Default::default()
                    };
                    let mut held = None;
                    for &position in presses {
                        let down = MouseDownEvent {
                            position,
                            button,
                            click_count: 1,
                            ..Default::default()
                        };
                        cx.update(|cx| aim(0., cx));
                        send(PlatformInput::MouseDown(down), cx);
                        match *name {
                            "flick" => {
                                cx.update(|cx| aim(20., cx));
                                held = Some(position);
                            }
                            _ => send(PlatformInput::MouseUp(up(position)), cx),
                        }
                        // 次に押す先は、描き直した画面で決まる。
                        for _ in 0..4 {
                            let wait = cx.background_executor().timer(Duration::from_millis(100));
                            wait.await;
                            let _ = cx
                                .update_window(window.into(), |_, window, cx| capture(window, cx));
                        }
                    }
                    cx.update(|cx| {
                        preferences::edit_keyboards(cx, |k| k.select(*item));
                        cx.refresh_windows();
                    });
                    let mut last = None;
                    for _ in 0..5 {
                        let wait = cx.background_executor().timer(Duration::from_millis(100));
                        wait.await;
                        let frame =
                            cx.update_window(window.into(), |_, window, cx| capture(window, cx));
                        last = frame.expect("window is closed").ok();
                    }
                    if let Some(position) = held {
                        send(PlatformInput::MouseUp(up(position)), cx);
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
    for (name, frame) in &shots {
        save(frame, &format!("target/tmp/look-twelve-key-{name}.bmp"));
    }
    for pair in shots.windows(2) {
        assert!(
            pair[0].1.rgba != pair[1].1.rgba,
            "{} changes nothing",
            pair[1].0
        );
    }
}
