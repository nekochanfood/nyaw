use super::*;
use crate::test_util::{self, *};

/// スタイルを `style` にする。
fn set_style(cx: &mut VisualTestContext, style: preferences::DashboardStyle) {
    cx.update(|_, cx| {
        cx.default_global::<preferences::State>()
            .current
            .dashboard_style = style;
        // 設定を変えたときと同じく、状態の書き戻しで見直させる。
        cx.default_global::<PanelControl>();
    });
    cx.run_until_parked();
}

/// コンパクトでは、画面をはめずに独立して開き、もう一度押すと閉じる。
#[gpui::test]
fn compact_opens_screens_on_their_own_and_closes_them_again(cx: &mut TestAppContext) {
    let (bar, cx) = cx.add_window_view(|_, cx| Dashboard::new(1, summon, summon, cx));
    set_style(cx, preferences::DashboardStyle::Compact);
    bar.update(cx, |d, cx| d.toggle(Page::QuickSettings, cx));
    open_spawned(cx, 2);
    assert!(!test_util::commands(cx, 2).iter().any(docked_to_bar));
    let primary = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let entries = bar.read(cx).entries(cx);
            let quick = entries
                .iter()
                .find(|e| e.key.as_ref() == "dashboard-quick-settings");
            quick.unwrap().primary
        })
    };
    assert!(primary(cx), "開いている画面は強調する");
    bar.update(cx, |d, cx| d.toggle(Page::QuickSettings, cx));
    assert!(test_util::commands(cx, 2).contains(&PanelCommand::Close));
}

/// 上の弧はランチャーから、下の弧はメニューから始まる。
#[gpui::test]
fn the_launcher_leads_the_top_arc_and_the_menu_the_bottom(cx: &mut TestAppContext) {
    let (bar, cx) = cx.add_window_view(|_, cx| Dashboard::new(1, summon, summon, cx));
    cx.run_until_parked();
    let entries = cx.update(|_, cx| bar.read(cx).entries(cx));
    let first = |top: bool| entries.iter().find(|e| e.top == top).map(|e| e.act.clone());
    assert_eq!(first(true), Some(Act::Page(Page::Launcher)));
    assert_eq!(first(false), Some(Act::Menu));
}

/// コンパクトに替えると、はめていた画面をその場で外す。
#[gpui::test]
fn switching_to_compact_undocks_the_docked_screen(cx: &mut TestAppContext) {
    let (bar, cx) = cx.add_window_view(|_, cx| {
        cx.default_global::<PanelControl>().dock = Some((1, BAR_TILT));
        Dashboard::new(1, summon, summon, cx)
    });
    cx.run_until_parked();
    bar.update(cx, |d, cx| d.toggle(Page::Settings, cx));
    open_spawned(cx, 2);
    assert!(take_commands(cx, 2).iter().any(docked_to_bar));
    set_style(cx, preferences::DashboardStyle::Compact);
    assert!(take_commands(cx, 2).contains(&PanelCommand::Parent(None)));
}
