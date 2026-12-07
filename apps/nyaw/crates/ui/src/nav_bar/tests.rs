use super::*;
use crate::test_util::*;

#[gpui::test]
fn source_nav_bar_has_minimize_beside_close(cx: &mut TestAppContext) {
    let (_bar, cx) = cx.add_window_view(|_, cx| {
        cx.default_global::<PanelControl>()
            .panels
            .entry(2)
            .or_default()
            .status
            .pointed = true;
        NavBar {
            id: 2,
            owner: 1,
            title: None,
            os_keyboard: false,
            dockable: false,
            minimize: None,
            source_minimize: Some(std::rc::Rc::new(|id, cx| {
                command(id, PanelCommand::Hide(true), cx)
            })),
            close_source: true,
            open: design::animation::Transition::rest(1.0),
            held: false,
        }
    });
    cx.run_until_parked();
    let minimize = cx.debug_bounds("nav-minimize-source").unwrap();
    let close = cx.debug_bounds("nav-close").unwrap();
    assert!(minimize.right() <= close.left());
    cx.simulate_click(minimize.center(), gpui::Modifiers::none());
    cx.simulate_click(close.center(), gpui::Modifiers::none());
    let commands = &cx.update(|_, cx| cx.global::<PanelControl>().panels[&1].commands.clone());
    assert_eq!(
        commands,
        &[PanelCommand::Hide(true), PanelCommand::CloseSource]
    );
}

/// ボタンはすべて右寄せで、右から閉じる・配信元を最小化・OS キーボード・「…」の順に詰めて配置する。手に持つ・外す・戻すは
/// バーに表示せず、「…」がポップオーバーを展開する。
#[gpui::test]
fn every_button_sits_on_the_right_ending_with_more(cx: &mut TestAppContext) {
    let (_bar, cx) = cx.add_window_view(|_, cx| {
        let ctl = cx.default_global::<PanelControl>();
        ctl.dock = Some((5, 0.0));
        ctl.panels.entry(2).or_default().status.pointed = true;
        NavBar {
            id: 2,
            owner: 1,
            title: None,
            os_keyboard: true,
            dockable: true,
            minimize: None,
            source_minimize: Some(std::rc::Rc::new(|_, _| {})),
            close_source: false,
            open: design::animation::Transition::rest(1.0),
            held: false,
        }
    });
    cx.run_until_parked();
    for id in ["nav-hand", "nav-dock", "nav-undock"] {
        assert!(cx.debug_bounds(id).is_none(), "{id}");
    }
    let row = [
        "nav-more",
        "nav-keyboard",
        "nav-minimize-source",
        "nav-close",
    ]
    .map(|s| cx.debug_bounds(s).unwrap());
    let width = cx.update(|w, _| w.viewport_size().width);
    assert!(row[0].left() > width / 2.0, "{:?} {width:?}", row[0]);
    for pair in row.windows(2) {
        let gap = pair[1].left() - pair[0].right();
        assert!(
            gap >= px(0.0) && gap <= px(design::spacing::SM + 1.0),
            "{gap:?}"
        );
    }
    cx.simulate_click(row[0].center(), gpui::Modifiers::none());
    assert_eq!(
        cx.update(|_, cx| cx.global::<PanelControl>().spawns.len()),
        1
    );
}
