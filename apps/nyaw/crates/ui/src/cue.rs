//! 部品の効果音要求（`design::cue`）をパネルのスピーカーへ転送する。種類ごとの音はここで一元管理する。

use design::cue::{Cue, TICKS};
use gpui::{App, Window};
use kernel::{PanelCommand, PanelId, Vec2, audio::Sound};
use preferences::Preferences;

use crate::{
    PanelControl,
    nyaw::{HOLD_SOUND, RELEASE_SOUND},
};

/// スライダーの刻み音（QR コードリーダーの枠の伸び縮みにも使う）と、その音量。素材はほかの効果音より大きい
/// （ピーク −1.8 dBFS）ので、クリック音とホバー音の間まで下げる。
pub const TICK_SOUND: &[u8] = include_bytes!("../assets/slider/tick.wav");
pub const TICK_VOLUME: f32 = 0.12;

/// 効果音の種類に対応する音声データ、再生速度（1.0 = 等速）、音量（1.0 = 素材のまま）。
fn sound(cue: Cue) -> (&'static [u8], f32, f32) {
    match cue {
        Cue::Hover => (include_bytes!("../assets/pointer/hover.wav"), 1., 1.),
        Cue::Click => (include_bytes!("../assets/pointer/click.wav"), 1., 1.),
        // つまみはパネルを掴む・離す音を使う。
        Cue::Grab => (HOLD_SOUND, 1., 1.),
        Cue::Release => (RELEASE_SOUND, 1., 1.),
        // 目盛りが高いほど高い音（中央が等速、両端で半オクターブずつ）。
        Cue::Tick(step) => (
            TICK_SOUND,
            (f32::from(step) / f32::from(TICKS) - 0.5).exp2(),
            TICK_VOLUME,
        ),
    }
}

/// 全体設定（タップ音・ホバー音）に基づく有効判定。
fn enabled(cue: Cue, preferences: &Preferences) -> bool {
    match cue {
        Cue::Hover => preferences.hover_sound,
        Cue::Click | Cue::Grab | Cue::Release | Cue::Tick(_) => preferences.tap_sound,
    }
}

