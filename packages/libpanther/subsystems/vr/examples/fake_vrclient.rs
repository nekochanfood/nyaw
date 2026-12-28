//! テスト用のフェイクの SteamVR（`vrclient`）。`tests/openvr.rs` が、本物と同じ手順で探して読み込む。
//!
//! 決まったデバイスと姿勢を返し、受け取った呼び出しを文字列で記録するだけで、SteamVR の挙動は再現しない。実際の挙動は、
//! 本物の SteamVR を null ドライバーで起動するテスト（`testkit::runtimes`）で確認する。

use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_void};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use openvr_bindings as sys;

#[derive(Default)]
struct Overlay {
    width: f32,
    alpha: f32,
    visible: bool,
    size: (u32, u32),
}

#[derive(Default)]
struct State {
    calls: Vec<String>,
    /// テストが [`fake_set`] で変えた値。
    values: HashMap<String, f32>,
    /// 入力のハンドルの名前。ハンドルは、名前を受け取った順の番号（1から）。
    handles: Vec<String>,
    overlays: HashMap<u64, Overlay>,
    created: u64,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(Mutex::default);

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn call(text: String) {
    state().calls.push(text);
}

fn value(key: &str) -> Option<f32> {
    state().values.get(key).copied()
}

fn on(key: &str) -> bool {
    value(key).is_some_and(|v| v != 0.0)
}

unsafe fn text(s: *const c_char) -> String {
    unsafe { CStr::from_ptr(s) }.to_str().unwrap().to_owned()
}

// --- テストからの操作 ---

/// 記録と、変えた値をすべて消す。
#[unsafe(no_mangle)]
extern "C" fn fake_reset() {
    *state() = State::default();
}

#[unsafe(no_mangle)]
unsafe extern "C" fn fake_set(key: *const c_char, value: f32) {
    let key = unsafe { text(key) };
    state().values.insert(key, value);
}

/// 記録した呼び出しを、古い順に `visit` へ渡して消す。
#[unsafe(no_mangle)]
unsafe extern "C" fn fake_take_calls(
    visit: unsafe extern "C" fn(*mut c_void, *const u8, usize),
    context: *mut c_void,
) {
    let calls = std::mem::take(&mut state().calls);
    for call in calls {
        unsafe { visit(context, call.as_ptr(), call.len()) };
    }
}

// --- IVRClientCore_003 ---

#[repr(C)]
struct CoreVtbl {
    init: unsafe extern "C" fn(
        *mut Core,
        sys::EVRApplicationType,
        *const c_char,
    ) -> sys::EVRInitError,
    cleanup: unsafe extern "C" fn(*mut Core),
    is_interface_version_valid: unsafe extern "C" fn(*mut Core, *const c_char) -> sys::EVRInitError,
    get_generic_interface:
        unsafe extern "C" fn(*mut Core, *const c_char, *mut sys::EVRInitError) -> *mut c_void,
    is_hmd_present: unsafe extern "C" fn(*mut Core) -> bool,
    english_error: unsafe extern "C" fn(*mut Core, sys::EVRInitError) -> *const c_char,
}

#[repr(C)]
struct Core {
    vtbl: &'static CoreVtbl,
}

static VTBL: CoreVtbl = CoreVtbl {
    init: core_init,
    cleanup: core_cleanup,
    is_interface_version_valid: core_version_valid,
    get_generic_interface: core_interface,
    is_hmd_present: core_hmd_present,
    english_error: core_error,
};
static CORE: Core = Core { vtbl: &VTBL };

#[unsafe(no_mangle)]
unsafe extern "C" fn VRClientCoreFactory(name: *const c_char, code: *mut i32) -> *mut c_void {
    let known = unsafe { CStr::from_ptr(name) } == c"IVRClientCore_003";
    unsafe { *code = i32::from(!known) };
    if known {
        (&raw const CORE).cast_mut().cast()
    } else {
        std::ptr::null_mut()
    }
}

unsafe extern "C" fn core_init(
    _: *mut Core,
    app: sys::EVRApplicationType,
    _: *const c_char,
) -> sys::EVRInitError {
    call(format!("Init {app}"));
    if on("init_fails") {
        sys::EVRInitError_VRInitError_Init_HmdNotFound
    } else {
        sys::EVRInitError_VRInitError_None
    }
}

unsafe extern "C" fn core_cleanup(_: *mut Core) {
    call("Cleanup".into());
}

unsafe extern "C" fn core_version_valid(_: *mut Core, _: *const c_char) -> sys::EVRInitError {
    sys::EVRInitError_VRInitError_None
}

unsafe extern "C" fn core_hmd_present(_: *mut Core) -> bool {
    true
}

unsafe extern "C" fn core_error(_: *mut Core, _: sys::EVRInitError) -> *const c_char {
    c"no headset (fake)".as_ptr()
}

unsafe extern "C" fn core_interface(
    _: *mut Core,
    name: *const c_char,
    error: *mut sys::EVRInitError,
) -> *mut c_void {
    fn table<T>(table: &'static LazyLock<Box<T>>) -> *mut c_void {
        (&raw const ***table).cast_mut().cast()
    }
    let name = unsafe { text(name) };
    let is = |version: &[u8]| {
        let version = CStr::from_bytes_with_nul(version).unwrap();
        name.strip_prefix("FnTable:") == version.to_str().ok()
    };
    unsafe { *error = sys::EVRInitError_VRInitError_None };
    match () {
        _ if is(sys::IVRSystem_Version) => table(&SYSTEM),
        _ if is(sys::IVRCompositor_Version) => table(&COMPOSITOR),
        _ if is(sys::IVROverlay_Version) => table(&OVERLAY),
        _ if is(sys::IVRApplications_Version) => table(&APPLICATIONS),
        _ if is(sys::IVRSettings_Version) => table(&SETTINGS),
        _ if is(sys::IVRInput_Version) => table(&INPUT),
        _ => {
            unsafe { *error = sys::EVRInitError_VRInitError_Init_InterfaceNotFound };
            std::ptr::null_mut()
        }
    }
}

/// 関数をすべて `None` にした関数表。
fn empty<T>() -> Box<T> {
    // SAFETY: 関数表の欄はすべて `Option` の関数ポインターで、0は `None`。
    Box::new(unsafe { std::mem::zeroed() })
}

// --- IVRSystem ---

/// デバイスの位置。番号は、0が HMD、1と2が左右のコントローラー、3がトラッカー、4が切断されたトラッカー。
const DEVICES: [[f32; 3]; 5] = [
    [0.0, 1.6, 0.0],
    [-0.2, 1.0, -0.3],
    [0.2, 1.0, -0.3],
    [0.0, 0.1, 0.0],
    [0.0, 0.2, 0.0],
];
const DISCONNECTED: usize = 4;

fn at([x, y, z]: [f32; 3]) -> sys::HmdMatrix34_t {
    sys::HmdMatrix34_t {
        m: [[1., 0., 0., x], [0., 1., 0., y], [0., 0., 1., z]],
    }
}

static SYSTEM: LazyLock<Box<sys::VR_IVRSystem_FnTable>> = LazyLock::new(|| {
    let mut t: Box<sys::VR_IVRSystem_FnTable> = empty();
    t.GetProjectionRaw = Some(projection);
    t.GetEyeToHeadTransform = Some(eye_to_head);
    t.GetTimeSinceLastVsync = Some(since_vsync);
    t.GetDXGIOutputInfo = Some(dxgi_output);
    t.GetOutputDevice = Some(output_device);
    t.GetDeviceToAbsoluteTrackingPose = Some(poses);
    t.GetTrackedDeviceIndexForControllerRole = Some(role);
    t.GetTrackedDeviceClass = Some(class);
    t.GetBoolTrackedDeviceProperty = Some(bool_property);
    t.GetFloatTrackedDeviceProperty = Some(float_property);
    t.GetStringTrackedDeviceProperty = Some(string_property);
    t.PollNextEvent = Some(next_event);
    t
});

/// 両目とも、内側が30°、外側が45°、上下が45°。上下は、Driver API のとおり `top` が下端（負）になる。
unsafe extern "C" fn projection(
    eye: sys::EVREye,
    left: *mut f32,
    right: *mut f32,
    top: *mut f32,
    bottom: *mut f32,
) {
    let inner = 30f32.to_radians().tan();
    let (l, r) = if eye == sys::EVREye_Eye_Left {
        (-1.0, inner)
    } else {
        (-inner, 1.0)
    };
    unsafe { (*left, *right, *top, *bottom) = (l, r, -1.0, 1.0) };
}

unsafe extern "C" fn eye_to_head(eye: sys::EVREye) -> sys::HmdMatrix34_t {
    let x = if eye == sys::EVREye_Eye_Left {
        -0.032
    } else {
        0.032
    };
    at([x, 0.0, 0.0])
}

unsafe extern "C" fn since_vsync(since: *mut f32, _: *mut u64) -> bool {
    unsafe { *since = 0.01 };
    true
}

/// 分からない（既定の GPU か WARP を使わせる）。
unsafe extern "C" fn dxgi_output(index: *mut i32) {
    unsafe { *index = -1 };
}

/// 分からない（最初の GPU を使わせる）。
unsafe extern "C" fn output_device(
    device: *mut u64,
    _: sys::ETextureType,
    _: *mut sys::VkInstance_T,
) {
    unsafe { *device = 0 };
}

unsafe extern "C" fn poses(
    _: sys::ETrackingUniverseOrigin,
    _: f32,
    out: *mut sys::TrackedDevicePose_t,
    count: u32,
) {
    let out = unsafe { std::slice::from_raw_parts_mut(out, count as usize) };
    let lost = on("hmd_lost");
    for (i, (out, position)) in out.iter_mut().zip(DEVICES).enumerate() {
        out.mDeviceToAbsoluteTracking = at(position);
        out.bPoseIsValid = i != 0 || !lost;
        out.bDeviceIsConnected = i != DISCONNECTED;
    }
}

unsafe extern "C" fn role(role: sys::ETrackedControllerRole) -> u32 {
    match role {
        sys::ETrackedControllerRole_TrackedControllerRole_LeftHand => 1,
        sys::ETrackedControllerRole_TrackedControllerRole_RightHand => 2,
        _ => u32::MAX,
    }
}

unsafe extern "C" fn class(device: u32) -> sys::ETrackedDeviceClass {
    match device {
        0 => sys::ETrackedDeviceClass_TrackedDeviceClass_HMD,
        1 | 2 => sys::ETrackedDeviceClass_TrackedDeviceClass_Controller,
        3 | 4 => sys::ETrackedDeviceClass_TrackedDeviceClass_GenericTracker,
        _ => sys::ETrackedDeviceClass_TrackedDeviceClass_Invalid,
    }
}

/// 電池は両手のコントローラーだけが申告し、右だけが充電中。
unsafe extern "C" fn bool_property(
    device: u32,
    property: sys::ETrackedDeviceProperty,
    _: *mut sys::ETrackedPropertyError,
) -> bool {
    match property {
        sys::ETrackedDeviceProperty_Prop_DeviceProvidesBatteryStatus_Bool => {
            matches!(device, 1 | 2)
        }
        sys::ETrackedDeviceProperty_Prop_DeviceIsCharging_Bool => device == 2,
        _ => false,
    }
}

/// 右の残量は、範囲（0〜1）を超えた値にする。
unsafe extern "C" fn float_property(
    device: u32,
    property: sys::ETrackedDeviceProperty,
    _: *mut sys::ETrackedPropertyError,
) -> f32 {
    match (property, device) {
        (sys::ETrackedDeviceProperty_Prop_DisplayFrequency_Float, 0) => 100.0,
        (sys::ETrackedDeviceProperty_Prop_DeviceBatteryPercentage_Float, 1) => 0.5,
        (sys::ETrackedDeviceProperty_Prop_DeviceBatteryPercentage_Float, 2) => 1.2,
        _ => 0.0,
    }
}

unsafe extern "C" fn string_property(
    device: u32,
    property: sys::ETrackedDeviceProperty,
    out: *mut c_char,
    size: u32,
    _: *mut sys::ETrackedPropertyError,
) -> u32 {
    let text = match (property, device) {
        (sys::ETrackedDeviceProperty_Prop_RenderModelName_String, 0) => "generic_hmd",
        (sys::ETrackedDeviceProperty_Prop_RenderModelName_String, 1) => "knuckles_left",
        (sys::ETrackedDeviceProperty_Prop_RenderModelName_String, 2) => "touch_right",
        (sys::ETrackedDeviceProperty_Prop_ControllerType_String, 1) => "knuckles",
        (sys::ETrackedDeviceProperty_Prop_ControllerType_String, 2) => "oculus_touch",
        (sys::ETrackedDeviceProperty_Prop_SerialNumber_String, 3) => "LHR-WAIST",
        (sys::ETrackedDeviceProperty_Prop_SerialNumber_String, 4) => "LHR-GONE",
        _ => "",
    };
    unsafe { copy_text(text, out, size) }
}

/// `text` を終端付きで書き、終端を含む長さを返す。
unsafe fn copy_text(text: &str, out: *mut c_char, size: u32) -> u32 {
    assert!(text.len() < size as usize);
    unsafe {
        out.copy_from_nonoverlapping(text.as_ptr().cast(), text.len());
        *out.add(text.len()) = 0;
    }
    text.len() as u32 + 1
}

/// `quit` を設定されたら、終了のイベントを1度だけ返す。
unsafe extern "C" fn next_event(event: *mut sys::VREvent_t, size: u32) -> bool {
    assert_eq!(size as usize, size_of::<sys::VREvent_t>());
    let quit = state().values.remove("quit").is_some();
    if quit {
        unsafe { (*event).eventType = sys::EVREventType_VREvent_Quit as _ };
    }
    quit
}

// --- IVRCompositor ---

static COMPOSITOR: LazyLock<Box<sys::VR_IVRCompositor_FnTable>> = LazyLock::new(|| {
    let mut t: Box<sys::VR_IVRCompositor_FnTable> = empty();
    t.GetVulkanInstanceExtensionsRequired = Some(instance_extensions);
    t.GetVulkanDeviceExtensionsRequired = Some(device_extensions);
    #[cfg(windows)]
    {
        t.GetMirrorTextureD3D11 = Some(mirror::get);
        t.ReleaseMirrorTextureD3D11 = Some(mirror::release);
    }
    t
});

unsafe extern "C" fn instance_extensions(out: *mut c_char, size: u32) -> u32 {
    unsafe { copy_text("", out, size) }
}

unsafe extern "C" fn device_extensions(
    _: *mut sys::VkPhysicalDevice_T,
    out: *mut c_char,
    size: u32,
) -> u32 {
    unsafe { copy_text("", out, size) }
}

/// 両目を左右に並べた4×2の画像。左目は (10, 20, 30)、右目は (40, 50, 60)。
#[cfg(windows)]
mod mirror {
    use super::*;
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::core::Interface;

