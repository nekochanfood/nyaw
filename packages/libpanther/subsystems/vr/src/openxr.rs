//! OpenXR バックエンド: オーバーレイは XR_EXTX_overlay セッション + クアッドレイヤー、
//! 入力はインタラクションプロファイルごとに推奨バインドしたアクションセット。
//! 描画は Vulkan（XR_KHR_vulkan_enable2）のスワップチェーンへ書き込む。

#[cfg(target_os = "linux")]
mod mirror;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};

use ash::vk::{self, Handle};
use openxr as xr;

use crate::gpu::{self, Gpu};
use crate::{
    Battery, Device, DeviceInfo, DeviceNames, Frame, Hand, HandSkeleton, MonadoControl, OpenXrMode,
    OverlayId, Pose, Quat, RawController, ReferenceSpace, Runtime, TrackingOrigin, Vec3, VrBackend,
    VrError,
};

static MODE: AtomicU8 = AtomicU8::new(OpenXrMode::Auto as u8);

/// セッションの種類の指定（`--openxr-standalone`、`--openxr-overlay`）。`connect` より前に呼ぶ。
pub(crate) fn set_mode(mode: OpenXrMode) {
    MODE.store(mode as u8, Ordering::Relaxed);
}

fn mode() -> OpenXrMode {
    match MODE.load(Ordering::Relaxed) {
        m if m == OpenXrMode::Overlay as u8 => OpenXrMode::Overlay,
        m if m == OpenXrMode::Standalone as u8 => OpenXrMode::Standalone,
        _ => OpenXrMode::Auto,
    }
}

/// 主アプリが無いことを、起動時に確認する時間。主アプリがあれば、`XR_EXTX_overlay` のセッションが同期した直後
/// （WiVRn で約 40ms）に、`MainSessionVisibilityChangedEXTX` が届く。
const MAIN_SESSION_WAIT: std::time::Duration = std::time::Duration::from_millis(1500);

/// 自動の判定で、主アプリが無いときに単独で起動してよいランタイム。主アプリが有るときにこのイベントを送ることを、
/// 実機で確認したものに限る。送らないランタイムで単独の起動に切り替えると、起動中のゲームを置き換えてしまう。
const STANDALONE_RUNTIMES: &[&str] = &["WiVRn"];

/// `libmonado` からデバイスと電池を再読み込みする間隔（OpenVR の電池と同じ5秒）。
const MONADO_REFRESH: std::time::Duration = std::time::Duration::from_secs(5);

/// 主アプリとして起動するか。`main_seen` は、主セッションの通知が届いたか。
fn standalone_needed(mode: OpenXrMode, runtime: &str, main_seen: bool) -> bool {
    match mode {
        OpenXrMode::Standalone => true,
        OpenXrMode::Overlay => false,
        OpenXrMode::Auto => STANDALONE_RUNTIMES.contains(&runtime) && !main_seen,
    }
}

/// 描画の下に見せる背景の合成方式。パススルー（`ALPHA_BLEND`、なければ `ADDITIVE`）を優先し、無ければ `OPAQUE`。
fn pick_blend(available: &[xr::EnvironmentBlendMode]) -> xr::EnvironmentBlendMode {
    [
        xr::EnvironmentBlendMode::ALPHA_BLEND,
        xr::EnvironmentBlendMode::ADDITIVE,
    ]
    .into_iter()
    .find(|m| available.contains(m))
    .unwrap_or(xr::EnvironmentBlendMode::OPAQUE)
}

pub(crate) fn available() -> bool {
    os::openxr_runtime_manifest().is_some()
}

pub(crate) fn connect() -> Result<Box<dyn VrBackend>, VrError> {
    let mode = mode();
    if mode == OpenXrMode::Standalone {
        return Ok(Box::new(OpenXrBackend::new(true)?));
    }
    let mut backend = OpenXrBackend::new(false)?;
    if mode == OpenXrMode::Auto && STANDALONE_RUNTIMES.contains(&backend.runtime_name.as_str()) {
        backend.wait_for_main_session(MAIN_SESSION_WAIT);
        if standalone_needed(mode, &backend.runtime_name, backend.main_seen) {
            logger::info!("no main OpenXR application, starting as the main application");
            // オーバーレイのセッションを閉じてから再生成する。ランタイムがクリーンアップするまで、作成に失敗することがある。
            drop(backend);
            return connect_standalone();
        }
    }
    Ok(Box::new(backend))
}

