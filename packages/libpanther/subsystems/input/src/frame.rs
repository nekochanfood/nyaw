//! ランタイムの1フレーム分の生入力から、機種に依らない共通フレームを生成する。

use std::collections::HashMap;

use vr::{Device, Hand, HandSkeleton, Pose};

use crate::{
    ControllerState, HAND_PROFILE, HandFilter, HandTuning, PoseFilter, hand_controller, map,
};

/// 上位に渡す共通フレーム。機種名・生入力・ランタイム固有の状態は含めない。
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub hmd: Pose,
    /// HMD の追跡を失っていて、`hmd` は実際の姿勢ではない。
    pub hmd_lost: bool,
    pub controllers: Vec<ControllerState>,
    /// 骨格が取得できている手（骨格トラッキング）。
    pub hands: Vec<HandSkeleton>,
    pub trackers: Vec<(String, Pose)>,
    /// 電池の残量を申告しているデバイス。
    pub batteries: Vec<vr::Battery>,
    pub quit: bool,
    /// 手ブレのある入力に対して、上位のポインター補正を有効にする。
    pub stabilize_pointer: bool,
    tracked: bool,
    /// 骨格で操作している手の、アタッチ先の姿勢。ランタイムがその手のデバイスを追跡していればその姿勢（ランタイムに
    /// 相対配置を任せられ、コントローラーと同じく遅れなく追従する）、無ければ [`vr::HandSkeleton::grip`] の揺れを抑えたもの。
    grips: Vec<(Hand, Pose)>,
}

impl Frame {
    /// 取り付け先の姿勢。追跡していないデバイスには追従しない。
    pub fn pose(&self, device: &Device) -> Option<Pose> {
        if !self.tracked {
            return None;
        }
        match device {
            Device::Hmd => Some(self.hmd),
            // 骨格で操作している手は、レーザーではなく手の姿勢に付ける（手首を返せば付いてくる）。
            Device::Controller(hand) => self
                .grips
                .iter()
                .find(|(h, _)| h == hand)
                .map(|(_, p)| *p)
                .or_else(|| {
                    self.controllers
                        .iter()
                        .find(|c| c.hand == *hand)
                        .map(|c| c.aim)
                }),
            Device::Tracker(id) => self.trackers.iter().find(|(i, _)| i == id).map(|(_, p)| *p),
        }
    }
}

/// 前のフレームまでの入力の履歴（押下、揺れの抑制、手ごとの入力の元）。
#[derive(Default)]
pub struct History {
    inputs: HashMap<Hand, (String, ControllerState)>,
    /// 骨格のみで操作している手ごとの、レーザーの揺れ抑制フィルター。
    filters: HashMap<Hand, HandFilter>,
    last_poll: Option<std::time::Instant>,
    /// 手ごとの、骨格で操作中か（`true`）と、もう一方への切り替え要求フレームの連続数、
    /// 骨格で操作中なのはコントローラーが不可視だったためか（復帰時に即座にコントローラーへ戻す）。
    sources: HashMap<Hand, Source>,
    /// 骨格で操作中の手ごとの、アタッチ先の姿勢の揺れ抑制フィルター。
    grips: HashMap<Hand, PoseFilter>,
}

/// 手ごとの入力ソース（[`History::frame`]）。
#[derive(Debug, Clone, Copy)]
struct Source {
    skeleton: bool,
    waited: u32,
    /// コントローラーが不可視だったため骨格にしている（指を全部追跡しているからではない）。
    fallback: bool,
}

/// 骨格とコントローラーのどちらでも操作可能な手で、入力ソースを切り替えるのに必要な連続フレーム数（90Hz で約0.2秒）。
/// ハンドトラッキングとコントローラーの持ち替え中はランタイムの申告（指の追跡精度）が揺れ、毎フレーム入れ替わると
/// 押下の履歴とレーザーの抑制が破棄されてクリックが効かなくなる。
// ponytail: フレーム数なのでリフレッシュレートで時間が変わる。気になれば経過時間で数える。
pub const SOURCE_SWITCH_FRAMES: u32 = 18;

