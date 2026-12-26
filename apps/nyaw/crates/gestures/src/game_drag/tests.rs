use super::*;
use kernel::desktop::{Frame, Status, Update, mock};
use kernel::vr::{Quat, RawController, Vec3, mock::MockBackend};
use kernel::{Config, Kernel, PanelCommand, PointerMode, Pose, UiEvent};

/// [`mirror`] に [`GameDrag`] を差し込んだカーネル。
fn setup() -> (Kernel<MockBackend>, PanelId, mock::Controller) {
    let (mut kernel, panel, control) = mirror();
    drag(&mut kernel);
    (kernel, panel, control)
}

/// 正面 1m に幅 1m・高さ 0.5m のミラーリングパネルがあるカーネル。
fn mirror() -> (Kernel<MockBackend>, PanelId, mock::Controller) {
    let mut config = Config::default();
    config.overlay.pointer_smoothing = Some(0.0);
    config.kernel.pointer_mode = Some(PointerMode::Mouse);
    let mut kernel = Kernel::with_backend(MockBackend::default(), config);
    let (stream, control) = mock::stream();
    let panel = open(&mut kernel, 0.0, stream, &control);
    (kernel, panel, control)
}

/// `x` に、`stream` を流すパネルを開く。
fn open(
    kernel: &mut Kernel<MockBackend>,
    x: f32,
    stream: Stream,
    control: &mock::Controller,
) -> PanelId {
    let pose = Pose::new(Vec3::new(x, 0.0, -1.0), Quat::IDENTITY);
    let panel = kernel
        .add_panel(&format!("mirror{x}"), pose, Vec2::new(1.0, 0.5), (100, 50))
        .unwrap();
    kernel.apply(panel, PanelCommand::Animated(false));
    kernel.set_desktop_stream(panel, stream).unwrap();
    control.publish(Update {
        status: Status::Streaming,
        frame: Some(Arc::new(Frame::new(4, 2, vec![128; 32]).unwrap())),
    });
    kernel.tick();
    panel
}

fn drag(kernel: &mut Kernel<MockBackend>) -> &mut GameDrag {
    kernel.stream_gestures_mut().get()
}

/// 右手のトリガーを押したまま (`x`, 0) を指す。
fn drag_to(kernel: &mut Kernel<MockBackend>, x: f32, held: bool) {
    kernel.subsystems.backend.frame.controllers = vec![RawController {
        hand: Hand::Right,
        profile: "khr/simple_controller".into(),
        model: String::new(),
        aim: Pose::new(Vec3::new(x, 0.0, 0.0), Quat::IDENTITY),
        inputs: vec![("select/click".into(), if held { 1.0 } else { 0.0 })],
    }];
    kernel.tick();
}

fn phases(control: &mock::Controller) -> Vec<TouchPhase> {
    control.touches().iter().map(|t| t.phase).collect()
}

fn text(text: &str) -> Selection {
    Selection {
        text: Some(text.into()),
        ..Default::default()
    }
}

fn target(kernel: &mut Kernel<MockBackend>) -> Option<DropTarget> {
    drag(kernel).carried(Hand::Right).map(|f| f.target)
}

/// 100×100ピクセルのメニュー（キャプチャー元の幅・高さを1とした `area` に出ている）。
fn popup(id: u64, area: [f32; 4]) -> desktop::Popup {
    desktop::Popup {
        id,
        area,
        image: Icon {
            width: 100,
            height: 100,
            rgba: [200; 100 * 100 * 4].into(),
        },
    }
}

/// 選択した文字を何も無い所で離すと、取得元の操作を取り消してゲームへ入力する。取得元の面へ戻って離すと、
/// 操作がそのまま続く。
#[test]
fn selected_text_released_off_the_panel_is_typed_into_the_game() {
    let (mut kernel, _, control) = setup();
    kernel.subsystems.backend.scene_app = Some(42);
    for (release_at, sent) in [(0.9, true), (0.2, false)] {
        drag_to(&mut kernel, 0.0, false);
        drag_to(&mut kernel, 0.0, true);
        control.touches();
        drag_to(&mut kernel, 0.9, true);
        assert_eq!(phases(&control), [], "moves wait for the selection");
        assert_eq!(control.answer_selection(&text("hello")), 1);
        drag_to(&mut kernel, 0.9, true);
        assert_eq!(phases(&control), [], "the drag stays where it was");
        assert_eq!(target(&mut kernel), Some(DropTarget::Game));
        drag_to(&mut kernel, release_at, true);
        let expected = if sent {
            DropTarget::Game
        } else {
            DropTarget::Cancel
        };
        assert_eq!(target(&mut kernel), Some(expected));
        control.touches();
        drag_to(&mut kernel, release_at, false);
        assert_eq!(target(&mut kernel), None);
        // ゲームへ送ったことは、一度だけ取り出せる（UI が、拡張が無いときの案内を出す）。
        assert_eq!(drag(&mut kernel).take_drops().len(), usize::from(sent));
        assert!(drag(&mut kernel).take_drops().is_empty());
        if sent {
            // 押した点へ戻してから取り消す。
            assert_eq!(phases(&control), [TouchPhase::Move, TouchPhase::Cancel]);
            assert_eq!(control.typed(), [(42, "hello".to_owned())]);
        } else {
            assert_eq!(phases(&control), [TouchPhase::Up]);
            assert_eq!(control.typed(), []);
        }
        drag_to(&mut kernel, 0.9, false);
    }
}

