use super::*;
use crate::test_util::*;

/// タイピング位置に配置するパネルは、手のやや上方に配置し、面は視線を重視しつつ手の方向にも若干傾ける。
#[test]
fn typing_panel_sits_just_above_the_hands_and_faces_mostly_the_eyes() {
    let mut kernel =
        Kernel::with_backend(kernel::vr::mock::MockBackend::default(), Default::default());
    kernel.tick();
    let eye = kernel.hmd().position;
    let hand = |hand, x| kernel::vr::RawController {
        hand,
        profile: "valve/index_controller".into(),
        model: String::new(),
        aim: Pose::new(eye + Vec3::new(x, -0.45, -0.3), Quat::IDENTITY),
        inputs: Vec::new(),
    };
    kernel.subsystems.backend.frame.controllers =
        vec![hand(Hand::Left, -0.2), hand(Hand::Right, 0.2)];
    kernel.tick();
    let spec = PanelSpec::root(Pose::IDENTITY, |_, _, _| gpui::Empty)
        .sized(Vec2::new(1.0, 0.2), (100, 20))
        .typing(0.0);
    let pose = spec.pose_for(&kernel, 0);
    let height = pose.position.y - eye.y;
    assert!(
        (height - (-0.45 + TYPING_ABOVE_HANDS)).abs() < 1e-4,
        "{height}"
    );
    let hands = eye + Vec3::new(0.0, -0.45, -0.3);
    let normal = pose.orientation * Vec3::Z;
    let aim = eye.lerp(hands, TYPING_TOWARD_HANDS);
    assert!(normal.dot((aim - pose.position).normalize()) > 1.0 - 1e-4);
    // 視線方向より手の方向（下方）に寄る。
    assert!(normal.dot((eye - pose.position).normalize()) < 1.0 - 1e-4);
    // 手を完全に下ろしていても、視認しやすい高さより下には配置しない。
    let mut low = hand(Hand::Right, 0.2);
    low.aim.position.y = eye.y - 1.2;
    kernel.subsystems.backend.frame.controllers = vec![low];
    kernel.tick();
    let height = spec.pose_for(&kernel, 0).position.y - eye.y;
    assert!((height - TYPING_LOWEST).abs() < 1e-4, "{height}");
    // 手を上げていても、上端は視線より下方に保つ。
    let mut high = hand(Hand::Right, 0.2);
    high.aim.position.y = eye.y + 0.3;
    kernel.subsystems.backend.frame.controllers = vec![high];
    kernel.tick();
    let height = spec.pose_for(&kernel, 0).position.y - eye.y;
    assert!(
        (height - (-0.1 - TYPING_CLEARANCE)).abs() < 1e-4,
        "{height}"
    );
}

/// 呼び出し元より手前に配置するため、視点から見て呼び出し元の下端（ナビゲーションバー込み）より下方に見えるよう下げる。
#[test]
fn typing_panel_shows_below_the_caller_without_covering_it() {
    let mut kernel =
        Kernel::with_backend(kernel::vr::mock::MockBackend::default(), Default::default());
    kernel.tick();
    let eye = kernel.hmd().position;
    let caller = kernel
        .add_panel(
            "caller",
            Pose::new(eye + Vec3::new(0.0, -0.1, -1.2), Quat::IDENTITY),
            Vec2::new(1.2, 0.8),
            (1200, 800),
        )
        .unwrap();
    let spec = PanelSpec::spawn(caller, |_, _, _| gpui::Empty)
        .sized(Vec2::new(1.0, 0.33), (1000, 330))
        .typing(0.0);
    let pose = spec.pose_for(&kernel, caller + 1);
    let elevation = |p: Vec3| (p.y - eye.y).atan2(eye.z - p.z);
    let top = elevation(pose.transform_point(Vec3::Y * 0.165));
    let bottom = elevation(eye + Vec3::new(0.0, -0.5, -1.2));
    assert!(top < bottom - TYPING_PANEL_GAP * 0.5, "{top} {bottom}");
    // 必要な分だけ下げる（過度に離さない）。
    assert!(top > bottom - TYPING_PANEL_GAP * 2.0, "{top} {bottom}");
}

