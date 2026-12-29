//! SteamVR Input（IVRInput）: action manifest と機種ごとの既定バインディングを書き出して登録し、手ごとのアクションを読み取る。
//! 旧来の `IVRSystem::GetControllerState` は、SteamVR Input が有効だと値が空（0）で返ることがあるため使用しない。
//! バインディングは SteamVR の「コントローラーのバインド」画面でユーザーが変更可能。

use std::ffi::{CString, c_char};
use std::mem::{MaybeUninit, size_of};
use std::path::Path;

use openvr_bindings as sys;

use super::bindings::{CONTROLLERS, template};
use super::{f, pose_from};
use crate::{
    FingerTracking, Hand, HandSkeleton, Haptic, JOINT_COUNT, PALM, Pose, Quat, Vec2, Vec3, VrError,
};

const MANIFEST: &str = include_str!("actions.json");

/// manifest と既定バインディングのファイルの名前とひな型。`{app}` はアプリの識別子、`"{name}"` はアプリの名前に置き換える
/// （[`render`]）。
fn files() -> Vec<(String, String)> {
    let bindings = (CONTROLLERS.iter()).map(|(controller, sources)| {
        let name = format!("bindings_{controller}.json");
        (name, template(controller, sources))
    });
    std::iter::once(("actions.json".to_string(), MANIFEST.to_string()))
        .chain(bindings)
        .collect()
}

/// ひな型を、識別子 `id` と名前 `name` のアプリの内容にする。
fn render(template: &str, id: &str, name: &str) -> String {
    // str の Debug は `\` と `"` をエスケープするので、名前はそのまま JSON の文字列になる。
    template
        .replace("\"{name}\"", &format!("{name:?}"))
        .replace("{app}", id)
}

/// 1フレーム分の、片手のアクション。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct HandActions {
    pub select: bool,
    /// トリガーの引き量（0〜1）。押下は入力層もしきい値で判定する。
    pub trigger: f32,
    /// 握り。アクションが非アクティブ（SteamVR のメニューに入力を取られたなど）なら `None`。
    pub grab: Option<bool>,
    pub menu: bool,
    pub middle_touch: bool,
    pub right_touch: bool,
    /// ショートカットのダブルタップ（バインドがカウントする）。1フレームのみ `true`。
    pub shortcut: bool,
    /// ショートカットのボタンを押している（長押しの判定用。バインドの「クリック」）。
    pub shortcut_hold: bool,
    pub scroll: Vec2,
    /// グラブ中パネルの拡縮（-1..1）。既定のバインドは存在せず、SteamVR の画面でユーザーが割り当て可能。
    pub resize: f32,
}

pub(super) struct Input {
    table: *const sys::VR_IVRInput_FnTable,
    set: u64,
    /// 骨格専用のアクションセット。常に優先度0で更新し、入力の遮断でも主アプリのハンドトラッキングを奪わない。
    skeleton_set: u64,
    aim: u64,
    select: u64,
    trigger: u64,
    grab: u64,
    menu: u64,
    middle_touch: u64,
    right_touch: u64,
    shortcut: u64,
    shortcut_hold: u64,
    scroll: u64,
    resize: u64,
    haptic: u64,
    /// 手ごとの骨格（ハンドトラッキング入力）のアクション。
    skeletons: [(Hand, u64); 2],
    /// 手ごとの入力元（`/user/hand/left` 等）のハンドル。
    hands: [(Hand, u64); 2],
}

fn check(what: &str, e: sys::EVRInputError) -> Result<(), VrError> {
    if e == sys::EVRInputError_VRInputError_None {
        Ok(())
    } else {
        Err(VrError::Runtime(format!("{what}: EVRInputError {e}")))
    }
}

type GetHandle = unsafe extern "C" fn(*mut c_char, *mut u64) -> sys::EVRInputError;

fn handle(get: Option<GetHandle>, name: &str) -> Result<u64, VrError> {
    let c = CString::new(name).unwrap();
    let mut h = 0;
    check(name, unsafe { f(get)(c.as_ptr().cast_mut(), &mut h) })?;
    Ok(h)
}

impl Input {
    /// manifest を `os::config_dir()/openvr` に書き出して登録する。最初の `PollNextEvent` より前に呼ぶこと。
    pub fn init(table: *const sys::VR_IVRInput_FnTable) -> Result<Self, VrError> {
        let dir = os::config_dir()
            .ok_or_else(|| VrError::Runtime("config directory unknown".into()))?
            .join("openvr");
        Self::init_in(&dir, table)
    }

