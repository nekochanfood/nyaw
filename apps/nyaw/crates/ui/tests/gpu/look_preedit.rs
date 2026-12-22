//! 見た目の確認用: nyaw の入力欄で変換していないとき（カーソルだけ）、変換の前（カーソルが途中にある）、変換した直後、
//! 候補の一覧を開いた後、カーソルを戻して前の部分だけを変換しているところ（Rime）の 5 つの状態で、ダークとライトで実 GPU で
//! 描画し、`target/tmp/look-preedit-*.bmp` に書き出す。状態ごとに絵が変わることだけを検査する。

use std::{cell::RefCell, rc::Rc, time::Duration};

use design::Mode;
use gpui::{AppContext, FocusHandle, IntoElement, ParentElement, Render, Styled, div, px, rgba};
use kernel::subsystems::ime::{Command, Engine, Event, Segment, State, Update};
use preferences::{KeyboardForm, LanguageKeyboard};
use ui::{PanelControl, Shell, capture, keyboard, open_panel_window};

use crate::look::save;

/// 1 つの入力欄。
struct Field(FocusHandle);

impl Render for Field {
    fn render(&mut self, _: &mut gpui::Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let theme = design::Theme::current(cx);
        div()
            .size_full()
            .p(px(24.))
            .bg(rgba(theme.background))
            .text_color(rgba(theme.neutral_text))
            .text_size(px(28.))
            .child(
                div()
                    .p(px(16.))
                    .rounded(px(12.))
                    .bg(rgba(theme.card))
                    .flex()
                    .child(keyboard::field_text("メモ: ", "", Some(&self.0))),
            )
    }
}

fn segment(text: &str, focused: bool) -> Segment {
    Segment {
        text: text.into(),
        focused,
    }
}

/// 撮る状態の名前と、変換の状態。
fn states() -> Vec<(&'static str, State)> {
    let typed = "きょうはいいてんきですね";
    vec![
        ("idle", State::default()),
        (
            "typing",
            State {
                preedit: vec![segment(typed, false)],
                candidates: vec!["今日はいい天気ですね".into()],
                cursor: Some(typed.len() - "すね".len()),
                listing: true,
                ..State::default()
            },
        ),
        (
            "converted",
            State {
                preedit: vec![segment("今日は", true), segment("いい天気ですね", false)],
                candidates: vec!["今日は".into(), "きょうは".into()],
                selected: Some(0),
                listing: false,
                ..State::default()
            },
        ),
        (
            "listing",
            State {
                preedit: vec![segment("今日は", false), segment("良い天気ですね", true)],
                candidates: vec!["いい天気ですね".into(), "良い天気ですね".into()],
                selected: Some(1),
                listing: true,
                ..State::default()
            },
        ),
        (
            "partly",
            State {
                preedit: vec![segment("wo", true), segment("men", false)],
                candidates: vec!["我".into(), "喔".into()],
                selected: Some(0),
                cursor: Some("wo".len()),
                listing: true,
                ..State::default()
            },
        ),
    ]
}

pub fn main() {
    if !crate::common::should_run("look_preedit") {
        return;
    }
    let shots = Rc::new(RefCell::new(Vec::new()));
    let out = shots.clone();
    ui::application().run(move |cx| {
        ui::install(cx);
        design::font::install(cx);
        design::corner::install();
        preferences::edit_keyboards(cx, |k| {
            let mozc = LanguageKeyboard {
                language: "ja".into(),
                engine: Some("mozc".into()),
                form: KeyboardForm::Xkb {
                    layout: "jp".into(),
                    variant: String::new(),
                },
            };
            *k = k.clone().with([mozc]);
        });
        let engine = Engine {
            letters: "",
            id: "mozc".into(),
            name: "Mozc".into(),
            language: "ja".into(),
        };
        ui::Nyaw.ime_event(Event::Engines(vec![engine]), cx);
        let window = open_panel_window(cx, (900, 140), |_, cx| {
            cx.new(|cx| Field(cx.focus_handle()))
        })
        .expect("cannot open panel window");
        // 欄を選ぶと、変換を始める依頼が出る。エンジンの返事は、その入力に宛てて届ける。
        let focus = window.read(cx).unwrap().0.clone();
        let window: gpui::AnyWindowHandle = window.into();
        let session = cx
            .update_window(window, |_, window, cx| {
                keyboard::focus_input(0, &focus, window, cx);
                let requests = std::mem::take(&mut cx.default_global::<PanelControl>().requests);
                requests.into_iter().rev().find_map(|r| match r {
                    kernel::Request::Ime(Command::Begin { session, .. }) => Some(session),
                    _ => None,
                })
            })
            .unwrap()
            .expect("the engine did not start");
        cx.spawn(async move |cx| {
            for (theme, mode) in [("dark", Mode::Dark), ("light", Mode::Light)] {
                for (name, state) in states() {
                    cx.update(|cx| {
                        cx.set_global(design::Scheme::of(mode));
                        let update = Update {
                            session,
                            state,
                            ..Update::default()
                        };
                        ui::Nyaw.ime_event(Event::Update(update), cx);
                        cx.refresh_windows();
                    });
                    let mut last = None;
                    for _ in 0..5 {
                        cx.background_executor()
                            .timer(Duration::from_millis(100))
                            .await;
                        let frame = cx.update_window(window, |_, window, cx| capture(window, cx));
                        last = frame.expect("window is closed").ok();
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
        save(frame, &format!("target/tmp/look-preedit-{name}.bmp"));
    }
    for theme in shots.chunks(5) {
        for pair in theme.windows(2) {
            assert!(
                pair[0].1.rgba != pair[1].1.rgba,
                "{} looks like {}",
                pair[1].0,
                pair[0].0
            );
        }
    }
}