/// 入力配送直後に呼び出す。`window` 宛ての効果音要求を、ポインター位置を音源として `panel` の操作要求にキューイングする。
/// 全体設定で無効化されている種類は破棄する。
pub(crate) fn flush(panel: PanelId, window: &Window, cx: &mut App) {
    let preferences = preferences::get(cx);
    let cues = design::cue::take(window, cx);
    let cues = cues
        .into_iter()
        .filter(|(cue, _)| enabled(*cue, &preferences));
    let commands = &mut cx
        .default_global::<PanelControl>()
        .panels
        .entry(panel)
        .or_default()
        .commands;
    commands.extend(cues.map(|(cue, at)| {
        let (wav, pitch, volume) = sound(cue);
        PanelCommand::PlayAt {
            sound: Sound::Wav(wav),
            at: Vec2::new(f32::from(at.x), f32::from(at.y)),
            pitch,
            volume,
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_cue_follows_its_own_setting() {
        let on = Preferences::default();
        assert!(enabled(Cue::Hover, &on) && enabled(Cue::Click, &on));
        let tap_off = Preferences {
            tap_sound: false,
            ..on
        };
        assert!(enabled(Cue::Hover, &tap_off) && !enabled(Cue::Click, &tap_off));
        let hover_off = Preferences {
            hover_sound: false,
            ..on
        };
        assert!(!enabled(Cue::Hover, &hover_off) && enabled(Cue::Click, &hover_off));
    }

    /// スライダー: ハンドルに触れるとホバー音、つかむ・離すでそれぞれの音、目盛りを越えるたびに位置に応じた高さの刻み音。
    /// つかんで動かしている間と離した直後は、ホバー音を繰り返さない。タッチ操作でも長押しを待たずに押下でき、つかんだら
    /// その手のレーザーを隠すよう要求する。指のスライドでも同じ音が鳴る。
    #[gpui::test]
    fn a_slider_sounds_on_touch_grab_ticks_and_release(cx: &mut gpui::TestAppContext) {
        cx.update(crate::install);
        use gpui::{
            Modifiers, MouseButton, MouseMoveEvent, PlatformInput, ScrollDelta, ScrollEvent,
            TouchPhase, div, point, prelude::*, px,
        };
        use kernel::{PointerEvent, PointerMode, vr::Hand};
        struct View(f32);
        impl Render for View {
            fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
                let theme = design::Theme::current(cx);
                let this = cx.entity();
                div()
                    .size_full()
                    .p(px(40.0))
                    .child(design::components::slider(
                        &theme,
                        "s",
                        self.0,
                        move |v, _, cx| {
                            this.update(cx, |s, cx| {
                                s.0 = v;
                                cx.notify()
                            })
                        },
                    ))
            }
        }
        let (_view, cx) = cx.add_window_view(|_, _| View(0.5));
        cx.run_until_parked();
        let at = cx.debug_bounds("s-handle").unwrap().center();
        // 入力を1つ配送して、鳴った `(音, 再生速度, 音量)` と、レーザーを隠すよう要求したかを返す。
        let send = |cx: &mut gpui::VisualTestContext, input: PlatformInput| {
            design::drive::advance(std::time::Duration::from_millis(100));
            let sent = cx.update(|window, cx| {
                crate::dispatch_input(0, Hand::Right, input, window, cx);
                let state = cx.default_global::<PanelControl>().panels.entry(0);
                let (mut played, mut hid) = (Vec::new(), false);
                for command in std::mem::take(&mut state.or_default().commands) {
                    match command {
                        PanelCommand::PlayAt {
                            sound: Sound::Wav(wav),
                            pitch,
                            volume,
                            ..
                        } => played.push((wav, pitch, volume)),
                        PanelCommand::HideLaser(Hand::Right) => hid = true,
                        other => panic!("{other:?}"),
                    }
                }
                (played, hid)
            });
            cx.run_until_parked();
            sent
        };
        let moved = |x: f32, pressed: bool| {
            PlatformInput::MouseMove(MouseMoveEvent {
                position: at + point(px(x), px(0.0)),
                pressed_button: pressed.then_some(MouseButton::Left),
                modifiers: Modifiers::none(),
            })
        };
        let one = |c: Cue| (vec![sound(c)], false);
        let silent = (vec![], false);

        assert_eq!(send(cx, moved(0.0, false)), one(Cue::Hover));
        // 指している間は、タッチ操作の押下が次の移動で届く（長押しを待たない）。
        let mut bridges = std::collections::HashMap::new();
        bridges.insert((0, Hand::Right), crate::PointerBridge::default());
        cx.update(|_, cx| crate::sync_press(&mut bridges, cx));
        let bridge = bridges.get_mut(&(0, Hand::Right)).unwrap();
        let pos = Vec2::new(at.x.into(), at.y.into());
        assert!(
            bridge
                .translate(PointerEvent::Down { pos }, PointerMode::Touch)
                .is_empty()
        );
        let mut down = bridge.translate(PointerEvent::Move { pos }, PointerMode::Touch);
        // 押下位置への移動は直前の移動と同じなので、押下と現在位置への移動だけが届く。
        down.retain(|i| matches!(i, PlatformInput::MouseDown(_)));
        assert_eq!(
            send(cx, down.remove(0)),
            (vec![sound(Cue::Grab)], true),
            "つかむ音とレーザーを隠す依頼"
        );

        // 移動幅は約 167.6px で、18px は値約 0.11 = 目盛り2つ。ポインターが先に行ってもホバー音は鳴らない。
        assert_eq!(send(cx, moved(18.0, true)), one(Cue::Tick(12)));
        assert_eq!(send(cx, moved(19.0, true)), silent, "同じ目盛りの中");
        assert_eq!(send(cx, moved(900.0, true)), one(Cue::Tick(TICKS)));
        assert_eq!(send(cx, moved(0.0, true)), one(Cue::Tick(10)));
        let mut up = bridge.translate(PointerEvent::Up { pos }, PointerMode::Touch);
        assert_eq!(send(cx, up.remove(0)), one(Cue::Release));
        assert_eq!(send(cx, moved(1.0, false)), silent, "ハンドルに乗ったまま");
        assert!(sound(Cue::Tick(0)).1 < 1.0 && sound(Cue::Tick(TICKS)).1 > 1.0);

        // 外へ移ると、長押し待ちに戻る。
        assert_eq!(send(cx, moved(0.0, false)), silent);
        send(
            cx,
            PlatformInput::MouseMove(MouseMoveEvent {
                position: at + point(px(0.0), px(100.0)),
                pressed_button: None,
                modifiers: Modifiers::none(),
            }),
        );
        cx.update(|_, cx| crate::sync_press(&mut bridges, cx));
        assert!(!bridges[&(0, Hand::Right)].immediate);

        let slide = |dx: f32, touch_phase| {
            PlatformInput::Scroll(ScrollEvent {
                position: at,
                delta: ScrollDelta::Pixels(point(px(dx), px(0.0))),
                modifiers: Modifiers::none(),
                touch_phase,
                source: Default::default(),
            })
        };
        let started = send(cx, slide(18.0, TouchPhase::Started));
        assert_eq!(
            started,
            (vec![sound(Cue::Grab), sound(Cue::Tick(12))], false)
        );
        assert_eq!(send(cx, slide(0.0, TouchPhase::Ended)), one(Cue::Release));
    }

    /// 押下可能なカード内のボタンは、ポインター進入時に1回だけ鳴る（ポインターの移動を続けても再発音しない）。
    /// カードの背景へ戻ると、カードのホバー音が再度鳴る。
    #[gpui::test]
    fn a_button_inside_a_card_sounds_once_per_entry(cx: &mut gpui::TestAppContext) {
        cx.update(crate::install);
        use design::components::{self, Variant};
        use gpui::{MouseMoveEvent, PlatformInput, div, point, prelude::*, px};
        struct Nested;
        impl Render for Nested {
            fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
                let theme = design::Theme::current(cx);
                div().size_full().child(
                    components::tile(&theme, "card")
                        .w(px(320.0))
                        .h(px(240.0))
                        .child(components::button(&theme, "inner", "OK", Variant::Default)),
                )
            }
        }
        let (_view, cx) = cx.add_window_view(|_, _| Nested);
        cx.run_until_parked();
        let card = cx.debug_bounds("card").unwrap();
        let inner = cx.debug_bounds("inner").unwrap().center();
        let hovers = |cx: &mut gpui::VisualTestContext, at: gpui::Point<gpui::Pixels>| {
            // 同一種類の音は連続再生しない（`Cue::min_gap`）ため、その間隔分だけ時計を進めてから操作する。
            design::drive::advance(std::time::Duration::from_millis(100));
            cx.update(|window, cx| {
                let input = PlatformInput::MouseMove(MouseMoveEvent {
                    position: at,
                    pressed_button: None,
                    modifiers: Default::default(),
                });
                crate::dispatch_input(0, kernel::vr::Hand::Right, input, window, cx);
                let state = cx
                    .default_global::<PanelControl>()
                    .panels
                    .entry(0)
                    .or_default();
                std::mem::take(&mut state.commands).len()
            })
        };
        let body = card.bottom_right() - point(px(20.0), px(20.0));
        assert_eq!(hovers(cx, body), 1, "カードへ進入");
        assert_eq!(hovers(cx, inner), 1, "内部ボタンへ進入");
        assert_eq!(
            hovers(cx, inner + point(px(2.0), px(0.0))),
            0,
            "ボタン上の移動では再発音しない"
        );
        assert_eq!(hovers(cx, inner + point(px(4.0), px(0.0))), 0);
        assert_eq!(hovers(cx, body), 1, "カード背景へ復帰");
        // スワイプや慣性で要素の方が動いてきても鳴らさず、止まった後の移動で進入として数える。
        let sliding = |cx: &mut gpui::VisualTestContext, on: bool| {
            cx.update(|_, cx| {
                let hands = &mut cx.default_global::<PanelControl>().sliding;
                hands.clear();
                hands.extend(on.then_some((0, kernel::vr::Hand::Right)));
            })
        };
        sliding(cx, true);
        assert_eq!(hovers(cx, inner), 0, "スライド中");
        sliding(cx, false);
        assert_eq!(hovers(cx, inner), 1, "スライド後");
    }
}
