use super::*;
use crate::test_util::*;
// `ui::commands`（親モジュール由来）ではなくテストユーティリティ側。
use crate::test_util::commands;

/// メニューボタンはバーに固定したポップオーバーを開き、項目を選択すると画面をドッキングしてメニューをクローズする。
#[gpui::test]
fn menu_items_open_screens_and_close_the_menu(cx: &mut TestAppContext) {
    let bar = cx
        .add_window(|_, cx| {
            cx.default_global::<PanelControl>().dock = Some((1, BAR_TILT));
            Dashboard::new(1, summon, summon, cx)
        })
        .root(cx)
        .unwrap();
    let (_bar_view, bcx) = cx.add_window_view({
        let bar = bar.clone();
        move |_, _| BarView(bar)
    });
    bcx.run_until_parked();
    click(bcx, "dashboard-menu");
    let spec = bcx.update(|_, cx| cx.default_global::<PanelControl>().spawns.pop().unwrap());
    assert!(
        spec.parent()
            .is_some_and(|p| p.panel == 1 && p.docked && p.dismiss)
    );
    let (_menu, mcx) = cx.add_window_view(|_, _| Menu {
        panel: 9,
        dashboard: bar.downgrade(),
    });
    mcx.run_until_parked();
    click(mcx, "menu-settings");
    assert!(commands(mcx, 9).contains(&PanelCommand::Close));
    assert_eq!(
        mcx.update(|_, cx| cx.global::<PanelControl>().spawns.len()),
        1
    );
}

/// メニューは中央配置のバーの左端に揃えて開く（バー幅が狭いほど右にずれる）。
#[test]
fn menu_follows_the_bar_left_edge() {
    let full = menu_offset(components::PANEL_MARGIN).position.x;
    let narrow = menu_offset(components::PANEL_MARGIN + 100.0).position.x;
    assert!((narrow - full - 100.0 * BAR_M.x / BAR_PX.0 as f32).abs() < 1e-5);
}

/// ナビゲーションバーのタイトルから開いた一覧では、開いた元の配信が選択中で、押してもクローズするだけ。ほかの配信を押すと
/// その配信に切り替わる。
#[gpui::test]
fn stream_menu_from_a_title_keeps_its_own_stream(cx: &mut TestAppContext) {
    let bar = cx
        .add_window(|_, cx| Dashboard::new(1, summon, summon, cx))
        .root(cx)
        .unwrap();
    let screen = |name: &str, n| {
        kernel::desktop::mock::with_target(
            kernel::desktop::mock::source(name, SourceKind::Screen),
            n,
        )
    };
    let streams = vec![
        Stream {
            key: stream_key(4),
            target: Target::Panel(4),
            kind: SourceKind::Screen,
            name: "Display 1".into(),
            icon: None,
            stashed: false,
        },
        Stream {
            key: "dashboard-screen-0".into(),
            target: Target::Screen(screen("Display 2", 2)),
            kind: SourceKind::Screen,
            name: "Display 2".into(),
            icon: None,
            stashed: true,
        },
    ];
    // 選ぶとダッシュボードが配信を探すので、バーにも並べておく。
    bar.update(cx, |d, _| d.streams.clone_from(&streams));
    let (_menu, mcx) = cx.add_window_view(|_, _| StreamMenu {
        panel: 9,
        dashboard: bar.downgrade(),
        streams,
        current: Some(4),
    });
    mcx.run_until_parked();
    click(mcx, "dashboard-stream-4");
    assert_eq!(take_commands(mcx, 9), [PanelCommand::Close]);
    assert!(
        mcx.update(|_, cx| cx.global::<PanelControl>().spawns.is_empty()),
        "開いた元の配信は、押しても開き直さない"
    );
    click(mcx, "dashboard-screen-0");
    assert_eq!(take_commands(mcx, 9), [PanelCommand::Close]);
    assert_eq!(
        mcx.update(|_, cx| cx.global::<PanelControl>().spawns.len()),
        1,
        "ほかの配信は、その配信を開く"
    );
}

/// 画面のボタン（独立した配信の `id` 向け）。
fn screen_stream(id: PanelId) -> Stream {
    Stream {
        key: stream_key(id),
        target: Target::Panel(id),
        kind: SourceKind::Screen,
        name: format!("Display {id}").into(),
        icon: None,
        stashed: false,
    }
}

/// 配信 `id` にキューされた操作。
fn queued(cx: &mut TestAppContext, id: PanelId) -> Vec<PanelCommand> {
    cx.update(|cx| {
        cx.global::<PanelControl>()
            .panels
            .get(&id)
            .map_or(Vec::new(), |p| p.commands.clone())
    })
}

