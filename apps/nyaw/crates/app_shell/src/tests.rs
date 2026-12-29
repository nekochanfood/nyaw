use super::*;
use gpui::TestAppContext;

fn wrist(cx: &mut Context<AppShell>) -> AppShell {
    AppShell::new(
        0,
        |f, _| PanelSpec::spawn(f, |_, _, _| gpui::Empty),
        |f, _| PanelSpec::spawn(f, |_, _, _| gpui::Empty),
        cx,
    )
}

/// ダッシュボードは起動時に隠したまま開き、X ボタンを二回押すたびに出す・隠すを繰り返す（閉じない）。
#[gpui::test]
fn double_x_shows_and_hides_the_dashboard_opened_at_startup(cx: &mut TestAppContext) {
    let (wrist, cx) = cx.add_window_view(|_, cx| wrist(cx));
    cx.run_until_parked();
    let press_twice = |cx: &mut gpui::VisualTestContext, n| {
        cx.update(|_, cx| {
            cx.default_global::<PanelControl>()
                .panels
                .entry(0)
                .or_default()
                .status
                .double_press = n
        });
        cx.run_until_parked();
    };
    let take = |cx: &mut gpui::VisualTestContext, id| {
        cx.update(|_, cx| {
            std::mem::take(
                &mut cx
                    .default_global::<PanelControl>()
                    .panels
                    .entry(id)
                    .or_default()
                    .commands,
            )
        })
    };
    // 起動時に隠したまま開いておく（ダッシュボード、通知のトースト、フォーカスモードの HUD）。
    assert_eq!(
        cx.update(|_, cx| cx.global::<PanelControl>().spawns.len()),
        3
    );
    wrist.update(cx, |w, _| w.dashboard = Some(3));
    let set_hidden = |cx: &mut gpui::VisualTestContext, hidden| {
        cx.update(|_, cx| {
            cx.default_global::<PanelControl>()
                .panels
                .entry(3)
                .or_default()
                .status
                .hidden = hidden
        })
    };
    set_hidden(cx, true);
    press_twice(cx, 1);
    assert!(take(cx, 3).contains(&PanelCommand::Hide(false)));
    assert!(take(cx, 0).is_empty(), "音は手首からは鳴らさない");
    set_hidden(cx, false);
    press_twice(cx, 2);
    assert!(take(cx, 3).contains(&PanelCommand::Hide(true)));
    set_hidden(cx, true);
    press_twice(cx, 3);
    assert!(take(cx, 3).contains(&PanelCommand::Hide(false)));
    assert_eq!(wrist.read_with(cx, |w, _| w.dashboard), Some(3));
    assert_eq!(
        cx.update(|_, cx| cx.global::<PanelControl>().spawns.len()),
        3,
        "開き直さない"
    );
}

/// ロックダウン中は X ボタンを二回押してもダッシュボードを出さない（押したことは受け取る）。
#[gpui::test]
fn double_x_does_nothing_in_lockdown(cx: &mut TestAppContext) {
    let (wrist, cx) = cx.add_window_view(|_, cx| wrist(cx));
    cx.run_until_parked();
    wrist.update(cx, |w, _| w.dashboard = Some(3));
    cx.update(|_, cx| {
        let ctl = cx.default_global::<PanelControl>();
        ctl.settings.lockdown = true;
        ctl.panels.entry(3).or_default().status.hidden = true;
        ctl.panels.entry(0).or_default().status.double_press = 1;
    });
    cx.run_until_parked();
    let commands = cx.update(|_, cx| {
        cx.default_global::<PanelControl>()
            .panels
            .entry(3)
            .or_default()
            .commands
            .clone()
    });
    assert!(commands.is_empty(), "{commands:?}");
    assert_eq!(
        cx.update(|_, cx| cx.global::<PanelControl>().spawns.len()),
        3,
        "開かない"
    );
}

/// ロックダウンに入ったとき、出ていたダッシュボードは隠れる（1回だけ。解けても出し直さない）。
#[gpui::test]
fn lockdown_hides_a_visible_dashboard_once(cx: &mut TestAppContext) {
    let (wrist, cx) = cx.add_window_view(|_, cx| wrist(cx));
    cx.run_until_parked();
    wrist.update(cx, |w, _| w.dashboard = Some(3));
    let commands = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| {
            std::mem::take(
                &mut cx
                    .default_global::<PanelControl>()
                    .panels
                    .entry(3)
                    .or_default()
                    .commands,
            )
        })
    };
    let set_lockdown = |cx: &mut gpui::VisualTestContext, on| {
        cx.update(|_, cx| {
            let ctl = cx.default_global::<PanelControl>();
            ctl.settings.lockdown = on;
            ctl.panels.entry(3).or_default().status.hidden = false;
        });
        cx.run_until_parked();
    };
    // 出ているダッシュボード（hidden = false）の前でロックダウンに入る。
    set_lockdown(cx, true);
    assert!(commands(cx).contains(&PanelCommand::Hide(true)));
    // 続けて状態が書かれても、もう一度は隠さない。
    set_lockdown(cx, true);
    assert!(commands(cx).is_empty());
    // 解けても出し直さない。
    set_lockdown(cx, false);
    assert!(commands(cx).is_empty());
}