/// 左右の向きと位置は呼び出し元に合わせ、頭を左右に向けても変化しない（頭の向きが影響するのは上下方向のみ）。
#[test]
fn typing_panel_follows_the_callers_heading_not_the_heads() {
    let mut kernel =
        Kernel::with_backend(kernel::vr::mock::MockBackend::default(), Default::default());
    kernel.tick();
    let eye = kernel.hmd().position;
    let yaw = Quat::from_rotation_y(0.3);
    let caller = kernel
        .add_panel(
            "caller",
            Pose::new(eye + yaw * Vec3::new(0.0, 0.3, -1.2), yaw),
            Vec2::new(1.0, 0.6),
            (1000, 600),
        )
        .unwrap();
    let spec = PanelSpec::spawn(caller, |_, _, _| gpui::Empty)
        .sized(Vec2::new(1.0, 0.2), (100, 20))
        .typing(0.1);
    let mut poses = Vec::new();
    for head_yaw in [-0.5, 0.0, 0.6] {
        kernel.subsystems.backend.frame.hmd = Pose::new(eye, Quat::from_rotation_y(head_yaw));
        kernel.tick();
        poses.push(spec.pose_for(&kernel, caller + 1));
    }
    for pose in &poses {
        assert!(
            pose.position.abs_diff_eq(poses[0].position, 1e-4),
            "{pose:?}"
        );
        assert!(pose.orientation.abs_diff_eq(poses[0].orientation, 1e-4));
        // 面の水平方向の向きは呼び出し元と同一。
        let normal = pose.orientation * Vec3::Z;
        let flat = Vec3::new(normal.x, 0.0, normal.z).normalize();
        assert!(flat.abs_diff_eq(yaw * Vec3::Z, 1e-4), "{flat}");
        // ホームポジション（中心から 0.1m）が呼び出し元の中心の左右位置に一致する。
        let home = yaw.inverse() * (pose.transform_point(Vec3::X * 0.1) - eye);
        assert!(home.x.abs() < 1e-4, "{home}");
    }
}

/// 仰臥時は手の高さによらず、視界内の正面下方（正面パネルと重ならない位置）に配置する。
#[test]
fn typing_panel_sits_low_in_view_while_lying() {
    let mut kernel =
        Kernel::with_backend(kernel::vr::mock::MockBackend::default(), Default::default());
    // 仰臥姿勢（真上を見る）。
    let head = Pose::new(
        Vec3::new(0.0, 0.3, 0.0),
        Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
    );
    kernel.subsystems.backend.frame.hmd = head;
    kernel.subsystems.backend.frame.controllers = vec![kernel::vr::RawController {
        hand: Hand::Right,
        profile: "valve/index_controller".into(),
        model: String::new(),
        aim: Pose::new(Vec3::new(0.2, 0.6, 0.0), Quat::IDENTITY),
        inputs: Vec::new(),
    }];
    kernel.tick();
    let spec = PanelSpec::root(Pose::IDENTITY, |_, _, _| gpui::Empty)
        .sized(Vec2::new(1.0, 0.2), (100, 20))
        .typing(0.0);
    let pose = spec.pose_for(&kernel, 0);
    let local = kernel.hmd().inverse().transform_point(pose.position);
    let expected = Vec3::new(0.0, -0.1 - TYPING_LYING_CLEARANCE, TYPING_AT.z);
    assert!(local.abs_diff_eq(expected, 1e-3), "{local}");
    // 面は視点に向く。
    let normal = pose.orientation * Vec3::Z;
    let toward = (kernel.hmd().position - pose.position).normalize();
    assert!(normal.dot(toward) > 1.0 - 1e-4);
}

