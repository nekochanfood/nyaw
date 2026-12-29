//! アプリの動作（[`Shell`]）を呼び出すことの検証。呼び出しを記録する [`Shell`] を差し込む。

use std::{cell::RefCell, rc::Rc};

use super::*;
use crate::test_util::*;
use kernel::overlay::{Drag, Gesture, Overlay, Steer};
use kernel::vr::{Quat, RawController, Vec3, VrBackend, mock::MockBackend};

#[derive(Default)]
struct Log {
    calls: Vec<String>,
    /// [`Shell::sync_settings`] が次に返す値。
    settings_changed: bool,
    dim: bool,
}

#[derive(Clone, Default)]
struct Recorder(Rc<RefCell<Log>>);

impl Recorder {
    fn push(&self, call: String) {
        self.0.borrow_mut().calls.push(call);
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut self.0.borrow_mut().calls)
    }
}

impl Shell for Recorder {
    fn sync_settings(
        &self,
        _: &toml::Table,
        store: Option<&kernel::config::Store>,
        _: &mut App,
    ) -> bool {
        assert!(
            store.is_none(),
            "テスト用のカーネルは設定ファイルを持たない"
        );
        std::mem::take(&mut self.0.borrow_mut().settings_changed)
    }

    fn dims(&self, _: PanelId, _: &App) -> bool {
        self.0.borrow().dim
    }

    fn nav_bar(&self, owner: PanelId, bar: Bar) -> Option<PanelSpec> {
        self.push(format!("nav_bar {owner} dockable={}", bar.dockable));
        Some(PanelSpec::root(Pose::IDENTITY, |_, _, _| Probe::default()))
    }

    fn panel_changed(
        &self,
        panel: PanelId,
        before: &PanelStatus,
        after: &PanelStatus,
        _: &mut App,
    ) {
        self.push(format!(
            "changed {panel} grabbed={}->{}",
            before.grabbed, after.grabbed
        ));
    }

    fn dock_snapped(&self, panel: PanelId, docked: bool, _: &mut App) {
        self.push(format!("snapped {panel} {docked}"));
    }

    fn ime_event(&self, event: kernel::subsystems::ime::Event, _: &mut App) {
        self.push(format!("{event:?}"));
    }

    fn desktop_ime_event(&self, event: kernel::subsystems::ime::desktop::Event, _: &mut App) {
        self.push(format!("{event:?}"));
    }

    fn before_input(&self, panel: PanelId, _: &PlatformInput, _: &mut App) {
        self.push(format!("before {panel}"));
    }

    fn after_input(&self, panel: PanelId, _: Hand, _: &mut Window, _: &mut App) {
        self.push(format!("after {panel}"));
    }
}

/// 右手で頭（原点）から `to` 方向を照準し、グラブ・解放を60 tick 継続する。
fn hand(kernel: &mut Kernel<MockBackend>, to: Vec3, grab: bool) {
    kernel.subsystems.backend.frame.controllers = vec![RawController {
        hand: Hand::Right,
        profile: "valve/index_controller".into(),
        model: String::new(),
        aim: Pose::new(
            Vec3::ZERO,
            Quat::from_rotation_arc(Vec3::NEG_Z, to.normalize()),
        ),
        inputs: vec![("squeeze/value".into(), if grab { 1.0 } else { 0.0 })],
    }];
    for _ in 0..60 {
        kernel.tick();
    }
}

/// はまっている画面を掴むと外し、離すとはめる操作。
#[derive(Debug, Default)]
struct DockByHand;

impl Gesture for DockByHand {
    fn drag(&mut self, overlay: &mut Overlay, drag: &Drag) -> Option<Steer> {
        if overlay.in_dock(drag.panel) {
            overlay.undock(drag.panel);
            overlay.snap_dock(drag.panel, false);
        }
        None
    }

    fn released(&mut self, ov: &mut Overlay, vr: &mut dyn VrBackend, _: Hand, panel: PanelId) {
        ov.snap_dock(panel, true);
        ov.dock(vr, panel);
    }
}

