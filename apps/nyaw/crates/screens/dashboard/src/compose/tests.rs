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

/// コンパクトでは、画面をドッキングせずに独立して開き、もう一度押すと閉じる。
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

/// コンパクトに切り替えると、ドッキングしていた画面をその場でドッキング解除する。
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

/// コンパクトで更新を見せるときは、開いている設定を閉じずに使う。
#[gpui::test]
fn compact_update_keeps_the_open_settings(cx: &mut TestAppContext) {
    let (bar, cx) = cx.add_window_view(|_, cx| Dashboard::new(1, summon, summon, cx));
    set_style(cx, preferences::DashboardStyle::Compact);
    bar.update(cx, |d, cx| d.toggle(Page::Settings, cx));
    open_spawned(cx, 2);
    take_commands(cx, 2);
    bar.update(cx, |d, cx| d.open_update(cx));
    assert!(!take_commands(cx, 2).contains(&PanelCommand::Close));
    let open = cx.update(|_, cx| bar.read(cx).page_panel(Page::Settings, cx));
    assert_eq!(open, Some(2));
}

/// 呼び出しの終わりで隠れたクイック設定を通知から出すときは、閉じて開き直す（隠れたままにしない）。
#[gpui::test]
fn compact_reveal_reopens_a_hidden_screen(cx: &mut TestAppContext) {
    let (bar, cx) = cx.add_window_view(|_, cx| Dashboard::new(1, summon, summon, cx));
    set_style(cx, preferences::DashboardStyle::Compact);
    bar.update(cx, |d, cx| d.toggle(Page::QuickSettings, cx));
    open_spawned(cx, 2);
    cx.update(|_, cx| {
        let ctl = cx.default_global::<PanelControl>();
        ctl.panels.entry(2).or_default().status.hidden = true;
    });
    bar.update(cx, |d, cx| d.reveal_page(Page::QuickSettings, cx));
    assert!(take_commands(cx, 2).contains(&PanelCommand::Close));
    open_spawned(cx, 3);
    let open = cx.update(|_, cx| bar.read(cx).page_panel(Page::QuickSettings, cx));
    assert_eq!(open, Some(3));
}

/// コンパクトで QR コードを読み始めると、コンポーズモードを終えるよう要求する（イマーシブでバーを隠す操作に当たる）。
#[gpui::test]
fn compact_qr_asks_to_end_compose_mode(cx: &mut TestAppContext) {
    let (bar, cx) = cx.add_window_view(|_, cx| Dashboard::new(1, summon, summon, cx));
    set_style(cx, preferences::DashboardStyle::Compact);
    let ends = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| cx.try_global::<ComposeEnds>().map_or(0, |e| e.0))
    };
    let before = ends(cx);
    bar.update(cx, |d, cx| d.start_qr(cx));
    assert_eq!(ends(cx), before + 1);
}