    pub(super) unsafe extern "C" fn get(
        eye: sys::EVREye,
        device: *mut c_void,
        out: *mut *mut c_void,
    ) -> sys::EVRCompositorError {
        call(format!("GetMirrorTextureD3D11 {eye}"));
        let pixels: Vec<u8> = (0..8)
            .flat_map(|i| {
                if i % 4 < 2 {
                    [10, 20, 30, 0]
                } else {
                    [40, 50, 60, 0]
                }
            })
            .collect();
        let desc = D3D11_TEXTURE2D_DESC {
            Width: 4,
            Height: 2,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..Default::default()
        };
        let data = D3D11_SUBRESOURCE_DATA {
            pSysMem: pixels.as_ptr().cast(),
            SysMemPitch: 16,
            SysMemSlicePitch: 0,
        };
        let (mut texture, mut view) = (None, None);
        unsafe {
            let device = ID3D11Device::from_raw_borrowed(&device).unwrap();
            device
                .CreateTexture2D(&desc, Some(&data), Some(&mut texture))
                .unwrap();
            device
                .CreateShaderResourceView(&texture.unwrap(), None, Some(&mut view))
                .unwrap();
            *out = view.unwrap().into_raw();
        }
        sys::EVRCompositorError_VRCompositorError_None
    }

