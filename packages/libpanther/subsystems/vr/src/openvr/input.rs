//! SteamVR Input（IVRInput）: action manifest と機種ごとの既定バインディングを書き出して登録し、手ごとのアクションを読み取る。
//! 旧来の `IVRSystem::GetControllerState` は、SteamVR Input が有効だと値が空（0）で返ることがあるため使用しない。
//! バインディングは SteamVR の「コントローラーのバインド」画面で利用者が変更可能。

use std::ffi::{CString, c_char};
use std::mem::{MaybeUninit, size_of};

use openvr_bindings as sys;

use super::{f, pose_from};
use crate::{
    FingerTracking, Hand, HandSkeleton, JOINT_COUNT, PALM, Pose, Quat, Vec2, Vec3, VrError,
};

/// manifest と既定バインディングのひな型。`{app}` はアプリの識別子、`"{name}"` はアプリの名前に置き換える（[`render`]）。
const FILES: [(&str, &str); 5] = [
    ("actions.json", include_str!("actions.json")),
    (
        "bindings_knuckles.json",
        include_str!("bindings_knuckles.json"),
    ),
    (
        "bindings_oculus_touch.json",
        include_str!("bindings_oculus_touch.json"),
    ),
    (
        "bindings_vive_controller.json",
        include_str!("bindings_vive_controller.json"),
    ),
    (
        "bindings_frame_controller.json",
        include_str!("bindings_frame_controller.json"),
    ),
];

/// ひな型を、識別子 `id` と名前 `name` のアプリの内容にする。
fn render(template: &str, id: &str, name: &str) -> String {
    // str の Debug は `\` と `"` をエスケープするので、名前はそのまま JSON の文字列になる。
    template
        .replace("\"{name}\"", &format!("{name:?}"))
        .replace("{app}", id)
}

/// 1 フレーム分の、片手のアクション。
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
    /// ショートカットのダブルタップ（バインドがカウントする）。1 フレームのみ真。
    pub shortcut: bool,
    /// ショートカットのボタンを押している（長押しの判定用。バインドの「クリック」）。
    pub shortcut_hold: bool,
    pub scroll: Vec2,
    /// グラブ中パネルの拡縮（-1..1）。既定のバインドは存在せず、SteamVR の画面で利用者が割り当て可能。
    pub resize: f32,
}