/// 送信先のゲームを特定できないとき（GNOME で拡張が動いていない）は、ゲームへ送るものとして表示し、離すと、
/// 入力せずにキャプチャー元の操作だけを取り消して、離したことを通知する。特定できるときと違い、特定を待たない。
#[test]
fn a_release_without_a_findable_game_is_reported_not_typed() {
    for blocked in [false, true] {
        let (mut kernel, _, control) = setup();
        drag(&mut kernel).set_blocked(blocked);
        drag_to(&mut kernel, 0.0, false);
        drag_to(&mut kernel, 0.0, true);
        control.touches();
        drag_to(&mut kernel, 0.9, true);
        assert_eq!(control.answer_selection(&text("hello")), 1);
        drag_to(&mut kernel, 0.9, true);
        let expected = if blocked {
            DropTarget::Game
        } else {
            DropTarget::Window
        };
        assert_eq!(target(&mut kernel), Some(expected));
        control.touches();
        drag_to(&mut kernel, 0.9, false);
        assert_eq!(drag(&mut kernel).take_drops().len(), usize::from(blocked));
        assert_eq!(control.typed(), []);
        if blocked {
            assert_eq!(phases(&control), [TouchPhase::Move, TouchPhase::Cancel]);
        }
    }
}

/// 送信先を特定できるかの最初の確認が終わる前に離しても、操作を捨てずに保持し、確認の結果で案内するか決める。
#[test]
fn a_release_before_the_first_check_is_held_for_the_result() {
    for blocked in [false, true] {
        let (mut kernel, _, control) = setup();
        drag(&mut kernel).set_checking(true);
        drag_to(&mut kernel, 0.0, false);
        drag_to(&mut kernel, 0.0, true);
        control.touches();
        drag_to(&mut kernel, 0.9, true);
        assert_eq!(control.answer_selection(&text("hello")), 1);
        drag_to(&mut kernel, 0.9, true);
        drag_to(&mut kernel, 0.9, false);
        assert!(drag(&mut kernel).take_drops().is_empty());
        assert!(!phases(&control).contains(&TouchPhase::Up));
        drag(&mut kernel).set_checking(false);
        drag(&mut kernel).set_blocked(blocked);
        kernel.tick();
        assert_eq!(drag(&mut kernel).take_drops().len(), usize::from(blocked));
        assert_eq!(control.typed(), []);
    }
}

/// 読み終える前に離しても、選択があれば入力する。
#[test]
fn releasing_before_the_selection_arrives_still_types() {
    let (mut kernel, _, control) = setup();
    kernel.subsystems.backend.scene_app = Some(42);
    drag_to(&mut kernel, 0.0, true);
    drag_to(&mut kernel, 0.9, true);
    drag_to(&mut kernel, 0.9, false);
    drag_to(&mut kernel, 0.9, false);
    control.touches();
    control.answer_selection(&text("hello"));
    kernel.tick();
    assert_eq!(phases(&control), [TouchPhase::Move, TouchPhase::Cancel]);
    assert_eq!(control.typed(), [(42, "hello".to_owned())]);
}

#[test]
fn minimizing_and_answering_a_released_selection_in_the_same_tick_cancels() {
    let (mut kernel, _, control) = setup();
    kernel.subsystems.backend.scene_app = Some(42);
    drag_to(&mut kernel, 0.0, true);
    drag_to(&mut kernel, 0.9, true);
    drag_to(&mut kernel, 0.9, false);
    control.touches();

    assert_eq!(control.answer_selection(&text("hello")), 1);
    control.publish(Update {
        status: Status::Minimized,
        frame: None,
    });
    kernel.tick();

    assert_eq!(phases(&control), [TouchPhase::Cancel]);
    assert!(control.typed().is_empty());
}