    pub(super) unsafe extern "C" fn release(view: *mut c_void) {
        call("ReleaseMirrorTextureD3D11".into());
        drop(unsafe { ID3D11ShaderResourceView::from_raw(view) });
    }

    /// 渡されたテクスチャーの大きさと、右下のピクセル（行の幅を取り違えると変わる）。
    pub(super) unsafe fn inspect(texture: *mut c_void) -> ((u32, u32), [u8; 4]) {
        unsafe {
            let texture = ID3D11Texture2D::from_raw_borrowed(&texture).unwrap();
            let device = texture.GetDevice().unwrap();
            let context = device.GetImmediateContext().unwrap();
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut desc);
            let size = (desc.Width, desc.Height);
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.MiscFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let mut copy = None;
            device
                .CreateTexture2D(&desc, None, Some(&mut copy))
                .unwrap();
            let copy = copy.unwrap();
            context.CopyResource(&copy, texture);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            context
                .Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .unwrap();
            let last = (size.1 - 1) * mapped.RowPitch + (size.0 - 1) * 4;
            let pixel = *mapped
                .pData
                .cast::<u8>()
                .add(last as usize)
                .cast::<[u8; 4]>();
            context.Unmap(&copy, 0);
            (size, pixel)
        }
    }
}

// --- IVROverlay ---