/// 起きている間に置いた呼び出し元が視界の外にあるまま寝転がっても、呼び出し元ではなく顔の正面に合わせて出る。
#[test]
fn typing_panel_ignores_a_caller_left_out_of_view_while_lying() {
    let mut kernel =
        Kernel::with_backend(kernel::vr::mock::MockBackend::default(), Default::default());
    let eye = Vec3::new(0.0, 0.3, 0.0);
    // 足を向けた側（上方向と面の法線がほぼ平行）と、体の横。
    for at in [Vec3::new(0.05, 1.2, -1.2), Vec3::new(1.2, 0.6, 0.0)] {
        let facing = Quat::from_rotation_y((-at.x).atan2(-at.z));
        let caller = kernel
            .add_panel(
                &format!("{at}"),
                Pose::new(at, facing),
                Vec2::new(1.0, 0.7),
                (100, 70),
            )
            .unwrap();
        kernel.subsystems.backend.frame.hmd =
            Pose::new(eye, Quat::from_rotation_x(std::f32::consts::FRAC_PI_2));
        kernel.tick();
        let pose = PanelSpec::spawn(caller, |_, _, _| gpui::Empty)
            .sized(Vec2::new(1.0, 0.2), (100, 20))
            .typing(0.0)
            .pose_for(&kernel, caller + 1);
        let local = kernel.hmd().inverse().transform_point(pose.position);
        let expected = Vec3::new(0.0, -0.1 - TYPING_LYING_CLEARANCE, TYPING_AT.z);
        assert!(local.abs_diff_eq(expected, 1e-3), "{at}: {local}");
    }
}

#[gpui::test]
fn spec_attaches_locks_and_sizes_panel(cx: &mut TestAppContext) {
    let mut kernel = Kernel::boot(Some("novr"), Default::default(), false).unwrap();
    let hand = Device::Controller(Hand::Left);
    let spec = PanelSpec::root(Pose::IDENTITY, |_, _, _| Probe::default())
        .sized(Vec2::new(0.1, 0.05), (10, 5))
        .attached(hand.clone(), Pose::IDENTITY)
        .locked()
        .without_animation();
    let (panel, _) = cx
        .update(|cx| open_panel(&mut kernel, spec, 0, cx))
        .unwrap();
    let p = kernel.panel(panel);
    assert_eq!(p.attached, Some((hand, Pose::IDENTITY)));
    assert!(p.locked);
    assert!(!p.animated);
    assert_eq!((p.size, p.resolution), (Vec2::new(0.1, 0.05), (10, 5)));
}

#[gpui::test]
fn closed_parent_cancels_pending_children_and_new_ids_discard_early_commands(
    cx: &mut TestAppContext,
) {
    let mut kernel = Kernel::boot(Some("novr"), Default::default(), false).unwrap();
    let parent = cx
        .update(|cx| {
            open_panel(
                &mut kernel,
                PanelSpec::root(Pose::IDENTITY, |_, _, _| Probe::default()),
                0,
                cx,
            )
        })
        .unwrap()
        .0;
    let child = PanelSpec::child(parent, false, |_, _, _| Probe::default());
    let mut bar = PanelSpec::root(Pose::IDENTITY, |_, _, _| Probe::default());
    bar.nav_bar_of = Some(parent);
    kernel.apply(parent, PanelCommand::Close);
    assert!(
        cx.update(|cx| open_panel(&mut kernel, child, 1, cx))
            .is_none()
    );
    assert!(
        cx.update(|cx| open_panel(&mut kernel, bar, 1, cx))
            .is_none()
    );
    assert!(kernel.get_panel(1).is_none());

    cx.update(|cx| command(1, PanelCommand::Close, cx));
    let spec = PanelSpec::root(Pose::IDENTITY, |id, _, cx| {
        command(id, PanelCommand::Lock(true), cx);
        Probe::default()
    });
    let panel = cx
        .update(|cx| open_panel(&mut kernel, spec, 1, cx))
        .unwrap()
        .0;
    cx.update(|cx| sync_panel(&mut kernel, panel, cx));
    assert!(!kernel.panel(panel).closed);
    assert!(
        kernel.panel(panel).locked,
        "commands issued by the builder are preserved"
    );
}