/// ロックダウン中は手首自身も隠れ、解けると出る。
#[gpui::test]
fn lockdown_hides_the_wrist_itself(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, cx| wrist(cx));
    cx.run_until_parked();
    let commands = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| {
            std::mem::take(
                &mut cx
                    .default_global::<PanelControl>()
                    .panels
                    .entry(0)
                    .or_default()
                    .commands,
            )
        })
    };
    let set_lockdown = |cx: &mut gpui::VisualTestContext, on| {
        cx.update(|_, cx| cx.default_global::<PanelControl>().settings.lockdown = on);
        cx.run_until_parked();
    };
    commands(cx);
    set_lockdown(cx, true);
    assert!(commands(cx).contains(&PanelCommand::Hide(true)));
    set_lockdown(cx, false);
    assert!(commands(cx).contains(&PanelCommand::Hide(false)));
}

/// ダッシュボードが出ている間だけ掴める（出ると `Lock(false)`、隠れると `Lock(true)`。変わらなければ積まない）。
#[gpui::test]
fn grabbable_only_while_the_dashboard_shows(cx: &mut TestAppContext) {
    let (wrist, cx) = cx.add_window_view(|_, cx| wrist(cx));
    cx.run_until_parked();
    wrist.update(cx, |w, _| w.dashboard = Some(3));
    let mut set_hidden = |hidden| {
        cx.update(|_, cx| {
            let ctl = cx.default_global::<PanelControl>();
            ctl.panels.entry(3).or_default().status.hidden = hidden;
        });
        cx.run_until_parked();
        cx.update(|_, cx| {
            let ctl = cx.default_global::<PanelControl>();
            let mut sent = std::mem::take(&mut ctl.panels.entry(0).or_default().commands);
            // 呼び出しは `the_dashboard_showing_is_the_summon` で見る。
            sent.retain(|c| !matches!(c, PanelCommand::Summon(_)));
            sent
        })
    };
    assert_eq!(set_hidden(false), [PanelCommand::Lock(false)]);
    assert_eq!(set_hidden(false), []);
    assert_eq!(set_hidden(true), [PanelCommand::Lock(true)]);
}

/// 調停役の中に置いた時計も設定変更に合わせて再描画される。
#[gpui::test]
fn wrist_view_updates_when_the_design_changes(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, cx| wrist(cx));
    cx.update(|_, cx| plugins::load_bundled(cx));
    cx.run_until_parked();
    let chronometer = "dial-net.chanfoo.nyaw.extras.watch/chronometer";
    assert!(cx.debug_bounds(chronometer).is_some());
    cx.update(|window, cx| {
        cx.default_global::<preferences::State>()
            .current
            .wrist_design = preferences::WristDesign::Ring.into();
        window.refresh();
    });
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("dial-net.chanfoo.nyaw.watch/ring")
            .is_some()
    );
}

/// ショートカットを2秒長押しするとフォーカスモードになり、手首と HUD 以外を隠す。その間は2回押してもダッシュボードを
/// 出さない。もう一度2秒長押しすると戻る。
#[gpui::test]
fn long_press_toggles_focus_mode(cx: &mut TestAppContext) {
    let (wrist, cx) = cx.add_window_view(|_, cx| wrist(cx));
    cx.run_until_parked();
    wrist.update(cx, |w, _| w.dashboard = Some(3));
    let status = |cx: &mut gpui::VisualTestContext, f: &dyn Fn(&mut kernel::PanelStatus)| {
        cx.update(|_, cx| {
            f(&mut cx
                .default_global::<PanelControl>()
                .panels
                .entry(0)
                .or_default()
                .status)
        });
        cx.run_until_parked();
    };
    let take = |cx: &mut gpui::VisualTestContext, id| {
        cx.update(|_, cx| {
            std::mem::take(
                &mut cx
                    .default_global::<PanelControl>()
                    .panels
                    .entry(id)
                    .or_default()
                    .commands,
            )
        })
    };
    let held = Instant::now() - std::time::Duration::from_secs(3);
    status(cx, &|s| s.shortcut_since = Some(held));
    assert!(cx.update(|_, cx| ui::focus_mode(cx)));
    assert!(take(cx, 0).contains(&PanelCommand::Isolate(Some(vec![]))));
    status(cx, &|s| s.shortcut_since = None);
    status(cx, &|s| s.double_press = 1);
    assert!(
        !take(cx, 3).contains(&PanelCommand::Hide(false)),
        "フォーカスモードの間はダッシュボードを出さない"
    );
    let held = Instant::now() - std::time::Duration::from_secs(3);
    status(cx, &|s| s.shortcut_since = Some(held));
    assert!(!cx.update(|_, cx| ui::focus_mode(cx)));
    assert!(take(cx, 0).contains(&PanelCommand::Isolate(None)));
}