const OVERLAY_OK: sys::EVROverlayError = sys::EVROverlayError_VROverlayError_None;

static OVERLAY: LazyLock<Box<sys::VR_IVROverlay_FnTable>> = LazyLock::new(|| {
    let mut t: Box<sys::VR_IVROverlay_FnTable> = empty();
    t.CreateOverlay = Some(create_overlay);
    t.DestroyOverlay = Some(destroy_overlay);
    t.SetOverlayFlag = Some(set_flag);
    t.SetOverlayColor = Some(set_color);
    t.SetOverlayAlpha = Some(set_alpha);
    t.SetOverlayTexelAspect = Some(set_aspect);
    t.SetOverlaySortOrder = Some(set_sort);
    t.SetOverlayWidthInMeters = Some(set_width);
    t.GetOverlayWidthInMeters = Some(get_width);
    t.GetOverlayAlpha = Some(get_alpha);
    t.SetOverlayTransformAbsolute = Some(set_absolute);
    t.SetOverlayTransformTrackedDeviceRelative = Some(set_relative);
    t.ShowOverlay = Some(show);
    t.HideOverlay = Some(hide);
    t.IsOverlayVisible = Some(is_visible);
    t.SetOverlayTexture = Some(set_texture);
    t.GetOverlayImageData = Some(image_data);
    t.IsDashboardVisible = Some(dashboard_visible);
    t
});

