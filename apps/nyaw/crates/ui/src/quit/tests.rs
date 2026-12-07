use super::*;
use gpui::{Modifiers, TestAppContext, VisualTestContext};
use kernel::PanelCommand;

fn app(id: &str, dialogs: usize) -> EmbeddedApp {
    EmbeddedApp {
        id: id.into(),
        name: id.into(),
        icon: None,
        dialogs,
    }
}

/// 終了を選択するとアプリを終了し、キャンセルならダイアログのみ閉じる。
#[gpui::test]
fn quits_or_cancels(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| QuitDialog::new(7, quit_app, Vec::new()));
    cx.run_until_parked();
    assert_eq!(click(cx, "quit-cancel"), (vec![PanelCommand::Close], false));
    assert!(click(cx, "quit-confirm").1);
}

/// `selector` を押し、パネル 7 への操作と、終了の要求を返す。
fn click(cx: &mut VisualTestContext, selector: &'static str) -> (Vec<PanelCommand>, bool) {
    cx.run_until_parked();
    let at = cx.debug_bounds(selector).expect(selector).center();
    cx.simulate_click(at, Modifiers::none());
    cx.update(|_, cx| {
        let control = cx.default_global::<PanelControl>();
        // 大きさを合わせる操作は除く。
        let commands = control.panels.entry(7).or_default().commands.clone();
        let commands = commands
            .into_iter()
            .filter(|c| !matches!(c, PanelCommand::Resize(..)))
            .collect();
        (commands, control.quit)
    })
}

fn quit_requested(cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| cx.default_global::<PanelControl>().quit)
}

/// アプリは 1 つずつ閉じるよう頼み、閉じたら次へ進む。閉じないアプリ（時間切れ、ダイアログが出た）は拒んだと
/// みなして次へ進み、最後に終わる。
#[test]
fn apps_are_closed_one_at_a_time() {
    let start = Instant::now();
    let at = |seconds: u64| start + Duration::from_secs(seconds);
    let mut sequence = Sequence::default();
    let apps = [app("a", 0), app("b", 0), app("c", 0)];

    assert_eq!(sequence.step(&apps, at(0)), Step::Close("a".into()));
    assert_eq!(
        sequence.step(&apps, at(1)),
        Step::Wait,
        "a が閉じるまで次へ進まない"
    );
    // a が閉じた。
    let apps = [app("b", 0), app("c", 0)];
    assert_eq!(sequence.step(&apps, at(2)), Step::Close("b".into()));
    // b は保存の確認を出した。出た直後は、閉じる途中かもしれないので待つ。
    let apps = [app("b", 1), app("c", 0)];
    assert_eq!(sequence.step(&apps, at(2)), Step::Wait);
    assert_eq!(sequence.step(&apps, at(3)), Step::Close("c".into()));
    // c は応答しない。
    assert_eq!(sequence.step(&apps, at(7)), Step::Wait);
    assert_eq!(sequence.step(&apps, at(8)), Step::Done);
    assert_eq!(
        sequence.refused.iter().collect::<Vec<_>>(),
        ["b", "c"],
        "閉じなかったアプリを覚える"
    );
}

/// 前から出ているダイアログは、閉じるのを拒んだことにしない。
#[test]
fn a_dialog_that_was_already_open_is_not_a_refusal() {
    let start = Instant::now();
    let mut sequence = Sequence::default();
    let apps = [app("a", 1)];
    assert_eq!(sequence.step(&apps, start), Step::Close("a".into()));
    assert_eq!(
        sequence.step(&apps, start + Duration::from_secs(2)),
        Step::Wait
    );
}

/// 強制終了は了承されたアプリだけに行う。SIGTERM で終わらなければ SIGKILL を送り、それでも残るものは諦める。
#[test]
fn forced_apps_are_terminated_then_killed() {
    let start = Instant::now();
    let at = |seconds: u64| start + Duration::from_secs(seconds);
    let mut sequence = Sequence {
        refused: ["a".to_owned()].into(),
        forced: ["a".to_owned()].into(),
        ..Sequence::default()
    };
    let apps = [app("a", 1), app("new", 0)];
    assert_eq!(sequence.step(&apps, at(0)), Step::Terminate("a".into()));
    assert_eq!(sequence.step(&apps, at(2)), Step::Wait);
    assert_eq!(sequence.step(&apps, at(3)), Step::Kill("a".into()));
    assert_eq!(sequence.step(&apps, at(4)), Step::Wait);
    // 残った a は諦め、了承していないアプリは普通に閉じるよう頼む。
    assert_eq!(sequence.step(&apps, at(6)), Step::Close("new".into()));
    assert_eq!(sequence.step(&[app("a", 1)], at(7)), Step::Done);
}