#[test]
fn a_late_empty_selection_releases_the_source_contact_once() {
    let (mut kernel, _, control) = setup();
    kernel.subsystems.backend.scene_app = Some(42);
    drag_to(&mut kernel, 0.0, true);
    control.touches();

    drag_to(&mut kernel, 0.9, true);
    drag_to(&mut kernel, 0.9, false);
    assert!(control.touches().is_empty());
    assert_eq!(control.answer_selection(&desktop::Selection::default()), 1);
    kernel.tick();
    let touches = control.touches();
    assert_eq!(touches.len(), 1);
    let up = touches[0];
    assert_eq!((up.id, up.phase, up.x), (1, TouchPhase::Up, 1.0));
    assert!((up.y - 0.5).abs() < 1e-4);

    kernel.tick();
    assert!(control.touches().is_empty());
    assert!(control.typed().is_empty());
    assert_eq!(target(&mut kernel), None);
}

#[test]
fn a_game_that_closes_during_the_drag_is_not_sent_text() {
    let (mut kernel, _, control) = setup();
    kernel.subsystems.backend.scene_app = Some(42);
    drag_to(&mut kernel, 0.0, true);
    assert_eq!(control.answer_selection(&text("hello")), 1);
    drag_to(&mut kernel, 0.9, true);
    assert_eq!(target(&mut kernel), Some(DropTarget::Game));
    control.touches();

    kernel.subsystems.backend.scene_app = None;
    drag_to(&mut kernel, 0.9, false);
    let returned = control.touches();
    assert_eq!(returned.len(), 1);
    let up = returned[0];
    assert_eq!((up.id, up.phase, up.x), (1, TouchPhase::Up, 1.0));
    assert!((up.y - 0.5).abs() < 1e-4);
    assert!(control.typed().is_empty());
    assert_eq!(target(&mut kernel), None);
}

/// 送るものが無ければ、面の外へのドラッグはこれまでどおり取得元へ送る。ゲームが無ければ、選択部分の複製だけを出す。
#[test]
fn dragging_off_with_nothing_to_send_keeps_the_drag() {
    let (mut kernel, _, control) = setup();
    for (selection, shown) in [
        (text("hello"), Some(DropTarget::Window)),
        (desktop::Selection::default(), None),
    ] {
        drag_to(&mut kernel, 0.0, false);
        drag_to(&mut kernel, 0.0, true);
        control.touches();
        drag_to(&mut kernel, 0.9, true);
        assert_eq!(control.answer_selection(&selection), 1);
        drag_to(&mut kernel, 0.9, true);
        assert_eq!(phases(&control).first(), Some(&TouchPhase::Move));
        assert_eq!(target(&mut kernel), shown);
        drag_to(&mut kernel, 0.9, false);
        assert!(phases(&control).contains(&TouchPhase::Up));
        assert_eq!(control.typed(), []);
        drag_to(&mut kernel, 0.9, false);
    }
}

/// 別のミラーリングの面へ運んで離すと、キャプチャー元の接点をそのキャプチャー元の座標で動かして離す。ゲームへは送らない。
#[test]
fn dragging_onto_another_mirror_drops_there() {
    let (mut kernel, _, control) = setup();
    kernel.subsystems.backend.scene_app = Some(42);
    let (stream, onto) = mock::window_stream(9);
    open(&mut kernel, 1.5, stream, &onto);
    kernel.tick();
    drag_to(&mut kernel, 0.0, true);
    control.touches();
    drag_to(&mut kernel, 1.5, true);
    control.answer_selection(&text("hello"));
    drag_to(&mut kernel, 1.5, true);
    assert_eq!(target(&mut kernel), Some(DropTarget::Window));
    drag_to(&mut kernel, 1.5, false);
    drag_to(&mut kernel, 1.5, false);
    let drags = control.drags();
    let over: Vec<_> = drags
        .iter()
        .filter(|(_, onto)| *onto == Some(9))
        .map(|(t, _)| t.phase)
        .collect();
    assert_eq!(over.first(), Some(&TouchPhase::Move));
    assert_eq!(over.last(), Some(&TouchPhase::Up));
    // 取得元の座標へは、離した後の操作を送らない。
    assert!(
        drags
            .iter()
            .all(|(t, onto)| onto.is_some() || t.phase == TouchPhase::Move)
    );
    let at = drags.iter().rfind(|(_, onto)| *onto == Some(9)).unwrap().0;
    assert!(
        (at.x - 0.5).abs() < 0.01 && (at.y - 0.5).abs() < 0.01,
        "{at:?}"
    );
    assert_eq!(control.typed(), []);
    assert_eq!(target(&mut kernel), None);
}

