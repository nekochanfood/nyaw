use super::*;
use crate::test_util::*;

/// `sync_profiler` を 1 回呼ぶ（予算は付けず、ステージ別の時間は 0）。
fn sync(
    kernel: &mut Kernel,
    slots: &mut Slots,
    panel: &mut Option<PanelId>,
    hide: bool,
    cx: &mut TestAppContext,
) {
    let mut app = cx.to_async();
    sync_profiler(
        kernel,
        slots,
        panel,
        hide,
        &|p| p,
        Stages::default(),
        &mut app,
    );
}

fn set_profiling(cx: &mut TestAppContext, on: bool) {
    cx.update(|cx| cx.default_global::<PanelControl>().profiling = on);
}

fn has_profiler(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| cx.has_global::<Profiler>())
}

#[gpui::test]
fn the_profiler_and_its_panel_follow_the_profiling_flag(cx: &mut TestAppContext) {
    let mut kernel = Kernel::boot(Some("novr"), Default::default(), false).unwrap();
    let (mut slots, mut panel) = (Slots::default(), None);

    sync(&mut kernel, &mut slots, &mut panel, false, cx);
    assert!(
        panel.is_none() && !has_profiler(cx),
        "nothing without profiling"
    );

    set_profiling(cx, true);
    sync(&mut kernel, &mut slots, &mut panel, false, cx);
    let opened = panel.expect("the panel opens while profiling");
    assert!(has_profiler(cx));
    assert!(!kernel.panel(opened).closed);
    // 開いている間は、もう一度呼んでも開き直さない。
    let count = slots.windows.len();
    sync(&mut kernel, &mut slots, &mut panel, false, cx);
    assert_eq!((panel, slots.windows.len()), (Some(opened), count));

    set_profiling(cx, false);
    sync(&mut kernel, &mut slots, &mut panel, false, cx);
    assert!(
        panel.is_none() && !has_profiler(cx),
        "profiling stops with the flag"
    );
    // 閉じる指示は、次のフレームの sync_panel が反映する。
    cx.update(|cx| sync_panel(&mut kernel, opened, cx));
    assert!(kernel.panel(opened).closed);
}

#[gpui::test]
fn the_panel_can_be_hidden_while_profiling(cx: &mut TestAppContext) {
    let mut kernel = Kernel::boot(Some("novr"), Default::default(), false).unwrap();
    let (mut slots, mut panel) = (Slots::default(), None);
    set_profiling(cx, true);
    sync(&mut kernel, &mut slots, &mut panel, true, cx);
    assert!(panel.is_none() && slots.windows.is_empty());
    assert!(has_profiler(cx), "the profiler still records");
}

#[gpui::test]
fn closing_the_panel_from_the_os_stops_profiling(cx: &mut TestAppContext) {
    let mut kernel = Kernel::boot(Some("novr"), Default::default(), false).unwrap();
    let (mut slots, mut panel) = (Slots::default(), None);
    set_profiling(cx, true);
    sync(&mut kernel, &mut slots, &mut panel, false, cx);
    let opened = panel.unwrap();

    kernel.apply(opened, PanelCommand::Close);
    sync(&mut kernel, &mut slots, &mut panel, false, cx);
    assert!(panel.is_none());
    assert!(!cx.update(|cx| cx.global::<PanelControl>().profiling));
    assert!(!has_profiler(cx));
}