/// `full_detail` を付けて開いたパネルは、遠くにあっても LOD0（付けないパネルは距離で粗くなる）。
#[gpui::test]
fn full_detail_spec_keeps_a_far_panel_at_full_resolution(cx: &mut TestAppContext) {
    let mut kernel = Kernel::boot(Some("novr"), Default::default(), false).unwrap();
    let far = Pose::new(Vec3::new(0.0, 0.0, -100.0), Quat::IDENTITY);
    let mut open = |spec: PanelSpec| {
        cx.update(|cx| open_panel(&mut kernel, spec, 0, cx))
            .unwrap()
            .0
    };
    let sharp = open(PanelSpec::root(far, |_, _, _| Probe::default()).full_detail());
    let plain = open(PanelSpec::root(far, |_, _, _| Probe::default()));
    assert_eq!(kernel.panel_lod(sharp), 0);
    assert!(kernel.panel_lod(plain) > 0);
}

/// 視界前方に配置するパネルは頭の水平方向に置き、うつむいていても垂直に配置する。
#[test]
fn in_view_places_level_in_front_of_head() {
    // +X を向き、30° うつむいた頭。
    let head = Pose::new(
        Vec3::new(1.0, 1.6, 0.0),
        Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2) * Quat::from_rotation_x(-0.5),
    );
    let p = head.leveled() * Pose::new(Vec3::new(0.0, 0.0, -1.0), Quat::IDENTITY);
    assert!(p.position.abs_diff_eq(Vec3::new(2.0, 1.6, 0.0), 1e-5));
    assert!((p.orientation * Vec3::Y).abs_diff_eq(Vec3::Y, 1e-5));
}

#[gpui::test]
fn panel_window_is_hidden_and_matches_panel_resolution(cx: &mut TestAppContext) {
    let options = panel_window_options(PANEL_PX);
    assert!(!options.show && !options.focus);
    assert!(matches!(
        options.window_background,
        gpui::WindowBackgroundAppearance::Transparent
    ));
    let window = cx.update(|cx| {
        open_panel_window(cx, PANEL_PX, |_, cx| cx.new(|_| Probe::default())).unwrap()
    });
    let vp = cx
        .update(|cx| cx.update_window(window.into(), |_, w, _| w.viewport_size()))
        .unwrap();
    assert_eq!(vp, gpui::size(px(PANEL_PX.0 as f32), px(PANEL_PX.1 as f32)));
}

/// 開く直前に不要になった（[`PanelSpec::while_wanted`] が `false` を返す）要求は開かない。
#[test]
fn a_spec_no_longer_wanted_does_not_open() {
    let kernel = Kernel::with_backend(kernel::vr::mock::MockBackend::default(), Default::default());
    let wanted = std::rc::Rc::new(std::cell::Cell::new(true));
    let spec = PanelSpec::root(Pose::IDENTITY, |_, _, _| gpui::Empty).while_wanted({
        let wanted = wanted.clone();
        move || wanted.get()
    });
    assert!(spec.can_open(&kernel));
    wanted.set(false);
    assert!(!spec.can_open(&kernel));
}

/// `parent` から開く指定で、パネルを開いたときの親子関係。
fn opened_parent(
    kernel: &mut Kernel,
    spec: PanelSpec,
    cx: &mut TestAppContext,
) -> Option<kernel::Parent> {
    let panel = cx
        .update(|cx| open_panel(kernel, spec, 1, cx))
        .expect("the panel opens")
        .0;
    kernel.panel(panel).parent
}

