//! 部品の効果音要求（`design::cue`）を、パネルのスピーカーと、操作した手のコントローラーの振動へ転送する。種類ごとの音と振動は
//! ここで一元管理する。

use std::time::Duration;

use design::cue::{Cue, TICKS};
use gpui::{App, Window};
use kernel::{
    PanelCommand, PanelId, Vec2,
    audio::Sound,
    vr::{Hand, Haptic},
};
use preferences::{Haptics, Preferences};

use crate::nyaw::{HOLD_SOUND, RELEASE_SOUND};

/// スライダーの刻み音（QR コードリーダーの枠の伸び縮みにも使う）と、その音量。素材はほかの効果音より大きい
/// （ピーク −1.8 dBFS）ので、クリック音とホバー音の間まで下げる。
pub const TICK_SOUND: &[u8] = include_bytes!("../assets/slider/tick.wav");
pub const TICK_VOLUME: f32 = 0.12;

/// 音の周波数に対する、振動の周波数の比。音程が揃うように音と同じ周波数にしたいが、350〜900Hz の効果音はコントローラーの振動子が
/// 出しにくく、指でも感じにくいので、1オクターブ下げる。
const HAPTIC_RATIO: f32 = 0.5;

/// 効果音の種類に対応する音声データ、再生速度（1.0 = 等速）、音量（1.0 = 素材のまま）。
fn sound(cue: Cue) -> Option<(&'static [u8], f32, f32)> {
    Some(match cue {
        Cue::Touch => return None,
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
    })
}

/// 効果音の種類に対応する、強さの設定が最大のときの振動。`pitch` は音の再生速度で、周波数も同じだけ変える。
fn haptic(cue: Cue, pitch: f32) -> Haptic {
    // 素材の周波数（Hz。スペクトルが最大になる所）、強さ、長さ（ms。素材が −20 dB に下がるまでと同じくらい）。
    let (sound, amplitude, duration) = match cue {
        Cue::Hover => (459., 0.4, 12),
        // 音を伴わない部品も、クリックに揃える。
        Cue::Click | Cue::Touch => (441., 1., 20),
        Cue::Grab => (430., 1., 20),
        Cue::Release => (356., 0.7, 17),
        Cue::Tick(_) => (655., 0.7, 15),
    };
    Haptic {
        frequency: sound * pitch * HAPTIC_RATIO,
        amplitude,
        duration: Duration::from_millis(duration),
    }
}

/// `cue` に合わせて `hand` のコントローラーを振動させる要求。`pitch` は、同時に鳴らす音の再生速度（1.0 = 等速）。
/// 全体設定で止めている種類は `None`。
pub fn vibrate(cue: Cue, pitch: f32, hand: Hand, cx: &App) -> Option<PanelCommand> {
    let on = match preferences::get(cx).haptics {
        Haptics::Off => false,
        Haptics::Minimal => !matches!(cue, Cue::Tick(_)),
        Haptics::On => true,
    };
    on.then(|| scaled(haptic(cue, pitch), hand, cx)).flatten()
}

/// パネルがドックか手に付いた（`attached` が `true`）・離れたのに合わせて、`hand` のコントローラーを振動させる要求。
pub(crate) fn vibrate_attach(attached: bool, hand: Hand, cx: &App) -> Option<PanelCommand> {
    // 装着音と取り外し音は高いので（1844Hz と 2732Hz）、3オクターブ下げる。
    let (frequency, amplitude, duration) = if attached {
        (1844. / 8., 1., 20)
    } else {
        (2732. / 8., 0.7, 30)
    };
    let haptic = Haptic {
        frequency,
        amplitude,
        duration: Duration::from_millis(duration),
    };
    let on = preferences::get(cx).haptics == Haptics::On;
    on.then(|| scaled(haptic, hand, cx)).flatten()
}

/// 全体設定の強さを掛ける。強さが0なら `None`。
fn scaled(haptic: Haptic, hand: Hand, cx: &App) -> Option<PanelCommand> {
    let strength = preferences::get(cx).haptics_strength;
    let amplitude = haptic.amplitude * strength;
    (strength > 0.).then_some(PanelCommand::Vibrate(
        hand,
        Haptic {
            amplitude,
            ..haptic
        },
    ))
}

/// 最後にボタンを押した手。ボタンやメニューでドックに付けた・外したときに振動させる。
pub(crate) struct LastClick(pub Hand);

impl gpui::Global for LastClick {}

/// 全体設定（タップ音・ホバー音）に基づく有効判定。
fn enabled(cue: Cue, preferences: &Preferences) -> bool {
    match cue {
        Cue::Hover => preferences.hover_sound,
        Cue::Click | Cue::Touch | Cue::Grab | Cue::Release | Cue::Tick(_) => preferences.tap_sound,
    }
}

