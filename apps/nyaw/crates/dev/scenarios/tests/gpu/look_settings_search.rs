//! 見た目の確認用: 設定の検索画面を開く途中、開いた所、検索した結果、見つからないとき、閉じる途中を、ダーク（日本語）と
//! ライト（英語）で実 GPU で描画し、`target/tmp/look-settings-search-*.bmp` に書き出す。

use std::{cell::RefCell, rc::Rc, time::Duration};

use design::{Mode, components, drive, spacing};
use gpui::{
    AppContext, Keystroke, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput, point, px,
};
use settings::Settings;
use ui::{capture, open_panel_window};

const MARGIN: f32 = components::PANEL_MARGIN + spacing::MD + components::BUTTON_HEIGHT / 2.0;

pub fn main() {
    if !crate::common::should_run("look_settings_search") {
        return;
    }
    let shots = Rc::new(RefCell::new(Vec::new()));
    let out = shots.clone();
    ui::application().run(move |cx| {
        design::font::install(cx);
        design::corner::install();
        ui::install(cx);
        // アニメーションを有効にする。
        cx.set_global(design::Motion::default());
        let window = open_panel_window(cx, settings::PX, |_, cx| {
            let view = cx.new(|_| Settings::new(0));
            cx.new(|_| ui::PanelRoot::new(view.into()))
        })
        .expect("cannot open panel window");
        cx.spawn(async move |cx| {
            drive::hold();
            for (theme, mode, language, query) in [
                ("dark", Mode::Dark, i18n::Lang::from_code("ja"), "音"),
                ("light", Mode::Light, i18n::Lang::from_code("en"), "size"),
            ] {
                cx.update(|cx| {
                    cx.set_global(design::Scheme::of(mode));
                    i18n::set_current(cx, language.expect("a language"));
                    cx.refresh_windows();
                });
                let click = |cx: &mut gpui::AsyncApp, x: f32| {
                    let position = point(px(x), px(MARGIN));
                    let button = MouseButton::Left;
                    cx.update_window(window.into(), |_, window, cx| {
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
                let types = |cx: &mut gpui::AsyncApp, text: &str| {
                    for c in text.chars() {
                        let mut key = Keystroke::parse("a").unwrap();
                        key.key = c.to_string();
                        key.key_char = Some(c.to_string());
                        cx.update_window(window.into(), |_, window, cx| {
                            window.dispatch_keystroke(key, cx);
                        })
                        .unwrap();
                    }
                };
                let steps = [
                    "rest", "open1", "open2", "open3", "idle", "found", "empty", "close1",
                    "close2", "closed",
                ];
                for step in steps {
                    match step {
                        // 検索ボタンは、サイドバー（320px）の右端。
                        "open1" => click(
                            cx,
                            components::PANEL_MARGIN + 320.0
                                - spacing::MD
                                - components::BUTTON_HEIGHT / 2.0,
                        ),
                        "found" => types(cx, query),
                        "empty" => types(cx, "zzz"),
                        "close1" => click(cx, MARGIN),
                        _ => {}
                    }
                    // Motion::Page は 300ms。
                    drive::advance(Duration::from_millis(match step {
                        "open1" | "close1" => 115,
                        "open2" | "close2" => 40,
                        "open3" => 40,
                        _ => 1000,
                    }));
                    let mut last = None;
                    for _ in 0..3 {
                        cx.update(|cx| cx.refresh_windows());
                        cx.background_executor()
                            .timer(Duration::from_millis(60))
                            .await;
                        let frame =
                            cx.update_window(window.into(), |_, window, cx| capture(window, cx));
                        last = frame.expect("window is closed").ok();
                    }
                    out.borrow_mut()
                        .push((format!("{theme}-{step}"), last.expect("captured")));
                }
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    for (name, frame) in shots.take() {
        crate::look::save(
            &frame,
            &format!("target/tmp/look-settings-search-{name}.bmp"),
        );
    }
}