#[test]
fn a_drop_between_popups_stays_with_their_desktop_streams() {
    let (mut kernel, _, control) = setup();
    kernel.subsystems.backend.scene_app = Some(42);
    control.set_popups(vec![popup(1, [-0.4, 0.25, 0.2, 0.5])]);
    let (stream, onto) = mock::window_stream(9);
    open(&mut kernel, 1.5, stream, &onto);
    onto.set_popups(vec![popup(2, [1.1, 0.25, 0.3, 0.5])]);
    kernel.tick();
    drag_to(&mut kernel, -0.8, true);
    control.answer_selection(&desktop::Selection {
        item: true,
        ..Default::default()
    });
    drag_to(&mut kernel, 2.25, true);
    drag_to(&mut kernel, 2.25, false);
    let (at, _) = control
        .drags()
        .into_iter()
        .find(|(t, target)| t.phase == TouchPhase::Up && *target == Some(9))
        .expect("the drop reached the target popup");
    assert!(
        (at.x - 1.25).abs() < 0.01 && (at.y - 0.5).abs() < 0.01,
        "{at:?}"
    );
    assert!(control.drops().is_empty());
}

/// 押した時点では何も出さず、面を出たら、アプリのドラッグの画像（Linux の nyaw の中のコンポジター）を運ぶ。
#[test]
fn the_app_drag_image_is_carried_once_off_the_panel() {
    let (mut kernel, _, control) = setup();
    drag_to(&mut kernel, 0.0, true);
    control.answer_selection(&desktop::Selection::default());
    control.set_drag_image(Some(popup(1, [0.0; 4]).image));
    drag_to(&mut kernel, 0.1, true);
    assert_eq!(target(&mut kernel), None);
    drag_to(&mut kernel, 0.9, true);
    let carried = drag(&mut kernel).carried(Hand::Right).unwrap();
    assert_eq!(carried.target, DropTarget::Window);
    assert_eq!(carried.image.unwrap().width, 100);
    drag_to(&mut kernel, 0.9, false);
    assert_eq!(target(&mut kernel), None);
}

/// 項目（ファイルなど）を何も無い所で離すと、ドラッグしたままゲームのウィンドウへ落とす。文字は入力しない。
#[test]
fn an_item_released_off_the_panel_is_dropped_into_the_game() {
    let (mut kernel, _, control) = setup();
    kernel.subsystems.backend.scene_app = Some(42);
    drag_to(&mut kernel, 0.0, true);
    control.answer_selection(&desktop::Selection {
        item: true,
        image: Some(popup(1, [0.0; 4]).image),
        ..Default::default()
    });
    drag_to(&mut kernel, 0.1, true);
    drag_to(&mut kernel, 0.9, true);
    assert_eq!(target(&mut kernel), Some(DropTarget::Game));
    drag_to(&mut kernel, 0.9, false);
    assert_eq!(control.drops(), [(1, 42)]);
    assert_eq!(control.typed(), []);
    assert_eq!(target(&mut kernel), None);
}

/// 運んでいる内容がファイルと分かったら（Linux）、残っていた選択の文字は入力せず、ファイルをドロップする。
#[test]
fn a_file_drag_wins_over_a_leftover_selection() {
    let (mut kernel, _, control) = setup();
    kernel.subsystems.backend.scene_app = Some(42);
    drag_to(&mut kernel, 0.0, true);
    control.answer_selection(&text("leftover"));
    drag_to(&mut kernel, 0.1, true);
    control.set_dragging_item(true);
    control.set_drag_image(Some(popup(1, [0.0; 4]).image));
    drag_to(&mut kernel, 0.9, true);
    assert_eq!(drag(&mut kernel).carried(Hand::Right).unwrap().text, None);
    drag_to(&mut kernel, 0.9, false);
    assert_eq!(control.drops(), [(1, 42)]);
    assert_eq!(control.typed(), []);
}

/// 最後の Move のあとに項目と分かった内容も、離すときに拾ってゲームへ落とす。
#[test]
fn releasing_after_the_contents_turn_into_a_file_still_drops_it() {
    let (mut kernel, _, control) = setup();
    kernel.subsystems.backend.scene_app = Some(42);
    drag_to(&mut kernel, 0.0, true);
    control.answer_selection(&text("leftover"));
    drag_to(&mut kernel, 0.9, true);
    assert_eq!(target(&mut kernel), Some(DropTarget::Game));
    control.touches();
    // Move はもう来ない。離す直前に、ファイルのドラッグだと分かる。
    control.set_dragging_item(true);
    control.set_drag_image(Some(popup(1, [0.0; 4]).image));
    drag_to(&mut kernel, 0.9, false);
    assert_eq!(control.drops(), [(1, 42)]);
    assert_eq!(control.typed(), []);
}

