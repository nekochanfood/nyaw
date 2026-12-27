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

/// メニューは中央配置のバーの左端に揃えて開く（バー幅が 200px 狭いと、左端は 100px 右にずれる）。
#[test]
fn menu_follows_the_bar_left_edge() {
    let full = menu_offset(MAX_BAR_PX).position.x;
    let narrow = menu_offset(MAX_BAR_PX - 200.0).position.x;
    assert!((full - (menu_m().x - BAR_M.x) / 2.0).abs() < 1e-5);
    assert!((narrow - full - 100.0 * BAR_M.x / BAR_PX.0 as f32).abs() < 1e-5);
}

/// ナビゲーションバーのタイトルから開いた一覧では、開いた元のミラーリングが選択中で、押してもクローズするだけ。ほかのミラーリングを
/// 押しても、新しいパネルは開かない（開いた元のパネルで切り替える。`mirror/tests.rs`）。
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
            target: Target::Source(screen("Display 2", 2)),
            kind: SourceKind::Screen,
            name: "Display 2".into(),
            icon: None,
            stashed: true,
        },
    ];
    // 選ぶとダッシュボードがミラーリングを探すので、バーにも並べておく。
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
    assert!(
        mcx.update(|_, cx| cx.global::<PanelControl>().spawns.is_empty()),
        "ほかの配信を選んでも、新しいパネルは開かない"
    );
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
            target: Target::Source(kernel::desktop::mock::source(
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
    // バーの上に開くポップオーバーと同じ高さ（最大行数）のウィンドウにする。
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