/// 呼び出しを記録し、オーバーレイ `id` があれば変える。無ければ、本物と同じく `UnknownOverlay` を返す。
fn change(id: u64, text: String, f: impl FnOnce(&mut Overlay)) -> sys::EVROverlayError {
    let mut state = state();
    state.calls.push(text);
    match state.overlays.get_mut(&id) {
        Some(overlay) => {
            f(overlay);
            OVERLAY_OK
        }
        None => sys::EVROverlayError_VROverlayError_UnknownOverlay,
    }
}

unsafe extern "C" fn create_overlay(
    key: *mut c_char,
    _: *mut c_char,
    out: *mut u64,
) -> sys::EVROverlayError {
    let key = unsafe { text(key) };
    let mut state = state();
    state.created += 1;
    let id = state.created;
    state.calls.push(format!("CreateOverlay {key}"));
    state.overlays.insert(id, Overlay::default());
    unsafe { *out = id };
    OVERLAY_OK
}

unsafe extern "C" fn destroy_overlay(id: u64) -> sys::EVROverlayError {
    let error = change(id, format!("DestroyOverlay {id}"), |_| ());
    state().overlays.remove(&id);
    error
}

unsafe extern "C" fn set_flag(
    id: u64,
    flag: sys::VROverlayFlags,
    on: bool,
) -> sys::EVROverlayError {
    let name = match flag {
        sys::VROverlayFlags_IsPremultiplied => "IsPremultiplied".to_owned(),
        sys::VROverlayFlags_IgnoreTextureAlpha => "IgnoreTextureAlpha".to_owned(),
        other => other.to_string(),
    };
    change(id, format!("SetOverlayFlag {id} {name} {on}"), |_| ())
}

unsafe extern "C" fn set_color(id: u64, r: f32, g: f32, b: f32) -> sys::EVROverlayError {
    change(id, format!("SetOverlayColor {id} {r} {g} {b}"), |_| ())
}

unsafe extern "C" fn set_alpha(id: u64, alpha: f32) -> sys::EVROverlayError {
    change(id, format!("SetOverlayAlpha {id} {alpha}"), |o| {
        o.alpha = alpha
    })
}

unsafe extern "C" fn set_aspect(id: u64, aspect: f32) -> sys::EVROverlayError {
    change(id, format!("SetOverlayTexelAspect {id} {aspect}"), |_| ())
}

unsafe extern "C" fn set_sort(id: u64, order: u32) -> sys::EVROverlayError {
    change(id, format!("SetOverlaySortOrder {id} {order}"), |_| ())
}

unsafe extern "C" fn set_width(id: u64, width: f32) -> sys::EVROverlayError {
    change(id, format!("SetOverlayWidthInMeters {id} {width}"), |o| {
        o.width = width
    })
}

