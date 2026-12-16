use super::*;
use crate::test_util::*;

#[gpui::test]
fn laser_click_reaches_gpui_view(cx: &mut TestAppContext) {
    let (testing, cx) = cx.add_window_view(|_, _| Probe::default());
    cx.run_until_parked();
    let c = cx.debug_bounds("probe").expect("button rendered").center();
    let pos = Vec2::new(c.x.into(), c.y.into());

    let mut bridge = PointerBridge::default();
    for ev in [
        PointerEvent::Move { pos },
        PointerEvent::Down { pos },
        PointerEvent::Up { pos },
        PointerEvent::Leave,
    ] {
        for input in bridge.translate(ev, PointerMode::Mouse) {
            cx.update(|window, cx| {
                window.dispatch_event(input, cx);
            });
        }
    }
    cx.run_until_parked();
    assert_eq!(testing.read_with(cx, |h, _| h.clicks), 1);
}

#[gpui::test]
fn hiding_a_hovered_panel_clears_its_tooltip(cx: &mut TestAppContext) {
    let (owner, cx) = cx.add_window_view(|_, _| Probe::default());
    let mut kernel =
        Kernel::with_backend(vr::mock::MockBackend::default(), kernel::Config::default());
    let panel = kernel
        .add_panel("bar", kernel::Pose::IDENTITY, Vec2::ONE, (100, 100))
        .unwrap();
    let hand = Hand::Right;
    let mut bridge = PointerBridge::default();
    let pos = Vec2::splat(50.);
    bridge.translate(PointerEvent::Move { pos }, PointerMode::Mouse);
    let mut bridges = HashMap::from([((panel, hand), bridge)]);
    cx.update(|window, cx| {
        let windows = [(panel, window.window_handle().window_id())];
        requests::tooltip::hover_tooltip(
            "dashboard-qr",
            "Read QR".into(),
            owner.clone().into_any().downgrade(),
            true,
            window,
            cx,
        );
        sync_tooltips(&kernel, &bridges, windows, cx);
        assert_eq!(cx.global::<PanelControl>().tooltip[&hand], "Read QR");
        kernel.apply(panel, kernel::PanelCommand::Hide(true));
        for (id, h, input) in pump(&mut kernel, &mut bridges) {
            dispatch_input(id, h, input, window, cx);
        }
        sync_tooltips(&kernel, &bridges, windows, cx);
        assert!(!cx.global::<PanelControl>().tooltip.contains_key(&hand));
        assert!(cx.global::<Tooltips>().0.is_empty());
        kernel.apply(panel, kernel::PanelCommand::Hide(false));
        assert!(
            !bridges
                .get_mut(&(panel, hand))
                .unwrap()
                .translate(PointerEvent::Move { pos }, PointerMode::Mouse)
                .is_empty()
        );
    });
}

#[gpui::test]
fn slots_forget_removes_closed_windows_without_reusing_indexes(cx: &mut TestAppContext) {
    let (_probe, _cx) = cx.add_window_view(|_, _| Probe::default());
    let handle = cx.windows()[0];
    let mut slots = Slots::default();
    slots.push((0, handle));
    // ウィンドウを持たないパネル（1）が欠番になる。
    slots.push((2, handle));
    slots.push((3, handle));
    slots.forget_closed(|panel| panel != 2);
    assert_eq!(slots.open, [2]);
    assert_eq!(slots.windows, [(2, handle)]);
    assert_eq!(slots.opened, 3, "オーバーレイのキーの連番は再利用しない");
    assert_eq!(slots.window(2), handle);
}

#[gpui::test]
fn a_state_change_does_not_hurry_a_panel_whose_readback_keeps_failing(cx: &mut TestAppContext) {
    let (_probe, _cx) = cx.add_window_view(|_, _| Probe::default());
    let handle = cx.windows()[0];
    let mut slots = Slots::default();
    for p in 0..3 {
        slots.push((p, handle));
    }
    let mut failing = HashSet::new();
    // パネル 1 は 2 回続けて読み戻しに失敗した。
    retry(&mut failing, &mut slots.drawn, &mut slots.idle, 1);
    retry(&mut failing, &mut slots.drawn, &mut slots.idle, 1);
    let at = Instant::now();
    slots.drawn[2] = Some(at);
    slots.idle[2] = IDLE_REDRAW;
    let kept = (slots.drawn[1], slots.idle[1]);
    // パネル 0 の状態が変わった。
    redraw_others(&slots.open, &mut slots.drawn, &mut slots.idle, 0, &failing);
    assert_eq!((slots.drawn[1], slots.idle[1]), kept);
    assert!(kept.1 >= IDLE_REDRAW);
    // ふつうのパネルは、次のフレームで描き直す。
    assert_eq!(
        slots.drawn[2],
        Some(at.checked_sub(RETRY_MAX).unwrap_or(at))
    );
    assert_eq!(slots.idle[2], Duration::ZERO);
}

#[gpui::test]
fn sync_panel_applies_commands_and_reports_status(cx: &mut TestAppContext) {
    let mut kernel = Kernel::boot(Some("novr"), Default::default(), false).unwrap();
    let panel = kernel
        .add_panel("t", Pose::IDENTITY, Vec2::ONE, PANEL_PX)
        .unwrap();
    cx.update(|cx| {
        commands(
            panel,
            [
                PanelCommand::Attach(Device::Hmd, Pose::IDENTITY),
                PanelCommand::Lock(true),
            ],
            cx,
        );
        sync_panel(&mut kernel, panel, cx);
        let ctl = &cx.global::<PanelControl>().panels[&panel];
        assert!(ctl.commands.is_empty());
        assert_eq!(
            ctl.status,
            PanelStatus {
                runtime: Some(Runtime::NoVr),
                attached: Some(Device::Hmd),
                locked: true,
                animated: true,
                // 音声出力の準備は別のスレッドで進むので、値は実行のたびに変わりうる。
                audio: ctl.status.audio,
                ..Default::default()
            }
        );
    });
}