/// ダッシュボードが出ている間を呼び出しとし、出た・隠れたときに一度ずつ通知する。
#[gpui::test]
fn the_dashboard_showing_is_the_summon(cx: &mut TestAppContext) {
    let (wrist, cx) = cx.add_window_view(|_, cx| wrist(cx));
    cx.run_until_parked();
    wrist.update(cx, |w, _| w.dashboard = Some(3));
    let set_hidden = |cx: &mut gpui::VisualTestContext, hidden| {
        cx.update(|_, cx| {
            let ctl = cx.default_global::<PanelControl>();
            ctl.panels.entry(3).or_default().status.hidden = hidden;
            // 状態を書くたびに呼ばれる（フレームループが書き戻すのと同じ）。
            ctl.panels.entry(0).or_default();
        });
        cx.run_until_parked();
        cx.update(|_, cx| {
            let ctl = cx.default_global::<PanelControl>();
            let summons: Vec<_> = std::mem::take(&mut ctl.panels.entry(0).or_default().commands)
                .into_iter()
                .filter(|c| matches!(c, PanelCommand::Summon(_)))
                .collect();
            (ctl.summoned, summons)
        })
    };
    assert_eq!(
        set_hidden(cx, false),
        (true, vec![PanelCommand::Summon(true)])
    );
    assert_eq!(
        set_hidden(cx, false),
        (true, vec![]),
        "変わらなければ送らない"
    );
    assert_eq!(
        set_hidden(cx, true),
        (false, vec![PanelCommand::Summon(false)])
    );
}

/// コンパクトでは、二回押しでダッシュボードを出さずにコンポーズモードを切り替え、その間を呼び出しとする。閉じるときは
/// 隠さない（コンポーズモードのパネルが、ボタンを戻し終えてから自分で隠れる）。
#[gpui::test]
fn compact_double_x_toggles_compose_mode(cx: &mut TestAppContext) {
    let (wrist, cx) = cx.add_window_view(|_, cx| wrist(cx));
    cx.run_until_parked();
    wrist.update(cx, |w, _| {
        w.dashboard = Some(3);
        w.compose = Some(4);
    });
    cx.update(|_, cx| {
        cx.default_global::<preferences::State>()
            .current
            .dashboard_style = preferences::DashboardStyle::Compact;
        cx.default_global::<PanelControl>()
            .panels
            .entry(3)
            .or_default()
            .status
            .hidden = true;
    });
    let press_twice = |cx: &mut gpui::VisualTestContext, n| {
        cx.update(|_, cx| {
            cx.default_global::<PanelControl>()
                .panels
                .entry(0)
                .or_default()
                .status
                .double_press = n
        });
        cx.run_until_parked();
        cx.update(|_, cx| {
            let ctl = cx.default_global::<PanelControl>();
            let compose = std::mem::take(&mut ctl.panels.entry(4).or_default().commands);
            let bar = std::mem::take(&mut ctl.panels.entry(3).or_default().commands);
            (compose, bar, ctl.summoned)
        })
    };
    let (compose, bar, summoned) = press_twice(cx, 1);
    assert!(compose.contains(&PanelCommand::Hide(false)), "{compose:?}");
    assert!(bar.is_empty(), "バーは出さない: {bar:?}");
    assert!(summoned);
    let (compose, _, summoned) = press_twice(cx, 2);
    assert!(!compose.contains(&PanelCommand::Hide(true)), "{compose:?}");
    assert!(!summoned);
}

/// スタイルを `style` にして、状態の書き戻しと同じく見直させる。
fn set_style(cx: &mut gpui::VisualTestContext, style: preferences::DashboardStyle) {
    cx.update(|_, cx| {
        cx.default_global::<preferences::State>()
            .current
            .dashboard_style = style;
        cx.default_global::<PanelControl>();
    });
    cx.run_until_parked();
}