/// 親から開く指定ごとに、親を暗転するか、外側を押すと閉じるか、一緒に動くかが決まる。
#[gpui::test]
fn each_way_to_open_from_a_panel_sets_its_relationship(cx: &mut TestAppContext) {
    let mut kernel = Kernel::boot(Some("novr"), Default::default(), false).unwrap();
    let root = PanelSpec::root(Pose::IDENTITY, |_, _, _| Probe::default());
    let panel = cx
        .update(|cx| open_panel(&mut kernel, root, 0, cx))
        .unwrap()
        .0;
    let probe = |_: PanelId, _: &mut Window, _: &mut Context<Probe>| Probe::default();
    let base = kernel::Parent {
        panel,
        ..Default::default()
    };
    let area = [0.25, 0.25, 0.5, 0.5];
    for (name, spec, expected) in [
        ("spawn", PanelSpec::spawn(panel, probe), None),
        (
            "popover",
            PanelSpec::popover(panel, probe),
            Some(kernel::Parent {
                carry: true,
                dismiss: true,
                docked: true,
                ..base
            }),
        ),
        (
            "over",
            PanelSpec::over(panel, area, probe),
            Some(kernel::Parent {
                carry: true,
                over: Some(area),
                ..base
            }),
        ),
        (
            "child",
            PanelSpec::child(panel, true, probe),
            Some(kernel::Parent {
                carry: true,
                dismiss: true,
                ..base
            }),
        ),
        (
            "child without dismiss",
            PanelSpec::child(panel, false, probe).without_dismiss(),
            Some(base),
        ),
        (
            "hud",
            PanelSpec::child(panel, false, probe).hud(),
            Some(kernel::Parent { hud: true, ..base }),
        ),
        (
            "docked",
            PanelSpec::root(Pose::IDENTITY, probe).docked_to(panel),
            Some(kernel::Parent {
                carry: true,
                docked: true,
                ..base
            }),
        ),
        (
            "attached",
            PanelSpec::root(Pose::IDENTITY, probe).attached_to(panel),
            Some(kernel::Parent {
                docked: true,
                surface: true,
                ..base
            }),
        ),
    ] {
        assert_eq!(spec.parent(), expected, "{name}");
        assert_eq!(opened_parent(&mut kernel, spec, cx), expected, "{name}");
    }
    // 親が無ければ、親についての指定は何もしない。
    let alone = PanelSpec::root(Pose::IDENTITY, probe)
        .without_dismiss()
        .hud();
    assert_eq!(alone.parent(), None);
}

/// 起動仕様の指定は、開いたパネルにすべて反映される。
#[gpui::test]
fn every_option_reaches_the_opened_panel(cx: &mut TestAppContext) {
    let mut kernel = Kernel::boot(Some("novr"), Default::default(), false).unwrap();
    let anchor = Pose::new(Vec3::new(0.0, 0.1, 0.0), Quat::IDENTITY);
    let follow = kernel::LazyFollow::new(1.0);
    let spec = PanelSpec::root(Pose::IDENTITY, |_, _, _| Probe::default())
        .with_veil()
        .without_resize()
        .without_grab_face_hmd()
        .corner_resize((100, 80), (400, 320))
        .keep_aspect()
        .reach(0.3)
        .grab_anchor(anchor)
        .dockable()
        .lockdown()
        .lazy_follow(follow);
    let plain = PanelSpec::root(Pose::IDENTITY, |_, _, _| Probe::default());
    let mut open = |spec, index| {
        cx.update(|cx| open_panel(&mut kernel, spec, index, cx))
            .unwrap()
            .0
    };
    let (panel, plain) = (open(spec, 0), open(plain, 1));
    assert!(kernel.lockdown());
    let p = kernel.panel(panel);
    assert!(p.veil && p.dockable && !p.resizable && !p.grab_face_hmd);
    assert_eq!(
        p.corner_resize,
        Some(kernel::ResizeLimits {
            min: (100, 80),
            max: (400, 320),
            keep_aspect: true,
        })
    );
    assert_eq!((p.reach, p.grab_anchor), (Some(0.3), Some(anchor)));
    assert!(p.lazy_follow.is_some());
    let p = kernel.panel(plain);
    assert!(!p.veil && !p.dockable && p.resizable && p.grab_face_hmd);
    assert_eq!(
        (p.corner_resize, p.reach, p.grab_anchor),
        (None, None, None)
    );
    assert!(p.lazy_follow.is_none());
}

