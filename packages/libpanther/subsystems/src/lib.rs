//! カーネルの最下部。OS・ランタイム・コントローラー入力・描画の差を吸収するサブシステム群の入口。
//! カーネルが使うサブシステムを再エクスポートし、[`Subsystems`] は VR ランタイムの入力を共通フレームへ変換する。
//! 音声・メディア・通知などのワーカーも所有し、起動は [`Subsystems::start_workers`] が行う。上位のパネル管理や設定には依存しない。
//! 新しい環境への対応は各サブシステム内に閉じ、上位層で環境ごとに分岐しない。

pub use {apps, audio, desktop, ime, input, keyboard, media, notifications, os, rendering, vr, wm};

pub use input::{ControllerState, Frame};
use vr::VrBackend;

/// ランタイムと入力履歴を所有し、環境に依らないフレームを生成する。
pub struct Subsystems<B: VrBackend = Box<dyn VrBackend>> {
    /// テストで入力注入・描画結果の確認をするための入口。
    pub backend: B,
    /// 骨格のみの手の調整値（判定しきい値・レーザーの揺れ抑制）。カーネルが設定から設定する。
    pub hand: input::HandTuning,
    history: input::History,
    /// 音声出力。`with_backend` ではデバイスを開かず（テスト用に [`audio::Engine::render`] で駆動する）、
    /// [`Self::start_workers`] で本番の出力スレッドに切り替える。
    pub audio: audio::Engine,
    /// 再生中のメディアの監視。`start_workers` でのみ起動する。
    pub media: Option<media::Media>,
    /// OS の通知の監視。`start_workers` でのみ起動する。
    pub notifications: Option<notifications::Notifications>,
    /// 入力欄に打った文字の変換。`start_workers` でのみ起動する。
    pub ime: Option<ime::Ime>,
    /// 変換した文字を出す、ほかのアプリの入力欄。`start_workers` でのみ起動する。
    pub desktop_ime: Option<ime::desktop::Desktop>,
}

impl<B: VrBackend> Subsystems<B> {
    pub fn with_backend(backend: B) -> Self {
        Self {
            backend,
            hand: input::HandTuning::default(),
            history: input::History::default(),
            audio: audio::Engine::offline(48_000, false),
            media: None,
            notifications: None,
            ime: None,
            desktop_ime: None,
        }
    }

    /// 音声・メディア監視・OS 通知監視・文字の変換のワーカーを起動する。本番の起動時のみ呼ぶ
    /// （テスト用のカーネルは OS に触れないよう、呼ばない）。
    pub fn start_workers(&mut self) {
        self.audio = audio::Engine::open();
        self.media = Some(media::Media::start());
        self.notifications = Some(notifications::Notifications::start());
        self.ime = Some(ime::Ime::start());
        self.desktop_ime = Some(ime::desktop::Desktop::start());
    }

