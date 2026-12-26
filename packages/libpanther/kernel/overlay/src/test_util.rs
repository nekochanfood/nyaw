//! テスト共通ユーティリティ。各テストはモジュール直下（`hand/tests.rs` 等）に配置する。

use super::*;
pub(crate) use vr::{Quat, RawController, mock::MockBackend};

/// ランタイムの代わりと、入力の履歴。
pub(crate) struct Subsystems<B> {
    pub backend: B,
    history: input::History,
}

impl<B: VrBackend> Subsystems<B> {
    pub fn with_backend(backend: B) -> Self {
        Self {
            backend,
            history: input::History::default(),
        }
    }

    pub fn poll(&mut self) -> Frame {
        self.history.frame(self.backend.poll(), &Default::default())
    }
}

impl Overlay {
    /// 入力を読み、1フレーム進める。
    pub(crate) fn tick<B: VrBackend>(&mut self, vr: &mut Subsystems<B>) -> Vec<UiEvent> {
        let frame = vr.poll();
        self.tick_frame(&mut vr.backend, frame)
    }
}

/// テストの見た目。余白があり、動きごとに長さが違い、行き過ぎる動きを含む。
pub(crate) const STYLE: Style = Style {
    panel: PanelMetrics {
        margin: 24.0,
        radius: 24.0,
        frame_pad: 18.0,
        corner_handle: 240,
    },
    enter: Curve::new(200, Ease::OutCubic),
    exit: Curve::new(200, Ease::InCubic),
    restore: Curve::new(150, Ease::OutCubic),
    shift: Curve::new(200, Ease::InOutCubic),
    morph: Curve::new(300, Ease::InOutCubic),
    fade: Curve::new(1000, Ease::InOutCubic),
    dock: Curve::new(300, Ease::OutBack),
    dim: 0.45,
    stand_in: 0.6,
};

/// 見た目が [`STYLE`] のオーバーレイ。
pub(crate) fn overlay() -> Overlay {
    let mut ov = Overlay::new();
    ov.set_style(STYLE);
    ov
}

pub(crate) fn advance(ov: &mut Overlay, vr: &mut Subsystems<MockBackend>, seconds: f32) {
    let now = Instant::now();
    for (_, last) in ov.animations.values_mut() {
        *last = now - std::time::Duration::from_secs_f32(seconds);
    }
    for (.., last) in ov.zooms.values_mut() {
        *last = now - std::time::Duration::from_secs_f32(seconds);
    }
    ov.animate(&mut vr.backend, now);
}

pub(crate) fn setup() -> (Subsystems<MockBackend>, Overlay) {
    let mut vr = Subsystems::with_backend(MockBackend::default());
    let mut ov = overlay();
    let pose = Pose::new(Vec3::new(0.0, 0.0, -1.0), Quat::IDENTITY);
    ov.add_panel(
        &mut vr.backend,
        "main",
        pose,
        Vec2::new(1.0, 1.0),
        (100, 100),
    )
    .unwrap();
    (vr, ov)
}

pub(crate) fn controller(vr: &mut Subsystems<MockBackend>, aim: Pose, inputs: &[(&str, f32)]) {
    vr.backend.frame.controllers = vec![RawController {
        hand: Hand::Right,
        profile: "valve/index_controller".into(),
        model: String::new(),
        aim,
        // 握りは、握っていなくても0が届く。
        inputs: [("squeeze/value", 0.0)]
            .iter()
            .filter(|(n, _)| inputs.iter().all(|(m, _)| m != n))
            .chain(inputs)
            .map(|(n, v)| (n.to_string(), *v))
            .collect(),
    }];
}

/// グラブ移動が収束するまで同一入力で tick を繰り返す。
pub(crate) fn settle(vr: &mut Subsystems<MockBackend>, ov: &mut Overlay) {
    for _ in 0..60 {
        ov.tick(vr);
    }
}

pub(crate) fn kinds(ev: &[UiEvent]) -> Vec<PointerEvent> {
    ev.iter().map(|e| e.event).collect()
}

/// 親（ID 0）の手前に小さい子パネルを配置する。
pub(crate) fn with_child(carry: bool) -> (Subsystems<MockBackend>, Overlay) {
    let (mut vr, mut ov) = setup();
    let child = ov
        .add_panel(
            &mut vr.backend,
            "child",
            at(0.0, 0.0, -0.9),
            Vec2::new(0.4, 0.4),
            (40, 40),
        )
        .unwrap();
    ov.set_parent(
        &mut vr.backend,
        child,
        Some(Parent {
            panel: 0,
            carry,
            dismiss: false,
            hud: false,
            docked: false,
            slot: None,
            stack: false,
            over: None,
            surface: false,
        }),
    );
    (vr, ov)
}

/// 親（ダッシュボード）の上端にスロット子（ドッキングパネル）を持つ構成を返す。親はリサイズ不可。
pub(crate) fn with_slot_child() -> (Subsystems<MockBackend>, Overlay) {
    let (mut vr, mut ov) = with_child(true);
    ov.set_animated(&mut vr.backend, 1, false);
    ov.set_parent(
        &mut vr.backend,
        1,
        Some(Parent {
            panel: 0,
            carry: true,
            docked: true,
            slot: Some(0.0),
            ..Default::default()
        }),
    );
    ov.set_resizable(0, false);
    ov.tick(&mut vr);
    // 子を目の高さの正面に配置するため親を下げる。目の高さの子は視線方向を向くため回転しない。
    let lift = ov.panel(1).pose.position.y;
    ov.set_pose(0, at(0.0, -lift, -1.0));
    ov.tick(&mut vr);
    (vr, ov)
}

pub(crate) fn at(x: f32, y: f32, z: f32) -> Pose {
    Pose::new(Vec3::new(x, y, z), Quat::IDENTITY)
}

pub(crate) fn assert_at(ov: &Overlay, vr: &Subsystems<MockBackend>, expected: Vec3) {
    let got = ov.panel(0).pose.position;
    assert!(got.abs_diff_eq(expected, 1e-5), "{got}");
    assert!(
        vr.backend.overlays[0]
            .pose
            .position
            .abs_diff_eq(expected, 1e-5)
    );
}

/// パネル（`z = -1`）の手前にレーザーとポインターを配置し、右手で中心を指す構成を返す。
pub(crate) fn with_pointers() -> (Subsystems<MockBackend>, Overlay, PanelId, PanelId) {
    let (mut vr, mut ov) = setup();
    let mut add = |ov: &mut Overlay, part| {
        let id = ov
            .add_panel(
                &mut vr.backend,
                "p",
                Pose::IDENTITY,
                Vec2::new(0.02, 0.02),
                (8, 8),
            )
            .unwrap();
        ov.set_pointer(&mut vr.backend, id, Hand::Right, part);
        id
    };
    let laser = add(&mut ov, Pointer::Laser);
    let cursor = add(&mut ov, Pointer::Cursor);
    (vr, ov, laser, cursor)
}

pub(crate) fn move_x(ev: &[UiEvent]) -> f32 {
    let PointerEvent::Move { pos } = ev[0].event else {
        panic!()
    };
    pos.x
}
