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
