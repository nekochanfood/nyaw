use super::*;
use crate::test_util::*;
use gpui::px;
use kernel::vr::{Hand, Quat, RawController, Vec3, mock::MockBackend};
use kernel::{Device, Kernel, PanelCommand, Pose, Vec2};
use preferences::{Preference, ThemeChoice};

/// 右手で頭（原点）から `to` 方向を照準し、グラブ・解放を60 tick 継続する。
fn hand(kernel: &mut Kernel<MockBackend>, to: Vec3, grab: bool) {
    kernel.subsystems.backend.frame.controllers = vec![RawController {
        hand: Hand::Right,
        profile: "valve/index_controller".into(),
        model: String::new(),
        aim: Pose::new(
            Vec3::ZERO,
            Quat::from_rotation_arc(Vec3::NEG_Z, to.normalize()),
        ),
        inputs: vec![("squeeze/value".into(), if grab { 1.0 } else { 0.0 })],
    }];
    for _ in 0..60 {
        kernel.tick();
    }
}

/// ドック中の画面を手で引き抜き、再び近づけて離すとドック状態の記録（[`docked`]）が追従する。
/// 着脱音は、グラブしたまま抜けた・吸着したときにパネルから鳴る（吸着しては引き抜き直すたびに鳴り、離したときは鳴らない）。
/// まだ描いていない画面を [`dock`] で装着したとき（開いたばかりの画面をはめる）は鳴らない。
#[gpui::test]
fn pulling_a_screen_off_by_hand_and_docking_it_again_updates_docked(cx: &mut TestAppContext) {
    cx.update(crate::install);
    let mut kernel = Kernel::with_backend(MockBackend::default(), Default::default());
    let at = |y: f32| Pose::new(Vec3::new(0.0, y, -1.0), Quat::IDENTITY);
    let bar = kernel
        .add_panel("bar", at(-0.3), Vec2::new(1.0, 0.1), (1000, 100))
        .unwrap();
    let screen = kernel
        .add_panel("screen", at(0.0), Vec2::new(0.4, 0.3), (400, 300))
        .unwrap();
    kernel.apply(screen, PanelCommand::Animated(false));
    kernel.apply(screen, PanelCommand::Dockable(true));
    // ドック状態の記録と、反映前に画面へキューイングされた着脱音（掴んだ音・離した音は除く）。
    let sync = |kernel: &mut Kernel<MockBackend>, cx: &mut TestAppContext| {
        cx.update(|cx| {
            // 先にバーを反映すると、着脱の記録が更新され、画面への着脱音がキューイングされる。
            sync_panel(kernel, bar, cx);
            let queued = cx.default_global::<PanelControl>().panels[&screen]
                .commands
                .clone();
            let sounds: Vec<_> = queued
                .iter()
                .filter(|c| {
                    matches!(c, PanelCommand::Play(kernel::audio::Sound::Wav(w), _)
                        if *w == DOCK_SOUND || *w == UNDOCK_SOUND)
                })
                .cloned()
                .collect();
            // 着脱音には、グラブしている手の振動が続く。
            for sound in &sounds {
                let docked =
                    *sound == PanelCommand::Play(kernel::audio::Sound::Wav(DOCK_SOUND), false);
                let at = queued.iter().position(|c| c == sound).unwrap();
                let felt = cue::vibrate_attach(docked, Hand::Right, cx);
                assert_eq!(queued.get(at + 1), felt.as_ref());
            }
            sync_panel(kernel, screen, cx);
            (docked(cx), sounds)
        })
    };
    let sound = |wav| vec![PanelCommand::Play(kernel::audio::Sound::Wav(wav), false)];
    cx.update(|cx| {
        offer_dock(bar, 0.0, cx);
        dock(screen, cx);
    });
    assert_eq!(sync(&mut kernel, cx), (Some(screen), vec![]));
    kernel.tick();
    let slot = kernel.panel(screen).pose.position;
    let away = slot + Vec3::X * 0.5;
    hand(&mut kernel, slot, true);
    assert_eq!(sync(&mut kernel, cx), (Some(screen), vec![]), "掴んだだけ");
    hand(&mut kernel, away, true);
    assert_eq!(kernel.panel(screen).parent, None);
    assert_eq!(sync(&mut kernel, cx), (None, sound(UNDOCK_SOUND)));
    // グラブしたまま吸着させると鳴り、そのまま引き抜き直すとまた鳴る（記録は離すまで変わらない）。
    hand(&mut kernel, slot, true);
    assert_eq!(sync(&mut kernel, cx), (None, sound(DOCK_SOUND)));
    hand(&mut kernel, away, true);
    assert_eq!(sync(&mut kernel, cx), (None, sound(UNDOCK_SOUND)));
    hand(&mut kernel, away, false);
    assert_eq!(sync(&mut kernel, cx), (None, vec![]));
    hand(&mut kernel, away, true);
    assert_eq!(sync(&mut kernel, cx), (None, vec![]), "掴み直しただけ");
    hand(&mut kernel, slot, true);
    assert_eq!(sync(&mut kernel, cx), (None, sound(DOCK_SOUND)));
    // 離すとドッキングされるが、音は吸着したときに鳴らしたので鳴らさない。
    hand(&mut kernel, slot, false);
    assert_eq!(kernel.panel(screen).parent.map(|p| p.panel), Some(bar));
    assert_eq!(sync(&mut kernel, cx), (Some(screen), vec![]));
}

