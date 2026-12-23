//! テスト共通の部品。

use kernel::overlay::{Overlay, Style};
use kernel::vr::{Quat, RawController, Vec3, mock::MockBackend};
use kernel::{Hand, Pose, Subsystems, Vec2};

/// 正面 1m にパネル（0 番）が 1 枚ある組。パネルには nyaw の余白がある。
pub(crate) fn setup() -> (Subsystems<MockBackend>, Overlay) {
    let mut vr = Subsystems::with_backend(MockBackend::default());
    let mut ov = Overlay::new();
    ov.set_style(Style {
        panel: design::PANEL,
        ..Default::default()
    });
    ov.add_panel(
        &mut vr.backend,
        "main",
        at(0.0, 0.0, -1.0),
        Vec2::ONE,
        (100, 100),
    )
    .unwrap();
    (vr, ov)
}

/// 入力を読み、オーバーレイを 1 フレーム進める。
pub(crate) trait Tick {
    fn tick(&mut self, vr: &mut Subsystems<MockBackend>);
}

impl Tick for Overlay {
    fn tick(&mut self, vr: &mut Subsystems<MockBackend>) {
        let frame = vr.poll();
        self.tick_frame(&mut vr.backend, frame);
    }
}

pub(crate) fn at(x: f32, y: f32, z: f32) -> Pose {
    Pose::new(Vec3::new(x, y, z), Quat::IDENTITY)
}

/// 右手を `aim` に置き、入力を `inputs` にする。
pub(crate) fn controller(vr: &mut Subsystems<MockBackend>, aim: Pose, inputs: &[(&str, f32)]) {
    vr.backend.frame.controllers = vec![RawController {
        hand: Hand::Right,
        profile: "valve/index_controller".into(),
        model: String::new(),
        aim,
        // 握りは、握っていなくても 0 が届く。
        inputs: [("squeeze/value", 0.0)]
            .iter()
            .filter(|(n, _)| inputs.iter().all(|(m, _)| m != n))
            .chain(inputs)
            .map(|(n, v)| (n.to_string(), *v))
            .collect(),
    }];
}

/// 掴んで動かしたパネルが落ち着くまで、同じ入力で tick を繰り返す。
pub(crate) fn settle(vr: &mut Subsystems<MockBackend>, ov: &mut Overlay) {
    for _ in 0..60 {
        ov.tick(vr);
    }
}
