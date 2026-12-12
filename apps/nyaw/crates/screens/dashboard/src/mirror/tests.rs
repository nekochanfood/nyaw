use super::*;
use crate::test_util::*;

/// 最小化されたウィンドウの画面には「復元」ボタンが表示され、押下すると同一ウィンドウを再配信する（再配信が最小化を復元する）。
#[gpui::test]
fn mirror_offers_restore_when_its_window_is_minimized(cx: &mut TestAppContext) {
    let source = kernel::desktop::mock::source("Editor", SourceKind::Window);
    let (_, cx) = cx.add_window_view(|_, cx| Mirror::new(4, Some(source), None, None, cx));
    cx.run_until_parked();
    cx.update(|_, cx| {
        cx.default_global::<PanelControl>()
            .panels
            .entry(4)
            .or_default()
            .status
            .desktop = Some(Status::Minimized)
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("mirror-retry").is_none());
    assert!(cx.debug_bounds("mirror-restore").is_some());
    take_commands(cx, 4);
    click(cx, "mirror-restore");
    assert_eq!(
        take_commands(cx, 4),
        [PanelCommand::Stream(
            Some(kernel::desktop::mock::source("Editor", SourceKind::Window)),
            DEFAULT_FRAME_RATE
        )]
    );
}

/// 配信が終了してもパネルに再試行ボタンを表示する。
#[gpui::test]
fn mirror_offers_retry_when_its_window_closes(cx: &mut TestAppContext) {
    let source = kernel::desktop::mock::source("Editor", SourceKind::Window);
    let (_, cx) = cx.add_window_view(|_, cx| Mirror::new(4, Some(source), None, None, cx));
    cx.run_until_parked();
    cx.update(|_, cx| {
        cx.default_global::<PanelControl>()
            .panels
            .entry(4)
            .or_default()
            .status
            .desktop = Some(Status::Closed)
    });
    cx.run_until_parked();
    assert!(take_commands(cx, 4).is_empty());
    assert!(cx.debug_bounds("mirror-retry").is_some());
    click(cx, "mirror-retry");
    assert_eq!(
        take_commands(cx, 4),
        [PanelCommand::Stream(
            Some(kernel::desktop::mock::source("Editor", SourceKind::Window)),
            DEFAULT_FRAME_RATE
        )]
    );
    cx.update(|_, cx| ui::redraw(4, cx));
    cx.run_until_parked();
    assert!(take_commands(cx, 4).is_empty());
}

#[gpui::test]
fn mirror_offers_retry_when_capture_fails(cx: &mut TestAppContext) {
    let source = kernel::desktop::mock::source("Editor", SourceKind::Window);
    let (_, cx) = cx.add_window_view(|_, cx| Mirror::new(4, Some(source.clone()), None, None, cx));
    cx.update(|_, cx| {
        cx.default_global::<PanelControl>()
            .panels
            .entry(4)
            .or_default()
            .status
            .desktop = Some(Status::Failed(kernel::desktop::Error(
            "capture stopped".into(),
        )))
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("mirror-retry").is_some());
    click(cx, "mirror-retry");
    assert_eq!(
        take_commands(cx, 4),
        [PanelCommand::Stream(Some(source), DEFAULT_FRAME_RATE)]
    );
}

#[gpui::test]
fn reconnecting_updates_the_mirrored_window_and_stream(cx: &mut TestAppContext) {
    let old = kernel::desktop::mock::source("Adobe Photoshop", SourceKind::Window);
    let next = kernel::desktop::mock::source("Untitled - Adobe Photoshop", SourceKind::Window);
    let (mirror, cx) = cx.add_window_view(|_, cx| {
        cx.set_global(Mirrors(vec![(old.clone(), 4, false)]));
        Mirror::new(4, Some(old), None, None, cx)
    });
    mirror.update(cx, |mirror, cx| mirror.restart(next.clone(), cx));
    assert_eq!(
        take_commands(cx, 4),
        [PanelCommand::Stream(Some(next.clone()), DEFAULT_FRAME_RATE)]
    );
    assert_eq!(
        cx.update(|_, cx| cx.global::<Mirrors>().0[0].0.name.clone()),
        next.name
    );
}

/// アプリがウィンドウを最小化すると（OS の操作やウィンドウの最小化ボタン）、デスクトップのタスクバーと同じくバーに
/// しまう。隠れてからバーのボタンで出すと、配信を始め直してウィンドウを戻す。隠す指示が反映される前には始め直さない。
#[gpui::test]
fn minimizing_a_window_stashes_it_and_showing_it_restores_the_window(cx: &mut TestAppContext) {
    let source = kernel::desktop::mock::source("Editor", SourceKind::Window);
    let bar = cx
        .add_window(|_, cx| {
            cx.default_global::<PanelControl>().dock = Some((1, BAR_TILT));
            Dashboard::new(1, summon, summon, cx)
        })
        .root(cx)
        .unwrap();
    let spec = mirror_spec(source.clone(), None, Some(bar.downgrade()), 2, false, false);
    let (_mirror, cx) = cx.add_window_view(|window, cx| {
        Waiter(spec.build(4, window, cx).downcast::<Mirror>().unwrap())
    });
    take_commands(cx, 4);
    let status = |cx: &mut gpui::VisualTestContext, f: &dyn Fn(&mut kernel::PanelStatus)| {
        cx.update(|_, cx| {
            f(&mut cx
                .default_global::<PanelControl>()
                .panels
                .entry(4)
                .or_default()
                .status)
        });
        cx.run_until_parked();
    };
    status(cx, &|s| s.desktop = Some(Status::Minimized));
    assert!(take_commands(cx, 4).contains(&PanelCommand::Hide(true)));
    assert!(bar.read_with(cx, |d, _| d.streams[0].stashed));
    // まだ隠れていない間の通知では、始め直さない。
    status(cx, &|s| s.lod = 1);
    assert!(take_commands(cx, 4).is_empty());
    status(cx, &|s| s.hidden = true);
    assert!(take_commands(cx, 4).is_empty());
    status(cx, &|s| s.hidden = false);
    assert_eq!(
        take_commands(cx, 4),
        [PanelCommand::Stream(Some(source), DEFAULT_FRAME_RATE)]
    );
}

/// nyaw の中のコンポジタのようなウィンドウ（特定のウィンドウで、アプリの ID を持つ）。
fn window(name: &str, app: &str, target: isize) -> Source {
    let mut source = kernel::desktop::mock::with_target(
        kernel::desktop::mock::source(name, SourceKind::Window),
        target,
    );
    source.app = Some(app.into());
    source
}

fn set_status(
    cx: &mut VisualTestContext,
    panel: PanelId,
    f: impl FnOnce(&mut kernel::PanelStatus),
) {
    cx.update(|_, cx| {
        f(&mut cx
            .default_global::<PanelControl>()
            .panels
            .entry(panel)
            .or_default()
            .status)
    });
    cx.run_until_parked();
}

/// 映していたウィンドウが閉じたら、パネルも閉じる。ただし、同じアプリが少しの間にウィンドウを出し直したら（X11 の
/// アプリはウィンドウを作り直すことがある）、閉じずにそれを映す。別のアプリのウィンドウは映さない。
#[gpui::test]
fn a_closed_window_closes_its_panel_unless_the_app_reopens_it(cx: &mut TestAppContext) {
    let old = window("Doc", "editor", 1);
    let (_, cx) = cx.add_window_view(|_, cx| {
        cx.set_global(Mirrors(vec![(old.clone(), 4, false)]));
        Mirror::new(4, Some(old.clone()), None, None, cx)
    });
    take_commands(cx, 4);
    // 待つ間は隠す（「閉じました」を見せず、デスクトップと同じくすぐ消える）。
    set_status(cx, 4, |s| s.desktop = Some(Status::Closed));
    assert_eq!(take_commands(cx, 4), [PanelCommand::Hide(true)]);
    assert!(!cx.update(|_, cx| hand_to_expecting(&window("Other", "viewer", 2), cx)));
    let next = window("Doc", "editor", 3);
    assert!(cx.update(|_, cx| hand_to_expecting(&next, cx)));
    assert_eq!(
        take_commands(cx, 4),
        [
            PanelCommand::Hide(false),
            PanelCommand::Stream(Some(next.clone()), DEFAULT_FRAME_RATE)
        ]
    );
    cx.executor().advance_clock(REOPEN_WAIT * 2);
    cx.run_until_parked();
    assert!(take_commands(cx, 4).is_empty());

    // 出し直さなければ、待ってから閉じる。
    set_status(cx, 4, |s| s.desktop = Some(Status::Streaming));
    set_status(cx, 4, |s| s.desktop = Some(Status::Closed));
    cx.executor().advance_clock(REOPEN_WAIT / 2);
    cx.run_until_parked();
    assert_eq!(take_commands(cx, 4), [PanelCommand::Hide(true)]);
    cx.executor().advance_clock(REOPEN_WAIT);
    cx.run_until_parked();
    assert_eq!(take_commands(cx, 4), [PanelCommand::Close]);
    // 閉じたパネルは、もう待たない。
    assert!(!cx.update(|_, cx| hand_to_expecting(&window("Doc", "editor", 5), cx)));
}

/// 起動を押した時点でバーにボタンを出し、ウィンドウが出たら同じボタンの名前を替えて映す。
#[gpui::test]
fn launching_adds_the_button_before_the_window_appears(cx: &mut TestAppContext) {
    let bar = cx
        .add_window(|_, cx| {
            cx.default_global::<PanelControl>().dock = Some((1, BAR_TILT));
            Dashboard::new(1, summon, summon, cx)
        })
        .root(cx)
        .unwrap();
    let app = InstalledApp {
        name: "Editor".into(),
        id: "editor".into(),
        exe: Some("editor".into()),
        icon: None,
    };
    let spec = launch_spec(app, None, Some(bar.downgrade()), 2, false);
    let (_mirror, cx) = cx.add_window_view(|window, cx| {
        Waiter(spec.build(4, window, cx).downcast::<Mirror>().unwrap())
    });
    let names = |cx: &mut VisualTestContext| {
        bar.read_with(cx, |d, _| {
            d.streams
                .iter()
                .map(|s| (s.panel(), s.name.to_string()))
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(names(cx), [(Some(4), "Editor".to_owned())]);
    let opened = window("Doc — Editor", "editor", 7);
    assert!(cx.update(|_, cx| hand_to_expecting(&opened, cx)));
    assert_eq!(names(cx), [(Some(4), "Doc — Editor".to_owned())]);
    assert!(take_commands(cx, 4).contains(&PanelCommand::Stream(Some(opened), DEFAULT_FRAME_RATE)));
}

/// 新しいウィンドウは新しいパネルで開く。別のアプリのウィンドウ（ALCOM から Unity を開くなど）は、アプリを起動した
/// ときと同じくはめる。映しているアプリの新しいウィンドウ（ブラウザーの新しいウィンドウなど）は、はめずに今のパネルの
/// 手前に独立して浮かべる。映しているウィンドウは開き直さない。
#[gpui::test]
fn a_new_window_opens_a_new_panel(cx: &mut TestAppContext) {
    let (bar, cx) = cx.add_window_view(|_, cx| {
        cx.default_global::<PanelControl>().dock = Some((1, BAR_TILT));
        Dashboard::new(1, summon, summon, cx)
    });
    let weak = bar.downgrade();
    // 別のアプリが開いたウィンドウは、はめる。
    let launched = window("Unity", "unity", 9);
    cx.update(|_, cx| windows_opened(vec![launched.clone()], &weak, cx));
    assert_eq!(
        cx.update(|_, cx| cx.global::<PanelControl>().spawns.len()),
        1
    );
    open_spawned(cx, 5);
    let sent = take_commands(cx, 5);
    assert!(sent.contains(&PanelCommand::Stream(
        Some(launched.clone()),
        DEFAULT_FRAME_RATE
    )));
    assert!(sent.iter().any(docked_to_bar));
    assert!(bar.read_with(cx, |d, _| d.streams.iter().any(|s| s.panel() == Some(5))));
    // 映しているウィンドウは開き直さない。
    cx.update(|_, cx| windows_opened(vec![launched], &weak, cx));
    assert!(cx.update(|_, cx| cx.global::<PanelControl>().spawns.is_empty()));
    // 同じアプリの新しいウィンドウは、はめずに浮かべる。
    let another = window("Unity 2", "unity", 10);
    cx.update(|_, cx| windows_opened(vec![another.clone()], &weak, cx));
    open_spawned(cx, 6);
    let sent = take_commands(cx, 6);
    assert!(sent.contains(&PanelCommand::Stream(Some(another), DEFAULT_FRAME_RATE)));
    assert!(!sent.iter().any(docked_to_bar));
    // 本体に付属するウィンドウは、何枚開いても本体のパネルに付け、閉じられるようにナビゲーションバーは持たせ、
    // バーのボタンは持たせない。
    cx.update(|_, cx| ui::install(cx));
    let buttons = bar.read_with(cx, |d, _| d.streams.len());
    for (panel, target) in [(7, 11), (8, 12)] {
        let mut floating = window("Inspector", "unity", target);
        floating.floating = true;
        cx.update(|_, cx| windows_opened(vec![floating], &weak, cx));
        let (parent, nav_bar) = cx.update(|_, cx| {
            let spec = &cx.global::<PanelControl>().spawns[0];
            (spec.parent(), spec.nav_bar_spec(panel, cx).is_some())
        });
        let parent = parent.unwrap();
        assert_eq!(
            (parent.panel, parent.docked, parent.dismiss),
            (5, true, false)
        );
        assert!(nav_bar);
        open_spawned(cx, panel);
    }
    assert_eq!(bar.read_with(cx, |d, _| d.streams.len()), buttons);
}

/// ウィンドウが閉じたらボタンもすぐ外し、同じアプリが出し直したら（映し直すので）もとの位置に戻す。
#[gpui::test]
fn the_button_goes_with_a_closed_window_and_returns_if_the_app_reopens_it(cx: &mut TestAppContext) {
    let old = window("Doc", "editor", 1);
    let bar = cx
        .add_window(|_, cx| {
            cx.default_global::<PanelControl>().dock = Some((1, BAR_TILT));
            Dashboard::new(1, summon, summon, cx)
        })
        .root(cx)
        .unwrap();
    let spec = mirror_spec(old.clone(), None, Some(bar.downgrade()), 2, false, false);
    let (_mirror, cx) = cx.add_window_view(|window, cx| {
        Waiter(spec.build(4, window, cx).downcast::<Mirror>().unwrap())
    });
    assert_eq!(bar.read_with(cx, |d, _| d.streams.len()), 1);
    set_status(cx, 4, |s| s.desktop = Some(Status::Closed));
    assert_eq!(bar.read_with(cx, |d, _| d.streams.len()), 0);
    let next = window("Doc", "editor", 3);
    assert!(cx.update(|_, cx| hand_to_expecting(&next, cx)));
    assert_eq!(bar.read_with(cx, |d, _| d.streams.len()), 1);
}

/// 終了ダイアログの「開く」は、そのアプリの本体のウィンドウだけを、ドックにはめずに開く。
#[gpui::test]
fn the_quit_dialog_opens_an_app_apart(cx: &mut TestAppContext) {
    let (bar, cx) = cx.add_window_view(|_, cx| {
        cx.default_global::<PanelControl>().dock = Some((1, BAR_TILT));
        Dashboard::new(1, summon, summon, cx)
    });
    let mut floating = window("Inspector", "unity", 11);
    floating.floating = true;
    let sources = vec![
        window("Unity", "unity", 9),
        floating,
        window("Paint", "paint", 12),
    ];
    bar.update(cx, |d, cx| d.open_app_apart("unity", sources, cx));
    assert_eq!(
        cx.update(|_, cx| cx.global::<PanelControl>().spawns.len()),
        1
    );
    open_spawned(cx, 5);
    let sent = take_commands(cx, 5);
    assert!(!sent.iter().any(docked_to_bar));
}

/// すでに映しているアプリの「開く」は、新しいパネルを作らず、そのパネルをドックから出して表示し直す。
/// 登録した処理（[`ui::ShowEmbeddedApp`]）は、ウィンドウの一覧を取り直してから開く。
#[gpui::test]
fn opening_a_mirrored_app_apart_moves_its_panel(cx: &mut TestAppContext) {
    let (bar, cx) = cx.add_window_view(|_, cx| {
        cx.default_global::<PanelControl>().dock = Some((1, BAR_TILT));
        Dashboard::new(1, summon, summon, cx)
    });
    let weak = bar.downgrade();
    let source = window("Editor", "editor", 9);
    cx.update(|_, cx| windows_opened(vec![source.clone()], &weak, cx));
    open_spawned(cx, 5);
    take_commands(cx, 5);
    bar.update(cx, |d, cx| d.open_app_apart("editor", vec![source], cx));
    assert!(cx.update(|_, cx| cx.global::<PanelControl>().spawns.is_empty()));
    let sent = take_commands(cx, 5);
    assert!(sent.contains(&PanelCommand::Parent(None)));
    assert!(sent.contains(&PanelCommand::Hide(false)));

    cx.update(|_, cx| {
        let show = cx.global::<ui::ShowEmbeddedApp>().0.clone();
        show("missing".into(), cx);
    });
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert!(cx.update(|_, cx| cx.global::<PanelControl>().spawns.is_empty()));
}

/// ダッシュボードのバーに並ぶ配信のナビゲーションバーでは、タイトルが押せるボタンになり、押すと同じ種類の配信だけの一覧が
/// 開く（ディスプレイならディスプレイ、アプリならアプリ）。付属するウィンドウなど、バーに並ばない配信のタイトルは押せない。
#[gpui::test]
fn title_opens_the_streams_of_its_own_kind(cx: &mut TestAppContext) {
    let bar = cx
        .add_window(|_, cx| {
            cx.default_global::<PanelControl>().dock = Some((1, BAR_TILT));
            Dashboard::new(1, summon, summon, cx)
        })
        .root(cx)
        .unwrap();
    let screen = |name: &str, n| {
        kernel::desktop::mock::with_target(
            kernel::desktop::mock::source(name, SourceKind::Screen),
            n,
        )
    };
    bar.update(cx, |d, cx| {
        d.add_stream(7, SourceKind::Window, "Editor".into(), None, false, cx);
        d.add_stream(8, SourceKind::Window, "Browser".into(), None, false, cx);
        d.add_stream(4, SourceKind::Screen, "Display 1".into(), None, true, cx);
        d.streams.push(Stream {
            key: "dashboard-screen-0".into(),
            target: Target::Source(screen("Display 2", 2)),
            kind: SourceKind::Screen,
            name: "Display 2".into(),
            icon: None,
            stashed: true,
        });
    });
    let spec = mirror_spec(
        screen("Display 1", 1),
        None,
        Some(bar.downgrade()),
        1,
        true,
        true,
    );
    let nav_spec = cx.update(|cx| {
        ui::install(cx);
        spec.nav_bar_spec(4, cx).unwrap()
    });
    let (_nav, ncx) =
        cx.add_window_view(|window, cx| ui::PanelRoot::new(nav_spec.build(5, window, cx)));
    ncx.update(|window, cx| {
        cx.default_global::<PanelControl>()
            .panels
            .entry(5)
            .or_default()
            .status
            .pointed = true;
        window.refresh();
    });
    ncx.run_until_parked();
    click(ncx, "nav-title");
    let popover = ncx.update(|_, cx| cx.default_global::<PanelControl>().spawns.pop().unwrap());
    assert!(
        popover.parent().is_some_and(|p| p.panel == 4 && p.dismiss),
        "配信パネルの上に開き、外側押下で閉じるはず"
    );
    let (_menu, mcx) =
        cx.add_window_view(|window, cx| ui::PanelRoot::new(popover.build(9, window, cx)));
    mcx.run_until_parked();
    for shown in ["dashboard-stream-4", "dashboard-screen-0"] {
        assert!(mcx.debug_bounds(shown).is_some(), "{shown}");
    }
    for hidden in ["dashboard-stream-7", "dashboard-stream-8"] {
        assert!(mcx.debug_bounds(hidden).is_none(), "{hidden}");
    }

    // アプリの配信からは、アプリの一覧が開く。
    let spec = mirror_spec(
        kernel::desktop::mock::source("Editor", SourceKind::Window),
        None,
        Some(bar.downgrade()),
        1,
        false,
        false,
    );
    let nav_spec = cx.update(|cx| spec.nav_bar_spec(7, cx).unwrap());
    let (_nav, ncx) =
        cx.add_window_view(|window, cx| ui::PanelRoot::new(nav_spec.build(5, window, cx)));
    ncx.update(|window, cx| {
        cx.default_global::<PanelControl>()
            .panels
            .entry(5)
            .or_default()
            .status
            .pointed = true;
        window.refresh();
    });
    ncx.run_until_parked();
    click(ncx, "nav-title");
    let popover = ncx.update(|_, cx| cx.default_global::<PanelControl>().spawns.pop().unwrap());
    let (_menu, mcx) =
        cx.add_window_view(|window, cx| ui::PanelRoot::new(popover.build(10, window, cx)));
    mcx.run_until_parked();
    for shown in ["dashboard-stream-7", "dashboard-stream-8"] {
        assert!(mcx.debug_bounds(shown).is_some(), "{shown}");
    }
    assert!(mcx.debug_bounds("dashboard-stream-4").is_none());

    // ダッシュボードのない配信と付属するウィンドウは、タイトルを押せない。
    let main = kernel::desktop::mock::source("Editor", SourceKind::Window);
    let specs = [
        mirror_spec(main.clone(), None, None, 1, false, false),
        attached_spec(main, None, 7, 0),
    ];
    for spec in specs {
        let nav_spec = cx.update(|cx| spec.nav_bar_spec(7, cx).unwrap());
        let (_nav, ncx) =
            cx.add_window_view(|window, cx| ui::PanelRoot::new(nav_spec.build(5, window, cx)));
        ncx.update(|window, cx| {
            cx.default_global::<PanelControl>()
                .panels
                .entry(5)
                .or_default()
                .status
                .pointed = true;
            window.refresh();
        });
        ncx.run_until_parked();
        assert!(ncx.debug_bounds("nav-close").is_some());
        assert!(ncx.debug_bounds("nav-title").is_none());
    }
}

/// `n` 番の取得元（`kind` の種類。特定のものを指す）。
fn target(name: &str, kind: SourceKind, n: isize) -> Source {
    kernel::desktop::mock::with_target(kernel::desktop::mock::source(name, kind), n)
}

/// ダッシュボード（バーはパネル 1。ドックを持つ）。
fn dashboard(cx: &mut TestAppContext) -> gpui::Entity<Dashboard> {
    cx.add_window(|_, cx| {
        cx.default_global::<PanelControl>().dock = Some((1, BAR_TILT));
        Dashboard::new(1, summon, summon, cx)
    })
    .root(cx)
    .unwrap()
}

/// パネル `id` で `source` を映し、バーにボタンを足す（`resident` はモニターの常駐配信）。
fn mirroring(
    cx: &mut TestAppContext,
    bar: &gpui::Entity<Dashboard>,
    id: PanelId,
    source: &Source,
    resident: bool,
) {
    let (shown, dashboard) = (source.clone(), bar.downgrade());
    cx.add_window_view(move |_, cx| {
        let mut mirrors = cx
            .try_global::<Mirrors>()
            .map_or(Vec::new(), |m| m.0.clone());
        mirrors.push((shown.clone(), id, resident));
        cx.set_global(Mirrors(mirrors));
        Mirror::new(id, Some(shown), None, Some(dashboard), cx)
    });
    let name = SharedString::from(source.name.clone());
    bar.update(cx, |d, cx| {
        d.add_stream(id, source.kind, name, None, resident, cx);
        if let Some(stream) = d.streams.iter_mut().find(|s| s.panel() == Some(id)) {
            stream.stashed = false;
        }
    });
}

/// バーのボタン `key` が指すもの（パネルか、パネルを作る前の取得元）と、しまっているか。
fn button(
    cx: &mut TestAppContext,
    bar: &gpui::Entity<Dashboard>,
    key: &str,
) -> (Option<PanelId>, Option<Source>, bool) {
    bar.read_with(cx, |d, _| {
        let s = d.streams.iter().find(|s| s.key.as_ref() == key).unwrap();
        let source = match &s.target {
            Target::Source(source) => Some(source.clone()),
            Target::Panel(_) => None,
        };
        (s.panel(), source, s.stashed)
    })
}

fn queued(cx: &mut TestAppContext, id: PanelId) -> Vec<PanelCommand> {
    cx.update(|cx| {
        std::mem::take(
            &mut cx
                .default_global::<PanelControl>()
                .panels
                .entry(id)
                .or_default()
                .commands,
        )
    })
}

fn retitled(cx: &mut TestAppContext, id: PanelId) -> SharedString {
    cx.update(|cx| ui::title_of(id, None, cx))
}

/// はめているディスプレイの配信で、タイトルの一覧からまだ開いていないディスプレイを選ぶと、新しいパネルを出さずに同じ
/// パネルで配信を切り替える。強調するボタンは選んだディスプレイに移り、映していたディスプレイのボタンは、パネルを作る
/// 前のボタンとして残る。
#[gpui::test]
fn switching_from_the_title_reuses_the_docked_panel(cx: &mut TestAppContext) {
    let bar = dashboard(cx);
    let (first, second) = (
        target("Display 1", SourceKind::Screen, 1),
        target("Display 2", SourceKind::Screen, 2),
    );
    mirroring(cx, &bar, 4, &first, true);
    bar.update(cx, |d, cx| {
        d.streams.push(Stream {
            key: "dashboard-screen-1".into(),
            target: Target::Source(second.clone()),
            kind: SourceKind::Screen,
            name: "Display 2".into(),
            icon: None,
            stashed: true,
        });
        ui::dock(4, cx);
    });
    queued(cx, 4);
    bar.update(cx, |d, cx| d.switch_in(4, "dashboard-screen-1", cx));
    assert_eq!(
        queued(cx, 4),
        [PanelCommand::Stream(
            Some(second.clone()),
            DEFAULT_FRAME_RATE
        )],
        "同じパネルで、選んだディスプレイを映す（はめ直さない）"
    );
    assert!(
        cx.update(|cx| cx.default_global::<PanelControl>().spawns.is_empty()),
        "新しいパネルは出さない"
    );
    assert_eq!(
        button(cx, &bar, "dashboard-screen-1"),
        (Some(4), None, false)
    );
    assert_eq!(
        cx.update(|cx| ui::docked_panel(cx)),
        Some(4),
        "はめたまま。強調するボタンは選んだディスプレイのもの"
    );
    let (panel, source, stashed) = button(cx, &bar, &stream_key(4));
    assert_eq!(panel, None);
    assert!(source.is_some_and(|s| s.same_target(&first)) && stashed);
    assert_eq!(retitled(cx, 4), "Display 2");
    assert!(cx.update(|cx| mirror_of(&second, cx)) == Some((4, true)));
    assert!(cx.update(|cx| mirror_of(&first, cx)).is_none());
}

/// バーで `panel` を指すボタン（しまっているか）。
fn button_of(
    cx: &mut TestAppContext,
    bar: &gpui::Entity<Dashboard>,
    panel: PanelId,
) -> (SharedString, bool) {
    bar.read_with(cx, |d, _| {
        let s = d.streams.iter().find(|s| s.panel() == Some(panel)).unwrap();
        (s.name.clone(), s.stashed)
    })
}

/// 独立したパネルから、ほかのパネルが映しているウィンドウを選ぶと、独立したパネルのまま映す。ほかのパネルは閉じずに、
/// そのウィンドウを映したまま最小化する。
#[gpui::test]
fn switching_from_a_standalone_panel_minimizes_the_other_one(cx: &mut TestAppContext) {
    let bar = dashboard(cx);
    let (editor, browser) = (
        target("Editor", SourceKind::Window, 7),
        target("Browser", SourceKind::Window, 8),
    );
    mirroring(cx, &bar, 7, &editor, false);
    mirroring(cx, &bar, 8, &browser, false);
    bar.update(cx, |_, cx| ui::dock(8, cx));
    queued(cx, 7);
    queued(cx, 8);
    bar.update(cx, |d, cx| d.switch_in(7, &stream_key(8), cx));
    assert_eq!(
        queued(cx, 8),
        [PanelCommand::Hide(true), PanelCommand::Parent(None)],
        "映していたほうは閉じずに、映したまま最小化する"
    );
    assert_eq!(
        queued(cx, 7),
        [PanelCommand::Stream(
            Some(browser.clone()),
            DEFAULT_FRAME_RATE
        )],
        "独立したまま（はめない）"
    );
    assert_eq!(
        cx.update(|cx| ui::docked_panel(cx)),
        None,
        "最小化したので外れる"
    );
    assert_eq!(button(cx, &bar, &stream_key(8)), (Some(7), None, false));
    assert_eq!(
        button_of(cx, &bar, 8),
        ("Browser".into(), true),
        "最小化したパネルにもボタンがある"
    );
    let (panel, source, _) = button(cx, &bar, &stream_key(7));
    assert_eq!(panel, None);
    assert!(source.is_some_and(|s| s.same_target(&editor)));
    assert_eq!(retitled(cx, 7), "Browser");
}

/// はめているパネルから、独立したパネルが映しているディスプレイを選ぶと、はめているパネルで映し、独立したほうは
/// 映したまま最小化する。強調するボタンは選んだディスプレイに移り、最小化したパネルはその隣のボタンで出せる。
#[gpui::test]
fn switching_the_docked_panel_minimizes_the_standalone_one(cx: &mut TestAppContext) {
    let bar = dashboard(cx);
    let (first, second) = (
        target("Display 1", SourceKind::Screen, 1),
        target("Display 2", SourceKind::Screen, 2),
    );
    mirroring(cx, &bar, 4, &first, true);
    mirroring(cx, &bar, 5, &second, true);
    bar.update(cx, |_, cx| ui::dock(4, cx));
    queued(cx, 4);
    queued(cx, 5);
    bar.update(cx, |d, cx| d.switch_in(4, &stream_key(5), cx));
    assert_eq!(
        queued(cx, 5),
        [PanelCommand::Hide(true), PanelCommand::Parent(None)]
    );
    assert_eq!(
        queued(cx, 4),
        [PanelCommand::Stream(
            Some(second.clone()),
            DEFAULT_FRAME_RATE
        )]
    );
    assert_eq!(button(cx, &bar, &stream_key(5)), (Some(4), None, false));
    assert_eq!(cx.update(|cx| ui::docked_panel(cx)), Some(4));
    let keys: Vec<_> = bar.read_with(cx, |d, _| d.streams.iter().map(|s| s.panel()).collect());
    let chosen = keys.iter().position(|&p| p == Some(4)).unwrap();
    assert_eq!(
        keys.get(chosen + 1),
        Some(&Some(5)),
        "選んだボタンの隣に並ぶ"
    );
    let (panel, source, stashed) = button(cx, &bar, &stream_key(4));
    assert!(panel.is_none() && stashed);
    assert!(source.is_some_and(|s| s.same_target(&first)));

    // 最小化したパネルは、そのボタンで出せる（はめていた配信はしまう）。
    let key = bar.read_with(cx, |d, _| {
        d.streams
            .iter()
            .find(|s| s.panel() == Some(5))
            .unwrap()
            .key
            .clone()
    });
    bar.update(cx, |d, cx| d.activate(&key, cx));
    assert_eq!(cx.update(|cx| ui::docked_panel(cx)), Some(5));
    assert!(queued(cx, 4).contains(&PanelCommand::Hide(true)));
    assert_eq!(button_of(cx, &bar, 5), ("Display 2".into(), false));
}

/// まだパネルを作っていないウィンドウを選ぶと、映していたウィンドウのボタンはパネルを作る前のボタンとして残り、押すと
/// また開いてはめる（はめていた配信は閉じずにしまう）。
#[gpui::test]
fn the_window_left_behind_reopens_from_its_button(cx: &mut TestAppContext) {
    let bar = dashboard(cx);
    let (editor, browser) = (
        target("Editor", SourceKind::Window, 7),
        target("Browser", SourceKind::Window, 8),
    );
    mirroring(cx, &bar, 7, &editor, false);
    bar.update(cx, |d, cx| {
        d.streams.push(Stream {
            key: "dashboard-stream-8".into(),
            target: Target::Source(browser.clone()),
            kind: SourceKind::Window,
            name: "Browser".into(),
            icon: None,
            stashed: true,
        });
        ui::dock(7, cx);
        d.switch_in(7, "dashboard-stream-8", cx);
    });
    let (panel, source, stashed) = button(cx, &bar, &stream_key(7));
    assert!(panel.is_none() && stashed);
    assert!(source.is_some_and(|s| s.same_target(&editor)));
    queued(cx, 7);
    bar.update(cx, |d, cx| d.activate(&stream_key(7), cx));
    assert!(
        queued(cx, 7).contains(&PanelCommand::Hide(true)),
        "はめていた配信はしまう"
    );
    let spec = cx.update(|cx| cx.default_global::<PanelControl>().spawns.pop().unwrap());
    let (_reopened, wcx) = cx.add_window_view(|window, cx| {
        Waiter(spec.build(11, window, cx).downcast::<Mirror>().unwrap())
    });
    assert_eq!(
        take_commands(wcx, 11)
            .into_iter()
            .filter(|c| matches!(c, PanelCommand::Stream(..)))
            .collect::<Vec<_>>(),
        [PanelCommand::Stream(
            Some(editor.clone()),
            DEFAULT_FRAME_RATE
        )]
    );
    assert_eq!(
        button(cx, &bar, &stream_key(7)),
        (Some(11), None, false),
        "同じボタンが新しいパネルを指す"
    );

    // 開き直したパネルから、ブラウザーを選ぶと、ブラウザーを映していたパネルは映したまま最小化する。
    bar.update(cx, |d, cx| d.switch_in(11, "dashboard-stream-8", cx));
    assert_eq!(
        button(cx, &bar, "dashboard-stream-8"),
        (Some(11), None, false)
    );
    assert_eq!(button_of(cx, &bar, 7), ("Browser".into(), true));
}

/// パネルを作る前のウィンドウのボタンは、ウィンドウが閉じたら外す。
#[gpui::test]
fn the_button_left_behind_goes_with_its_window(cx: &mut TestAppContext) {
    let bar = dashboard(cx);
    let (editor, browser) = (
        target("Editor", SourceKind::Window, 7),
        target("Browser", SourceKind::Window, 8),
    );
    mirroring(cx, &bar, 7, &editor, false);
    bar.update(cx, |d, cx| {
        d.streams.push(Stream {
            key: "dashboard-stream-8".into(),
            target: Target::Source(browser.clone()),
            kind: SourceKind::Window,
            name: "Browser".into(),
            icon: None,
            stashed: true,
        });
        d.switch_in(7, "dashboard-stream-8", cx);
        d.forget_sources(std::slice::from_ref(&browser), cx);
    });
    assert!(
        bar.read_with(cx, |d, _| d.streams.iter().any(|s| s.key == stream_key(7))),
        "ほかのウィンドウが閉じても残る"
    );
    bar.update(cx, |d, cx| {
        d.forget_sources(std::slice::from_ref(&editor), cx)
    });
    assert!(bar.read_with(cx, |d, _| d.streams.iter().all(|s| s.key != stream_key(7))));
}

/// ロックダウン中は、タイトルの一覧から選んでも切り替えない。
#[gpui::test]
fn switching_from_the_title_is_refused_during_lockdown(cx: &mut TestAppContext) {
    let bar = dashboard(cx);
    let (first, second) = (
        target("Display 1", SourceKind::Screen, 1),
        target("Display 2", SourceKind::Screen, 2),
    );
    mirroring(cx, &bar, 4, &first, true);
    mirroring(cx, &bar, 5, &second, true);
    queued(cx, 4);
    queued(cx, 5);
    cx.update(|cx| cx.default_global::<PanelControl>().settings.lockdown = true);
    bar.update(cx, |d, cx| d.switch_in(4, &stream_key(5), cx));
    assert_eq!(queued(cx, 4), []);
    assert_eq!(queued(cx, 5), []);
    assert_eq!(button(cx, &bar, &stream_key(5)), (Some(5), None, false));
}