/// アプリの操作がドックの画面を着脱すると、ドック状態の記録（[`docked`]）が追従し、操作が通知した着脱をアプリに通知する。
/// [`dock`] で装着したときは通知しない。
#[gpui::test]
fn docking_by_a_gesture_updates_docked(cx: &mut TestAppContext) {
    let recorder = Recorder::default();
    cx.update(|cx| set_shell(recorder.clone(), cx));
    let mut kernel = Kernel::with_backend(MockBackend::default(), Default::default());
    kernel.gestures_mut().get::<DockByHand>();
    let at = |y: f32| Pose::new(Vec3::new(0.0, y, -1.0), Quat::IDENTITY);
    let bar = kernel
        .add_panel("bar", at(-0.3), Vec2::new(1.0, 0.1), (1000, 100))
        .unwrap();
    let screen = kernel
        .add_panel("screen", at(0.0), Vec2::new(0.4, 0.3), (400, 300))
        .unwrap();
    kernel.apply(screen, PanelCommand::Animated(false));
    kernel.apply(screen, PanelCommand::Dockable(true));
    // ドック状態の記録と、アプリへの吸着の知らせ。
    let sync = |kernel: &mut Kernel<MockBackend>, cx: &mut TestAppContext| {
        let docked = cx.update(|cx| {
            for p in [bar, screen] {
                sync_panel(kernel, p, cx);
            }
            docked(cx)
        });
        let snaps: Vec<_> = recorder
            .take()
            .into_iter()
            .filter(|c| c.starts_with("snapped"))
            .collect();
        (docked, snaps)
    };
    let snapped = |docked: bool| vec![format!("snapped {screen} {docked}")];
    let none = Vec::<String>::new;
    cx.update(|cx| {
        offer_dock(bar, 0.0, cx);
        dock(screen, cx);
    });
    assert_eq!(sync(&mut kernel, cx), (Some(screen), none()));
    kernel.tick();
    let slot = kernel.panel(screen).pose.position;
    hand(&mut kernel, slot, true);
    assert_eq!(kernel.panel(screen).parent, None);
    assert_eq!(sync(&mut kernel, cx), (None, snapped(false)));
    hand(&mut kernel, slot, false);
    assert_eq!(kernel.panel(screen).parent.map(|p| p.panel), Some(bar));
    assert_eq!(sync(&mut kernel, cx), (Some(screen), snapped(true)));
}

/// パネルの状態が変わると前後の状態をアプリに通知し、アプリの設定が変わると全パネルを再描画する。
#[gpui::test]
fn sync_panel_reports_changes_to_the_app(cx: &mut TestAppContext) {
    let recorder = Recorder::default();
    cx.update(|cx| set_shell(recorder.clone(), cx));
    let mut kernel = Kernel::with_backend(MockBackend::default(), Default::default());
    let pose = Pose::new(Vec3::new(0.0, 0.0, -1.0), Quat::IDENTITY);
    let panel = kernel
        .add_panel("panel", pose, Vec2::new(0.4, 0.3), (400, 300))
        .unwrap();
    kernel.apply(panel, PanelCommand::Animated(false));
    let sync = |kernel: &mut Kernel<MockBackend>, cx: &mut TestAppContext| {
        let changed = cx.update(|cx| sync_panel(kernel, panel, cx));
        (changed, recorder.take())
    };
    sync(&mut kernel, cx);
    assert_eq!(sync(&mut kernel, cx), (false, vec![]));
    hand(&mut kernel, pose.position, true);
    assert_eq!(
        sync(&mut kernel, cx),
        (true, vec![format!("changed {panel} grabbed=false->true")])
    );
    recorder.0.borrow_mut().settings_changed = true;
    assert_eq!(
        sync(&mut kernel, cx),
        (true, vec![format!("changed {panel} grabbed=true->true")]),
        "アプリの設定の変化"
    );
    assert_eq!(sync(&mut kernel, cx), (false, vec![]));
    // 暗くする指定は、値が変わったときにカーネルへ送る。
    recorder.0.borrow_mut().dim = true;
    sync(&mut kernel, cx);
    assert!(kernel.panel(panel).dimmed);
    recorder.0.borrow_mut().dim = false;
    sync(&mut kernel, cx);
    assert!(!kernel.panel(panel).dimmed);
}