/// レーザーなどを描くパネルは、手と役割を持ち、ナビゲーションバーを付けない。ドラッグの表示だけは、運ぶ間に描くため
/// ウィンドウを登録する。
#[gpui::test]
fn pointer_panels_know_their_hand_and_part(cx: &mut TestAppContext) {
    let mut kernel = Kernel::boot(Some("novr"), Default::default(), false).unwrap();
    for (i, part) in [Pointer::Cursor, Pointer::Drag].into_iter().enumerate() {
        let spec =
            PanelSpec::root(Pose::IDENTITY, |_, _, _| Probe::default()).pointer(Hand::Left, part);
        let (panel, window) = cx
            .update(|cx| open_panel(&mut kernel, spec, i, cx))
            .unwrap();
        assert_eq!(kernel.panel(panel).pointer, Some((Hand::Left, part)));
        let registered = cx.update(|cx| cx.default_global::<DragWindows>().0.contains(&window));
        assert_eq!(registered, part == Pointer::Drag);
    }
}

/// [`PanelSpec::offset`] は親の面からの位置になる。指定しなければ、親の手前に離して重ねる。
#[test]
fn offset_places_the_panel_from_its_parent() {
    let mut kernel =
        Kernel::with_backend(kernel::vr::mock::MockBackend::default(), Default::default());
    let turned = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
    let at = Pose::new(Vec3::new(0.0, 1.0, -1.0), turned);
    let from = kernel
        .add_panel("from", at, Vec2::new(1.0, 0.6), (100, 60))
        .unwrap();
    let spec = || PanelSpec::spawn(from, |_, _, _| gpui::Empty);
    let scale = kernel.ui_scale();
    let near = |spec: PanelSpec, expected: Vec3| {
        let pose = spec.pose_for(&kernel, from + 1);
        assert!(pose.position.abs_diff_eq(expected, 1e-5), "{pose:?}");
        assert!(pose.orientation.abs_diff_eq(turned, 1e-5));
    };
    // 親は +X を向いているので、手前は +X、親の右は -Z。
    near(spec(), Vec3::new(0.1 * scale, 1.0, -1.0));
    let offset = Pose::new(Vec3::new(0.2, 0.3, 0.0), Quat::IDENTITY);
    near(
        spec().offset(offset),
        Vec3::new(0.0, 1.0 + 0.3 * scale, -1.0 - 0.2 * scale),
    );
}