/// 取り出した、パネル `id` に送ったコマンド。
fn take_commands(cx: &mut gpui::VisualTestContext, id: PanelId) -> Vec<PanelCommand> {
    cx.update(|_, cx| {
        let ctl = cx.default_global::<PanelControl>();
        std::mem::take(&mut ctl.panels.entry(id).or_default().commands)
    })
}

/// イマーシブに戻してから、またコンパクトに替えたときも、出ているバーを隠す。
#[gpui::test]
fn switching_to_compact_again_hides_the_bar_again(cx: &mut TestAppContext) {
    use preferences::DashboardStyle::{Compact, Immersive};
    let (wrist, cx) = cx.add_window_view(|_, cx| wrist(cx));
    cx.run_until_parked();
    wrist.update(cx, |w, _| w.dashboard = Some(3));
    cx.update(|_, cx| {
        let ctl = cx.default_global::<PanelControl>();
        ctl.panels.entry(3).or_default().status.hidden = false;
    });
    for _ in 0..2 {
        set_style(cx, Compact);
        assert!(take_commands(cx, 3).contains(&PanelCommand::Hide(true)));
        set_style(cx, Immersive);
        take_commands(cx, 3);
    }
}

/// ダッシュボードから頼まれたら（QR コードを読み始めたなど）、コンポーズモードを終える。
#[gpui::test]
fn the_dashboard_can_end_compose_mode(cx: &mut TestAppContext) {
    let (wrist, cx) = cx.add_window_view(|_, cx| wrist(cx));
    cx.run_until_parked();
    wrist.update(cx, |w, _| {
        w.dashboard = Some(3);
        w.compose = Some(4);
    });
    set_style(cx, preferences::DashboardStyle::Compact);
    cx.update(|_, cx| {
        let ctl = cx.default_global::<PanelControl>();
        ctl.panels.entry(0).or_default().status.double_press = 1;
    });
    cx.run_until_parked();
    assert!(cx.update(|_, cx| cx.global::<PanelControl>().summoned));
    cx.update(|_, cx| {
        cx.default_global::<dashboard::ComposeEnds>().0 += 1;
        cx.default_global::<PanelControl>();
    });
    cx.run_until_parked();
    assert!(!cx.update(|_, cx| cx.global::<PanelControl>().summoned));
}

/// バーかコンポーズモードが出ている間にスタイルを替えると、もう一方に入れ替わり、呼び出しは途切れない。出ていなければ
/// 何も出さない。
#[gpui::test]
fn switching_styles_keeps_the_dashboard_active(cx: &mut TestAppContext) {
    use preferences::DashboardStyle::{Compact, Immersive};
    let (wrist, cx) = cx.add_window_view(|_, cx| wrist(cx));
    cx.run_until_parked();
    wrist.update(cx, |w, _| {
        w.dashboard = Some(3);
        w.compose = Some(4);
    });
    let set_hidden = |cx: &mut gpui::VisualTestContext, hidden| {
        cx.update(|_, cx| {
            let ctl = cx.default_global::<PanelControl>();
            ctl.panels.entry(3).or_default().status.hidden = hidden;
        });
        cx.run_until_parked();
    };
    let summons = |cx: &mut gpui::VisualTestContext| {
        let mut sent = take_commands(cx, 0);
        sent.retain(|c| matches!(c, PanelCommand::Summon(_)));
        sent
    };
    set_hidden(cx, false);
    assert_eq!(summons(cx), [PanelCommand::Summon(true)]);

    set_style(cx, Compact);
    assert!(take_commands(cx, 3).contains(&PanelCommand::Hide(true)));
    assert!(take_commands(cx, 4).contains(&PanelCommand::Hide(false)));
    set_hidden(cx, true);
    assert_eq!(summons(cx), [], "呼び出しは続く");

    set_style(cx, Immersive);
    assert!(take_commands(cx, 3).contains(&PanelCommand::Hide(false)));
    // バーが出たと状態に届くまでの間も、呼び出しは続く。
    set_hidden(cx, true);
    set_hidden(cx, false);
    assert_eq!(summons(cx), [], "呼び出しは続く");

    set_hidden(cx, true);
    assert_eq!(summons(cx), [PanelCommand::Summon(false)]);
    take_commands(cx, 4);
    set_style(cx, Compact);
    assert!(!take_commands(cx, 4).contains(&PanelCommand::Hide(false)));
    assert_eq!(summons(cx), [], "出ていなければ、替えても出さない");
}