/// アプリがあるときは、名前の一覧を出して確認する。閉じないアプリが残ったら強制終了を出し、1 回押すと始める。
#[gpui::test]
fn refusing_apps_need_a_confirmed_force_quit(cx: &mut TestAppContext) {
    let (dialog, cx) =
        cx.add_window_view(|_, _| QuitDialog::new(7, quit_app, vec![app("editor", 0)]));
    cx.run_until_parked();
    assert!(cx.debug_bounds("quit-app-editor").is_some());

    click(cx, "quit-confirm");
    assert!(!quit_requested(cx), "アプリが閉じるまで nyaw は終了しない");
    let start = Instant::now();
    let advance = |cx: &mut VisualTestContext, apps: Vec<EmbeddedApp>, seconds: u64| {
        dialog.update(cx, |dialog, cx| {
            dialog.advance(apps, start + Duration::from_secs(seconds), cx)
        });
        cx.run_until_parked();
    };
    advance(cx, vec![app("editor", 0)], 0);
    assert!(cx.debug_bounds("quit-closing-editor").is_some());
    advance(cx, vec![app("editor", 1)], 2);
    advance(cx, vec![app("editor", 1)], 3);
    assert!(cx.debug_bounds("quit-force").is_some());
    assert!(cx.debug_bounds("quit-confirm").is_none());

    click(cx, "quit-force");
    assert_eq!(dialog.read_with(cx, |d, _| d.phase), Phase::Closing);
    assert!(!quit_requested(cx));
    advance(cx, vec![app("editor", 1)], 4);
    // アプリが終了したら、nyaw も終了する。
    advance(cx, Vec::new(), 5);
    assert!(quit_requested(cx));
}

/// 利用者がアプリの画面で保存して閉じたら、普通の確認に戻る（勝手には終了しない）。
#[gpui::test]
fn saving_in_the_app_returns_to_the_question(cx: &mut TestAppContext) {
    let (dialog, cx) =
        cx.add_window_view(|_, _| QuitDialog::new(7, quit_app, vec![app("editor", 0)]));
    click(cx, "quit-confirm");
    let start = Instant::now();
    dialog.update(cx, |d, cx| {
        d.advance(vec![app("editor", 0)], start, cx);
        d.advance(vec![app("editor", 0)], start + CLOSE_WAIT, cx);
        assert_eq!(d.phase, Phase::Refused);
        d.advance(Vec::new(), start + CLOSE_WAIT, cx);
        assert_eq!(d.phase, Phase::Ask);
    });
    assert!(!quit_requested(cx));
    assert!(click(cx, "quit-confirm").1);
}

/// パネルの高さは、開いた後に増減する一覧に合わせる（下のボタンの下に余白を残さない）。
#[gpui::test]
fn the_panel_follows_the_height_of_its_content(cx: &mut TestAppContext) {
    let apps = vec![app("a", 0), app("b", 0), app("c", 0)];
    let (dialog, cx) = cx.add_window_view(|_, _| QuitDialog::new(7, quit_app, apps));
    let heights = |cx: &mut VisualTestContext| -> Vec<u32> {
        cx.run_until_parked();
        cx.update(|_, cx| {
            let panel = cx
                .default_global::<PanelControl>()
                .panels
                .entry(7)
                .or_default();
            panel
                .commands
                .iter()
                .filter_map(|c| match c {
                    PanelCommand::Resize(_, h) => Some(*h),
                    _ => None,
                })
                .collect()
        })
    };
    let first = heights(cx);
    dialog.update(cx, |d, cx| d.advance(vec![app("a", 0)], Instant::now(), cx));
    let after = heights(cx);
    assert!(after.last() < first.last(), "{first:?} {after:?}");
}

/// 一覧の右端の「開く」は、そのアプリのウィンドウを開く処理を呼ぶ。nyaw は終了せず、ダイアログも閉じない。
#[gpui::test]
fn each_app_has_a_button_that_opens_its_window(cx: &mut TestAppContext) {
    let shown = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let record = shown.clone();
    cx.update(|cx| {
        cx.set_global(ShowEmbeddedApp(std::rc::Rc::new(move |id, _| {
            record.borrow_mut().push(id)
        })))
    });
    let (_, cx) = cx.add_window_view(|_, _| QuitDialog::new(7, quit_app, vec![app("editor", 0)]));
    assert_eq!(click(cx, "quit-open-editor"), (Vec::new(), false));
    assert_eq!(*shown.borrow(), ["editor"]);
}

/// 起動仕様は、説明の長さに合わせた大きさで、ナビゲーションバーを持たない。
#[gpui::test]
fn the_dialog_spec_is_sized_to_its_content(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| QuitDialog::new(7, quit_app, Vec::new()));
    cx.update(|window, cx| {
        let spec = quit_dialog(window, cx, quit_app, |build| PanelSpec::spawn(1, build));
        let (width, height) = spec.resolution();
        assert_eq!(width, components::DIALOG_WIDTH);
        assert!(height > 0);
        assert!(spec.nav_bar_spec(2, cx).is_none());
    });
}