    /// manifest を `dir` に書き出して登録する。
    fn init_in(dir: &Path, table: *const sys::VR_IVRInput_FnTable) -> Result<Self, VrError> {
        let app = os::app();
        for (name, template) in files() {
            let path = dir.join(name);
            os::write_file(&path, &render(&template, app.id, app.name))
                .map_err(|e| VrError::Runtime(format!("{}: {e}", path.display())))?;
        }
        let t = unsafe { &*table };
        let manifest = CString::new(dir.join("actions.json").to_string_lossy().as_ref()).unwrap();
        check("SetActionManifestPath", unsafe {
            f(t.SetActionManifestPath)(manifest.as_ptr().cast_mut())
        })?;
        let set = format!("/actions/{}", app.id);
        let action = |name: &str| handle(t.GetActionHandle, &format!("{set}/in/{name}"));
        Ok(Self {
            table,
            set: handle(t.GetActionSetHandle, &set)?,
            skeleton_set: handle(t.GetActionSetHandle, &format!("/actions/{}-hands", app.id))?,
            aim: action("aim")?,
            select: action("select")?,
            trigger: action("trigger")?,
            grab: action("grab")?,
            menu: action("menu")?,
            middle_touch: action("middle_touch")?,
            right_touch: action("right_touch")?,
            shortcut: action("shortcut")?,
            shortcut_hold: action("shortcut_hold")?,
            scroll: action("scroll")?,
            resize: action("resize")?,
            haptic: handle(t.GetActionHandle, &format!("{set}/out/haptic"))?,
            skeletons: [
                (
                    Hand::Left,
                    handle(
                        t.GetActionHandle,
                        &format!("/actions/{}-hands/in/skeleton_left", app.id),
                    )?,
                ),
                (
                    Hand::Right,
                    handle(
                        t.GetActionHandle,
                        &format!("/actions/{}-hands/in/skeleton_right", app.id),
                    )?,
                ),
            ],
            hands: [
                (
                    Hand::Left,
                    handle(t.GetInputSourceHandle, "/user/hand/left")?,
                ),
                (
                    Hand::Right,
                    handle(t.GetInputSourceHandle, "/user/hand/right")?,
                ),
            ],
        })
    }

    fn t(&self) -> &sys::VR_IVRInput_FnTable {
        unsafe { &*self.table }
    }

    /// このフレームのアクションの状態を取り込む。手ごとの値を読む前に毎フレーム呼ぶ。`left` / `right` が `true` の手は、
    /// オーバーレイの全体優先度で更新して、このアクションセットが使うその手のコントローラー入力をシーンアプリ（ゲーム）から奪う。
    pub fn update(&self, left: bool, right: bool) -> Result<(), VrError> {
        let entry = |set, device, exclusive| sys::VRActiveActionSet_t {
            ulActionSet: set,
            ulRestrictedToDevice: device,
            ulSecondaryActionSet: 0,
            unPadding: 0,
            nPriority: if exclusive {
                sys::k_nActionSetOverlayGlobalPriorityMax
            } else {
                0
            },
        };
        let [(_, left_hand), (_, right_hand)] = self.hands;
        // 奪わない手も優先度0で渡す（渡さない手はアクションが取れない）。
        // 骨格のセットは常に優先度0とし、遮断がかかっても主アプリのハンドトラッキングを奪わない。
        let mut active = [
            entry(self.set, left_hand, left),
            entry(self.set, right_hand, right),
            entry(self.skeleton_set, 0, false),
        ];
        check("UpdateActionState", unsafe {
            f(self.t().UpdateActionState)(
                active.as_mut_ptr(),
                size_of::<sys::VRActiveActionSet_t>() as u32,
                active.len() as u32,
            )
        })
    }

    /// `hand` のコントローラーを、いますぐ1回振動させる。
    pub fn vibrate(&self, hand: Hand, haptic: Haptic) -> Result<(), VrError> {
        let Some(&(_, source)) = self.hands.iter().find(|(h, _)| *h == hand) else {
            return Ok(());
        };
        check("TriggerHapticVibrationAction", unsafe {
            f(self.t().TriggerHapticVibrationAction)(
                self.haptic,
                0.0,
                haptic.duration.as_secs_f32(),
                haptic.frequency,
                haptic.amplitude,
                source,
            )
        })
    }

    /// 見えている手ごとに（手, デバイス番号, レーザーの姿勢, アクション）。姿勢は `predict` 秒後の予測。
    pub fn hands(&self, predict: f32) -> Vec<(Hand, u32, Pose, HandActions)> {
        self.hands
            .iter()
            .filter_map(|&(hand, source)| {
                let (device, aim) = self.aim(source, predict)?;
                Some((hand, device, aim, self.actions(source)))
            })
            .collect()
    }

    /// 骨格が取れている手。関節は `predict` 秒後の予測のトラッキング空間で、並びは OpenXR に揃える（[`crate::JOINT_COUNT`]）。
    pub fn skeletons(&self, predict: f32) -> Vec<HandSkeleton> {
        self.skeletons
            .iter()
            .filter_map(|&(hand, action)| {
                // 骨格のアクションの姿勢は骨格の根（eBone_Root）。
                let root = self.pose(action, 0, predict)?.1;
                let bones = self.bones(action)?;
                let mut joints = [Pose::IDENTITY; JOINT_COUNT];
                // OpenVR の eBone_Wrist..eBone_PinkyFinger4（1〜25）は OpenXR の手首〜小指の先と同じ並び。
                for (joint, bone) in joints.iter_mut().zip(bones.iter()).skip(1) {
                    *joint = root * *bone;
                }
                // OpenVR に手のひらは無いので、中指の中手骨（11）と基節（12）の中点に中手骨の向きで置く。
                joints[PALM] = Pose::new(
                    joints[11].position.lerp(joints[12].position, 0.5),
                    joints[11].orientation,
                );
                Some(HandSkeleton {
                    hand,
                    joints,
                    tracking: self.tracking(action),
                })
            })
            .collect()
    }