/// 面の外で運んでいる間にミラーリングが止まったら、キャプチャー元へ残した接点を取り消す。
#[test]
fn stopping_the_stream_cancels_the_held_contact() {
    let (mut kernel, _, control) = setup();
    kernel.subsystems.backend.scene_app = Some(42);
    drag_to(&mut kernel, 0.0, true);
    control.answer_selection(&text("hello"));
    drag_to(&mut kernel, 0.9, true);
    assert_eq!(target(&mut kernel), Some(DropTarget::Game));
    control.touches();
    control.publish(Update {
        status: Status::Minimized,
        frame: None,
    });
    kernel.tick();
    assert_eq!(phases(&control), [TouchPhase::Cancel]);
    assert_eq!(target(&mut kernel), None);
}

/// 照会の結果を決めて、操作に入力を直接渡す。取得元の面の中央を押したところから始める。
struct Rig {
    kernel: Kernel<MockBackend>,
    id: PanelId,
    control: mock::Controller,
    drag: GameDrag,
    size: Vec2,
    origin: Vec2,
    outside: Vec2,
}

const HAND: Hand = Hand::Right;

impl Rig {
    /// 中央を押した。カーネルは接点だけを持つ。
    fn pressed(game: PickedGame) -> Self {
        Self::pressed_at(game, Vec2::splat(0.5))
    }

    /// 操作には、`origin`（面の幅・高さは1）を押したと伝える。
    fn pressed_at(game: PickedGame, origin: Vec2) -> Self {
        let (kernel, id, control) = mirror();
        Self::press(kernel, id, control, game, origin)
    }

    fn press(
        mut kernel: Kernel<MockBackend>,
        id: PanelId,
        control: mock::Controller,
        game: PickedGame,
        origin: Vec2,
    ) -> Self {
        drag_to(&mut kernel, 0.0, true);
        control.touches();
        let size = kernel.streams().size(id);
        let mut rig = Self {
            kernel,
            id,
            control,
            drag: GameDrag::default(),
            size,
            origin: origin * size,
            outside: Vec2::new(2.0, 0.5) * size,
        };
        let pos = rig.origin;
        assert!(rig.contact().is_some());
        assert!(!rig.send(game, PointerEvent::Down { pos }));
        rig
    }

    fn input(&mut self, game: PickedGame, input: StreamInput) -> bool {
        let streams = &mut self.kernel.streams();
        self.drag.input_with(streams, &input, |_, _| game)
    }

    /// 何も無い所か、取得元の面の中を指している入力。
    fn send(&mut self, game: PickedGame, event: PointerEvent) -> bool {
        let event = UiEvent {
            panel: self.id,
            hand: HAND,
            event,
        };
        let input = StreamInput {
            event,
            over: None,
            on_source: false,
        };
        self.input(game, input)
    }

    /// 別のミラーリング `dest` の中央を指している入力。
    fn send_over(&mut self, dest: PanelId, event: PointerEvent) -> bool {
        let event = UiEvent {
            panel: self.id,
            hand: HAND,
            event,
        };
        let input = StreamInput {
            event,
            over: Some((dest, Vec2::splat(0.5))),
            on_source: false,
        };
        self.input(PickedGame::One(42), input)
    }

    fn step(&mut self, pick: impl FnMut(&mut dyn VrBackend, Option<&mut GameQuery>) -> PickedGame) {
        self.drag.step_with(&mut self.kernel.streams(), pick);
    }

    fn contact(&mut self) -> Option<Vec2> {
        self.kernel.streams().contact(self.id, HAND)
    }

    fn forward(&mut self) -> &mut Forward {
        self.drag.drags.get_mut(&self.id).expect("運んでいる")
    }

    /// 選択の読み取りを、待つ上限を過ぎたことにする。
    fn pass_read_wait(&mut self) {
        let State::Reading { since, .. } = &mut self.forward().state else {
            panic!("selection is still pending");
        };
        *since = Instant::now() - READ_WAIT;
    }

    fn answer(&self, selection: &Selection) {
        assert_eq!(self.control.answer_selection(selection), 1);
    }

    /// 取得元の `at` での接点。
    fn touch(&self, phase: TouchPhase, at: Vec2) -> desktop::Touch {
        touch(HAND, phase, at / self.size)
    }
}