pub(super) struct Input {
    table: *const sys::VR_IVRInput_FnTable,
    set: u64,
    /// 骨格専用のアクションセット。常に優先度 0 で更新し、入力の遮断でも主アプリのハンドトラッキングを奪わない。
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
    /// 手ごとの骨格（スケルタル入力）のアクション。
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
        let app = os::app();
        for (name, template) in FILES {
            let path = dir.join(name);
            os::write_file(&path, &render(template, app.id, app.name))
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

    /// このフレームのアクションの状態を取り込む。手ごとの値を読む前に毎フレーム呼ぶ。
    /// アクションの状態を読み直す。`exclusive` なら、オーバーレイの全体優先度で更新して、このアクションセットが使う入力を
    /// シーンのアプリ（ゲーム）から奪う。
    pub fn update(&self, exclusive: bool) -> Result<(), VrError> {
        // 骨格のセットは常に優先度 0 とし、遮断がかかっても主アプリのハンドトラッキングを奪わない。
        let mut active = [
            sys::VRActiveActionSet_t {
                ulActionSet: self.set,
                ulRestrictedToDevice: 0,
                ulSecondaryActionSet: 0,
                unPadding: 0,
                nPriority: if exclusive {
                    sys::k_nActionSetOverlayGlobalPriorityMax
                } else {
                    0
                },
            },
            sys::VRActiveActionSet_t {
                ulActionSet: self.skeleton_set,
                ulRestrictedToDevice: 0,
                ulSecondaryActionSet: 0,
                unPadding: 0,
                nPriority: 0,
            },
        ];
        check("UpdateActionState", unsafe {
            f(self.t().UpdateActionState)(
                active.as_mut_ptr(),
                size_of::<sys::VRActiveActionSet_t>() as u32,
                active.len() as u32,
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

    /// 骨格の指をどれだけ実際に追っているか。聞けなければ、コントローラを握っているとみなす。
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

    /// 骨格の根から見たボーン（OpenVR の 31 本）の姿勢。コントローラを握った形に縛らない可動域（WithoutController）で、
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

    /// 姿勢のアクション（`source` = 0 で手を限らない）の（デバイス番号, 姿勢）。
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
        // `pulse` は押し続けても状態が変わった 1 フレームだけ真（ダブルタップのバインドの出力）。
        let digital =
            |action, pulse: bool| read(action).is_some_and(|d| d.bState && (!pulse || d.bChanged));
        // 割り当てが無ければ 0。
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
            serde_json::from_str(&render(FILES[0].1, "demo", "Demo \"VR\"")).unwrap();
        assert_eq!(actions["action_sets"][0]["name"], "/actions/demo");
        assert_eq!(actions["actions"][0]["name"], "/actions/demo/in/aim");
        assert_eq!(actions["localization"][0]["/actions/demo"], "Demo \"VR\"");
        for (name, template) in FILES {
            let body = render(template, "demo", "Demo");
            assert!(
                !body.contains("{app}") && !body.contains("{name}"),
                "{name}"
            );
        }
    }

    /// 既定バインディングは manifest に載っていて、出力先はどれも manifest のアクション。
    /// 利用者が割り当てる `resize` 以外の入力アクション（ショートカットを含む）は、どの機種でも最低限バインドされている。
    #[test]
    fn bindings_match_manifest() {
        let manifest = json(FILES[0].1);
        let names: Vec<&str> = manifest["actions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["name"].as_str().unwrap())
            .collect();
        let listed = manifest["default_bindings"].to_string();
        for (name, body) in &FILES[1..] {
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
        }
    }

    /// 同じ部品を同じモードで二度書かない。SteamVR はどちらか一方の割り当てしか使わないことがあり、Touch では
    /// 左の X を二度書いていたため、長押し（クリック）と右クリックの修飾（タッチ）の割り当てが効かなかった。
    /// 同じ部品でもモードが違えば（スティックの傾きと押し込みなど）別の割り当てとして並べてよい。
    #[test]
    fn no_source_is_listed_twice_with_the_same_mode() {
        for (name, body) in &FILES[1..] {
            let bindings = json(body);
            let set = format!("/actions/{}", os::app().id);
            let sources = bindings["bindings"][set.as_str()]["sources"]
                .as_array()
                .unwrap();
            let mut seen = std::collections::HashSet::new();
            for s in sources {
                let key = (s["path"].as_str().unwrap(), s["mode"].as_str().unwrap());
                assert!(seen.insert(key), "{name}: {key:?} listed twice");
            }
        }
    }

    /// ショートカットの長押し（クリック）は、二回押し（ダブル）と同じ部品の同じ割り当てに置く。
    /// 別のボタンにあると、長押しと二回押しで押すボタンが変わってしまう。
    #[test]
    fn shortcut_hold_shares_the_double_press_source() {
        let set = format!("/actions/{}", os::app().id);
        for (name, body) in &FILES[1..] {
            let bindings = json(body);
            let sources = bindings["bindings"][set.as_str()]["sources"]
                .as_array()
                .unwrap();
            let double: Vec<_> = sources
                .iter()
                .filter(|s| s["inputs"]["double"]["output"] == format!("{set}/in/shortcut"))
                .collect();
            assert_eq!(double.len(), 1, "{name}: shortcut double bound once");
            assert_eq!(
                double[0]["inputs"]["click"]["output"],
                format!("{set}/in/shortcut_hold"),
                "{name}: shortcut_hold is not the click of {}",
                double[0]["path"]
            );
        }
    }

    /// どの機種も、両手のトリガーが押下と引き量の両方を出す。引き量が欠けると、押下のしきい値が SteamVR 任せになる。
    #[test]
    fn both_triggers_report_click_and_pull() {
        for (name, body) in &FILES[1..] {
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
            let bindings = json(FILES.iter().find(|(n, _)| *n == name).unwrap().1);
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
        let manifest = json(FILES[0].1);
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
        let manifest = json(FILES[0].1);
        let loc = &manifest["localization"][0];
        for a in manifest["actions"].as_array().unwrap() {
            let n = a["name"].as_str().unwrap();
            assert!(loc[n].is_string(), "{n} has no label");
        }
    }
}
