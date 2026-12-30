use super::*;
use crate::test_util::*;
use gpui::{Context, Window, px};
use kernel::PanelCommand;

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
            title_menu: None,
            os_keyboard: false,
            dockable: false,
            minimize: None,
            source_minimize: Some(std::rc::Rc::new(|id, cx| {
                command(id, PanelCommand::Hide(true), cx)
            })),
            close_source: true,
            open: design::animation::Transition::rest(1.0),
            held: Default::default(),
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

/// 「…」は左端に置き、ほかのボタンは右寄せで、右から閉じる・キャプチャー元を最小化・OS キーボードの順に詰めて配置する。
/// 手に持つ・外す・戻すはバーに表示せず、「…」がポップオーバーを展開する。
#[gpui::test]
fn more_sits_on_the_left_and_the_rest_on_the_right(cx: &mut TestAppContext) {
    let (_bar, cx) = cx.add_window_view(|_, cx| {
        let ctl = cx.default_global::<PanelControl>();
        ctl.dock = Some((5, 0.0));
        ctl.panels.entry(2).or_default().status.pointed = true;
        NavBar {
            id: 2,
            owner: 1,
            title: None,
            title_menu: None,
            os_keyboard: true,
            dockable: true,
            minimize: None,
            source_minimize: Some(std::rc::Rc::new(|_, _| {})),
            close_source: false,
            open: design::animation::Transition::rest(1.0),
            held: Default::default(),
        }
    });
    cx.run_until_parked();
    for id in ["nav-hand", "nav-dock", "nav-undock"] {
        assert!(cx.debug_bounds(id).is_none(), "{id}");
    }
    let more = cx.debug_bounds("nav-more").unwrap();
    let row =
        ["nav-keyboard", "nav-minimize-source", "nav-close"].map(|s| cx.debug_bounds(s).unwrap());
    let width = cx.update(|w, _| w.viewport_size().width);
    assert!(more.right() < width / 4.0, "{more:?} {width:?}");
    assert!(row[0].left() > width / 2.0, "{:?} {width:?}", row[0]);
    for pair in row.windows(2) {
        let gap = pair[1].left() - pair[0].right();
        assert!(
            gap >= px(0.0) && gap <= px(design::spacing::SM + 1.0),
            "{gap:?}"
        );
    }
    cx.simulate_click(more.center(), gpui::Modifiers::none());
    assert_eq!(
        cx.update(|_, cx| cx.global::<PanelControl>().spawns.len()),
        1
    );
}

/// タイトルは既定では押せない。`title_menu` を渡したバーだけ、タイトルが Ghost のボタン（背景なし）になり、押すと持ち主を
/// 渡して呼ぶ。
#[gpui::test]
fn title_is_a_button_only_when_asked(cx: &mut TestAppContext) {
    let bar = |menu: Option<TitleMenu>| {
        move |_: &mut Window, cx: &mut Context<NavBar>| {
            cx.default_global::<PanelControl>()
                .panels
                .entry(2)
                .or_default()
                .status
                .pointed = true;
            NavBar {
                id: 2,
                owner: 1,
                title: Some(Title::Text("Display 1".into())),
                title_menu: menu,
                os_keyboard: false,
                dockable: false,
                minimize: None,
                source_minimize: None,
                close_source: false,
                open: design::animation::Transition::rest(1.0),
                held: Default::default(),
            }
        }
    };
    let (_plain, pcx) = cx.add_window_view(bar(None));
    pcx.run_until_parked();
    assert!(pcx.debug_bounds("nav-title").is_none());

    let opened = std::rc::Rc::new(std::cell::Cell::new(None));
    let menu: TitleMenu = {
        let opened = opened.clone();
        std::rc::Rc::new(move |owner, _| opened.set(Some(owner)))
    };
    let (_bar, cx) = cx.add_window_view(bar(Some(menu)));
    cx.run_until_parked();
    let title = cx.debug_bounds("nav-title").unwrap();
    let close = cx.debug_bounds("nav-close").unwrap();
    assert!(
        title.right() < close.left(),
        "ボタンはタイトルの領域に収まる"
    );
    cx.simulate_click(title.center(), gpui::Modifiers::none());
    assert_eq!(opened.get(), Some(1));
}

/// 差し替えたタイトル（ミラーリングの切り替え）は、開いたときのタイトルより優先し、バーを再描画する。同じ持ち主に付け直した
/// バーには引き継がない。
#[gpui::test]
fn retitle_replaces_the_title_and_redraws_the_bar(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.default_global::<PanelControl>().nav_bars.insert(1, 2);
        let opened = Title::Text("Display 1".into());
        assert_eq!(title_of(1, Some(&opened), cx), "Display 1");
        retitle(1, "Display 2", cx);
        assert_eq!(title_of(1, Some(&opened), cx), "Display 2");
        assert_eq!(
            title_of(3, Some(&opened), cx),
            "Display 1",
            "ほかのパネルは変えない"
        );
        assert!(cx.global::<PanelControl>().panels[&2].redraw);
    });
    // 同じ持ち主にバーを付け直したら、差し替えは引き継がない。
    let bar = spec(
        1,
        Bar {
            title: Some(Title::Text("Display 1".into())),
            title_menu: None,
            os_keyboard: false,
            dockable: false,
            minimize: None,
            source_minimize: None,
            close_source: false,
        },
    );
    let (_bar, cx) =
        cx.add_window_view(|window, cx| crate::PanelRoot::new(bar.build(4, window, cx)));
    cx.update(|_, cx| {
        assert_eq!(
            title_of(1, Some(&Title::Text("Display 1".into())), cx),
            "Display 1"
        );
    });
}

/// ピン留め中は、呼び出していない間は持ち主を指しても広げず、呼び出すと広げる。
#[gpui::test]
fn the_bar_of_a_pinned_panel_opens_only_while_summoned(cx: &mut TestAppContext) {
    for summoned in [false, true] {
        let (bar, cx) = cx.add_window_view(|_, cx| {
            let ctl = cx.default_global::<PanelControl>();
            ctl.summoned = summoned;
            ctl.panels.entry(1).or_default().pinned = true;
            ctl.panels.entry(2).or_default().status.pointed = true;
            let mut held = attach::Held::default();
            attach::hold(1, &mut held, cx);
            NavBar {
                id: 2,
                owner: 1,
                title: None,
                title_menu: None,
                os_keyboard: false,
                dockable: false,
                minimize: None,
                source_minimize: None,
                close_source: false,
                open: design::animation::Transition::rest(0.0),
                held,
            }
        });
        cx.run_until_parked();
        let open = cx.update(|_, cx| bar.read(cx).open.target());
        assert_eq!(open, if summoned { 1.0 } else { 0.0 });
    }
}