impl History {
    /// 機種別変換と押下のヒステリシスを一括処理する。フレームごとに1回呼ぶ。
    pub fn frame(&mut self, mut raw: vr::Frame, tuning: &HandTuning) -> Frame {
        let now = std::time::Instant::now();
        let dt = self
            .last_poll
            .replace(now)
            .map_or(0.0, |t| (now - t).as_secs_f32());
        // コントローラーを保持していない手は、骨格から生成したコントローラーで操作する（骨格トラッキング）。
        // 指を全部追跡している手（光学式ハンドトラッキング）は、ランタイムがコントローラーとして提示していても骨格で操作する
        // （ランタイムのピンチ → トリガー変換にはグラブ・小指ピンチが存在しない）。
        // 両方ある手は、指の追跡精度で決定し、切り替え要求が連続してから切り替える（片方のみなら即座に切り替え）。
        // コントローラーが一瞬不可視だったため骨格にしていた手は、コントローラー復帰時に即座に戻す（待機中クリックがピンチ判定になる）。
        for hand in [Hand::Left, Hand::Right] {
            let skeleton = raw.hands.iter().find(|s| s.hand == hand);
            let controller = raw.controllers.iter().any(|c| c.hand == hand);
            let full = skeleton.is_some_and(|s| s.tracking == vr::FingerTracking::Full);
            let want = skeleton.is_some() && (full || !controller);
            let s = self.sources.entry(hand).or_insert(Source {
                skeleton: want,
                waited: 0,
                fallback: want && !full,
            });
            let before = s.skeleton;
            if skeleton.is_none() || !controller {
                *s = Source {
                    skeleton: want,
                    waited: 0,
                    fallback: want && !full,
                };
            } else if want == s.skeleton {
                s.waited = 0;
            } else if s.fallback {
                *s = Source {
                    skeleton: want,
                    waited: 0,
                    fallback: false,
                };
            } else {
                s.waited += 1;
                if s.waited >= SOURCE_SWITCH_FRAMES {
                    (s.skeleton, s.waited) = (want, 0);
                }
            }
            if s.skeleton != before {
                logger::debug!("hand input source switched", hand = ?hand, skeleton = s.skeleton);
            }
        }
        let bare: Vec<_> = raw
            .hands
            .iter()
            .filter(|s| self.sources.get(&s.hand).is_some_and(|s| s.skeleton))
            .map(|s| {
                let mut c = hand_controller(s, raw.hmd, tuning);
                let prev = self
                    .inputs
                    .get(&s.hand)
                    .filter(|(p, _)| p == HAND_PROFILE)
                    .map(|(_, state)| state);
                self.filters
                    .entry(s.hand)
                    .or_default()
                    .steady(&mut c, prev, dt, tuning);
                c
            })
            .collect();
        // ロストした・コントローラーを保持した手のフィルターは破棄する（復帰時に前回の位置から追跡しない）。
        self.filters
            .retain(|hand, _| bare.iter().any(|c| c.hand == *hand));
        self.grips
            .retain(|hand, _| bare.iter().any(|c| c.hand == *hand));
        let grips = raw
            .hands
            .iter()
            .filter(|s| bare.iter().any(|c| c.hand == s.hand))
            .map(
                |s| match raw.hand_devices.iter().find(|(h, _)| *h == s.hand) {
                    Some(&device) => device,
                    None => (
                        s.hand,
                        self.grips.entry(s.hand).or_default().steady(s.grip(), dt),
                    ),
                },
            )
            .collect();
        raw.controllers
            .retain(|c| bare.iter().all(|b| b.hand != c.hand));
        raw.controllers.extend(bare);
        // 切断後や別機種への切り替え時に、古い押下状態を引き継がない。
        self.inputs.retain(|hand, (profile, _)| {
            raw.controllers
                .iter()
                .any(|c| c.hand == *hand && c.profile == *profile)
        });
        let controllers = raw
            .controllers
            .iter()
            .map(|c| {
                let prev = self.inputs.get(&c.hand).map(|(_, state)| state);
                let state = map(c, prev);
                let buttons =
                    |s: &ControllerState| (s.select, s.grab, s.menu, s.shortcut, s.facing);
                if prev.is_none_or(|p| buttons(p) != buttons(&state)) {
                    logger::debug!("controller buttons", hand = ?c.hand, profile = c.profile,
                    select = state.select, grab = state.grab, menu = state.menu,
                    shortcut = state.shortcut, facing = ?state.facing, inputs = ?c.inputs);
                }
                self.inputs.insert(c.hand, (c.profile.clone(), state));
                state
            })
            .collect();
        Frame {
            hmd: raw.hmd,
            hmd_lost: raw.hmd_lost,
            controllers,
            hands: raw.hands,
            trackers: raw.trackers,
            batteries: raw.batteries,
            quit: raw.quit,
            stabilize_pointer: !raw.emulated,
            tracked: !raw.emulated,
            grips,
        }
    }
}