/// 離した後の照会で送信先が決まるまで待ち、離したときに決まっていた送信先と違えば送らない。
#[test]
fn a_deferred_release_uses_only_the_game_picked_at_release() {
    for (at_release, current, expired, selection_first) in [
        (PickedGame::One(42), PickedGame::One(42), false, false),
        (PickedGame::One(42), PickedGame::One(41), false, false),
        (PickedGame::One(42), PickedGame::None, false, false),
        (PickedGame::One(42), PickedGame::One(42), true, false),
        (PickedGame::Pending, PickedGame::One(42), false, false),
        (PickedGame::Pending, PickedGame::One(41), false, false),
        (PickedGame::Pending, PickedGame::One(41), false, true),
    ] {
        // メニューは、親の面の外に出ることがある。
        let mut rig = Rig::pressed_at(PickedGame::One(41), Vec2::new(1.25, 0.5));
        let pos = rig.outside;
        assert!(rig.send(PickedGame::One(41), PointerEvent::Move { pos }));
        assert!(rig.send(at_release, PointerEvent::Up { pos }));
        assert!(rig.send(PickedGame::Pending, PointerEvent::Leave));
        if at_release == PickedGame::Pending && !selection_first {
            // 選択が届く前に、離したときの照会の結果が出る。
            rig.step(|_, _| PickedGame::One(42));
        }
        rig.answer(&text("hello"));
        let first = if selection_first {
            PickedGame::One(42)
        } else {
            PickedGame::Pending
        };
        let mut picks = 0;
        rig.step(|_, _| {
            picks += 1;
            first
        });
        assert_eq!(picks, 1);
        let typed = [
            rig.touch(TouchPhase::Move, rig.origin),
            rig.touch(TouchPhase::Cancel, rig.origin),
        ];
        if selection_first {
            // 選択が届いたその照会で確定したばかりの送信先へ、もう1周させずに送る。
            assert!(!rig.drag.active());
            assert_eq!(rig.contact(), None);
            assert_eq!(rig.control.touches(), typed);
            assert_eq!(rig.control.typed(), [(42, "hello".into())]);
            continue;
        }
        assert!(rig.contact().is_some());
        assert!(rig.control.touches().is_empty());
        assert!(rig.control.typed().is_empty());

        if expired {
            rig.forward().released = Some((Instant::now() - GAME_WAIT, Some(42)));
        }
        rig.step(|_, _| current);
        assert!(!rig.drag.active());
        assert_eq!(rig.contact(), None);
        if expired {
            assert_eq!(phases(&rig.control), [TouchPhase::Cancel]);
            assert!(rig.control.typed().is_empty());
        } else if current == PickedGame::One(42) {
            assert_eq!(rig.control.touches(), typed);
            assert_eq!(rig.control.typed(), [(42, "hello".into())]);
        } else {
            let at = Vec2::new(rig.size.x, pos.y);
            assert_eq!(rig.control.touches(), [rig.touch(TouchPhase::Up, at)]);
            assert!(rig.control.typed().is_empty());
        }
    }
}

#[test]
fn a_move_returned_to_the_source_is_not_replayed_after_an_empty_read() {
    let mut rig = Rig::pressed(PickedGame::One(42));
    let pos = rig.outside;
    assert!(rig.send(PickedGame::One(42), PointerEvent::Move { pos }));
    // 面の外に出たメニューの上に戻る。
    let event = UiEvent {
        panel: rig.id,
        hand: HAND,
        event: PointerEvent::Move {
            pos: Vec2::new(1.25, 0.5) * rig.size,
        },
    };
    let input = StreamInput {
        event,
        over: None,
        on_source: true,
    };
    assert!(!rig.input(PickedGame::One(42), input));
    rig.answer(&Selection::default());
    rig.step(|_, _| PickedGame::One(42));
    assert!(rig.control.touches().is_empty());
}

#[test]
fn an_empty_selection_does_not_wait_for_a_game_lookup() {
    for (answered_before_up, disconnected) in [(false, false), (true, false), (true, true)] {
        let mut rig = Rig::pressed(PickedGame::Pending);
        let pos = rig.outside;
        let edge = Vec2::new(rig.size.x, pos.y);
        assert!(rig.send(PickedGame::Pending, PointerEvent::Move { pos }));
        rig.pass_read_wait();
        rig.step(|_, _| PickedGame::Pending);
        assert!(rig.control.touches().is_empty());
        assert!(rig.send(PickedGame::Pending, PointerEvent::Move { pos }));
        if answered_before_up {
            if disconnected {
                let State::Read(carried) = &mut rig.forward().state else {
                    panic!("selection read passed the wait threshold");
                };
                carried.late = Some(std::sync::mpsc::channel().1);
            } else {
                rig.answer(&Selection::default());
            }
            rig.step(|_, _| PickedGame::Pending);
            let moved = rig.touch(TouchPhase::Move, edge);
            assert_eq!(rig.control.touches(), [moved]);
            assert!(!rig.send(PickedGame::Pending, PointerEvent::Up { pos }));
        } else {
            assert!(rig.send(PickedGame::Pending, PointerEvent::Up { pos }));
            rig.answer(&Selection::default());
            rig.step(|_, _| panic!("an empty selection needs no game lookup"));
            assert_eq!(rig.control.touches(), [rig.touch(TouchPhase::Up, edge)]);
        }
        assert!(!rig.drag.active());
        assert!(rig.control.typed().is_empty());
    }
}