    /// 骨格の指をどれだけ実際に追っているか。取得できなければ、コントローラーを握っているとみなす。
    fn tracking(&self, action: u64) -> FingerTracking {
        let mut level = sys::EVRSkeletalTrackingLevel_VRSkeletalTracking_Partial;
        let e = unsafe { f(self.t().GetSkeletalTrackingLevel)(action, &mut level) };
        match level {
            _ if e != sys::EVRInputError_VRInputError_None => FingerTracking::Partial,
            sys::EVRSkeletalTrackingLevel_VRSkeletalTracking_Estimated => FingerTracking::Estimated,
            sys::EVRSkeletalTrackingLevel_VRSkeletalTracking_Full => FingerTracking::Full,
            _ => FingerTracking::Partial,
        }
    }

    /// 骨格の根から見たボーン（OpenVR の31本）の姿勢。コントローラーを握った形に縛らない可動域（`WithoutController`）で、
    /// 握りこぶし・指を伸ばしきった形まで出る（握る・つまむの判定に要る）。
    fn bones(&self, action: u64) -> Option<[Pose; 31]> {
        let mut raw: [sys::VRBoneTransform_t; 31] = unsafe { MaybeUninit::zeroed().assume_init() };
        let e = unsafe {
            f(self.t().GetSkeletalBoneData)(
                action,
                sys::EVRSkeletalTransformSpace_VRSkeletalTransformSpace_Model,
                sys::EVRSkeletalMotionRange_VRSkeletalMotionRange_WithoutController,
                raw.as_mut_ptr(),
                raw.len() as u32,
            )
        };
        (e == sys::EVRInputError_VRInputError_None).then(|| {
            raw.map(|b| {
                let (p, q) = (b.position.v, b.orientation);
                Pose::new(
                    Vec3::new(p[0], p[1], p[2]),
                    Quat::from_xyzw(q.x, q.y, q.z, q.w).normalize(),
                )
            })
        })
    }

    fn aim(&self, source: u64, predict: f32) -> Option<(u32, Pose)> {
        self.pose(self.aim, source, predict)
    }

    /// 姿勢のアクション（`source` = 0で手を限らない）の（デバイス番号, 姿勢）。
    fn pose(&self, action: u64, source: u64, predict: f32) -> Option<(u32, Pose)> {
        let t = self.t();
        let mut data: sys::InputPoseActionData_t = unsafe { MaybeUninit::zeroed().assume_init() };
        let e = unsafe {
            f(t.GetPoseActionDataRelativeToNow)(
                action,
                sys::ETrackingUniverseOrigin_TrackingUniverseStanding,
                predict,
                &mut data,
                size_of::<sys::InputPoseActionData_t>() as u32,
                source,
            )
        };
        if e != sys::EVRInputError_VRInputError_None || !data.bActive || !data.pose.bPoseIsValid {
            return None;
        }
        let mut info: sys::InputOriginInfo_t = unsafe { MaybeUninit::zeroed().assume_init() };
        let e = unsafe {
            f(t.GetOriginTrackedDeviceInfo)(
                data.activeOrigin,
                &mut info,
                size_of::<sys::InputOriginInfo_t>() as u32,
            )
        };
        (e == sys::EVRInputError_VRInputError_None).then(|| {
            (
                info.trackedDeviceIndex,
                pose_from(&data.pose.mDeviceToAbsoluteTracking.m),
            )
        })
    }