/// 主アプリとして接続する。直前のセッションをランタイムがクリーンアップするまでの失敗は、少し待って繰り返す。
fn connect_standalone() -> Result<Box<dyn VrBackend>, VrError> {
    let mut last = None;
    for _ in 0..10 {
        match OpenXrBackend::new(true) {
            Ok(b) => return Ok(Box::new(b)),
            Err(e) => last = Some(e),
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    Err(last.unwrap_or(VrError::NoRuntime))
}

fn xr_err(what: &str) -> impl FnOnce(xr::sys::Result) -> VrError + '_ {
    move |e| VrError::Runtime(format!("{what}: {e}"))
}

/// プロファイルごとに読む入力（OpenXR の語彙、`/user/hand/*/input/` 以下）。
/// 入力層の `PROFILES` が使うものを、ランタイムにバインドを提案するために列挙する。
const BINDINGS: &[(&str, &[&str])] = &[
    ("khr/simple_controller", &["select/click", "menu/click"]),
    (
        "valve/index_controller",
        &[
            "trigger/value",
            "squeeze/value",
            "a/click",
            "b/click",
            "thumbstick/x",
            "thumbstick/y",
        ],
    ),
    (
        "oculus/touch_controller",
        &[
            "trigger/value",
            "squeeze/value",
            "menu/click",
            "x/click",
            "y/click",
            "b/click",
            "x/touch",
            "y/touch",
            "a/touch",
            "b/touch",
            "thumbstick/x",
            "thumbstick/y",
        ],
    ),
    (
        "htc/vive_controller",
        &[
            "trigger/value",
            "squeeze/click",
            "menu/click",
            "trackpad/click",
            "trackpad/x",
            "trackpad/y",
        ],
    ),
];

/// その入力がその手のコントローラーに存在するか。左右で異なるのは Touch のボタンのみ。
fn on_hand(profile: &str, input: &str, hand: Hand) -> bool {
    match (profile, input) {
        (
            "oculus/touch_controller",
            "menu/click" | "x/click" | "y/click" | "x/touch" | "y/touch",
        ) => hand == Hand::Left,
        ("oculus/touch_controller", "a/click" | "b/click" | "a/touch" | "b/touch") => {
            hand == Hand::Right
        }
        _ => true,
    }
}

/// `"trigger/value"` → `"trigger_value"`（アクション名に `/` は使用できない）。
fn action_name(input: &str) -> String {
    input.replace('/', "_")
}

/// XR_HTCX_vive_tracker_interaction のロール（`/user/vive_tracker_htcx/role/<名前>`）。
/// トラッカーの ID にはこの名前をそのまま使用する。
const TRACKER_ROLES: &[&str] = &[
    "waist",
    "chest",
    "left_foot",
    "right_foot",
    "left_knee",
    "right_knee",
    "left_elbow",
    "right_elbow",
    "left_shoulder",
    "right_shoulder",
];

const HANDS: [(Hand, &str); 2] = [(Hand::Left, "left"), (Hand::Right, "right")];

struct Overlay {
    width_m: f32,
    /// 固定された高さ。未設定の場合はテクスチャーの縦横比で決まる。
    height_m: Option<f32>,
    pose: Pose,
    visible: bool,
    color_scale: xr::sys::CompositionLayerColorScaleBiasKHR,
    /// `color_scale` の元になる不透明度と明るさ（どちらを変えても両方から求め直す）。
    alpha: f32,
    brightness: f32,
    sort: u32,
    swapchain: Option<Swapchain>,
}

struct Swapchain {
    handle: xr::Swapchain<xr::Vulkan>,
    width: u32,
    height: u32,
    images: Vec<vk::Image>,
    /// 最後に書き込んだ画像の index。
    last: Option<usize>,
    /// 取得したが、書き込めなかったためランタイムへ返していない画像の index。
    acquired: Option<u32>,
    /// 別の形式のビューを作れる（外部の画像の取り込みに要る。[`Gpu::convert`]）。
    mutable: bool,
}

pub(crate) struct OpenXrBackend {
    // フィールドは宣言順に破棄される。セッション由来のものを先に、Vulkan、インスタンスの順に。
    overlays: HashMap<u64, Overlay>,
    /// xrEndFrame に渡す背景の合成方式。
    blend: xr::EnvironmentBlendMode,
    next_id: u64,
    /// 1フレームに出力可能なレイヤー数（`maxLayerCount`）。超過すると `xrEndFrame` が失敗して何も出力されなくなる。
    max_layers: usize,
    stage: xr::Space,
    view: xr::Space,
    aim_spaces: Vec<xr::Space>,
    /// 手ごとの骨格トラッカー（XR_EXT_hand_tracking）。拡張が未対応のランタイムでは空。
    hand_trackers: Vec<(Hand, xr::HandTracker)>,
    /// ロールごとのトラッカーの空間。拡張が未対応のランタイムでは空。
    tracker_spaces: Vec<(&'static str, xr::Space)>,
    actions: Vec<(String, xr::Action<f32>)>,
    button_actions: Vec<(String, xr::Action<bool>)>,
    haptic: xr::Action<xr::Haptic>,
    /// レーザーの姿勢。`aim_spaces` の元であるため保持する。
    _aim: xr::Action<xr::Posef>,
    _tracker: Option<xr::Action<xr::Posef>>,
    action_set: xr::ActionSet,
    hand_paths: [xr::Path; 2],
    stream: xr::FrameStream<xr::Vulkan>,
    waiter: xr::FrameWaiter,
    session: xr::Session<xr::Vulkan>,
    /// セッションが実行中で、フレームループを進行してよいか。
    running: bool,
    /// `begin` 済みで `end` していないフレームの表示時刻。
    in_frame: Option<xr::Time>,
    /// 直近のフレームでランタイムが返した表示周期。
    period: Option<std::time::Duration>,
    /// ランタイムとの接続が喪失した（クラッシュ等）。以後は何もしない。
    lost: bool,
    /// ランタイムが可変形式のスワップチェーンを作れなかった。以後は外部の画像を取り込まない。
    immutable_swapchains: bool,
    /// セッションが EXITING / LOSS_PENDING になった。`Frame::quit` で上位へ通知する。
    quit: bool,
    /// 主セッションの通知（`MainSessionVisibilityChangedEXTX`）が届いた。主アプリが有ることを示す。
    main_seen: bool,
    /// 主アプリとして起動した（オーバーレイのセッションではない）。
    standalone: bool,
    /// ランタイムのライブラリーを読み込んでいるプロセス（実行中のゲームの候補）。
    clients: openxr_scene::Clients,
    /// `libmonado` への接続（Monado 系のときだけ。デバイス・電池・各種操作に使う）。
    /// 主アプリの判別は `clients` のバックグラウンドスレッドの接続で行い、こちらは操作と読み取り用に別に持つ。
    monado: Option<monado::Connection>,
    /// 最後に `libmonado` から読んだ時刻と、デバイス一覧・電池（[`MONADO_REFRESH`] ごとに再読み込みする）。
    monado_snapshot: (Option<std::time::Instant>, Vec<DeviceInfo>, Vec<Battery>),
    runtime_name: String,
    /// システム（HMD）の名前。診断出力で使う。
    system_name: String,
    #[cfg(target_os = "linux")]
    mirror: mirror::Source,
    /// 両目に映る範囲（最初に目の位置が取得できたフレームで読み取る）。
    fov: Option<crate::Fov>,
    gpu: Gpu,
    instance: xr::Instance,
}

impl OpenXrBackend {
    fn new(standalone: bool) -> Result<Self, VrError> {
        let entry = xr::Entry::linked(&()).map_err(xr_err("OpenXR loader"))?;
        let available = entry
            .enumerate_extensions()
            .map_err(xr_err("xrEnumerateInstanceExtensionProperties"))?;
        for (ok, name) in [
            (standalone || available.extx_overlay, "XR_EXTX_overlay"),
            (available.khr_vulkan_enable2, "XR_KHR_vulkan_enable2"),
        ] {
            if !ok {
                return Err(VrError::Runtime(format!(
                    "OpenXR runtime does not support {name}"
                )));
            }
        }
        let mut extensions = xr::ExtensionSet::default();
        extensions.extx_overlay = !standalone;
        extensions.khr_vulkan_enable2 = true;
        extensions.khr_composition_layer_color_scale_bias =
            available.khr_composition_layer_color_scale_bias;
        // トラッカーは任意。未対応のランタイムでもコントローラーのみで動作する。
        let has_trackers = available.htcx_vive_tracker_interaction;
        extensions.htcx_vive_tracker_interaction = has_trackers;
        // 骨格（ハンドトラッキング入力）も任意。
        extensions.ext_hand_tracking = available.ext_hand_tracking;
        let instance = entry
            .create_instance(
                &xr::ApplicationInfo {
                    application_name: os::app().name,
                    engine_name: os::app().name,
                    api_version: xr::Version::new(1, 0, 0),
                    ..Default::default()
                },
                &extensions,
                &[],
                &(),
            )
            .map_err(xr_err("xrCreateInstance"))?;
        let runtime_name = instance
            .properties()
            .map_err(xr_err("xrGetInstanceProperties"))?
            .runtime_name;
        let system = instance
            .system(xr::FormFactor::HEAD_MOUNTED_DISPLAY)
            .map_err(xr_err("xrGetSystem"))?;

        let system_props = instance
            .system_properties(system)
            .map_err(xr_err("xrGetSystemProperties"))?;
        let max_layers = system_props.graphics_properties.max_layer_count as usize;
        let gpu = create_gpu(&instance, system)?;
        let session = create_session(&instance, system, &gpu, standalone)?;
        let (session, waiter, stream) = session;
        let blend = if standalone {
            let modes = instance
                .enumerate_environment_blend_modes(
                    system,
                    xr::ViewConfigurationType::PRIMARY_STEREO,
                )
                .map_err(xr_err("xrEnumerateEnvironmentBlendModes"))?;
            let blend = pick_blend(&modes);
            logger::info!("OpenXR standalone session", blend = ?blend, available = ?modes);
            blend
        } else {
            // オーバーレイは主アプリの合成方式に従う。
            xr::EnvironmentBlendMode::OPAQUE
        };

        let stage_type = if session
            .enumerate_reference_spaces()
            .map_err(xr_err("xrEnumerateReferenceSpaces"))?
            .contains(&xr::ReferenceSpaceType::STAGE)
        {
            xr::ReferenceSpaceType::STAGE
        } else {
            xr::ReferenceSpaceType::LOCAL
        };
        let stage = session
            .create_reference_space(stage_type, xr::Posef::IDENTITY)
            .map_err(xr_err("xrCreateReferenceSpace"))?;
        let view = session
            .create_reference_space(xr::ReferenceSpaceType::VIEW, xr::Posef::IDENTITY)
            .map_err(xr_err("xrCreateReferenceSpace"))?;

        let path = |s: &str| instance.string_to_path(s).map_err(xr_err("xrStringToPath"));
        let hand_paths = [path("/user/hand/left")?, path("/user/hand/right")?];
        let action_set = instance
            .create_action_set(os::app().id, os::app().name, 0)
            .map_err(xr_err("xrCreateActionSet"))?;
        let aim = action_set
            .create_action::<xr::Posef>("aim", "aim", &hand_paths)
            .map_err(xr_err("xrCreateAction"))?;
        let haptic = action_set
            .create_action::<xr::Haptic>("haptic", "haptic", &hand_paths)
            .map_err(xr_err("xrCreateAction"))?;
        let mut actions: Vec<(String, xr::Action<f32>)> = Vec::new();
        let mut button_actions: Vec<(String, xr::Action<bool>)> = Vec::new();
        for input in BINDINGS.iter().flat_map(|(_, inputs)| inputs.iter()) {
            if input.ends_with("/touch") || input.ends_with("/click") {
                if button_actions.iter().any(|(n, _)| n == input) {
                    continue;
                }
                let name = action_name(input);
                let action = action_set
                    .create_action::<bool>(&name, &name, &hand_paths)
                    .map_err(xr_err("xrCreateAction"))?;
                button_actions.push((input.to_string(), action));
                continue;
            }
            if actions.iter().any(|(n, _)| n == input) {
                continue;
            }
            let name = action_name(input);
            let action = action_set
                .create_action::<f32>(&name, &name, &hand_paths)
                .map_err(xr_err("xrCreateAction"))?;
            actions.push((input.to_string(), action));
        }
        for (profile, inputs) in BINDINGS {
            let mut bindings = Vec::new();
            for (hand, side) in HANDS {
                bindings.push(xr::Binding::new(
                    &aim,
                    path(&format!("/user/hand/{side}/input/aim/pose"))?,
                ));
                bindings.push(xr::Binding::new(
                    &haptic,
                    path(&format!("/user/hand/{side}/output/haptic"))?,
                ));
                for input in inputs.iter().filter(|i| on_hand(profile, i, hand)) {
                    if let Some((_, action)) = button_actions.iter().find(|(n, _)| n == input) {
                        bindings.push(xr::Binding::new(
                            action,
                            path(&format!("/user/hand/{side}/input/{input}"))?,
                        ));
                        continue;
                    }
                    let (_, action) = actions.iter().find(|(n, _)| n == input).unwrap();
                    bindings.push(xr::Binding::new(
                        action,
                        path(&format!("/user/hand/{side}/input/{input}"))?,
                    ));
                }
            }
            // 対応していないプロファイルはランタイムが拒否するが、他のプロファイルは使えるので続ける。
            if let Err(e) = instance.suggest_interaction_profile_bindings(
                path(&format!("/interaction_profiles/{profile}"))?,
                &bindings,
            ) {
                eprintln!("OpenXR: {profile} bindings rejected: {e}");
            }
        }
        let tracker = if has_trackers {
            let role_paths = TRACKER_ROLES
                .iter()
                .map(|r| path(&format!("/user/vive_tracker_htcx/role/{r}")))
                .collect::<Result<Vec<_>, _>>()?;
            let action = action_set
                .create_action::<xr::Posef>("tracker", "tracker", &role_paths)
                .map_err(xr_err("xrCreateAction"))?;
            let bindings = TRACKER_ROLES
                .iter()
                .map(|r| {
                    Ok(xr::Binding::new(
                        &action,
                        path(&format!("/user/vive_tracker_htcx/role/{r}/input/grip/pose"))?,
                    ))
                })
                .collect::<Result<Vec<_>, VrError>>()?;
            if let Err(e) = instance.suggest_interaction_profile_bindings(
                path("/interaction_profiles/htc/vive_tracker_htcx")?,
                &bindings,
            ) {
                eprintln!("OpenXR: tracker bindings rejected: {e}");
            }
            Some((action, role_paths))
        } else {
            None
        };
        session
            .attach_action_sets(&[&action_set])
            .map_err(xr_err("xrAttachSessionActionSets"))?;
        let aim_spaces = hand_paths
            .iter()
            .map(|&p| {
                aim.create_space(&session, p, xr::Posef::IDENTITY)
                    .map_err(xr_err("xrCreateActionSpace"))
            })
            .collect::<Result<_, _>>()?;
        let hand_trackers = if available.ext_hand_tracking {
            [(Hand::Left, xr::Hand::LEFT), (Hand::Right, xr::Hand::RIGHT)]
                .into_iter()
                .filter_map(|(hand, side)| match session.create_hand_tracker(side) {
                    Ok(t) => Some((hand, t)),
                    Err(e) => {
                        logger::warn!("failed to create hand tracker", hand = ?hand, error = e);
                        None
                    }
                })
                .collect()
        } else {
            Vec::new()
        };
        let mut tracker_spaces = Vec::new();
        if let Some((action, role_paths)) = &tracker {
            for (&role, &p) in TRACKER_ROLES.iter().zip(role_paths) {
                let space = action
                    .create_space(&session, p, xr::Posef::IDENTITY)
                    .map_err(xr_err("xrCreateActionSpace"))?;
                tracker_spaces.push((role, space));
            }
        }

        Ok(Self {
            overlays: HashMap::new(),
            blend,
            next_id: 0,
            max_layers,
            stage,
            view,
            aim_spaces,
            hand_trackers,
            tracker_spaces,
            actions,
            button_actions,
            haptic,
            _aim: aim,
            _tracker: tracker.map(|(a, _)| a),
            action_set,
            hand_paths,
            stream,
            waiter,
            session,
            running: false,
            #[cfg(target_os = "linux")]
            mirror: mirror::Source::new(!standalone),
            fov: None,
            in_frame: None,
            period: None,
            lost: false,
            immutable_swapchains: false,
            quit: false,
            main_seen: false,
            standalone,
            // ランタイムごとの判別は、ここに並べる（Monado 系は `monado`）。
            clients: openxr_scene::Clients::watch(&[monado::open], !standalone),
            monado: monado::connect_loaded(),
            monado_snapshot: (None, Vec::new(), Vec::new()),
            runtime_name,
            system_name: system_props.system_name,
            gpu,
            instance,
        })
    }

    /// 主セッションの通知が届くか、`wait` が過ぎるまで、イベントを処理して待つ。
    fn wait_for_main_session(&mut self, wait: std::time::Duration) {
        let end = std::time::Instant::now() + wait;
        while !self.main_seen && std::time::Instant::now() < end {
            self.handle_events();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    /// セッションやインスタンスが失われたら、以後のフレームと送信を止める（エラーを出し続けないため）。
    fn check_lost(&mut self, e: xr::sys::Result) {
        if matches!(
            e,
            xr::sys::Result::ERROR_SESSION_LOST | xr::sys::Result::ERROR_INSTANCE_LOST
        ) {
            eprintln!("OpenXR: lost connection to runtime");
            self.lost = true;
            self.quit = true;
            self.running = false;
            self.in_frame = None;
        }
    }

    /// 姿勢を取れないフレーム。終了要求だけは伝える。
    fn idle(&self) -> Frame {
        Frame {
            hmd_lost: true,
            quit: self.quit,
            ..Frame::default()
        }
    }

    fn handle_events(&mut self) {
        let mut buf = xr::EventDataBuffer::new();
        while let Ok(Some(event)) = self.instance.poll_event(&mut buf) {
            if matches!(event, xr::Event::MainSessionVisibilityChangedEXTX(_)) {
                self.main_seen = true;
                continue;
            }
            let xr::Event::SessionStateChanged(e) = event else {
                continue;
            };
            match e.state() {
                xr::SessionState::READY => {
                    match self
                        .session
                        .begin(xr::ViewConfigurationType::PRIMARY_STEREO)
                    {
                        Ok(_) => self.running = true,
                        Err(e) => eprintln!("OpenXR: xrBeginSession: {e}"),
                    }
                }
                xr::SessionState::STOPPING => {
                    self.end_frame();
                    self.running = false;
                    if let Err(e) = self.session.end() {
                        eprintln!("OpenXR: xrEndSession: {e}");
                    }
                }
                xr::SessionState::EXITING | xr::SessionState::LOSS_PENDING => {
                    self.running = false;
                    self.in_frame = None;
                    self.quit = true;
                }
                _ => {}
            }
        }
    }

    /// 両目に映る範囲（両目の視野の重なり）。目の位置が取れなければ `None`（次のフレームで再読み込みする）。
    fn locate_fov(&self, time: xr::Time) -> Option<crate::Fov> {
        let (_, views) = self
            .session
            .locate_views(xr::ViewConfigurationType::PRIMARY_STEREO, time, &self.view)
            .ok()?;
        let fov = views
            .iter()
            .map(|v| crate::Fov {
                left: -v.fov.angle_left,
                right: v.fov.angle_right,
                up: v.fov.angle_up,
                down: -v.fov.angle_down,
            })
            .reduce(crate::Fov::overlap)?;
        fov.valid().then_some(fov)
    }

    /// 開いているフレームを、画像が届いているオーバーレイのクアッドを載せて閉じる。
    fn end_frame(&mut self) {
        let Some(time) = self.in_frame.take() else {
            return;
        };
        // レイヤーは後ろのものほど手前に合成される。描画順、同じなら作った順に並べる。
        let mut overlays: Vec<_> = self.overlays.iter().filter(|(_, o)| o.visible).collect();
        overlays.sort_by_key(|(id, o)| (o.sort, **id));
        let quads: Vec<_> = overlays
            .into_iter()
            .filter_map(|(_, o)| {
                // 一度も画像を返していないスワップチェーンは合成できない（XR_ERROR_LAYER_INVALID）。
                let sc = o.swapchain.as_ref().filter(|sc| sc.last.is_some())?;
                let height_m = o
                    .height_m
                    .unwrap_or(o.width_m * sc.height as f32 / sc.width as f32);
                let mut quad = xr::CompositionLayerQuad::new()
                    .layer_flags(
                        // GPUI の描画は透明な背景に合成した事前乗算アルファ。
                        xr::CompositionLayerFlags::BLEND_TEXTURE_SOURCE_ALPHA,
                    )
                    .space(&self.stage)
                    .eye_visibility(xr::EyeVisibility::BOTH)
                    .sub_image(
                        xr::SwapchainSubImage::new()
                            .swapchain(&sc.handle)
                            .image_rect(xr::Rect2Di {
                                offset: xr::Offset2Di { x: 0, y: 0 },
                                extent: xr::Extent2Di {
                                    width: sc.width as i32,
                                    height: sc.height as i32,
                                },
                            }),
                    )
                    .pose(to_posef(o.pose))
                    .size(xr::Extent2Df {
                        width: o.width_m,
                        height: height_m,
                    })
                    .into_raw();
                if self
                    .instance
                    .exts()
                    .khr_composition_layer_color_scale_bias
                    .is_some()
                {
                    quad.next = (&o.color_scale
                        as *const xr::sys::CompositionLayerColorScaleBiasKHR)
                        .cast();
                }
                // SAFETY: swapchain・stage・拡張構造体は、下の xrEndFrame が終わるまで保持される。
                Some(unsafe { xr::CompositionLayerQuad::from_raw(quad) })
            })
            .collect();
        let layers: Vec<&xr::CompositionLayerBase<xr::Vulkan>> =
            quads.iter().map(|q| &**q).collect();
        if let Err(e) = self.stream.end(time, self.blend, &layers) {
            eprintln!("OpenXR: xrEndFrame: {e}");
        }
    }

    /// いま追跡できているトラッカー（ロール名, 姿勢）。つながっていないロールは位置が無効で落ちる。
    fn trackers(&self, time: xr::Time) -> Vec<(String, Pose)> {
        self.tracker_spaces
            .iter()
            .filter_map(|(role, space)| {
                let l = space.locate(&self.stage, time).ok()?;
                l.location_flags
                    .contains(
                        xr::SpaceLocationFlags::POSITION_VALID
                            | xr::SpaceLocationFlags::ORIENTATION_VALID,
                    )
                    .then(|| (role.to_string(), from_posef(l.pose)))
            })
            .collect()
    }

    /// 骨格が取れている手。手首の位置が無効なら（追跡を見失った）落とす。
    fn hands(&self, time: xr::Time) -> Vec<HandSkeleton> {
        self.hand_trackers
            .iter()
            .filter_map(|(hand, tracker)| {
                let joints = self.stage.locate_hand_joints(tracker, time).ok()??;
                joints[crate::WRIST]
                    .location_flags
                    .contains(xr::SpaceLocationFlags::POSITION_VALID)
                    .then(|| HandSkeleton {
                        hand: *hand,
                        joints: joints.map(|j| from_posef(j.pose)),
                        // ponytail: 骨格の元（光学式かコントローラーか）を取得していない（`XR_EXT_hand_tracking_data_source`）。
                        // コントローラーのプロファイルが出ている手はコントローラーで操作する。
                        tracking: crate::FingerTracking::Partial,
                    })
            })
            .collect()
    }

    fn controllers(&self, time: xr::Time) -> Vec<RawController> {
        let mut out = Vec::new();
        for (i, (hand, _)) in HANDS.into_iter().enumerate() {
            let hand_path = self.hand_paths[i];
            let Ok(profile_path) = self.session.current_interaction_profile(hand_path) else {
                continue;
            };
            if profile_path == xr::Path::NULL {
                continue;
            }
            let Ok(profile) = self.instance.path_to_string(profile_path) else {
                continue;
            };
            let profile = profile
                .trim_start_matches("/interaction_profiles/")
                .to_owned();
            let Ok(location) = self.aim_spaces[i].locate(&self.stage, time) else {
                continue;
            };
            if !location.location_flags.contains(
                xr::SpaceLocationFlags::POSITION_VALID | xr::SpaceLocationFlags::ORIENTATION_VALID,
            ) {
                continue;
            }
            let mut inputs: Vec<(String, f32)> = self
                .actions
                .iter()
                .filter_map(|(name, action)| {
                    let state = action.state(&self.session, hand_path).ok()?;
                    state.is_active.then(|| (name.clone(), state.current_state))
                })
                .collect();
            inputs.extend(self.button_actions.iter().filter_map(|(name, action)| {
                let state = action.state(&self.session, hand_path).ok()?;
                state
                    .is_active
                    .then(|| (name.clone(), f32::from(state.current_state as u8)))
            }));
            out.push(RawController {
                hand,
                profile,
                model: String::new(),
                aim: from_posef(location.pose),
                inputs,
            });
        }
        out
    }

    /// いま各手に割り当たっているインタラクションプロファイル（診断出力用。姿勢や入力は含まない）。
    fn interaction_profiles(&self) -> Vec<(Hand, String)> {
        HANDS
            .into_iter()
            .enumerate()
            .filter_map(|(i, (hand, _))| {
                let profile_path = self
                    .session
                    .current_interaction_profile(self.hand_paths[i])
                    .ok()?;
                if profile_path == xr::Path::NULL {
                    return None;
                }
                let profile = self.instance.path_to_string(profile_path).ok()?;
                let profile = profile
                    .trim_start_matches("/interaction_profiles/")
                    .to_owned();
                (!profile.is_empty()).then_some((hand, profile))
            })
            .collect()
    }

    /// `libmonado` からデバイスの一覧と電池を再読み込みする（間隔が過ぎたときだけ）。
    fn refresh_monado_devices(&mut self) {
        if self
            .monado_snapshot
            .0
            .is_some_and(|t| t.elapsed() < MONADO_REFRESH)
        {
            return;
        }
        let mapped: Vec<(DeviceInfo, Option<Battery>)> = self
            .monado
            .as_mut()
            .and_then(|c| c.devices())
            .map(|devices| devices.iter().map(monado_device).collect())
            .unwrap_or_default();
        let batteries = mapped.iter().filter_map(|(_, b)| b.clone()).collect();
        let devices = mapped.into_iter().map(|(d, _)| d).collect();
        self.monado_snapshot = (Some(std::time::Instant::now()), devices, batteries);
    }

    fn submit(&mut self, id: u64, width: u32, height: u32, rgba: &[u8]) -> Result<(), VrError> {
        // OpenXR はカラー用のスワップチェーンを COLOR_ATTACHMENT_OPTIMAL で返してもらう決まり。
        self.submit_with(id, width, height, false, |gpu, image| {
            gpu.upload(
                image,
                width,
                height,
                rgba,
                vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
            )
        })
    }

    /// スワップチェーンから取得したイメージを `write` に書かせて返す。`convert` は `write` が別の形式のビューで
    /// 書き込むことを示し、可変形式でないスワップチェーンではイメージを取得せずにエラーを返す。
    fn submit_with(
        &mut self,
        id: u64,
        width: u32,
        height: u32,
        convert: bool,
        write: impl FnOnce(&mut Gpu, vk::Image) -> Result<(), VrError>,
    ) -> Result<(), VrError> {
        let mutable = self.gpu.import_formats().is_some();
        let overlay = self
            .overlays
            .get_mut(&id)
            .ok_or_else(|| VrError::Runtime(format!("unknown overlay {id}")))?;
        if overlay
            .swapchain
            .as_ref()
            .is_none_or(|s| (s.width, s.height) != (width, height))
        {
            if let Some(old) = overlay.swapchain.take() {
                // 古い画像を GPU がまだ使っているかもしれない。LOD の切り替えなどで再生成するたびに待つ。
                self.gpu.wait_idle();
                drop(old);
            }
            let create = |usage| {
                self.session.create_swapchain(&xr::SwapchainCreateInfo {
                    create_flags: xr::SwapchainCreateFlags::EMPTY,
                    usage_flags: xr::SwapchainUsageFlags::COLOR_ATTACHMENT
                        | xr::SwapchainUsageFlags::TRANSFER_DST
                        | xr::SwapchainUsageFlags::TRANSFER_SRC
                        | usage,
                    format: gpu::FORMAT.as_raw() as u32,
                    sample_count: 1,
                    width,
                    height,
                    face_count: 1,
                    array_size: 1,
                    mip_count: 1,
                })
            };
            // 取り込んだ画像は UNORM のビューで書き写す（Gpu::convert）。可変形式を作れないランタイムでは、
            // 取り込みをやめて RGBA の転送を続ける。
            let (handle, mutable) =
                match mutable.then(|| create(xr::SwapchainUsageFlags::MUTABLE_FORMAT)) {
                    Some(Ok(handle)) => (handle, true),
                    failed => {
                        let handle = create(xr::SwapchainUsageFlags::EMPTY)
                            .map_err(xr_err("xrCreateSwapchain"))?;
                        if let Some(Err(error)) = failed {
                            logger::warn!(
                                "OpenXR cannot create a mutable swapchain; images are not imported",
                                error = error
                            );
                            self.immutable_swapchains = true;
                        }
                        (handle, false)
                    }
                };
            let images = handle
                .enumerate_images()
                .map_err(xr_err("xrEnumerateSwapchainImages"))?
                .into_iter()
                .map(vk::Image::from_raw)
                .collect();
            overlay.swapchain = Some(Swapchain {
                handle,
                width,
                height,
                images,
                last: None,
                acquired: None,
                mutable,
            });
        }
        let sc = overlay.swapchain.as_mut().unwrap();
        // 可変形式でないイメージに別の形式のビューを作るのは Vulkan の仕様違反である。
        if convert && !sc.mutable {
            return Err(VrError::Runtime(
                "OpenXR: the swapchain does not allow another view format".into(),
            ));
        }
        let index = match sc.acquired {
            Some(index) => index,
            None => {
                let index = sc
                    .handle
                    .acquire_image()
                    .map_err(xr_err("xrAcquireSwapchainImage"))?;
                sc.handle
                    .wait_image(xr::Duration::from_nanos(100_000_000))
                    .map_err(xr_err("xrWaitSwapchainImage"))?;
                *sc.acquired.insert(index)
            }
        };
        // ランタイムは最後に返した画像を合成する。書き込めなかった画像は返さず、前の画像を見せたまま次の送信で使う。
        write(&mut self.gpu, sc.images[index as usize])?;
        (sc.acquired, sc.last) = (None, Some(index as usize));
        sc.handle
            .release_image()
            .map_err(xr_err("xrReleaseSwapchainImage"))
    }
}

/// ランタイムに Vulkan のインスタンスとデバイスを作らせる（XR_KHR_vulkan_enable2 の決まり）。
fn create_gpu(instance: &xr::Instance, system: xr::SystemId) -> Result<Gpu, VrError> {
    // 作成前に要件を問い合わせるのが仕様上の義務。内容は Vulkan 1.1 なら満たす想定で見ない。
    instance
        .graphics_requirements::<xr::Vulkan>(system)
        .map_err(xr_err("xrGetVulkanGraphicsRequirements2KHR"))?;
    let entry = gpu::entry()?;
    let get_proc = unsafe {
        std::mem::transmute::<vk::PFN_vkGetInstanceProcAddr, xr::sys::platform::VkGetInstanceProcAddr>(
            entry.static_fn().get_instance_proc_addr,
        )
    };
    let vk_instance = gpu::create_instance(&entry, &[], |info| {
        unsafe { instance.create_vulkan_instance(system, get_proc, info as *const _ as *const _) }
            .map_err(xr_err("xrCreateVulkanInstanceKHR"))?
            .map(|raw| vk::Instance::from_raw(raw as u64))
            .map_err(|e| VrError::Runtime(format!("vkCreateInstance: {}", vk::Result::from_raw(e))))
    })?;
    let physical = vk::PhysicalDevice::from_raw(
        unsafe { instance.vulkan_graphics_device(system, vk_instance.handle().as_raw() as _) }
            .map_err(xr_err("xrGetVulkanGraphicsDevice2KHR"))? as u64,
    );
    gpu::create_device(entry, vk_instance, physical, &[], |_, info| {
        unsafe {
            instance.create_vulkan_device(
                system,
                get_proc,
                physical.as_raw() as _,
                info as *const _ as *const _,
            )
        }
        .map_err(xr_err("xrCreateVulkanDeviceKHR"))?
        .map(|raw| vk::Device::from_raw(raw as u64))
        .map_err(|e| VrError::Runtime(format!("vkCreateDevice: {}", vk::Result::from_raw(e))))
    })
}

type SessionParts = (
    xr::Session<xr::Vulkan>,
    xr::FrameWaiter,
    xr::FrameStream<xr::Vulkan>,
);

/// セッションを作る。オーバーレイなら `SessionCreateInfoOverlayEXTX` を繋ぐ。`openxr` クレートの `create_session` は
/// `next` を繋げないので、生の関数を呼んでから包む。
fn create_session(
    instance: &xr::Instance,
    system: xr::SystemId,
    gpu: &Gpu,
    standalone: bool,
) -> Result<SessionParts, VrError> {
    let overlay = xr::sys::SessionCreateInfoOverlayEXTX {
        ty: xr::sys::SessionCreateInfoOverlayEXTX::TYPE,
        next: std::ptr::null(),
        create_flags: xr::OverlaySessionCreateFlagsEXTX::EMPTY,
        // 他のオーバーレイとの重なり順。大きいほど手前。
        session_layers_placement: 1,
    };
    let binding = xr::sys::GraphicsBindingVulkanKHR {
        ty: xr::sys::GraphicsBindingVulkanKHR::TYPE,
        next: if standalone {
            std::ptr::null()
        } else {
            &overlay as *const _ as *const _
        },
        instance: gpu.instance.handle().as_raw() as _,
        physical_device: gpu.physical.as_raw() as _,
        device: gpu.device.handle().as_raw() as _,
        queue_family_index: gpu.queue_family,
        queue_index: 0,
    };
    let info = xr::sys::SessionCreateInfo {
        ty: xr::sys::SessionCreateInfo::TYPE,
        next: &binding as *const _ as *const _,
        create_flags: Default::default(),
        system_id: system,
    };
    let mut raw = <xr::sys::Session as xr::sys::Handle>::NULL;
    let r = unsafe { (instance.fp().create_session)(instance.as_raw(), &info, &mut raw) };
    if r.into_raw() < 0 {
        return Err(VrError::Runtime(format!("xrCreateSession: {r}")));
    }
    Ok(unsafe { xr::Session::from_raw(instance.clone(), raw, Box::new(())) })
}

/// 不透明度と明るさから、レイヤーの色の拡大率 `[r, g, b, a]` を求める。
/// 描画は事前乗算アルファなので、RGB も alpha と同じ割合で減らす。alpha だけを減らすと、半透明の間は
/// RGB が alpha より明るくなり、閉じるフェードの途中で縁や内容が白く乱れる（WiVRn で確認した）。
fn layer_scale(alpha: f32, brightness: f32) -> [f32; 4] {
    let rgb = brightness * alpha;
    [rgb, rgb, rgb, alpha]
}

/// libmonado のデバイスを、この層のデバイス分類と電池へ写す。役目の分かるものは対応する
/// デバイスに、そうでないものは名前を ID とするトラッカーにする。
fn monado_device(info: &monado::DeviceInfo) -> (DeviceInfo, Option<Battery>) {
    let device = match info.role {
        Some(monado::Role::Head) => Device::Hmd,
        Some(monado::Role::Left) => Device::Controller(Hand::Left),
        Some(monado::Role::Right) => Device::Controller(Hand::Right),
        _ => Device::Tracker(info.name.clone()),
    };
    let battery = info.battery.map(|b| Battery {
        device: device.clone(),
        level: b.charge,
        charging: b.charging,
    });
    (
        DeviceInfo {
            name: info.name.clone(),
            device,
        },
        battery,
    )
}

fn from_monado_pose(p: monado::Pose) -> Pose {
    Pose::new(
        Vec3::new(p.position[0], p.position[1], p.position[2]),
        Quat::from_xyzw(
            p.orientation[0],
            p.orientation[1],
            p.orientation[2],
            p.orientation[3],
        ),
    )
}

fn to_monado_pose(p: Pose) -> monado::Pose {
    monado::Pose {
        orientation: [
            p.orientation.x,
            p.orientation.y,
            p.orientation.z,
            p.orientation.w,
        ],
        position: [p.position.x, p.position.y, p.position.z],
    }
}

fn to_monado_space(space: ReferenceSpace) -> monado::ReferenceSpace {
    match space {
        ReferenceSpace::View => monado::ReferenceSpace::View,
        ReferenceSpace::Local => monado::ReferenceSpace::Local,
        ReferenceSpace::LocalFloor => monado::ReferenceSpace::LocalFloor,
        ReferenceSpace::Stage => monado::ReferenceSpace::Stage,
        ReferenceSpace::Unbounded => monado::ReferenceSpace::Unbounded,
    }
}

/// プロセスの名前（`/proc/<pid>/comm`）。Linux 以外では分からない。
fn comm_of(pid: u32) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string(format!("/proc/{pid}/comm"))
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        None
    }
}

fn apply_scale(o: &mut Overlay) {
    let [r, g, b, a] = layer_scale(o.alpha, o.brightness);
    o.color_scale.color_scale = xr::Color4f { r, g, b, a };
}

fn to_posef(p: Pose) -> xr::Posef {
    let q = p.orientation;
    xr::Posef {
        orientation: xr::Quaternionf {
            x: q.x,
            y: q.y,
            z: q.z,
            w: q.w,
        },
        position: xr::Vector3f {
            x: p.position.x,
            y: p.position.y,
            z: p.position.z,
        },
    }
}

fn from_posef(p: xr::Posef) -> Pose {
    let (q, v) = (p.orientation, p.position);
    Pose::new(
        Vec3::new(v.x, v.y, v.z),
        Quat::from_xyzw(q.x, q.y, q.z, q.w),
    )
}

impl VrBackend for OpenXrBackend {
    fn device_names(&mut self) -> DeviceNames {
        self.refresh_monado_devices();
        let mut names = DeviceNames {
            hmd: (!self.system_name.is_empty()).then(|| self.system_name.clone()),
            controllers: Vec::new(),
        };
        for info in &self.monado_snapshot.1 {
            match &info.device {
                Device::Hmd => names.hmd = Some(info.name.clone()),
                Device::Controller(hand) => names.controllers.push((*hand, info.name.clone())),
                Device::Tracker(_) => {}
            }
        }
        if names.controllers.is_empty() {
            // インタラクションプロファイルは xrSyncActions でしか選ばれない。起動直後で poll より前なので一度同期する
            // （セッションにフォーカスが無ければ失敗し、その場合は名前が得られない）。
            let _ = self
                .session
                .sync_actions(&[xr::ActiveActionSet::new(&self.action_set)]);
            names.controllers = self.interaction_profiles();
        }
        names
    }

    fn fov(&self) -> Option<crate::Fov> {
        self.fov
    }

    #[cfg(target_os = "linux")]
    fn can_mirror(&self) -> bool {
        self.mirror.ready()
    }

    #[cfg(target_os = "linux")]
    fn eye_view(&self, eye: crate::Eye) -> Option<crate::EyeView> {
        let (flags, views) = self
            .session
            .locate_views(
                xr::ViewConfigurationType::PRIMARY_STEREO,
                self.in_frame?,
                &self.view,
            )
            .ok()?;
        if !flags
            .contains(xr::ViewStateFlags::POSITION_VALID | xr::ViewStateFlags::ORIENTATION_VALID)
        {
            return None;
        }
        let v = views.get(usize::from(matches!(eye, crate::Eye::Right)))?;
        Some(crate::EyeView {
            to_head: from_posef(v.pose),
            left: v.fov.angle_left.tan(),
            right: v.fov.angle_right.tan(),
            up: v.fov.angle_up.tan(),
            down: v.fov.angle_down.tan(),
        })
    }

    #[cfg(target_os = "linux")]
    fn begin_mirror(
        &mut self,
        eye: crate::Eye,
        region: [f32; 4],
    ) -> Result<crate::MirrorRead, String> {
        if !matches!(eye, crate::Eye::Left) {
            return Err("only the left OpenXR view can be captured".into());
        }
        self.mirror.begin(region)
    }

    fn scene_apps(&mut self) -> Vec<u32> {
        self.clients.pids()
    }

    fn forwarding_apps(&mut self) -> Option<Vec<u32>> {
        self.clients.identified_pids()
    }

    fn check_forwarding_apps(&mut self) -> Option<std::sync::mpsc::Receiver<Option<Vec<u32>>>> {
        Some(self.clients.check_forwarding_apps())
    }

    fn monado(&mut self) -> Option<&mut dyn MonadoControl> {
        // libmonado に接続できていないランタイムでは、操作の入口自体を返さない。
        self.monado.as_ref()?;
        Some(self)
    }

    fn block_app_input(&mut self, left: bool, right: bool) {
        // 主アプリとして動いているときは遮断の対象が自分自身になるため行わない。
        // 実際の設定は背景のスレッドが行う（libmonado の呼び出しは IPC で待機するため）。
        // libmonado はクライアント単位でしか遮断できないため、片手だけの要求でも両手を止める。
        if !self.standalone {
            self.clients.set_blocked(left || right);
        }
    }

    fn vibrate(&mut self, hand: Hand, haptic: crate::Haptic) {
        if !self.running {
            return;
        }
        let hand_path = self.hand_paths[usize::from(hand == Hand::Right)];
        let vibration = xr::HapticVibration::new()
            .duration(xr::Duration::from_nanos(haptic.duration.as_nanos() as i64))
            .frequency(haptic.frequency)
            .amplitude(haptic.amplitude);
        if let Err(e) = (self.haptic).apply_feedback(&self.session, hand_path, &vibration) {
            logger::debug!("failed to vibrate the controller", hand = ?hand, error = e);
            self.check_lost(e);
        }
    }

    fn max_overlays(&self) -> Option<usize> {
        Some(self.max_layers)
    }

    fn runtime(&self) -> Runtime {
        Runtime::OpenXr
    }

    fn poll(&mut self) -> Frame {
        // 前回の poll から今までに送られた画像を載せて、前のフレームを閉じる。
        self.end_frame();
        // 読み終えた取り込みのバッファーを、次の画像を待たずに表示サーバーへ返す。
        self.gpu.collect();
        if self.lost {
            return self.idle();
        }
        self.handle_events();
        if !self.running {
            return self.idle();
        }
        let state = match self.waiter.wait() {
            Ok(s) => s,
            Err(e) => {
                eprintln!("OpenXR: xrWaitFrame: {e}");
                self.check_lost(e);
                return self.idle();
            }
        };
        if let Err(e) = self.stream.begin() {
            eprintln!("OpenXR: xrBeginFrame: {e}");
            return self.idle();
        }
        let time = state.predicted_display_time;
        self.in_frame = Some(time);
        #[cfg(target_os = "linux")]
        self.mirror.poll();
        self.period = u64::try_from(state.predicted_display_period.as_nanos())
            .ok()
            .filter(|&nanos| nanos > 0)
            .map(std::time::Duration::from_nanos);

        if let Err(e) = self
            .session
            .sync_actions(&[xr::ActiveActionSet::new(&self.action_set)])
        {
            eprintln!("OpenXR: xrSyncActions: {e}");
        }
        let hmd = self
            .view
            .locate(&self.stage, time)
            .ok()
            .filter(|l| {
                l.location_flags.contains(
                    xr::SpaceLocationFlags::POSITION_VALID
                        | xr::SpaceLocationFlags::ORIENTATION_VALID,
                )
            })
            .map(|l| from_posef(l.pose));
        if self.fov.is_none() {
            self.fov = self.locate_fov(time);
        }
        self.refresh_monado_devices();
        Frame {
            hmd: hmd.unwrap_or(Pose::IDENTITY),
            hmd_lost: hmd.is_none(),
            controllers: self.controllers(time),
            hands: self.hands(time),
            // OpenXR はオーバーレイの相対配置をランタイムに任せられないので、骨格の手は骨格から置く。
            hand_devices: Vec::new(),
            trackers: self.trackers(time),
            batteries: self.monado_snapshot.2.clone(),
            quit: self.quit,
            emulated: false,
        }
    }

    fn create_overlay(&mut self, _key: &str, width_m: f32) -> Result<OverlayId, VrError> {
        if self.overlays.len() >= self.max_layers {
            return Err(VrError::Runtime(format!(
                "OpenXR: no more than {} layers per frame",
                self.max_layers
            )));
        }
        let id = self.next_id;
        self.next_id += 1;
        self.overlays.insert(
            id,
            Overlay {
                width_m,
                height_m: None,
                pose: Pose::IDENTITY,
                visible: true,
                color_scale: xr::sys::CompositionLayerColorScaleBiasKHR {
                    ty: xr::sys::CompositionLayerColorScaleBiasKHR::TYPE,
                    next: std::ptr::null(),
                    color_scale: xr::Color4f {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 1.0,
                    },
                    color_bias: xr::Color4f {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: 0.0,
                    },
                },
                alpha: 1.0,
                brightness: 1.0,
                sort: 0,
                swapchain: None,
            },
        );
        Ok(OverlayId(id))
    }

    fn set_overlay_pose(&mut self, id: OverlayId, pose: Pose) {
        if let Some(o) = self.overlays.get_mut(&id.0) {
            o.pose = pose;
        }
    }

    fn set_overlay_width(&mut self, id: OverlayId, width_m: f32) {
        if let Some(o) = self.overlays.get_mut(&id.0) {
            o.width_m = width_m;
        }
    }

    fn set_overlay_height(&mut self, id: OverlayId, height_m: f32) {
        if let Some(o) = self.overlays.get_mut(&id.0) {
            o.height_m = Some(height_m);
        }
    }

    fn set_overlay_visible(&mut self, id: OverlayId, visible: bool) -> bool {
        if let Some(o) = self.overlays.get_mut(&id.0) {
            o.visible = visible;
            return true;
        }
        false
    }

    fn set_overlay_alpha(&mut self, id: OverlayId, alpha: f32) -> bool {
        if self
            .instance
            .exts()
            .khr_composition_layer_color_scale_bias
            .is_none()
        {
            return false;
        }
        if let Some(o) = self.overlays.get_mut(&id.0) {
            o.alpha = alpha.clamp(0.0, 1.0);
            apply_scale(o);
        }
        true
    }

    fn set_overlay_tint(&mut self, id: OverlayId, brightness: f32) -> bool {
        if self
            .instance
            .exts()
            .khr_composition_layer_color_scale_bias
            .is_none()
        {
            return false;
        }
        if let Some(o) = self.overlays.get_mut(&id.0) {
            o.brightness = brightness.clamp(0.0, 1.0);
            apply_scale(o);
        }
        true
    }

    fn set_overlay_sort(&mut self, id: OverlayId, order: u32) {
        if let Some(o) = self.overlays.get_mut(&id.0) {
            o.sort = order;
        }
    }

    fn destroy_overlay(&mut self, id: OverlayId) {
        if let Some(o) = self.overlays.remove(&id.0) {
            self.gpu.wait_idle();
            drop(o);
        }
    }

    fn overlay_image(&mut self, id: OverlayId) -> Option<(u32, u32, Vec<u8>)> {
        // 最後に書き込んだスワップチェーン画像。submit は acquire した画像へ書いて release するので、
        // 直近に書いたのは「次に acquire される一つ前」だが、ここでは最後に使った index を保持している。
        let sc = self.overlays.get(&id.0)?.swapchain.as_ref()?;
        let image = sc.images[sc.last?];
        let rgba = self
            .gpu
            .download(
                image,
                sc.width,
                sc.height,
                vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
            )
            .ok()?;
        Some((sc.width, sc.height, rgba))
    }

    fn display_interval(&self) -> Option<std::time::Duration> {
        self.period
    }

    fn submit_overlay_pixels(
        &mut self,
        id: OverlayId,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> bool {
        assert_eq!(
            rgba.len(),
            (width * height * 4) as usize,
            "invalid RGBA buffer size"
        );
        if self.lost {
            return false;
        }
        self.submit(id.0, width, height, rgba)
            .inspect_err(|e| eprintln!("{e}"))
            .is_ok()
    }

    fn import_formats(&self) -> Option<crate::ImportFormats> {
        let mut formats = self
            .gpu
            .import_formats()
            .filter(|_| !self.immutable_swapchains)?;
        // UI の画像は、不透明度と明るさをランタイムが合成できるときだけ取り込む（できなければピクセルを加工して送る）。
        let exts = self.instance.exts();
        if exts.khr_composition_layer_color_scale_bias.is_none() {
            formats.gpu = None;
        }
        Some(formats)
    }

    fn submit_overlay_external(
        &mut self,
        id: OverlayId,
        image: &std::sync::Arc<crate::ExternalImage>,
    ) -> Result<(), VrError> {
        if self.lost {
            return Ok(());
        }
        self.submit_with(id.0, image.width(), image.height(), true, |gpu, target| {
            gpu.convert(target, image, vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
        })
    }
}

impl MonadoControl for OpenXrBackend {
    fn devices(&mut self) -> Vec<DeviceInfo> {
        self.refresh_monado_devices();
        self.monado_snapshot.1.clone()
    }

    fn recenter(&mut self) -> bool {
        self.monado.as_mut().is_some_and(|c| c.recenter())
    }

    fn reference_space_offset(&mut self, space: ReferenceSpace) -> Option<Pose> {
        self.monado
            .as_mut()
            .and_then(|c| c.reference_space_offset(to_monado_space(space)))
            .map(from_monado_pose)
    }

    fn set_reference_space_offset(&mut self, space: ReferenceSpace, offset: Pose) -> bool {
        self.monado.as_mut().is_some_and(|c| {
            c.set_reference_space_offset(to_monado_space(space), to_monado_pose(offset))
        })
    }

    fn tracking_origins(&mut self) -> Vec<TrackingOrigin> {
        self.monado
            .as_mut()
            .and_then(|c| c.tracking_origins())
            .unwrap_or_default()
            .into_iter()
            .map(|o| TrackingOrigin {
                name: o.name,
                offset: o.offset.map(from_monado_pose),
            })
            .collect()
    }

    fn set_tracking_origin_offset(&mut self, index: u32, offset: Pose) -> bool {
        self.monado
            .as_mut()
            .is_some_and(|c| c.set_tracking_origin_offset(index, to_monado_pose(offset)))
    }

    fn set_primary_app(&mut self, pid: u32) -> bool {
        match (self.monado.as_mut(), comm_of(pid)) {
            (Some(conn), Some(comm)) => conn.set_primary_by_name(&comm),
            _ => false,
        }
    }

    fn set_focused_app(&mut self, pid: u32) -> bool {
        match (self.monado.as_mut(), comm_of(pid)) {
            (Some(conn), Some(comm)) => conn.set_focused_by_name(&comm),
            _ => false,
        }
    }

    fn set_chroma_key(&mut self, key: crate::ChromaKey) -> bool {
        self.monado.as_mut().is_some_and(|c| {
            c.set_chroma_key(monado::ChromaKey {
                min: key.min,
                max: key.max,
                curve: key.curve,
                despill: key.despill,
            })
        })
    }
}

impl Drop for OpenXrBackend {
    fn drop(&mut self) {
        // スワップチェーンが GPU で使われている間に破棄しない。
        self.gpu.wait_idle();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 自動の判定は、通知を確認したランタイムで主アプリが無いときだけ、単独で起動する。
    /// 通知を確認していないランタイムでは、主アプリが有っても通知が届かないかもしれず、ゲームを置き換えてしまう。
    #[test]
    fn auto_starts_standalone_only_without_a_main_app_on_a_verified_runtime() {
        use OpenXrMode::*;
        assert!(standalone_needed(Auto, "WiVRn", false));
        assert!(!standalone_needed(Auto, "WiVRn", true));
        assert!(!standalone_needed(Auto, "Monado", false));
        assert!(!standalone_needed(Auto, "SteamVR/OpenXR", false));
        // 指定は判定より優先する。
        assert!(standalone_needed(Standalone, "Monado", true));
        assert!(!standalone_needed(Overlay, "WiVRn", false));
    }

    #[test]
    fn passthrough_is_preferred_over_an_opaque_background() {
        use xr::EnvironmentBlendMode as M;
        assert_eq!(pick_blend(&[M::OPAQUE, M::ALPHA_BLEND]), M::ALPHA_BLEND);
        assert_eq!(pick_blend(&[M::ADDITIVE, M::OPAQUE]), M::ADDITIVE);
        assert_eq!(
            pick_blend(&[M::OPAQUE, M::ADDITIVE, M::ALPHA_BLEND]),
            M::ALPHA_BLEND
        );
        assert_eq!(pick_blend(&[M::OPAQUE]), M::OPAQUE);
        assert_eq!(pick_blend(&[]), M::OPAQUE);
    }

    #[test]
    fn monado_devices_map_to_devices_and_batteries() {
        use monado::{BatteryStatus, DeviceInfo as MonadoDevice, Role};
        let info = |name: &str, role, battery| MonadoDevice {
            name: name.into(),
            role,
            battery,
        };
        let (device, battery) = monado_device(&info(
            "HMD",
            Some(Role::Head),
            Some(BatteryStatus {
                charge: 1.0,
                charging: true,
            }),
        ));
        assert_eq!(
            device,
            DeviceInfo {
                name: "HMD".into(),
                device: Device::Hmd,
            }
        );
        assert_eq!(
            battery,
            Some(Battery {
                device: Device::Hmd,
                level: 1.0,
                charging: true,
            })
        );

        let (device, battery) = monado_device(&info(
            "Controller L",
            Some(Role::Left),
            Some(BatteryStatus {
                charge: 0.42,
                charging: false,
            }),
        ));
        assert_eq!(device.device, Device::Controller(Hand::Left));
        assert_eq!(battery.map(|b| b.level), Some(0.42));

        // 役目の無いデバイスと、電池を申告しないデバイス。
        let (device, battery) = monado_device(&info("Hand", Some(Role::HandLeft), None));
        assert_eq!(device.device, Device::Tracker("Hand".into()));
        assert_eq!(battery, None);
        let (device, _) = monado_device(&info("Mystery", None, None));
        assert_eq!(device.device, Device::Tracker("Mystery".into()));

        let (device, battery) = monado_device(&info(
            "Controller R",
            Some(Role::Right),
            Some(BatteryStatus {
                charge: 0.0,
                charging: false,
            }),
        ));
        assert_eq!(device.device, Device::Controller(Hand::Right));
        assert_eq!(battery.map(|b| b.level), Some(0.0));
    }

    #[test]
    fn monado_reference_spaces_keep_the_openxr_numbering() {
        use monado::ReferenceSpace as M;
        assert_eq!(to_monado_space(ReferenceSpace::View), M::View);
        assert_eq!(to_monado_space(ReferenceSpace::Local), M::Local);
        assert_eq!(to_monado_space(ReferenceSpace::LocalFloor), M::LocalFloor);
        assert_eq!(to_monado_space(ReferenceSpace::Stage), M::Stage);
        assert_eq!(to_monado_space(ReferenceSpace::Unbounded), M::Unbounded);
    }

    #[test]
    fn comm_of_reads_the_process_name() {
        // 存在しないプロセスの名前は分からない（Linux では `/proc/<pid>/comm` が無い）。
        assert_eq!(comm_of(0), None);
        #[cfg(target_os = "linux")]
        assert!(comm_of(std::process::id()).is_some_and(|comm| !comm.is_empty()));
    }

    #[test]
    fn monado_pose_roundtrips() {
        let p = Pose::new(Vec3::new(0.1, -0.2, 0.3), Quat::from_rotation_y(0.7));
        let back = from_monado_pose(to_monado_pose(p));
        assert!(back.position.abs_diff_eq(p.position, 1e-6));
        assert!(back.orientation.abs_diff_eq(p.orientation, 1e-6));
    }

    #[test]
    fn posef_roundtrip() {
        let p = Pose::new(Vec3::new(0.1, 1.6, -0.5), Quat::from_rotation_y(0.7));
        let back = from_posef(to_posef(p));
        assert!(back.position.abs_diff_eq(p.position, 1e-6));
        assert!(back.orientation.abs_diff_eq(p.orientation, 1e-6));
    }

    #[test]
    fn action_names_have_no_slash() {
        for (_, inputs) in BINDINGS {
            for input in *inputs {
                let name = action_name(input);
                assert!(
                    name.chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'),
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn touch_buttons_are_per_hand() {
        let touch = "oculus/touch_controller";
        assert!(on_hand(touch, "menu/click", Hand::Left));
        assert!(!on_hand(touch, "menu/click", Hand::Right));
        assert!(on_hand(touch, "b/click", Hand::Right));
        assert!(!on_hand(touch, "b/click", Hand::Left));
        assert!(on_hand(touch, "x/touch", Hand::Left));
        assert!(!on_hand(touch, "x/touch", Hand::Right));
        assert!(on_hand(touch, "a/touch", Hand::Right));
        assert!(!on_hand(touch, "a/touch", Hand::Left));
        assert!(on_hand("valve/index_controller", "b/click", Hand::Left));
    }
}