unsafe extern "C" fn get_width(id: u64, out: *mut f32) -> sys::EVROverlayError {
    match state().overlays.get(&id) {
        Some(o) => unsafe { *out = o.width },
        None => return sys::EVROverlayError_VROverlayError_UnknownOverlay,
    }
    OVERLAY_OK
}

unsafe extern "C" fn get_alpha(id: u64, out: *mut f32) -> sys::EVROverlayError {
    match state().overlays.get(&id) {
        Some(o) => unsafe { *out = o.alpha },
        None => return sys::EVROverlayError_VROverlayError_UnknownOverlay,
    }
    OVERLAY_OK
}

/// 行列の平行移動（mm に丸める）。回転があれば、その行列も付ける。
unsafe fn placed(matrix: *const sys::HmdMatrix34_t) -> String {
    let m = unsafe { (*matrix).m };
    let round = |v: f32| (v * 1000.0).round() / 1000.0 + 0.0;
    let position = m.map(|row| round(row[3]));
    let rotation = m.map(|row| [round(row[0]), round(row[1]), round(row[2])]);
    if rotation == [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]] {
        format!("{position:?}")
    } else {
        format!("{position:?} {rotation:?}")
    }
}

unsafe extern "C" fn set_absolute(
    id: u64,
    origin: sys::ETrackingUniverseOrigin,
    matrix: *mut sys::HmdMatrix34_t,
) -> sys::EVROverlayError {
    assert_eq!(
        origin,
        sys::ETrackingUniverseOrigin_TrackingUniverseStanding
    );
    let placed = unsafe { placed(matrix) };
    change(
        id,
        format!("SetOverlayTransformAbsolute {id} {placed}"),
        |_| (),
    )
}

unsafe extern "C" fn set_relative(
    id: u64,
    device: u32,
    matrix: *mut sys::HmdMatrix34_t,
) -> sys::EVROverlayError {
    let placed = unsafe { placed(matrix) };
    let text = format!("SetOverlayTransformTrackedDeviceRelative {id} {device} {placed}");
    change(id, text, |_| ())
}

unsafe extern "C" fn show(id: u64) -> sys::EVROverlayError {
    change(id, format!("ShowOverlay {id}"), |o| o.visible = true)
}

unsafe extern "C" fn hide(id: u64) -> sys::EVROverlayError {
    change(id, format!("HideOverlay {id}"), |o| o.visible = false)
}

unsafe extern "C" fn is_visible(id: u64) -> bool {
    state().overlays.get(&id).is_some_and(|o| o.visible)
}

unsafe extern "C" fn dashboard_visible() -> bool {
    on("dashboard")
}

unsafe extern "C" fn set_texture(id: u64, texture: *mut sys::Texture_t) -> sys::EVROverlayError {
    let texture = unsafe { &*texture };
    #[cfg(windows)]
    let (size, pixel) = {
        assert_eq!(texture.eType, sys::ETextureType_TextureType_DirectX);
        let (size, pixel) = unsafe { mirror::inspect(texture.handle) };
        (size, format!(" {pixel:?}"))
    };
    #[cfg(not(windows))]
    let (size, pixel) = {
        assert_eq!(texture.eType, sys::ETextureType_TextureType_Vulkan);
        let data = unsafe { &*texture.handle.cast::<sys::VRVulkanTextureData_t>() };
        assert!(data.m_nImage != 0 && !data.m_pDevice.is_null() && !data.m_pQueue.is_null());
        assert!(!data.m_pInstance.is_null() && !data.m_pPhysicalDevice.is_null());
        assert_eq!(data.m_nSampleCount, 1);
        ((data.m_nWidth, data.m_nHeight), "")
    };
    let (w, h) = size;
    change(id, format!("SetOverlayTexture {id} {w}x{h}{pixel}"), |o| {
        o.size = size
    })
}

/// バッファーが小さければ、本物と同じく大きさだけを返す。
unsafe extern "C" fn image_data(
    id: u64,
    buffer: *mut c_void,
    size: u32,
    width: *mut u32,
    height: *mut u32,
) -> sys::EVROverlayError {
    let Some((w, h)) = state().overlays.get(&id).map(|o| o.size) else {
        return sys::EVROverlayError_VROverlayError_UnknownOverlay;
    };
    unsafe { (*width, *height) = (w, h) };
    if size < w * h * 4 {
        return sys::EVROverlayError_VROverlayError_ArrayTooSmall;
    }
    unsafe { buffer.cast::<u8>().write_bytes(7, size as usize) };
    OVERLAY_OK
}

// --- IVRApplications ---