/// 行が多い一覧は、行の高さを保ち、ポップオーバーに収まらない分はスクロールで見せる（行が縮んで全部が収まらない）。
#[gpui::test]
fn many_streams_keep_their_row_height_and_scroll(cx: &mut TestAppContext) {
    let bar = cx
        .add_window(|_, cx| Dashboard::new(1, summon, summon, cx))
        .root(cx)
        .unwrap();
    let streams: Vec<_> = (0..12)
        .map(|n| Stream {
            key: format!("dashboard-screen-{n}").into(),
            target: Target::Screen(kernel::desktop::mock::source(
                &format!("Display {n}"),
                SourceKind::Screen,
            )),
            kind: SourceKind::Screen,
            name: format!("Display {n}").into(),
            icon: None,
            stashed: true,
        })
        .collect();
    let (_menu, mcx) = cx.add_window_view(|_, _| StreamMenu {
        panel: 9,
        dashboard: bar.downgrade(),
        streams,
        current: Some(4),
    });
    // バーの上に開くポップオーバーと同じ高さ（最大行数）の窓にする。
    let rows = ui::BAR_POPOVER_MAX_ROWS as f32;
    let height = rows * components::MENU_ITEM_HEIGHT
        + 2.0 * (components::MENU_PADDING + components::PANEL_MARGIN);
    mcx.simulate_resize(gpui::size(px(380.0), px(height)));
    mcx.run_until_parked();
    let first = mcx.debug_bounds("dashboard-screen-0").unwrap();
    assert_eq!(first.size.height, px(components::MENU_ITEM_HEIGHT));
    let last = mcx.debug_bounds("dashboard-screen-11").unwrap();
    assert!(
        last.bottom() > px(height),
        "9 行目からはポップオーバーに収まらない"
    );
    mcx.simulate_event(gpui::ScrollWheelEvent {
        position: first.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-300.0))),
        ..Default::default()
    });
    mcx.run_until_parked();
    let scrolled = mcx.debug_bounds("dashboard-screen-0").unwrap();
    assert!(scrolled.top() < first.top(), "一覧がスクロールする");
}

/// タイトルの一覧から選ぶと、ドッキング中の配信は格納されずにそのまま出ている。
#[gpui::test]
fn switching_to_the_docked_stream_keeps_it(cx: &mut TestAppContext) {
    let bar = cx
        .add_window(|_, cx| {
            cx.default_global::<PanelControl>().dock = Some((1, BAR_TILT));
            Dashboard::new(1, summon, summon, cx)
        })
        .root(cx)
        .unwrap();
    bar.update(cx, |d, cx| {
        d.streams.push(screen_stream(7));
        ui::dock(7, cx);
    });
    cx.update(|cx| {
        cx.default_global::<PanelControl>()
            .panels
            .entry(7)
            .or_default()
            .commands
            .clear()
    });
    bar.update(cx, |d, cx| d.switch_to("dashboard-stream-7", cx));
    assert_eq!(queued(cx, 7), [], "ドッキング中の配信は触らない");
    assert!(!bar.read_with(cx, |d, _| d.streams[0].stashed));
}

/// ダッシュボードが隠れているときは、出してから配信をドッキングする（隠れている間はドッキングできない）。
#[gpui::test]
fn switching_while_the_dashboard_is_hidden_shows_it_first(cx: &mut TestAppContext) {
    let bar = cx
        .add_window(|_, cx| {
            let ctl = cx.default_global::<PanelControl>();
            ctl.dock = Some((1, BAR_TILT));
            ctl.panels.entry(1).or_default().status.hidden = true;
            Dashboard::new(1, summon, summon, cx)
        })
        .root(cx)
        .unwrap();
    bar.update(cx, |d, _| d.streams.push(screen_stream(8)));
    bar.update(cx, |d, cx| d.switch_to("dashboard-stream-8", cx));
    assert!(queued(cx, 1).contains(&PanelCommand::Hide(false)), "出す");
    assert_eq!(queued(cx, 8), [], "出る前はドッキングしない");
    // 出たら、その配信をドッキングする。
    cx.update(|cx| {
        cx.default_global::<PanelControl>()
            .panels
            .entry(1)
            .or_default()
            .status
            .hidden = false
    });
    cx.run_until_parked();
    assert!(
        queued(cx, 8)
            .iter()
            .any(|c| matches!(c, PanelCommand::Parent(Some(p)) if p.docked)),
        "出たらドッキングする: {:?}",
        queued(cx, 8)
    );
}

/// ロックダウン中は、タイトルの一覧から選んでも、隠れたダッシュボードを出さない。出るのを待っていた切り替えも取りやめる。
#[gpui::test]
fn switching_is_refused_during_lockdown(cx: &mut TestAppContext) {
    let set = |cx: &mut TestAppContext, lockdown: bool, hidden: bool| {
        cx.update(|cx| {
            let ctl = cx.default_global::<PanelControl>();
            ctl.settings.lockdown = lockdown;
            ctl.panels.entry(1).or_default().status.hidden = hidden;
        })
    };
    let bar = cx
        .add_window(|_, cx| {
            cx.default_global::<PanelControl>().dock = Some((1, BAR_TILT));
            Dashboard::new(1, summon, summon, cx)
        })
        .root(cx)
        .unwrap();
    bar.update(cx, |d, _| d.streams.push(screen_stream(8)));

    set(cx, true, true);
    bar.update(cx, |d, cx| d.switch_to("dashboard-stream-8", cx));
    assert!(!queued(cx, 1).contains(&PanelCommand::Hide(false)));
    assert!(bar.read_with(cx, |d, _| d.stream_waiting.is_none()));

    // 出るのを待つ間にロックダウンに入ったら、出ても切り替えない。
    set(cx, false, true);
    bar.update(cx, |d, cx| d.switch_to("dashboard-stream-8", cx));
    assert!(bar.read_with(cx, |d, _| d.stream_waiting.is_some()));
    set(cx, true, false);
    cx.run_until_parked();
    assert_eq!(queued(cx, 8), [], "ロックダウン中はドッキングしない");
}