/// `hand` の入力配送直後に呼び出す。`window` 宛ての効果音要求を、ポインター位置を音源とする再生と `hand` の振動として、`panel` の
/// 操作要求にキューイングする。全体設定で無効化されている種類は破棄する。
pub(crate) fn flush(panel: PanelId, hand: Hand, window: &Window, cx: &mut App) {
    let preferences = preferences::get(cx);
    for (cue, at) in design::cue::take(window, cx) {
        if cue == Cue::Click {
            cx.set_global(LastClick(hand));
        }
        let sound = sound(cue);
        let pitch = sound.map_or(1., |(_, pitch, _)| pitch);
        let play = sound
            .filter(|_| enabled(cue, &preferences))
            .map(|(wav, pitch, volume)| PanelCommand::PlayAt {
                sound: Sound::Wav(wav),
                at: Vec2::new(f32::from(at.x), f32::from(at.y)),
                pitch,
                volume,
            });
        let vibrate = vibrate(cue, pitch, hand, cx);
        crate::commands(panel, play.into_iter().chain(vibrate), cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PanelControl;

    /// 振動の周波数は音の高さに比例する。刻みは目盛りが高いほど高く、両端の比は音と同じ1オクターブ。
    #[test]
    fn haptics_follow_the_pitch_of_the_sound() {
        let frequency = |step| {
            let cue = Cue::Tick(step);
            haptic(cue, sound(cue).unwrap().1).frequency
        };
        assert!((frequency(TICKS / 2) - 655. * HAPTIC_RATIO).abs() < 1e-3);
        assert!((frequency(TICKS) / frequency(0) - 2.).abs() < 1e-3);
        assert!((0..TICKS).all(|step| frequency(step) < frequency(step + 1)));
    }

    /// 最小では刻みと着脱だけを止め、オフでは何も振動させない。効果音の設定には左右されない。
    #[gpui::test]
    fn haptics_follow_their_setting(cx: &mut gpui::TestAppContext) {
        let cues = [
            Cue::Hover,
            Cue::Click,
            Cue::Touch,
            Cue::Grab,
            Cue::Release,
            Cue::Tick(3),
        ];
        let on = |haptics| {
            cx.update(|cx| {
                cx.default_global::<preferences::State>().current = Preferences {
                    haptics,
                    tap_sound: false,
                    hover_sound: false,
                    ..Preferences::default()
                };
                let cues = cues.map(|cue| vibrate(cue, 1., Hand::Left, cx).is_some());
                (cues, vibrate_attach(true, Hand::Left, cx).is_some())
            })
        };
        assert_eq!(on(Haptics::On), ([true; 6], true));
        let minimal = cues.map(|cue| cue != Cue::Tick(3));
        assert_eq!(on(Haptics::Minimal), (minimal, false));
        assert_eq!(on(Haptics::Off), ([false; 6], false));
    }

    /// 強さは設定に比例し、0では振動させない。
    #[gpui::test]
    fn haptics_scale_with_their_strength(cx: &mut gpui::TestAppContext) {
        let amplitude = |strength| {
            cx.update(|cx| {
                cx.default_global::<preferences::State>()
                    .current
                    .haptics_strength = strength;
                match vibrate(Cue::Click, 1., Hand::Left, cx) {
                    Some(PanelCommand::Vibrate(_, haptic)) => Some(haptic.amplitude),
                    None => None,
                    other => panic!("{other:?}"),
                }
            })
        };
        assert_eq!(amplitude(1.), Some(1.));
        assert_eq!(amplitude(0.5), Some(0.5));
        assert_eq!(amplitude(0.), None);
    }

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
    /// その手のレーザーを隠すよう要求する。指のスライドでも同じ音が鳴る。どの音でも、操作した手が同じ高さで振動する。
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
                let (mut played, mut felt, mut hid) = (Vec::new(), Vec::new(), false);
                for command in std::mem::take(&mut state.or_default().commands) {
                    match command {
                        PanelCommand::PlayAt {
                            sound: Sound::Wav(wav),
                            pitch,
                            volume,
                            ..
                        } => played.push((wav, pitch, volume)),
                        PanelCommand::Vibrate(Hand::Right, haptic) => felt.push(haptic.frequency),
                        PanelCommand::HideLaser(Hand::Right) => hid = true,
                        other => panic!("{other:?}"),
                    }
                }
                assert_eq!(felt.len(), played.len(), "音ごとに1回振動する");
                for ((wav, pitch, _), felt) in played.iter().zip(felt) {
                    if *wav == TICK_SOUND {
                        assert_eq!(felt, haptic(Cue::Tick(0), *pitch).frequency);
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
        let sound = |c: Cue| sound(c).unwrap();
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
                let commands = std::mem::take(&mut state.commands);
                let played = |c: &&PanelCommand| matches!(c, PanelCommand::PlayAt { .. });
                commands.iter().filter(played).count()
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