const APPLICATION_OK: sys::EVRApplicationError = sys::EVRApplicationError_VRApplicationError_None;

static APPLICATIONS: LazyLock<Box<sys::VR_IVRApplications_FnTable>> = LazyLock::new(|| {
    let mut t: Box<sys::VR_IVRApplications_FnTable> = empty();
    t.IsApplicationInstalled = Some(installed);
    t.IdentifyApplication = Some(identify);
    t.GetApplicationAutoLaunch = Some(auto_launch);
    t.SetApplicationAutoLaunch = Some(set_auto_launch);
    t.AddApplicationManifest = Some(add_manifest);
    t.GetCurrentSceneProcessId = Some(scene_process);
    t
});

unsafe extern "C" fn installed(_: *mut c_char) -> bool {
    on("installed")
}

unsafe extern "C" fn identify(process: u32, key: *mut c_char) -> sys::EVRApplicationError {
    call(format!("IdentifyApplication {process} {}", unsafe {
        text(key)
    }));
    APPLICATION_OK
}

unsafe extern "C" fn auto_launch(_: *mut c_char) -> bool {
    on("auto_launch")
}

unsafe extern "C" fn set_auto_launch(key: *mut c_char, on: bool) -> sys::EVRApplicationError {
    call(format!("SetApplicationAutoLaunch {} {on}", unsafe {
        text(key)
    }));
    APPLICATION_OK
}