/// 独立した画面を、バーのボタンで呼び戻す（[`dock`]）と、手やメニューではめたときと同じく装着音がその画面から鳴る。
/// ドッキングを解除して隠していた画面を出し直すとき（バーのボタンによる画面の切り替え）は鳴らない。
#[gpui::test]
fn calling_a_free_screen_back_to_the_dock_plays_the_dock_sound(cx: &mut TestAppContext) {
    cx.update(crate::install);
    let mut kernel = Kernel::with_backend(MockBackend::default(), Default::default());
    let at = |y: f32| Pose::new(Vec3::new(0.0, y, -1.0), Quat::IDENTITY);
    let bar = kernel
        .add_panel("bar", at(-0.3), Vec2::new(1.0, 0.1), (1000, 100))
        .unwrap();
    let screen = kernel
        .add_panel("screen", at(0.0), Vec2::new(0.4, 0.3), (400, 300))
        .unwrap();
    kernel.apply(screen, PanelCommand::Animated(false));
    kernel.apply(screen, PanelCommand::Dockable(true));
    // 要求を反映し、そこで起きた着脱を受け取るまで2回反映して、画面へキューイングされた着脱音を返す。
    let sync = |kernel: &mut Kernel<MockBackend>, cx: &mut TestAppContext| {
        cx.update(|cx| {
            let mut sounds = Vec::new();
            for _ in 0..2 {
                sync_panel(kernel, bar, cx);
                let queued = &cx.default_global::<PanelControl>().panels[&screen].commands;
                sounds.extend(queued.iter().filter_map(|c| match c {
                    PanelCommand::Play(kernel::audio::Sound::Wav(w), _)
                        if *w == DOCK_SOUND || *w == UNDOCK_SOUND =>
                    {
                        Some(*w)
                    }
                    _ => None,
                }));
                sync_panel(kernel, screen, cx);
            }
            sounds
        })
    };
    cx.update(|cx| {
        offer_dock(bar, 0.0, cx);
        dock(screen, cx);
    });
    assert!(sync(&mut kernel, cx).is_empty(), "描いていない画面");
    kernel.submit(screen, 1, 1, &[255; 4]);
    cx.update(|cx| undock(screen, cx));
    assert!(
        sync(&mut kernel, cx).is_empty(),
        "取り外しは呼んだ側が鳴らす"
    );
    cx.update(|cx| dock(screen, cx));
    assert_eq!(sync(&mut kernel, cx), vec![DOCK_SOUND]);
    assert_eq!(cx.update(|cx| docked(cx)), Some(screen));
    // 隠してからドッキング解除し、ドッキングし直してから出す（バーのボタンで出し直す）ときは鳴らない。
    cx.update(|cx| {
        command(screen, PanelCommand::Hide(true), cx);
        undock(screen, cx);
    });
    assert!(sync(&mut kernel, cx).is_empty());
    cx.update(|cx| {
        dock(screen, cx);
        command(screen, PanelCommand::Hide(false), cx);
    });
    assert!(sync(&mut kernel, cx).is_empty());
}