/// 開いた直後に適用する操作は、仕様で指定したものだけ（既定の仕様では何も適用しない）。
#[test]
fn setup_lists_only_what_the_spec_asks_for() {
    let spec = || PanelSpec::root(Pose::IDENTITY, |_, _, _| Probe::default());
    assert_eq!(spec().setup(), []);
    assert_eq!(
        spec().lockdown().reach(0.3).dockable().setup(),
        [
            PanelCommand::Lockdown(true),
            PanelCommand::Reach(Some(0.3)),
            PanelCommand::Dockable(true),
        ]
    );
}

/// ナビゲーションバーは、アプリが起動仕様を返す場合に付く。外した指定のパネルには付けない。
#[gpui::test]
fn the_app_provides_the_nav_bar(cx: &mut TestAppContext) {
    let spec = || PanelSpec::root(Pose::IDENTITY, |_, _, _| Probe::default());
    assert!(
        cx.update(|cx| spec().nav_bar_spec(1, cx)).is_none(),
        "既定では付けない"
    );
    let recorder = Recorder::default();
    cx.update(|cx| set_shell(recorder.clone(), cx));
    let bar = cx
        .update(|cx| spec().dockable().nav_bar_spec(1, cx))
        .unwrap();
    assert_eq!(bar.nav_bar_of(), Some(1));
    assert_eq!(recorder.take(), ["nav_bar 1 dockable=true"]);
    assert!(
        cx.update(|cx| bar.nav_bar_spec(2, cx)).is_none(),
        "バーにはバーを付けない"
    );
    assert!(
        cx.update(|cx| spec().without_nav_bar().nav_bar_spec(1, cx))
            .is_none()
    );
}

/// 入力の配送の前後でアプリを呼ぶ。
#[gpui::test]
fn input_is_wrapped_by_the_app(cx: &mut TestAppContext) {
    let recorder = Recorder::default();
    cx.update(|cx| set_shell(recorder.clone(), cx));
    let (_, cx) = cx.add_window_view(|_, _| Probe::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        let input = PlatformInput::MouseMove(MouseMoveEvent {
            position: Point::default(),
            pressed_button: None,
            modifiers: Default::default(),
        });
        dispatch_input(3, Hand::Right, input, window, cx);
    });
    assert_eq!(recorder.take(), ["before 3", "after 3"]);
}

/// 持ち主が隠れていても、表示用（[`docked_panel`]）は装着中の画面を返す。
/// 操作用（[`docked`]）は隠れた持ち主では無効なまま（ドッキング操作を受け付けないため）。
#[gpui::test]
fn docked_panel_stays_docked_while_the_owner_is_hidden(cx: &mut TestAppContext) {
    cx.update(|cx| {
        {
            let ctl = cx.default_global::<PanelControl>();
            ctl.dock = Some((1, 0.0));
            ctl.docked = Some(2);
            ctl.panels.entry(1).or_default().status.hidden = true;
        }
        assert_eq!(docked(cx), None, "操作用は隠れた持ち主では無効");
        assert_eq!(
            docked_panel(cx),
            Some(2),
            "表示用は隠れていても装着中を返す"
        );
        // 閉じた画面は表示用でも出さない。
        cx.default_global::<PanelControl>()
            .panels
            .entry(2)
            .or_default()
            .status
            .closed = true;
        assert_eq!(docked_panel(cx), None);
    });
}