unsafe extern "C" fn add_manifest(path: *mut c_char, temporary: bool) -> sys::EVRApplicationError {
    let json = std::fs::read_to_string(unsafe { text(path) }).unwrap();
    let overlay = json.contains(r#""is_dashboard_overlay": true"#);
    call(format!(
        "AddApplicationManifest temporary={temporary} overlay={overlay}"
    ));
    APPLICATION_OK
}

unsafe extern "C" fn scene_process() -> u32 {
    value("scene").unwrap_or_default() as u32
}

// --- IVRSettings ---

static SETTINGS: LazyLock<Box<sys::VR_IVRSettings_FnTable>> = LazyLock::new(|| {
    let mut t: Box<sys::VR_IVRSettings_FnTable> = empty();
    t.GetBool = Some(get_bool);
    t.SetBool = Some(set_bool);
    t.RemoveKeyInSection = Some(remove_key);
    t
});

unsafe fn setting(section: *mut c_char, key: *mut c_char) -> String {
    unsafe { format!("{}/{}", text(section), text(key)) }
}

unsafe extern "C" fn get_bool(
    section: *mut c_char,
    key: *mut c_char,
    error: *mut sys::EVRSettingsError,
) -> bool {
    let value = value(&unsafe { setting(section, key) });
    unsafe {
        *error = match value {
            Some(_) => sys::EVRSettingsError_VRSettingsError_None,
            None => sys::EVRSettingsError_VRSettingsError_UnsetSettingHasNoDefault,
        }
    };
    value.is_some_and(|v| v != 0.0)
}

unsafe extern "C" fn set_bool(
    section: *mut c_char,
    key: *mut c_char,
    on: bool,
    error: *mut sys::EVRSettingsError,
) {
    let name = unsafe { setting(section, key) };
    let mut state = state();
    state.calls.push(format!("SetBool {name} {on}"));
    state.values.insert(name, f32::from(u8::from(on)));
    unsafe { *error = sys::EVRSettingsError_VRSettingsError_None };
}

unsafe extern "C" fn remove_key(
    section: *mut c_char,
    key: *mut c_char,
    error: *mut sys::EVRSettingsError,
) {
    let name = unsafe { setting(section, key) };
    let mut state = state();
    state.calls.push(format!("RemoveKeyInSection {name}"));
    state.values.remove(&name);
    unsafe { *error = sys::EVRSettingsError_VRSettingsError_None };
}

// --- IVRInput ---

const INPUT_OK: sys::EVRInputError = sys::EVRInputError_VRInputError_None;
/// コントローラーの本体から見たレーザーの出口（`/pose/tip`）。
const TIP: [f32; 3] = [0.0, 0.0, -0.1];

static INPUT: LazyLock<Box<sys::VR_IVRInput_FnTable>> = LazyLock::new(|| {
    let mut t: Box<sys::VR_IVRInput_FnTable> = empty();
    t.SetActionManifestPath = Some(set_manifest);
    t.GetActionSetHandle = Some(handle);
    t.GetActionHandle = Some(handle);
    t.GetInputSourceHandle = Some(handle);
    t.UpdateActionState = Some(update_actions);
    t.GetDigitalActionData = Some(digital);
    t.GetAnalogActionData = Some(analog);
    t.GetPoseActionDataRelativeToNow = Some(action_pose);
    t.GetOriginTrackedDeviceInfo = Some(origin);
    t
});

unsafe extern "C" fn set_manifest(path: *mut c_char) -> sys::EVRInputError {
    let exists = std::path::Path::new(&unsafe { text(path) }).is_file();
    call(format!("SetActionManifestPath exists={exists}"));
    INPUT_OK
}

unsafe extern "C" fn handle(name: *mut c_char, out: *mut u64) -> sys::EVRInputError {
    let name = unsafe { text(name) };
    let mut state = state();
    state.handles.push(name);
    unsafe { *out = state.handles.len() as u64 };
    INPUT_OK
}

/// ハンドルの名前の末尾（`select`、`left` など）。0は空。
fn name(handle: u64) -> String {
    let state = state();
    let name = (handle as usize).checked_sub(1).map(|i| &state.handles[i]);
    name.map_or(String::new(), |n| n.rsplit('/').next().unwrap().to_owned())
}

/// 手ごとのセットの優先度を記録する（変わったときだけ）。
unsafe extern "C" fn update_actions(
    sets: *mut sys::VRActiveActionSet_t,
    size: u32,
    count: u32,
) -> sys::EVRInputError {
    assert_eq!(size as usize, size_of::<sys::VRActiveActionSet_t>());
    let sets = unsafe { std::slice::from_raw_parts(sets, count as usize) };
    let blocked: Vec<String> = sets
        .iter()
        .filter(|s| s.nPriority == sys::k_nActionSetOverlayGlobalPriorityMax)
        .map(|s| name(s.ulRestrictedToDevice))
        .collect();
    let bits = ["left", "right"].map(|hand| blocked.iter().any(|b| b == hand));
    let bits = f32::from(u8::from(bits[0]) + 2 * u8::from(bits[1]));
    if value("blocked").unwrap_or_default() != bits {
        call(format!("UpdateActionState blocked={blocked:?}"));
        state().values.insert("blocked".into(), bits);
    }
    INPUT_OK
}

/// `<アクション>_<手>` を設定された手だけが押している。
unsafe extern "C" fn digital(
    action: u64,
    out: *mut sys::InputDigitalActionData_t,
    _: u32,
    source: u64,
) -> sys::EVRInputError {
    let pressed = on(&format!("{}_{}", name(action), name(source)));
    let out = unsafe { &mut *out };
    (out.bActive, out.bState, out.bChanged) = (true, pressed, pressed);
    INPUT_OK
}

unsafe extern "C" fn analog(
    action: u64,
    out: *mut sys::InputAnalogActionData_t,
    _: u32,
    source: u64,
) -> sys::EVRInputError {
    let out = unsafe { &mut *out };
    out.bActive = true;
    out.x = value(&format!("{}_{}", name(action), name(source))).unwrap_or_default();
    INPUT_OK
}

/// 両手の `aim` だけが取れる。`hands_lost` を設定されたら取れない。骨格は無い。
unsafe extern "C" fn action_pose(
    action: u64,
    _: sys::ETrackingUniverseOrigin,
    _: f32,
    out: *mut sys::InputPoseActionData_t,
    _: u32,
    source: u64,
) -> sys::EVRInputError {
    let device = match name(source).as_str() {
        "left" => 1,
        "right" => 2,
        _ => return INPUT_OK,
    };
    if name(action) != "aim" || on("hands_lost") {
        return INPUT_OK;
    }
    let [x, y, z] = DEVICES[device];
    let out = unsafe { &mut *out };
    (out.bActive, out.activeOrigin) = (true, device as u64);
    out.pose.bPoseIsValid = true;
    out.pose.bDeviceIsConnected = true;
    out.pose.mDeviceToAbsoluteTracking = at([x + TIP[0], y + TIP[1], z + TIP[2]]);
    INPUT_OK
}

/// 入力元は、[`action_pose`] が返したデバイスの番号。
unsafe extern "C" fn origin(
    origin: u64,
    out: *mut sys::InputOriginInfo_t,
    _: u32,
) -> sys::EVRInputError {
    unsafe { (*out).trackedDeviceIndex = origin as u32 };
    INPUT_OK
}