/// パネルを掴むと掴んだ音が、離すと離した音がそのパネルから鳴り、掴んだ手が振動する。掴み続けている間は何も起きない。
#[gpui::test]
fn grabbing_and_releasing_a_panel_plays_its_sounds(cx: &mut TestAppContext) {
    cx.update(crate::install);
    let mut kernel = Kernel::with_backend(MockBackend::default(), Default::default());
    let ahead = Vec3::new(0.0, 0.0, -1.0);
    let pose = Pose::new(ahead, Quat::IDENTITY);
    let panel = kernel
        .add_panel("panel", pose, Vec2::new(0.4, 0.3), (400, 300))
        .unwrap();
    kernel.apply(panel, PanelCommand::Animated(false));
    // 反映した後、次のフレームへ向けてキューイングされた操作。
    let sync = |kernel: &mut Kernel<MockBackend>, cx: &mut TestAppContext| {
        cx.update(|cx| {
            sync_panel(kernel, panel, cx);
            let ctl = cx.default_global::<PanelControl>();
            std::mem::take(&mut ctl.panels.get_mut(&panel).unwrap().commands)
        })
    };
    let sound = |wav, cue, cx: &mut TestAppContext| {
        let play = PanelCommand::Play(kernel::audio::Sound::Wav(wav), false);
        vec![
            play,
            cx.update(|cx| vibrate(cue, 1., Hand::Right, cx)).unwrap(),
        ]
    };
    assert_eq!(sync(&mut kernel, cx), vec![]);
    hand(&mut kernel, ahead, true);
    assert!(kernel.status(panel).grabbed);
    assert_eq!(sync(&mut kernel, cx), sound(HOLD_SOUND, Cue::Grab, cx));
    hand(&mut kernel, ahead, true);
    assert_eq!(sync(&mut kernel, cx), vec![]);
    hand(&mut kernel, ahead, false);
    assert_eq!(
        sync(&mut kernel, cx),
        sound(RELEASE_SOUND, Cue::Release, cx)
    );
}

/// 手に付けると、その手が振動し、外すともう一度振動する。開いたときから付いているパネルでは振動しない。
#[gpui::test]
fn attaching_a_panel_to_a_hand_vibrates_that_hand(cx: &mut TestAppContext) {
    cx.update(crate::install);
    let mut kernel = Kernel::with_backend(MockBackend::default(), Default::default());
    let left = PanelCommand::Attach(Device::Controller(Hand::Left), Pose::IDENTITY);
    let mut panel = || {
        kernel
            .add_panel("panel", Pose::IDENTITY, Vec2::ONE, (100, 100))
            .unwrap()
    };
    let (watch, panel) = (panel(), panel());
    kernel.apply(watch, left.clone());
    let sync = |kernel: &mut Kernel<MockBackend>, panel, cx: &mut TestAppContext| {
        cx.update(|cx| {
            sync_panel(kernel, panel, cx);
            let ctl = cx.default_global::<PanelControl>();
            std::mem::take(&mut ctl.panels.get_mut(&panel).unwrap().commands)
        })
    };
    let felt = |attached, cx: &mut TestAppContext| {
        let vibrate = cx.update(|cx| cue::vibrate_attach(attached, Hand::Left, cx));
        vec![vibrate.unwrap()]
    };
    assert_eq!(sync(&mut kernel, watch, cx), vec![]);
    assert_eq!(sync(&mut kernel, panel, cx), vec![]);
    kernel.apply(panel, left);
    assert_eq!(sync(&mut kernel, panel, cx), felt(true, cx));
    assert_eq!(sync(&mut kernel, panel, cx), vec![], "付いたまま");
    kernel.apply(panel, PanelCommand::Detach);
    assert_eq!(sync(&mut kernel, panel, cx), felt(false, cx));
}