    /// 待機・生入力の取得・機種別変換・押下のヒステリシスを一括処理する。
    pub fn poll(&mut self) -> Frame {
        self.history.frame(self.backend.poll(), &self.hand)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use input::SOURCE_SWITCH_FRAMES;
    use vr::{Device, Hand, Pose, Quat, RawController, Vec2, Vec3, mock::MockBackend};

    fn controller(hand: Hand, profile: &str, inputs: &[(&str, f32)]) -> RawController {
        RawController {
            hand,
            profile: profile.into(),
            model: String::new(),
            aim: Pose::IDENTITY,
            inputs: inputs.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
        }
    }

    /// ワーカー（音声・メディア・通知）は `with_backend` では起動せず、`start_workers` でだけ起動する。
    #[test]
    fn workers_start_only_on_request() {
        let mut systems = Subsystems::with_backend(MockBackend::default());
        assert!(systems.media.is_none() && systems.notifications.is_none());
        systems.start_workers();
        assert!(systems.media.is_some() && systems.notifications.is_some());
    }

    #[test]
    fn device_profiles_produce_the_same_common_actions() {
        let mut systems = Subsystems::with_backend(MockBackend::default());
        let mut expected = None;
        for (profile, grab, menu, stick) in [
            (
                "valve/index_controller",
                "squeeze/value",
                "b/click",
                "thumbstick",
            ),
            (
                "oculus/touch_controller",
                "squeeze/value",
                "y/click",
                "thumbstick",
            ),
            (
                "htc/vive_controller",
                "squeeze/click",
                "menu/click",
                "trackpad",
            ),
        ] {
            systems.backend.frame.controllers = vec![controller(
                Hand::Right,
                profile,
                &[
                    ("trigger/value", 1.0),
                    (grab, 1.0),
                    (menu, 1.0),
                    (&format!("{stick}/x"), 0.25),
                    (&format!("{stick}/y"), -0.5),
                ],
            )];
            let frame = systems.poll();
            // 機種（操作ガイド用）は違って当然なので、共通のアクションだけを比べる。
            assert!(frame.controllers[0].controller.is_some());
            let state = ControllerState {
                controller: None,
                ..frame.controllers[0]
            };
            assert!(state.select && state.grab && state.menu);
            assert_eq!(state.scroll, Vec2::new(0.25, -0.5));
            assert_eq!(state.select_progress(), 1.0);
            assert_eq!(*expected.get_or_insert(state), state);
        }
    }

    /// コントローラーを持たない手だけが、骨格から作ったコントローラーになる（つまむとクリック）。
    #[test]
    fn bare_hands_become_controllers() {
        let mut systems = Subsystems::with_backend(MockBackend::default());
        let mut joints = [Pose::IDENTITY; vr::JOINT_COUNT];
        joints[vr::TIPS[1]].position = Vec3::new(0.0, 0.0, -0.005);
        let hand = |hand, tracking| vr::HandSkeleton {
            hand,
            joints,
            tracking,
        };
        systems.backend.frame.hands = vec![
            hand(Hand::Left, vr::FingerTracking::Partial),
            hand(Hand::Right, vr::FingerTracking::Partial),
        ];
        systems.backend.frame.controllers =
            vec![controller(Hand::Right, "valve/index_controller", &[])];
        let frame = systems.poll();
        assert_eq!(frame.controllers.len(), 2);
        let right = frame
            .controllers
            .iter()
            .find(|c| c.hand == Hand::Right)
            .unwrap();
        assert!(
            !right.select && right.facing.is_none(),
            "the held controller wins"
        );
        let left = frame
            .controllers
            .iter()
            .find(|c| c.hand == Hand::Left)
            .unwrap();
        assert!(
            left.select && left.facing.is_some(),
            "pinching the bare hand clicks"
        );
        assert_eq!(frame.hands.len(), 2);
        // 指を全部追っている手は、ランタイムがコントローラーとして見せていても骨格で操作する。
        systems.backend.frame.hands[1].tracking = vr::FingerTracking::Full;
        // 持ち替えの揺れと区別するため、続いてから切り替わる。
        for _ in 1..SOURCE_SWITCH_FRAMES {
            let right = systems
                .poll()
                .controllers
                .into_iter()
                .find(|c| c.hand == Hand::Right);
            assert!(right.unwrap().metrics.is_none(), "still the controller");
        }
        let frame = systems.poll();
        assert_eq!(frame.controllers.len(), 2);
        let right = frame
            .controllers
            .iter()
            .find(|c| c.hand == Hand::Right)
            .unwrap();
        assert!(
            right.select && right.metrics.is_some(),
            "the optical hand drives"
        );
        // 骨格で操作している手に取り付けたものは、レーザーではなく手の姿勢に付く。
        // （指の追跡の精度が上がってから SOURCE_SWITCH_FRAMES 続いたので、もう骨格で操作している。）
        let grip = frame.hands[1].grip();
        assert_eq!(frame.pose(&Device::Controller(Hand::Right)), Some(grip));
        assert_ne!(grip, right.aim);
        // ランタイムがその手のデバイスを追っていれば、そのデバイスに付く（コントローラーと同じく相対配置で追従できる）。
        let device = Pose::new(Vec3::new(0.3, 1.0, -0.2), Quat::from_rotation_y(0.5));
        systems.backend.frame.hand_devices = vec![(Hand::Right, device)];
        let frame = systems.poll();
        assert_eq!(frame.pose(&Device::Controller(Hand::Right)), Some(device));
    }

    /// 持ち替えの間に指の追跡の精度が揺れても、入力の元は入れ替わらず、押下が続く。
    #[test]
    fn flapping_tracking_level_keeps_the_input_source() {
        let mut systems = Subsystems::with_backend(MockBackend::default());
        let joints = [Pose::IDENTITY; vr::JOINT_COUNT];
        systems.backend.frame.controllers = vec![controller(
            Hand::Right,
            "valve/index_controller",
            &[("trigger/value", 1.0)],
        )];
        for i in 0..100 {
            // 最初はコントローラーを握っていて（一部）、ときどき「全部」と申告される。
            let tracking = if i % 3 == 2 {
                vr::FingerTracking::Full
            } else {
                vr::FingerTracking::Partial
            };
            systems.backend.frame.hands = vec![vr::HandSkeleton {
                hand: Hand::Right,
                joints,
                tracking,
            }];
            let c = systems.poll().controllers[0];
            assert!(c.select && c.metrics.is_none(), "frame {i}");
        }
    }

    /// コントローラーが一瞬見えなくなって骨格で操作した手は、コントローラーが戻ればすぐコントローラーに戻る（クリックはトリガー）。
    #[test]
    fn controller_dropout_returns_to_the_controller_at_once() {
        let mut systems = Subsystems::with_backend(MockBackend::default());
        let joints = [Pose::IDENTITY; vr::JOINT_COUNT];
        systems.backend.frame.hands = vec![vr::HandSkeleton {
            hand: Hand::Right,
            joints,
            tracking: vr::FingerTracking::Partial,
        }];
        let held = controller(
            Hand::Right,
            "valve/index_controller",
            &[("trigger/value", 1.0)],
        );
        systems.backend.frame.controllers = vec![held.clone()];
        assert!(systems.poll().controllers[0].metrics.is_none());
        systems.backend.frame.controllers.clear();
        assert!(
            systems.poll().controllers[0].metrics.is_some(),
            "falls back to the skeleton"
        );
        systems.backend.frame.controllers = vec![held];
        let c = systems.poll().controllers[0];
        assert!(
            c.metrics.is_none() && c.select,
            "back to the controller at once"
        );
    }

    #[test]
    fn hysteresis_is_independent_per_hand_and_resets_after_disconnect() {
        let mut systems = Subsystems::with_backend(MockBackend::default());
        let right = |v| {
            controller(
                Hand::Right,
                "valve/index_controller",
                &[("trigger/value", v)],
            )
        };
        let left = |v| {
            controller(
                Hand::Left,
                "valve/index_controller",
                &[("trigger/value", v)],
            )
        };
        systems.backend.frame.controllers = vec![right(0.7), left(0.5)];
        let frame = systems.poll();
        assert!(frame.controllers[0].select);
        assert!(!frame.controllers[1].select);
        systems.backend.frame.controllers = vec![right(0.5), left(0.7)];
        assert!(systems.poll().controllers.iter().all(|c| c.select));
        systems.backend.frame.controllers = vec![left(0.5)];
        assert!(systems.poll().controllers[0].select);
        systems.backend.frame.controllers = vec![right(0.5), left(0.3)];
        assert!(systems.poll().controllers.iter().all(|c| !c.select));
    }

    #[test]
    fn changing_device_does_not_inherit_previous_button_state() {
        let mut systems = Subsystems::with_backend(MockBackend::default());
        systems.backend.frame.controllers = vec![controller(
            Hand::Right,
            "valve/index_controller",
            &[("trigger/value", 0.7)],
        )];
        assert!(systems.poll().controllers[0].select);
        systems.backend.frame.controllers[0].profile = "oculus/touch_controller".into();
        systems.backend.frame.controllers[0].inputs[0].1 = 0.5;
        assert!(!systems.poll().controllers[0].select);
    }

    #[test]
    fn common_frame_preserves_tracking_and_quit_without_exposing_emulation() {
        let mut systems = Subsystems::with_backend(MockBackend::default());
        let head = Pose {
            position: Vec3::Y,
            ..Pose::IDENTITY
        };
        systems.backend.frame.hmd = head;
        systems.backend.frame.controllers = vec![controller(
            Hand::Left,
            "khr/simple_controller",
            &[("select/click", 1.0)],
        )];
        systems.backend.frame.trackers = vec![("waist".into(), Pose::IDENTITY)];
        systems.backend.frame.quit = true;
        let frame = systems.poll();
        assert!(frame.quit && frame.stabilize_pointer && frame.controllers[0].select);
        assert_eq!(frame.pose(&Device::Hmd), Some(head));
        assert_eq!(
            frame.pose(&Device::Controller(Hand::Left)),
            Some(Pose::IDENTITY)
        );
        assert_eq!(frame.pose(&Device::Controller(Hand::Right)), None);
        assert_eq!(
            frame.pose(&Device::Tracker("waist".into())),
            Some(Pose::IDENTITY)
        );
        assert_eq!(frame.pose(&Device::Tracker("missing".into())), None);
        systems.backend.frame.emulated = true;
        let frame = systems.poll();
        assert!(!frame.stabilize_pointer);
        for device in [
            Device::Hmd,
            Device::Controller(Hand::Left),
            Device::Tracker("waist".into()),
        ] {
            assert_eq!(frame.pose(&device), None);
        }
        assert_eq!(frame.hmd, head);
        assert!(frame.controllers[0].select);
    }
}