fn media(
    title: &str,
    position: u64,
) -> Option<std::sync::Arc<kernel::subsystems::media::NowPlaying>> {
    use kernel::subsystems::media::{App, Controls, NowPlaying};
    Some(std::sync::Arc::new(NowPlaying {
        title: title.into(),
        artist: String::new(),
        album: String::new(),
        playing: true,
        position: std::time::Duration::from_secs(position),
        duration: None,
        at: std::time::Instant::now(),
        app: App {
            id: "a".into(),
            name: "a".into(),
            icon: None,
            exe: None,
        },
        art: None,
        backdrop: None,
        light: None,
        controls: Controls::default(),
        session: Default::default(),
        sessions: 1,
    }))
}

/// 再生中のメディアは、表示が変わったときだけ「変わった」とみなす（再生位置が進むだけでは全パネルを再描画しない）。
#[test]
fn media_changes_ignore_the_playback_position() {
    assert!(same_media(&None, &None));
    assert!(!same_media(&None, &media("a", 0)));
    assert!(same_media(&media("a", 0), &media("a", 30)));
    assert!(!same_media(&media("a", 0), &media("b", 0)));
}

/// 画面が要求した変換はワーカーへ届き、その結果は届いた順に一度だけアプリへ渡る。
#[gpui::test]
fn ime_requests_and_results_pass_between_the_views_and_the_worker(cx: &mut gpui::TestAppContext) {
    use kernel::subsystems::ime::{Command, Event, Ime, Update};
    let mut kernel = Kernel::with_backend(MockBackend::default(), kernel::Config::default());
    let (ime, commands, events) = Ime::fixed();
    kernel.set_ime(ime);
    let app = Recorder::default();
    let sent = cx.update(|cx| {
        set_shell(app.clone(), cx);
        request(Request::Ime(Command::List), cx);
        sync_settings(&mut kernel, cx);
        assert_eq!(commands.try_iter().collect::<Vec<_>>(), [Command::List]);
        let sent = [
            Event::Engines(vec![]),
            Event::Update(Update {
                commit: "字".into(),
                ..Update::default()
            }),
        ];
        sent.iter().for_each(|e| events.send(e.clone()).unwrap());
        sync_settings(&mut kernel, cx);
        sync_settings(&mut kernel, cx);
        assert!(app.take().is_empty(), "ウィンドウの更新中には渡さない");
        sent
    });
    assert_eq!(app.take(), sent.map(|e| format!("{e:?}")));
}

/// OS の入力欄へ出すものは、パネルへの操作の順にワーカーへ届き、OS の入力欄の変化はアプリへ渡る。
#[gpui::test]
fn composed_text_and_os_fields_pass_between_the_views_and_the_worker(
    cx: &mut gpui::TestAppContext,
) {
    use kernel::subsystems::ime::desktop::{Command, Desktop, Event, Field};
    let mut kernel = Kernel::with_backend(MockBackend::default(), kernel::Config::default());
    let (desktop, commands, events) = Desktop::fixed();
    kernel.set_desktop_ime(desktop);
    let app = Recorder::default();
    let event = Event::Field(Some(Field {
        id: 7,
        secret: false,
        private: false,
    }));
    cx.update(|cx| {
        set_shell(app.clone(), cx);
        request(Request::DesktopIme(Command::Connect), cx);
        sync_settings(&mut kernel, cx);
        // 同じフレームのパネルの操作より後に、次の tick で送る。
        kernel.tick();
        assert_eq!(commands.try_iter().collect::<Vec<_>>(), [Command::Connect]);
        events.send(event).unwrap();
        sync_settings(&mut kernel, cx);
        assert!(app.take().is_empty(), "ウィンドウの更新中には渡さない");
    });
    assert_eq!(app.take(), [format!("{event:?}")]);
}

/// ミラーリングの計測値は毎秒変わるが、他のパネルは再描画しない。ミラーリングの状態が変われば再描画する。
#[test]
fn stream_stats_do_not_redraw_the_other_panels() {
    let before = PanelStatus::default();
    let mut after = PanelStatus {
        desktop_stats: Some(Default::default()),
        ..before.clone()
    };
    assert!(!shared_change(&before, &after));
    after.desktop = Some(kernel::desktop::Status::Streaming);
    assert!(shared_change(&before, &after));
}