/// フレーム同期は、テーマとパーソナルカラーの設定を全画面に反映する。
#[gpui::test]
fn sync_panel_applies_the_theme(cx: &mut TestAppContext) {
    cx.update(crate::install);
    let mut kernel = Kernel::with_backend(MockBackend::default(), Default::default());
    let panel = kernel
        .add_panel("t", Pose::IDENTITY, Vec2::ONE, (800, 600))
        .unwrap();
    cx.update(|cx| {
        sync_panel(&mut kernel, panel, cx);
        assert_eq!(Theme::current(cx), Theme::DARK);
        preferences::set(Preference::Theme(ThemeChoice::Light), cx);
        sync_panel(&mut kernel, panel, cx);
        assert_eq!(Theme::current(cx), Theme::LIGHT, "every screen follows");
        let color = preferences::PersonalColor {
            lightness: 0.87,
            chroma: 0.18,
            hue: 95.0,
        };
        preferences::set(Preference::PersonalColor(color), cx);
        sync_panel(&mut kernel, panel, cx);
        let yellow = design::Accent::new(0.87, 0.18, 95.0);
        let now = Theme::current(cx);
        assert_eq!(now, Theme::with(design::Mode::Light, yellow));
        assert_eq!(
            now.on_accent,
            design::scale::BLACK,
            "dark text on a light fill"
        );
    });
}

/// 閉じるボタンは、ほかのボタンと同じく押したときにクリック音を押した位置から鳴らし、離すとキーボードを閉じる。
/// 音は全体設定のタップ音に従う（オフなら鳴らさずに閉じる）。
#[gpui::test]
fn the_close_button_clicks_like_other_buttons(cx: &mut TestAppContext) {
    use gpui::{
        Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput,
    };
    cx.update(crate::install);
    let (_, cx) = cx.add_window_view(|window, cx| {
        keyboard::show_keyboard(0, keyboard::KeyboardMode::Persistent, cx);
        let spec = cx.default_global::<PanelControl>().spawns.pop().unwrap();
        PanelRoot::new(spec.build(1, window, cx))
    });
    cx.simulate_resize(gpui::size(px(2400.), px(1200.)));
    cx.run_until_parked();
    let at = cx.debug_bounds("close-keyboard").unwrap().center();
    // 入力を1つ配送し、キーボードのパネル（1）への操作要求を返す。
    let send = |cx: &mut gpui::VisualTestContext, input: PlatformInput| {
        // 同じ種類の音は続けて鳴らさない（`Cue::min_gap`）ため、その間隔分だけ時計を進めてから操作する。
        design::drive::advance(std::time::Duration::from_millis(100));
        let sent = cx.update(|window, cx| {
            dispatch_input(1, kernel::vr::Hand::Right, input, window, cx);
            let control = cx.global_mut::<PanelControl>();
            std::mem::take(&mut control.panels.entry(1).or_default().commands)
        });
        cx.run_until_parked();
        sent
    };
    let press = |pressed: bool| {
        let (button, modifiers) = (MouseButton::Left, Modifiers::none());
        if pressed {
            PlatformInput::MouseDown(MouseDownEvent {
                button,
                position: at,
                modifiers,
                click_count: 1,
                first_mouse: false,
            })
        } else {
            PlatformInput::MouseUp(MouseUpEvent {
                button,
                position: at,
                modifiers,
                click_count: 1,
            })
        }
    };
    let click: &[u8] = include_bytes!("../../assets/pointer/click.wav");
    for tap_sound in [true, false] {
        cx.update(|_, cx| {
            cx.default_global::<preferences::State>().current.tap_sound = tap_sound;
        });
        send(
            cx,
            PlatformInput::MouseMove(MouseMoveEvent {
                position: at,
                pressed_button: None,
                modifiers: Modifiers::none(),
            }),
        );
        let down = send(cx, press(true));
        let clicked = down.iter().any(|command| {
            matches!(command, PanelCommand::PlayAt { sound: kernel::audio::Sound::Wav(wav), at: from, .. }
                if *wav == click
                    && (from.x - f32::from(at.x)).abs() < 0.01
                    && (from.y - f32::from(at.y)).abs() < 0.01)
        });
        assert_eq!(clicked, tap_sound, "{down:?}");
        assert!(
            !down.contains(&PanelCommand::Close),
            "押しただけでは閉じない"
        );
        let up = send(cx, press(false));
        assert!(up.contains(&PanelCommand::Close), "{up:?}");
    }
}