/// 選択を読む間に始まった照会は、選択が届いたら捨てて照会し直す（その間に候補のウィンドウが変わりうる）。
#[test]
fn a_lookup_started_before_the_selection_arrived_is_not_trusted() {
    let mut rig = Rig::pressed(PickedGame::Pending);
    let pos = rig.outside;
    rig.send(PickedGame::Pending, PointerEvent::Move { pos });
    rig.send(PickedGame::Pending, PointerEvent::Up { pos });
    rig.step(|_, query| {
        query.unwrap().confirmed = Some(42);
        PickedGame::Pending
    });
    rig.answer(&text("hello"));
    rig.step(|_, query| {
        assert_eq!(query.unwrap().confirmed, None);
        PickedGame::One(42)
    });
    assert_eq!(rig.control.typed(), [(42, "hello".into())]);
}

/// 送信先を特定できず（案内の対象）、選択が上限を超えて遅れている間に離しても、届くまで待ってから案内する。
#[test]
fn a_blocked_release_waits_for_a_late_selection() {
    let mut rig = Rig::pressed(PickedGame::Blocked);
    let pos = rig.outside;
    rig.send(PickedGame::Blocked, PointerEvent::Move { pos });
    rig.pass_read_wait();
    rig.step(|_, _| PickedGame::Blocked);
    rig.send(PickedGame::Blocked, PointerEvent::Up { pos });
    rig.step(|_, _| PickedGame::Blocked);
    assert!(rig.drag.take_drops().is_empty());
    assert!(rig.drag.active());
    rig.answer(&text("hello"));
    rig.step(|_, _| PickedGame::Blocked);
    assert_eq!(rig.drag.take_drops(), [rig.id]);
    assert!(rig.control.typed().is_empty());
}

#[test]
fn a_late_negative_lookup_replays_the_held_move_once() {
    let mut rig = Rig::pressed(PickedGame::Pending);
    let pos = rig.outside;
    assert!(rig.send(PickedGame::Pending, PointerEvent::Move { pos }));
    rig.answer(&text("hello"));
    rig.step(|_, _| PickedGame::Pending);
    assert!(rig.control.touches().is_empty());
    rig.step(|_, _| PickedGame::None);
    let edge = Vec2::new(rig.size.x, pos.y);
    assert_eq!(rig.control.touches(), [rig.touch(TouchPhase::Move, edge)]);
    rig.step(|_, _| PickedGame::None);
    assert!(rig.control.touches().is_empty());
}

/// 選択の読み取りが上限（[`READ_WAIT`]）を超えて遅れて届いても、ドラッグ中なら表示と転送に使う。
/// Windows の読み取りはアプリの応答待ちで上限を超えうるため、捨てずに後から取り込む。
#[test]
fn a_selection_arriving_after_the_read_wait_still_shows_the_preview() {
    late_text_preview(false, Some("hello"), None);
}

#[test]
fn a_late_text_selection_does_not_replace_an_observed_item() {
    late_text_preview(true, None, None);
}

#[test]
fn a_release_after_the_read_wait_can_still_forward_late_text() {
    for at_release in [PickedGame::One(42), PickedGame::Pending] {
        late_text_preview(false, Some("hello"), Some(at_release));
    }
}

fn late_text_preview(item: bool, expected_text: Option<&str>, release: Option<PickedGame>) {
    let mut rig = Rig::pressed(PickedGame::One(42));
    let pos = rig.outside;
    rig.pass_read_wait();
    assert!(rig.send(PickedGame::One(42), PointerEvent::Move { pos }));
    rig.control.set_dragging_item(item);
    // 上限を超えた時点では、ドラッグ中の項目だけを表示する。
    rig.step(|_, _| PickedGame::One(42));
    assert_eq!(rig.drag.carried(HAND).is_some(), item);
    assert!(rig.control.touches().is_empty());
    if let Some(at_release) = release {
        assert!(rig.send(at_release, PointerEvent::Up { pos }));
        rig.step(|_, _| {
            assert_eq!(at_release, PickedGame::Pending);
            PickedGame::One(42)
        });
        assert!(rig.control.touches().is_empty());
        assert!(rig.control.typed().is_empty());
    }
    rig.answer(&text("hello"));
    if release.is_some() {
        rig.step(|_, _| PickedGame::Pending);
        assert!(rig.control.touches().is_empty());
        assert!(rig.control.typed().is_empty());
    }
    rig.step(|_, _| PickedGame::One(42));
    if release.is_none() {
        let carried = rig.drag.carried(HAND).expect("運んでいる内容が表示される");
        assert_eq!(carried.target, DropTarget::Game);
        assert_eq!(carried.text.as_deref(), expected_text);
        assert!(rig.send(PickedGame::One(42), PointerEvent::Up { pos }));
    }
    if item {
        assert!(rig.control.typed().is_empty());
        assert_eq!(rig.control.drops(), [(1, 42)]);
    } else {
        assert_eq!(rig.control.typed(), [(42, "hello".into())]);
    }
}