/// ナビゲーションバーの上に出すものは、バーの今の大きさに合わせて、位置も大きさも拡縮する。
#[test]
fn a_panel_over_the_nav_bar_scales_with_it() {
    let mut kernel =
        Kernel::with_backend(kernel::vr::mock::MockBackend::default(), Default::default());
    let at = |y: f32| Pose::new(Vec3::new(0.0, y, -1.0), Quat::IDENTITY);
    let owner = kernel
        .add_panel("owner", at(1.0), Vec2::new(1.0, 0.6), (100, 60))
        .unwrap();
    let bar = kernel
        .add_panel("bar", at(0.6), Vec2::new(0.5, 0.05), (100, 10))
        .unwrap();
    let offset = Pose::new(Vec3::new(0.0, 0.2, 0.0), Quat::IDENTITY);
    let spec = || {
        PanelSpec::popover(owner, |_, _, _| gpui::Empty)
            .sized(Vec2::new(0.3, 0.2), (30, 20))
            .offset(offset)
            .over_nav_bar(0.25)
    };
    // バーが無ければ、呼び出し元から等倍で置く。
    assert_eq!(spec().size(&kernel), (Vec2::new(0.3, 0.2), (30, 20)));
    kernel.apply(bar, PanelCommand::NavBar(owner));
    let (bar_at, width) = (kernel.panel(bar).pose, kernel.panel(bar).size.x);
    let scale = kernel.ui_scale();
    let k = width / (0.25 * scale);
    assert!(
        (k - 1.0).abs() > 0.1,
        "the bar must not be at its base size"
    );
    let (size, resolution) = spec().size(&kernel);
    assert!(size.abs_diff_eq(Vec2::new(0.3, 0.2) * k, 1e-5), "{size}");
    assert_eq!(resolution, (30, 20));
    let pose = spec().pose_for(&kernel, bar + 1);
    let expected = bar_at.position + Vec3::Y * 0.2 * scale * k;
    assert!(pose.position.abs_diff_eq(expected, 1e-5), "{pose:?}");
}

/// 縦の大きさだけを決めても、解像度の縦横比は変わらない。
#[test]
fn fit_height_keeps_the_aspect_ratio() {
    let spec = PanelSpec::root(Pose::IDENTITY, |_, _, _| gpui::Empty)
        .sized(Vec2::new(9.0, 9.0), (400, 100))
        .fit_height(0.2);
    assert!(spec.base_size().abs_diff_eq(Vec2::new(0.8, 0.2), 1e-6));
    assert_eq!(spec.resolution(), (400, 100));
}

/// ナビゲーションバーに渡された内容。
#[derive(Clone, Default)]
struct Bars(std::rc::Rc<std::cell::RefCell<Vec<Bar>>>);

impl Shell for Bars {
    fn nav_bar(&self, _: PanelId, bar: Bar) -> Option<PanelSpec> {
        self.0.borrow_mut().push(bar);
        Some(PanelSpec::root(Pose::IDENTITY, |_, _, _| gpui::Empty))
    }
}

/// バーのタイトルとボタンの指定は、アプリの描くバーに渡る。押したときの処理は、持ち主のパネルを受け取る。
#[gpui::test]
fn nav_bar_options_are_handed_to_the_app(cx: &mut TestAppContext) {
    let bars = Bars::default();
    cx.update(|cx| set_shell(bars.clone(), cx));
    let called = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let record = |name: &'static str| {
        let called = called.clone();
        move |panel: PanelId, _: &mut App| called.borrow_mut().push((name, panel))
    };
    let root = || PanelSpec::root(Pose::IDENTITY, |_, _, _| gpui::Empty);
    cx.update(|cx| {
        let full = root()
            .titled_text("Window")
            .title_menu(record("menu"))
            .with_os_keyboard()
            .dockable()
            .minimizable(record("minimize"))
            .source_minimizable(record("source"))
            .closes_source();
        assert_eq!(full.nav_bar_spec(7, cx).unwrap().nav_bar_of(), Some(7));
        root().titled("settings.title").nav_bar_spec(8, cx).unwrap();
        let bars = bars.0.take();
        let [bar, plain] = bars.as_slice() else {
            panic!("one bar for each panel");
        };
        assert!(matches!(&bar.title, Some(Title::Text(t)) if t == "Window"));
        assert!(bar.os_keyboard && bar.dockable && bar.close_source);
        for action in [&bar.title_menu, &bar.minimize, &bar.source_minimize] {
            action.as_ref().unwrap()(7, cx);
        }
        assert!(matches!(plain.title, Some(Title::Key("settings.title"))));
        assert!(!plain.os_keyboard && !plain.dockable && !plain.close_source);
        assert!(plain.title_menu.is_none() && plain.minimize.is_none());
    });
    assert_eq!(
        *called.borrow(),
        [("menu", 7), ("minimize", 7), ("source", 7)]
    );
}