    fn actions(&self, source: u64) -> HandActions {
        let t = self.t();
        // 非アクティブなら `None`。
        let read = |action| {
            let mut d: sys::InputDigitalActionData_t =
                unsafe { MaybeUninit::zeroed().assume_init() };
            let e = unsafe {
                f(t.GetDigitalActionData)(
                    action,
                    &mut d,
                    size_of::<sys::InputDigitalActionData_t>() as u32,
                    source,
                )
            };
            (e == sys::EVRInputError_VRInputError_None && d.bActive).then_some(d)
        };
        // `pulse` は押し続けても状態が変わった1フレームだけ `true`（ダブルタップのバインドの出力）。
        let digital =
            |action, pulse: bool| read(action).is_some_and(|d| d.bState && (!pulse || d.bChanged));
        // 割り当てが無ければ0。
        let analog = |action| {
            let mut d: sys::InputAnalogActionData_t =
                unsafe { MaybeUninit::zeroed().assume_init() };
            let e = unsafe {
                f(t.GetAnalogActionData)(
                    action,
                    &mut d,
                    size_of::<sys::InputAnalogActionData_t>() as u32,
                    source,
                )
            };
            if e == sys::EVRInputError_VRInputError_None && d.bActive {
                Vec2::new(d.x, d.y)
            } else {
                Vec2::ZERO
            }
        };
        HandActions {
            select: digital(self.select, false),
            trigger: analog(self.trigger).x,
            grab: read(self.grab).map(|d| d.bState),
            menu: digital(self.menu, false),
            middle_touch: digital(self.middle_touch, false),
            right_touch: digital(self.right_touch, false),
            shortcut: digital(self.shortcut, true),
            shortcut_hold: digital(self.shortcut_hold, false),
            scroll: analog(self.scroll),
            resize: analog(self.resize).x,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// JSON の中の `"output"` を全部集める（sources・poses・skeleton のどこにあっても）。
    fn outputs(v: &serde_json::Value, out: &mut Vec<String>) {
        match v {
            serde_json::Value::Object(m) => {
                for (k, x) in m {
                    match x.as_str() {
                        Some(s) if k == "output" => out.push(s.to_owned()),
                        _ => outputs(x, out),
                    }
                }
            }
            serde_json::Value::Array(a) => a.iter().for_each(|x| outputs(x, out)),
            _ => {}
        }
    }

    /// ひな型をテストのアプリの内容にして読み取る。
    fn json(template: &str) -> serde_json::Value {
        let app = os::app();
        serde_json::from_str(&render(template, app.id, app.name)).expect("valid JSON")
    }

    #[test]
    fn templates_take_the_app_identity() {
        let actions: serde_json::Value =
            serde_json::from_str(&render(MANIFEST, "demo", "Demo \"VR\"")).unwrap();
        assert_eq!(actions["action_sets"][0]["name"], "/actions/demo");
        assert_eq!(actions["actions"][0]["name"], "/actions/demo/in/aim");
        assert_eq!(actions["localization"][0]["/actions/demo"], "Demo \"VR\"");
        for (name, template) in files() {
            let body = render(&template, "demo", "Demo");
            assert!(
                !body.contains("{app}") && !body.contains("{name}"),
                "{name}"
            );
        }
    }

    /// 既定バインディングは manifest に載っていて、出力先はどれも manifest のアクション。
    /// ユーザーが割り当てる `resize` 以外の入力アクション（ショートカットを含む）は、どの機種でも最低限バインドされている。
    #[test]
    fn bindings_match_manifest() {
        let manifest = json(MANIFEST);
        let names: Vec<&str> = manifest["actions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["name"].as_str().unwrap())
            .collect();
        let listed = manifest["default_bindings"].to_string();
        for (name, body) in &files()[1..] {
            assert!(
                listed.contains(name),
                "{name} missing from default_bindings"
            );
            let mut bound = Vec::new();
            outputs(&json(body), &mut bound);
            for out in &bound {
                assert!(names.contains(&out.as_str()), "{name}: {out}");
            }
            // ショートカット（二回押しでダッシュボード）も、どの機種でも開けるよう必ずバインドする。
            for need in [
                "aim",
                "select",
                "grab",
                "menu",
                "scroll",
                "shortcut",
                "shortcut_hold",
            ] {
                let full = format!("/actions/{}/in/{need}", os::app().id);
                assert!(bound.contains(&full), "{name}: {need} unbound");
            }
            let haptic = format!("/actions/{}/out/haptic", os::app().id);
            let both = bound.iter().filter(|out| **out == haptic).count();
            assert_eq!(both, 2, "{name}: haptic unbound");
        }
    }

    /// クリックを割り当てた部品は、どれも SteamVR による振動を止めている。
    #[test]
    fn steamvr_does_not_vibrate_on_clicks_by_itself() {
        let set = format!("/actions/{}", os::app().id);
        for (name, body) in &files()[1..] {
            let bindings = json(body);
            for s in bindings["bindings"][set.as_str()]["sources"]
                .as_array()
                .unwrap()
            {
                if s["inputs"]["click"].is_object() || s["inputs"]["double"].is_object() {
                    assert_eq!(s["parameters"]["haptic_amplitude"], "0", "{name}: {s}");
                }
            }
        }
    }

    /// 主アクションセットの `sources` の（部品, モード, 入力の表）。
    fn sources(body: &str) -> Vec<(String, String, serde_json::Map<String, serde_json::Value>)> {
        let set = format!("/actions/{}", os::app().id);
        json(body)["bindings"][set.as_str()]["sources"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                (
                    s["path"].as_str().unwrap().to_owned(),
                    s["mode"].as_str().unwrap().to_owned(),
                    s["inputs"].as_object().unwrap().clone(),
                )
            })
            .collect()
    }

    /// 同じ部品の同じモードの同じ入力（クリックなど）は、一度だけ割り当てる。
    #[test]
    fn no_input_is_bound_twice() {
        for (name, body) in &files()[1..] {
            let mut seen = std::collections::HashSet::new();
            for (path, mode, inputs) in sources(body) {
                for input in inputs.keys() {
                    let key = (path.clone(), mode.clone(), input.clone());
                    assert!(
                        seen.insert(key),
                        "{name}: {path} {mode} {input} bound twice"
                    );
                }
            }
        }
    }

    /// ショートカットの長押し（クリック）は、二回押し（ダブル）と同じ部品の、別の割り当てに置く。
    /// 同じ割り当てに `double` があると、SteamVR は押し続けている間 `click` を出さず、長押しを判定できない。
    #[test]
    fn shortcut_hold_is_a_separate_source_of_the_double_press_button() {
        let set = format!("/actions/{}", os::app().id);
        for (name, body) in &files()[1..] {
            let sources = sources(body);
            let of = |input: &str, action: &str| {
                let found: Vec<_> = sources
                    .iter()
                    .filter(|(_, _, i)| {
                        i.get(input)
                            .is_some_and(|x| x["output"] == format!("{set}/in/{action}"))
                    })
                    .collect();
                assert_eq!(found.len(), 1, "{name}: {action} bound once");
                found[0]
            };
            let (double, hold) = (of("double", "shortcut"), of("click", "shortcut_hold"));
            assert_eq!(double.0, hold.0, "{name}: different buttons");
            assert_eq!(double.2.len(), 1, "{name}: double shares its source");
        }
    }

    /// どの機種も、両手のトリガーが押下と引き量の両方を出す。引き量が欠けると、押下のしきい値が SteamVR 任せになる。
    #[test]
    fn both_triggers_report_click_and_pull() {
        for (name, body) in &files()[1..] {
            let bindings = json(body);
            let set = format!("/actions/{}", os::app().id);
            let sources = bindings["bindings"][set.as_str()]["sources"]
                .as_array()
                .unwrap();
            for hand in ["left", "right"] {
                let path = format!("/user/hand/{hand}/input/trigger");
                let trigger: Vec<_> = sources.iter().filter(|s| s["path"] == *path).collect();
                // 同じ部品を二度書くと、片方の割り当てが使われないことがある。
                assert_eq!(trigger.len(), 1, "{name}: {path}");
                for (input, action) in [("click", "select"), ("pull", "trigger")] {
                    assert_eq!(
                        trigger[0]["inputs"][input]["output"],
                        format!("{set}/in/{action}"),
                        "{name}: {path} {input}"
                    );
                }
            }
        }
    }

    /// 機種ごとの入力元がすべて既定バインドにあり（`/input/system` は SteamVR が予約するため除く）、
    /// 骨格だけは主アプリのハンドトラッキングを奪わない別アクションセットにある。
    /// 入力元の一覧は SteamVR 同梱の各機種のプロファイル（`input_source`）から取る。
    #[test]
    fn every_input_source_is_bound_except_the_skeleton() {
        const KNUCKLES: &[&str] = &[
            "trigger",
            "grip",
            "a",
            "b",
            "thumbstick",
            "trackpad",
            "finger/index",
            "finger/middle",
            "finger/pinky",
            "finger/ring",
            "pinch",
        ];
        const TOUCH_LEFT: &[&str] = &["trigger", "grip", "x", "y", "joystick", "thumbrest"];
        const TOUCH_RIGHT: &[&str] = &["trigger", "grip", "a", "b", "joystick", "thumbrest"];
        const VIVE: &[&str] = &["trigger", "grip", "application_menu", "trackpad"];
        const FRAME_LEFT: &[&str] = &[
            "trigger",
            "grip",
            "thumbstick",
            "dpad_up",
            "dpad_down",
            "dpad_left",
            "dpad_right",
            "menu",
            "view",
            "x",
            "y",
            "bumper",
            "thumbrest",
        ];
        const FRAME_RIGHT: &[&str] = &[
            "trigger",
            "grip",
            "thumbstick",
            "dpad_up",
            "dpad_down",
            "dpad_left",
            "dpad_right",
            "menu",
            "view",
            "a",
            "b",
            "x",
            "y",
            "bumper",
            "thumbrest",
        ];
        let expected: [(&str, &[&str], &[&str]); 4] = [
            ("bindings_knuckles.json", KNUCKLES, KNUCKLES),
            ("bindings_oculus_touch.json", TOUCH_LEFT, TOUCH_RIGHT),
            ("bindings_vive_controller.json", VIVE, VIVE),
            ("bindings_frame_controller.json", FRAME_LEFT, FRAME_RIGHT),
        ];
        let app = os::app();
        let main_set = format!("/actions/{}", app.id);
        let hands_set = format!("/actions/{}-hands", app.id);
        for (name, left, right) in expected {
            let bindings = json(&files().iter().find(|(n, _)| *n == name).unwrap().1);
            let body = &bindings["bindings"][main_set.as_str()];
            let bound: Vec<&str> = body["sources"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| s["path"].as_str().unwrap())
                .collect();
            for (hand, sources) in [("left", left), ("right", right)] {
                for source in sources {
                    let path = format!("/user/hand/{hand}/input/{source}");
                    assert!(bound.contains(&path.as_str()), "{name}: {path} unbound");
                }
            }
            // 骨格は別アクションセットに出力し、主セットには出さない。
            let mut bound_outputs = Vec::new();
            outputs(&bindings, &mut bound_outputs);
            assert!(
                bound_outputs.contains(&format!("{main_set}/in/blocker")),
                "{name}: blocker unbound"
            );
            for s in body["skeleton"].as_array().unwrap() {
                let out = s["output"].as_str().unwrap();
                assert!(out.starts_with(&hands_set), "{name}: {out}");
            }
        }
        // manifest でも骨格は別セットのアクションであり、主セットには含まれない。
        let manifest = json(MANIFEST);
        let sets: Vec<&str> = manifest["action_sets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["name"].as_str().unwrap())
            .collect();
        assert!(sets.contains(&main_set.as_str()), "{sets:?}");
        assert!(sets.contains(&hands_set.as_str()), "{sets:?}");
        for a in manifest["actions"].as_array().unwrap() {
            let n = a["name"].as_str().unwrap();
            if n.contains("skeleton") {
                assert!(n.starts_with(&hands_set), "{n}");
            } else {
                assert!(!n.starts_with(&hands_set), "{n}");
            }
        }
    }

    /// SteamVR のバインド画面に出る名前が、どのアクションにもある。
    #[test]
    fn every_action_is_localized() {
        let manifest = json(MANIFEST);
        let loc = &manifest["localization"][0];
        for a in manifest["actions"].as_array().unwrap() {
            let n = a["name"].as_str().unwrap();
            assert!(loc[n].is_string(), "{n} has no label");
        }
    }

    /// フェイクの `IVRInput` の状態。ハンドルは、名前を受け取った順の番号（1から）。
    #[derive(Default)]
    struct Fake {
        names: Vec<String>,
        /// 失敗させる名前（末尾）。
        missing: Option<&'static str>,
        /// 押しているアクション（末尾の名前、入力元の手、このフレームで変わったか）。
        pressed: Vec<(&'static str, &'static str, bool)>,
        /// 傾けているアクション。
        tilted: Vec<(&'static str, &'static str, [f32; 2])>,
        /// 姿勢が取れているアクション（末尾の名前、入力元の手、位置）。
        posed: Vec<(&'static str, &'static str, [f32; 3])>,
        level: sys::EVRSkeletalTrackingLevel,
        /// 最後の更新で渡されたセット（セット、限った手、優先度）。
        sets: Vec<(u64, u64, i32)>,
        /// 振動（アクション、手、長さ、周波数、強さ）。
        vibrated: Vec<(String, String, [f32; 3])>,
    }

    thread_local! {
        static FAKE: std::cell::RefCell<Fake> = std::cell::RefCell::default();
    }

    const OK: sys::EVRInputError = sys::EVRInputError_VRInputError_None;
    const INVALID: sys::EVRInputError = sys::EVRInputError_VRInputError_InvalidHandle;

    impl Fake {
        /// ハンドルの名前の末尾。0（手を限らない）は空。
        fn name(&self, handle: u64) -> &str {
            match handle {
                0 => "",
                n => self.names[n as usize - 1].rsplit('/').next().unwrap(),
            }
        }

        fn find<T: Copy>(&self, list: &[(&str, &str, T)], action: u64, source: u64) -> Option<T> {
            let key = (self.name(action), self.name(source));
            list.iter().find(|e| (e.0, e.1) == key).map(|e| e.2)
        }
    }

    unsafe extern "C" fn set_manifest(path: *mut c_char) -> sys::EVRInputError {
        let path = unsafe { std::ffi::CStr::from_ptr(path) }.to_str().unwrap();
        if Path::new(path).is_file() {
            OK
        } else {
            INVALID
        }
    }

    unsafe extern "C" fn get_handle(name: *mut c_char, out: *mut u64) -> sys::EVRInputError {
        let name = unsafe { std::ffi::CStr::from_ptr(name) }.to_str().unwrap();
        FAKE.with_borrow_mut(|fake| {
            if fake.missing.is_some_and(|m| name.ends_with(m)) {
                return INVALID;
            }
            fake.names.push(name.to_owned());
            unsafe { *out = fake.names.len() as u64 };
            OK
        })
    }

    unsafe extern "C" fn update_state(
        sets: *mut sys::VRActiveActionSet_t,
        size: u32,
        count: u32,
    ) -> sys::EVRInputError {
        assert_eq!(size as usize, size_of::<sys::VRActiveActionSet_t>());
        let sets = unsafe { std::slice::from_raw_parts(sets, count as usize) };
        FAKE.with_borrow_mut(|fake| {
            fake.sets = sets
                .iter()
                .map(|s| (s.ulActionSet, s.ulRestrictedToDevice, s.nPriority))
                .collect();
        });
        OK
    }

    unsafe extern "C" fn digital(
        action: u64,
        out: *mut sys::InputDigitalActionData_t,
        _: u32,
        source: u64,
    ) -> sys::EVRInputError {
        FAKE.with_borrow(|fake| {
            if let Some(changed) = fake.find(&fake.pressed, action, source) {
                let out = unsafe { &mut *out };
                (out.bActive, out.bState, out.bChanged) = (true, true, changed);
            }
        });
        OK
    }

    unsafe extern "C" fn analog(
        action: u64,
        out: *mut sys::InputAnalogActionData_t,
        _: u32,
        source: u64,
    ) -> sys::EVRInputError {
        FAKE.with_borrow(|fake| {
            if let Some([x, y]) = fake.find(&fake.tilted, action, source) {
                let out = unsafe { &mut *out };
                (out.bActive, out.x, out.y) = (true, x, y);
            }
        });
        OK
    }

    unsafe extern "C" fn pose(
        action: u64,
        _: sys::ETrackingUniverseOrigin,
        _: f32,
        out: *mut sys::InputPoseActionData_t,
        _: u32,
        source: u64,
    ) -> sys::EVRInputError {
        FAKE.with_borrow(|fake| {
            if let Some([x, y, z]) = fake.find(&fake.posed, action, source) {
                let out = unsafe { &mut *out };
                (out.bActive, out.activeOrigin, out.pose.bPoseIsValid) = (true, action, true);
                out.pose.mDeviceToAbsoluteTracking.m =
                    [[1., 0., 0., x], [0., 1., 0., y], [0., 0., 1., z]];
            }
        });
        OK
    }

    /// デバイス番号は、入力元（ここではアクションのハンドル）に100を足したもの。
    unsafe extern "C" fn origin(
        origin: u64,
        out: *mut sys::InputOriginInfo_t,
        _: u32,
    ) -> sys::EVRInputError {
        unsafe { (*out).trackedDeviceIndex = origin as u32 + 100 };
        OK
    }

    unsafe extern "C" fn level(
        _: u64,
        out: *mut sys::EVRSkeletalTrackingLevel,
    ) -> sys::EVRInputError {
        unsafe { *out = FAKE.with_borrow(|fake| fake.level) };
        OK
    }

    /// `i` 番のボーンを、骨格の根から x に `i` cm の所に置く。
    unsafe extern "C" fn bones(
        _: u64,
        _: sys::EVRSkeletalTransformSpace,
        range: sys::EVRSkeletalMotionRange,
        out: *mut sys::VRBoneTransform_t,
        count: u32,
    ) -> sys::EVRInputError {
        assert_eq!(
            range,
            sys::EVRSkeletalMotionRange_VRSkeletalMotionRange_WithoutController
        );
        let out = unsafe { std::slice::from_raw_parts_mut(out, count as usize) };
        for (i, bone) in out.iter_mut().enumerate() {
            bone.position.v = [i as f32 * 0.01, 0., 0., 1.];
            bone.orientation.w = 1.;
        }
        OK
    }

    unsafe extern "C" fn vibrate(
        action: u64,
        after: f32,
        duration: f32,
        frequency: f32,
        amplitude: f32,
        source: u64,
    ) -> sys::EVRInputError {
        assert_eq!(after, 0.0);
        FAKE.with_borrow_mut(|fake| {
            let (action, hand) = (fake.name(action).into(), fake.name(source).into());
            fake.vibrated
                .push((action, hand, [duration, frequency, amplitude]));
        });
        OK
    }

    fn table() -> Box<sys::VR_IVRInput_FnTable> {
        // SAFETY: 欄はすべて `Option` の関数ポインターで、0は `None`。
        let mut t: Box<sys::VR_IVRInput_FnTable> =
            Box::new(unsafe { MaybeUninit::zeroed().assume_init() });
        t.SetActionManifestPath = Some(set_manifest);
        t.GetActionSetHandle = Some(get_handle);
        t.GetActionHandle = Some(get_handle);
        t.GetInputSourceHandle = Some(get_handle);
        t.UpdateActionState = Some(update_state);
        t.GetDigitalActionData = Some(digital);
        t.GetAnalogActionData = Some(analog);
        t.GetPoseActionDataRelativeToNow = Some(pose);
        t.GetOriginTrackedDeviceInfo = Some(origin);
        t.GetSkeletalTrackingLevel = Some(level);
        t.GetSkeletalBoneData = Some(bones);
        t.TriggerHapticVibrationAction = Some(vibrate);
        t
    }

    /// 一時ディレクトリーに manifest を書き出して初期化し、書き出したファイルの名前も返す。
    fn init(table: &sys::VR_IVRInput_FnTable, name: &str) -> (Result<Input, VrError>, Vec<String>) {
        let dir = std::env::temp_dir().join(format!("test-openvr-{name}-{}", std::process::id()));
        let input = Input::init_in(&dir, table);
        let files = std::fs::read_dir(&dir).unwrap();
        let mut files: Vec<_> = files
            .map(|f| f.unwrap().file_name().into_string().unwrap())
            .collect();
        files.sort();
        std::fs::remove_dir_all(&dir).unwrap();
        (input, files)
    }

    /// manifest と全機種のバインドを書き出し、manifest にあるアクションだけを引く。引けなければ、名前の付いたエラーになる。
    #[test]
    fn init_writes_the_files_and_looks_up_manifest_actions() {
        let table = table();
        let (input, files) = init(&table, "init");
        assert!(input.is_ok());
        let mut expected: Vec<_> = super::files().into_iter().map(|f| f.0).collect();
        expected.sort();
        assert_eq!(files, expected);
        let manifest = json(MANIFEST).to_string();
        FAKE.with_borrow(|fake| {
            for name in fake.names.iter().filter(|n| n.starts_with("/actions/")) {
                assert!(manifest.contains(&format!("\"{name}\"")), "{name}");
            }
        });
        FAKE.with_borrow_mut(|fake| fake.missing = Some("/in/grab"));
        let Err(VrError::Runtime(e)) = init(&table, "missing").0 else {
            panic!("a missing action must fail");
        };
        assert!(e.contains("/in/grab"), "{e}");
    }

    /// 入力を奪うのは、指定した手の操作のセットだけ。もう一方の手と骨格のセットは優先度0。
    #[test]
    fn only_the_blocked_hand_takes_the_global_priority() {
        let table = table();
        let input = init(&table, "priority").0.unwrap();
        let [(_, left_hand), (_, right_hand)] = input.hands;
        let max = sys::k_nActionSetOverlayGlobalPriorityMax;
        for (left, right, priorities) in [
            (false, false, (0, 0)),
            (true, false, (max, 0)),
            (false, true, (0, max)),
            (true, true, (max, max)),
        ] {
            input.update(left, right).unwrap();
            assert_eq!(
                FAKE.with_borrow(|fake| fake.sets.clone()),
                [
                    (input.set, left_hand, priorities.0),
                    (input.set, right_hand, priorities.1),
                    (input.skeleton_set, 0, 0)
                ]
            );
        }
    }

    /// 見えている手だけを、そのコントローラー入力とともに返す。ダブルタップは、変わったフレームだけ `true` にする。
    #[test]
    fn each_visible_hand_reports_its_own_actions() {
        let table = table();
        let input = init(&table, "hands").0.unwrap();
        assert!(input.hands(0.).is_empty(), "no hand is visible");
        FAKE.with_borrow_mut(|fake| {
            fake.posed = vec![("aim", "right", [1., 2., 3.])];
            fake.pressed = vec![
                ("select", "right", false),
                ("shortcut", "right", true),
                ("grab", "left", true),
            ];
            fake.tilted = vec![
                ("trigger", "right", [0.75, 0.]),
                ("scroll", "right", [0.25, -0.5]),
            ];
        });
        let hands = input.hands(0.);
        let [(hand, device, aim, actions)] = hands.as_slice() else {
            panic!("only the right hand is visible: {hands:?}");
        };
        assert_eq!((*hand, *device), (Hand::Right, input.aim as u32 + 100));
        assert_eq!(aim.position, Vec3::new(1., 2., 3.));
        let expected = HandActions {
            select: true,
            trigger: 0.75,
            shortcut: true,
            scroll: Vec2::new(0.25, -0.5),
            ..Default::default()
        };
        assert_eq!(*actions, expected);
        FAKE.with_borrow_mut(|fake| fake.pressed = vec![("shortcut", "right", false)]);
        assert!(!input.hands(0.)[0].3.shortcut, "still held");
    }

    /// 振動は、要求した手のコントローラーだけに、値を変えずに届く。
    #[test]
    fn a_vibration_reaches_only_its_hand() {
        let table = table();
        let input = init(&table, "vibrate").0.unwrap();
        let haptic = Haptic {
            frequency: 230.0,
            amplitude: 0.5,
            duration: std::time::Duration::from_millis(500),
        };
        input.vibrate(Hand::Left, haptic).unwrap();
        let sent = FAKE.with_borrow(|fake| fake.vibrated.clone());
        assert_eq!(sent, [("haptic".into(), "left".into(), [0.5, 230.0, 0.5])]);
    }

    /// 関節は骨格の根の姿勢から置き、OpenVR に無い手のひらは中指の付け根の間に補う。
    #[test]
    fn skeleton_joints_are_placed_from_the_root() {
        let table = table();
        let input = init(&table, "skeleton").0.unwrap();
        for (level, tracking) in [
            (
                sys::EVRSkeletalTrackingLevel_VRSkeletalTracking_Estimated,
                FingerTracking::Estimated,
            ),
            (
                sys::EVRSkeletalTrackingLevel_VRSkeletalTracking_Partial,
                FingerTracking::Partial,
            ),
            (
                sys::EVRSkeletalTrackingLevel_VRSkeletalTracking_Full,
                FingerTracking::Full,
            ),
        ] {
            FAKE.with_borrow_mut(|fake| {
                fake.posed = vec![("skeleton_left", "", [0., 1., 0.])];
                fake.level = level;
            });
            let hands = input.skeletons(0.);
            let [skeleton] = hands.as_slice() else {
                panic!("only the left hand is tracked");
            };
            assert_eq!(skeleton.hand, Hand::Left);
            assert_eq!(skeleton.tracking, tracking);
            let near = |joint: usize, x: f32| {
                let at = skeleton.joints[joint].position;
                assert!(at.abs_diff_eq(Vec3::new(x, 1., 0.), 1e-5), "{joint}: {at}");
            };
            near(1, 0.01);
            near(25, 0.25);
            near(PALM, 0.115);
        }
    }
}