/// 別のミラーリングパネルの上では、表示の行き先としてそのパネルを渡す（面に張り付けるため）。別のパネルにも、内容の分からない
/// 押したままの操作がある。
#[test]
fn the_carry_names_the_destination_panel_it_is_over() {
    let (mut kernel, id, control) = mirror();
    let (stream, onto) = mock::window_stream(9);
    let other = open(&mut kernel, 1.5, stream, &onto);
    let mut rig = Rig::press(kernel, id, control, PickedGame::One(42), Vec2::splat(0.5));
    let event = UiEvent {
        panel: other,
        hand: HAND,
        event: PointerEvent::Down { pos: rig.origin },
    };
    let input = StreamInput {
        event,
        over: None,
        on_source: false,
    };
    assert!(!rig.input(PickedGame::Pending, input));
    rig.answer(&text("hello"));
    rig.step(|_, _| PickedGame::One(42));
    let pos = rig.outside;
    assert!(rig.send_over(other, PointerEvent::Move { pos }));
    let target = rig.drag.carried(HAND).map(|f| f.target);
    assert_eq!(target, Some(DropTarget::Window));
    let carry = rig.drag.carry(HAND, &rig.kernel.streams());
    assert_eq!(carry.map(|c| c.over), Some(Some(other)));
}

/// 画面同士の移動では複製の表示を出さない（OS のドラッグ絵が映像に入るため）。落下自体は届く。
#[test]
fn a_screen_to_screen_drag_shows_no_preview_but_still_drops() {
    let (mut kernel, id, control) = mirror();
    let (stream, onto) = mock::stream();
    let other = open(&mut kernel, 1.5, stream, &onto);
    for panel in [id, other] {
        kernel.set_desktop_source(panel, mock::source("screen", SourceKind::Screen));
    }
    let mut rig = Rig::press(kernel, id, control, PickedGame::One(42), Vec2::splat(0.5));
    rig.answer(&text("hello"));
    rig.step(|_, _| PickedGame::One(42));
    let pos = rig.outside;
    assert!(rig.send_over(other, PointerEvent::Move { pos }));
    assert_eq!(rig.drag.carried(HAND), None, "画面同士では表示しない");
    assert!(rig.drag.carry(HAND, &rig.kernel.streams()).is_none());
    assert!(rig.send_over(other, PointerEvent::Up { pos }));
    let drags = rig.control.drags();
    let drops = drags
        .iter()
        .filter(|(t, target)| *target == Some(1) && t.phase == TouchPhase::Up);
    assert_eq!(drops.count(), 1, "行き先の画面へ届く: {drags:?}");
}

#[test]
fn releasing_within_the_edge_margin_does_not_start_forwarding() {
    let mut rig = Rig::pressed(PickedGame::One(42));
    rig.answer(&text("selection"));
    rig.step(|_, _| PickedGame::One(42));
    let width = rig.kernel.panel(rig.id).size.x;
    let pos = Vec2::new(1.0 + MARGIN * 0.99 / width, 0.5) * rig.size;
    assert!(!rig.send(PickedGame::One(42), PointerEvent::Move { pos }));
    assert!(rig.drag.carried(HAND).is_none());
    assert!(!rig.send(PickedGame::One(42), PointerEvent::Up { pos }));
    assert!(rig.control.typed().is_empty());
}

#[test]
fn pressing_again_cancels_the_old_release_before_its_selection_arrives() {
    let mut rig = Rig::pressed(PickedGame::One(42));
    let (pos, origin) = (rig.outside, rig.origin);
    assert!(rig.send(PickedGame::One(42), PointerEvent::Move { pos }));
    assert!(rig.send(PickedGame::One(42), PointerEvent::Up { pos }));

    assert!(!rig.send(PickedGame::One(42), PointerEvent::Down { pos: origin }));
    assert_eq!(phases(&rig.control), [TouchPhase::Cancel]);
    assert_eq!(rig.contact(), None);
    assert_eq!(rig.control.answer_selection(&text("selection")), 2);
    rig.step(|_, _| PickedGame::One(42));
    assert!(rig.control.typed().is_empty());
    assert!(rig.control.touches().is_empty());
    assert!(rig.drag.carried(HAND).is_none());
}
