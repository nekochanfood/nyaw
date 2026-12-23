//! OpenVR (SteamVR) バックエンド: オーバーレイは `IVROverlay`、入力は SteamVR Input（`IVRInput`、[`input`]）。
//! C++ の vtable ではなく C API の関数表（`FnTable:IVRSystem_022` 等）を通して呼ぶ。

use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString, c_char, c_void};
use std::mem::{MaybeUninit, size_of};
use std::time::{Duration, Instant};

use ash::vk::{self, Handle};
use glam::Mat3;
use openvr_bindings as sys;

mod app;
mod bindings;
mod client;
mod input;
#[cfg(windows)]
mod mirror;

use app::App;
use client::Client;
pub use client::runtime_path;
use input::{HandActions, Input};

use crate::gpu::{self, Gpu, vk_err};
use crate::{
    Battery, Device, DeviceNames, Frame, Hand, OverlayId, Pose, Quat, RawController, Runtime, Vec3,
    VrBackend, VrError,
};

pub(crate) fn available() -> bool {
    os::openvr_paths_file().is_some()
}

pub(crate) fn connect() -> Result<Box<dyn VrBackend>, VrError> {
    let client = Client::init(sys::EVRApplicationType_VRApplication_Overlay)?;
    let system = client.interface(sys::IVRSystem_Version)?;
    let compositor = client.interface(sys::IVRCompositor_Version)?;
    // アプリの登録は SteamVR Input の manifest より前に行う（バインドがそのアプリに紐付く）。
    let app = client
        .interface(sys::IVRApplications_Version)
        .inspect_err(|e| logger::warn!("SteamVR applications unavailable", error = e))
        .ok()
        .map(App::init);
    // manifest の登録は最初の PollNextEvent より前でなければならない。
    let input = Input::init(client.interface(sys::IVRInput_Version)?)
        .inspect_err(|e| {
            logger::warn!(
                "SteamVR Input unavailable, running without controllers",
                error = e
            )
        })
        .ok();
    Ok(Box::new(OpenVrBackend {
        system,
        compositor,
        #[cfg(windows)]
        mirror: None,
        input,
        app,
        overlay: client.interface(sys::IVROverlay_Version)?,
        textures: HashMap::new(),
        devices: HashMap::new(),
        tips: HashMap::new(),
        relative: HashMap::new(),
        fixed: HashMap::new(),
        shown: HashSet::new(),
        dashboard: false,
        capturing: false,
        block_input: false,
        settings: client
            .interface(sys::IVRSettings_Version)
            .inspect_err(|e| logger::warn!("SteamVR settings unavailable", error = e))
            .ok(),
        restore_global_priority: None,
        batteries: (None, Vec::new()),
        gpu: create_gpu(unsafe { &*system }, unsafe { &*compositor })?,
        client,
    }))
}

/// SteamVR が要求する拡張を有効にし、HMD が接続されている GPU で Vulkan デバイスを作成する。
fn create_gpu(
    system: &sys::VR_IVRSystem_FnTable,
    compositor: &sys::VR_IVRCompositor_FnTable,
) -> Result<Gpu, VrError> {
    let entry = gpu::entry()?;
    let mut buf = [0 as c_char; 4096];
    unsafe {
        f(compositor.GetVulkanInstanceExtensionsRequired)(buf.as_mut_ptr(), buf.len() as u32)
    };
    let instance = gpu::create_instance(
        &entry,
        &gpu::extension_names(&gpu::c_buf_to_string(&buf)),
        |info| {
            unsafe { entry.create_instance(info, None) }
                .map(|i| i.handle())
                .map_err(vk_err("vkCreateInstance"))
        },
    )?;
    let mut physical = 0u64;
    unsafe {
        f(system.GetOutputDevice)(
            &mut physical,
            sys::ETextureType_TextureType_Vulkan,
            instance.handle().as_raw() as *mut sys::VkInstance_T,
        )
    };
    let physical = match physical {
        // 不明の場合は最初の GPU を使用する。
        0 => *unsafe { instance.enumerate_physical_devices() }
            .map_err(vk_err("vkEnumeratePhysicalDevices"))?
            .first()
            .ok_or_else(|| VrError::Runtime("Vulkan: no GPU".into()))?,
        raw => vk::PhysicalDevice::from_raw(raw),
    };
    unsafe {
        f(compositor.GetVulkanDeviceExtensionsRequired)(
            physical.as_raw() as *mut sys::VkPhysicalDevice_T,
            buf.as_mut_ptr(),
            buf.len() as u32,
        )
    };
    let extensions = gpu::extension_names(&gpu::c_buf_to_string(&buf));
    gpu::create_device(entry, instance, physical, &extensions, |instance, info| {
        unsafe { instance.create_device(physical, info, None) }
            .map(|d| d.handle())
            .map_err(vk_err("vkCreateDevice"))
    })
}

/// 関数表の各項目は `Option<fn>`。ランタイムが設定していなければ ABI の不一致のためパニックする。
fn f<T>(func: Option<T>) -> T {
    func.expect("OpenVR function table is missing a function")
}

const MAX_DEVICES: usize = sys::k_unMaxTrackedDeviceCount as usize;

/// オーバーレイ 1 枚あたりのイメージ数。コンポジタが読み取り中のイメージへの書き込みを避けるため順番に使用する。
// ponytail: 3 枚あれば足りる想定。絵がちらつく・崩れるなら増やすか、送ったイメージの使用完了を待つ。
const RING: usize = 3;

/// 電池を再読み取りする間隔。残量は緩やかにしか変化しないため、毎フレームは読み取らない。
const BATTERY_INTERVAL: Duration = Duration::from_secs(5);

struct Textures {
    width: u32,
    height: u32,
    images: Vec<gpu::Image>,
    next: usize,
}

pub(crate) struct OpenVrBackend {
    system: *const sys::VR_IVRSystem_FnTable,
    /// 合成の絵（[`VrBackend::mirror`]）を読むための関数表。
    compositor: *const sys::VR_IVRCompositor_FnTable,
    /// 合成の絵を写す D3D11 のデバイス（Windows。初めて読むときに作る）。
    #[cfg(windows)]
    mirror: Option<mirror::Mirror>,
    /// 利用不可であれば（manifest を登録できない等）コントローラは無し。
    input: Option<Input>,
    /// SteamVR のアプリとしての登録と自動起動（[`VrBackend::auto_launch`]）。
    app: Option<App>,
    overlay: *const sys::VR_IVROverlay_FnTable,
    textures: HashMap<u64, Textures>,
    /// 最後の poll で見えていたデバイスの番号と、その生の姿勢から [`Frame::pose`] の姿勢への相対姿勢
    /// （コントローラは `/pose/tip`）。相対配置をランタイムに任せるため。
    devices: HashMap<Device, (u32, Pose)>,
    /// デバイスの番号 → 入力のアクションで最後に分かった、本体から見た tip（[`role_device`]）。
    tips: HashMap<u32, Pose>,
    /// ランタイムに相対配置を委任したオーバーレイ → 最後に送信した（デバイスの番号, デバイスから見た姿勢）。相対配置は毎 tick
    /// 再要求されるため、変更時のみ送信する（同じ取り付け先でも、持ち替えで裏のデバイスが入れ替わると番号が変わる）。
    relative: HashMap<u64, (u32, Pose)>,
    /// 高さを固定したオーバーレイの（幅, 高さ）（m）。OpenVR は高さを縦横比で決めるので、テクセルの縦横比で合わせる。
    fixed: HashMap<u64, (f32, f32)>,
    /// アプリが表示したいオーバーレイ。SteamVR のダッシュボード表示中は、これらも非表示にする。
    shown: HashSet<u64>,
    /// 最後の poll で SteamVR のダッシュボードが表示されていたか。
    dashboard: bool,
    capturing: bool,
    /// シーンのアプリ（ゲーム）への入力をブロック中（[`VrBackend::block_app_input`]）。
    block_input: bool,
    /// SteamVR の設定（入力ブロック機能を有効化する）。使用後は `None` にして、以降は変更しない。
    settings: Option<*const sys::VR_IVRSettings_FnTable>,
    /// この接続で設定を有効化した場合のみ、終了時に元の値へ復元する。
    restore_global_priority: Option<(*const sys::VR_IVRSettings_FnTable, bool)>,
    /// 最後に電池を読み取った時刻と、その結果（[`BATTERY_INTERVAL`] ごとに再読み取りする）。
    batteries: (Option<Instant>, Vec<Battery>),
    gpu: Gpu,
    /// SteamVR との接続。関数表の持ち主なので最後に破棄する。
    client: Client,
}

impl OpenVrBackend {
    fn system(&self) -> &sys::VR_IVRSystem_FnTable {
        unsafe { &*self.system }
    }

    fn hmd_float(&self, prop: sys::ETrackedDeviceProperty) -> f32 {
        let mut err = Default::default();
        unsafe {
            f(self.system().GetFloatTrackedDeviceProperty)(
                sys::k_unTrackedDeviceIndex_Hmd as _,
                prop,
                &mut err,
            )
        }
    }

    /// 次の vsync まで待機し、このフレームで送信する姿勢が表示されるまでの秒数（姿勢の予測に使用する）を返す。
    /// オーバーレイアプリは WaitGetPoses でフレームを進められないので、直前の vsync からの経過時間と
    /// 表示周波数から残りを計算して眠る。
    /// 経過時間が 1 フレームを超えて返るドライバ（Quest 系で実測）があるので、周期で割った余りを使う。
    /// そうしないと待たずに空回りし、毎回全パネルを描き直してフレームレートを落とす。
    fn wait_vsync(&self) -> f32 {
        let hz = self.hmd_float(sys::ETrackedDeviceProperty_Prop_DisplayFrequency_Float);
        let (mut since, mut counter) = (0.0f32, Default::default());
        let synced = unsafe { f(self.system().GetTimeSinceLastVsync)(&mut since, &mut counter) };
        let photons =
            self.hmd_float(sys::ETrackedDeviceProperty_Prop_SecondsFromVsyncToPhotons_Float);
        let (left, predict) = vsync_timing(hz, synced.then_some(since), photons);
        std::thread::sleep(std::time::Duration::from_secs_f32(left));
        predict
    }

    /// 高さを固定したオーバーレイの見た目の高さを、テクセルの縦横比（横 / 縦）で合わせる。
    /// 表示の高さ = 幅 × テクスチャの高さ / テクスチャの幅 / テクセルの縦横比。
    fn apply_height(&self, id: u64) {
        let (Some(&(w, h)), Some(t)) = (self.fixed.get(&id), self.textures.get(&id)) else {
            return;
        };
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let aspect = t.height as f32 * w / (t.width as f32 * h);
        let e = unsafe { f(self.overlay().SetOverlayTexelAspect)(id, aspect) };
        log(check("SetOverlayTexelAspect", e));
    }

    /// 見えているデバイスのうち、電池を申告しているものの残量（順は決まらない）。
    fn read_batteries(&self, devices: &HashMap<Device, (u32, Pose)>) -> Vec<Battery> {
        let s = self.system();
        let flag = |index, prop| {
            let mut err = Default::default();
            unsafe { f(s.GetBoolTrackedDeviceProperty)(index, prop, &mut err) }
        };
        devices
            .iter()
            .filter(|&(_, &(index, _))| {
                flag(
                    index,
                    sys::ETrackedDeviceProperty_Prop_DeviceProvidesBatteryStatus_Bool,
                )
            })
            .map(|(device, &(index, _))| {
                let mut err = Default::default();
                let level = unsafe {
                    f(s.GetFloatTrackedDeviceProperty)(
                        index,
                        sys::ETrackedDeviceProperty_Prop_DeviceBatteryPercentage_Float,
                        &mut err,
                    )
                };
                Battery {
                    device: device.clone(),
                    level: level.clamp(0.0, 1.0),
                    charging: flag(
                        index,
                        sys::ETrackedDeviceProperty_Prop_DeviceIsCharging_Bool,
                    ),
                }
            })
            .collect()
    }

    fn overlay(&self) -> &sys::VR_IVROverlay_FnTable {
        unsafe { &*self.overlay }
    }

    fn string_property(&self, device: u32, prop: sys::ETrackedDeviceProperty) -> String {
        let mut buf = [0 as c_char; 256];
        let mut err = Default::default();
        unsafe {
            f(self.system().GetStringTrackedDeviceProperty)(
                device,
                prop,
                buf.as_mut_ptr(),
                buf.len() as u32,
                &mut err,
            );
            CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
        }
    }

    fn attach(&self, id: u64, index: u32, offset: Pose) -> Result<(), VrError> {
        let mut m = sys::HmdMatrix34_t {
            m: matrix_from(offset),
        };
        let e = unsafe {
            f(self.overlay().SetOverlayTransformTrackedDeviceRelative)(id, index, &mut m)
        };
        check("SetOverlayTransformTrackedDeviceRelative", e)
    }

    fn place_absolute(&self, id: u64, pose: Pose) {
        let mut m = sys::HmdMatrix34_t {
            m: matrix_from(pose),
        };
        let e = unsafe {
            f(self.overlay().SetOverlayTransformAbsolute)(
                id,
                sys::ETrackingUniverseOrigin_TrackingUniverseStanding,
                &mut m,
            )
        };
        log(check("SetOverlayTransformAbsolute", e));
    }

    /// `id` を、今の状態に合わせて出すか隠す。ランタイムが受け付けなければ `false`。
    fn apply_visible(&self, id: u64) -> bool {
        let o = self.overlay();
        let e = unsafe {
            if self.shown.contains(&id) && !self.dashboard && !self.capturing {
                f(o.ShowOverlay)(id)
            } else {
                f(o.HideOverlay)(id)
            }
        };
        log(check("ShowOverlay / HideOverlay", e))
    }

    fn release(&mut self, id: u64) {
        if let Some(old) = self.textures.remove(&id) {
            self.gpu.wait_idle();
            for image in old.images {
                self.gpu.destroy_image(image);
            }
        }
    }

    fn submit(&mut self, id: u64, width: u32, height: u32, rgba: &[u8]) -> Result<(), VrError> {
        self.submit_with(id, width, height, |gpu, image| {
            gpu.upload(
                image,
                width,
                height,
                rgba,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
            )
        })
    }

    /// `write` がリングの次のイメージを書き、そのイメージをオーバーレイのテクスチャにする。
    fn submit_with(
        &mut self,
        id: u64,
        width: u32,
        height: u32,
        write: impl FnOnce(&mut Gpu, vk::Image) -> Result<(), VrError>,
    ) -> Result<(), VrError> {
        let mut replacement = if self
            .textures
            .get(&id)
            .is_none_or(|t| (t.width, t.height) != (width, height))
        {
            let usage = vk::ImageUsageFlags::TRANSFER_DST
                | vk::ImageUsageFlags::TRANSFER_SRC
                | vk::ImageUsageFlags::SAMPLED;
            let images = create_ring(
                || self.gpu.create_image(width, height, usage),
                |image| self.gpu.destroy_image(image),
            )?;
            Some(Textures {
                width,
                height,
                images,
                next: 0,
            })
        } else {
            None
        };
        let t = replacement
            .as_mut()
            .unwrap_or_else(|| self.textures.get_mut(&id).unwrap());
        let image = t.images[t.next].image;
        t.next = (t.next + 1) % RING;
        // SteamVR は Vulkan のテクスチャを TRANSFER_SRC_OPTIMAL で受け取る。
        let result = (|| {
            write(&mut self.gpu, image)?;
            let g = &self.gpu;
            let mut data = sys::VRVulkanTextureData_t {
                m_nImage: image.as_raw(),
                m_pDevice: g.device.handle().as_raw() as *mut _,
                m_pPhysicalDevice: g.physical.as_raw() as *mut _,
                m_pInstance: g.instance.handle().as_raw() as *mut _,
                m_pQueue: g.queue.as_raw() as *mut _,
                m_nQueueFamilyIndex: g.queue_family,
                m_nWidth: width,
                m_nHeight: height,
                m_nFormat: gpu::FORMAT.as_raw() as u32,
                m_nSampleCount: 1,
            };
            let mut texture = sys::Texture_t {
                handle: &mut data as *mut _ as *mut c_void,
                eType: sys::ETextureType_TextureType_Vulkan,
                eColorSpace: sys::EColorSpace_ColorSpace_Auto,
            };
            check("SetOverlayTexture", unsafe {
                f(self.overlay().SetOverlayTexture)(id, &mut texture)
            })
        })();
        if let Some(new) = replacement {
            if result.is_ok() {
                if let Some(old) = self.textures.insert(id, new) {
                    old.images
                        .into_iter()
                        .for_each(|image| self.gpu.retire(image));
                }
            } else {
                self.gpu.wait_idle();
                for image in new.images {
                    self.gpu.destroy_image(image);
                }
            }
        }
        result
    }
}

/// HMD の表示周波数として受け付ける範囲（Hz）。
const MIN_DISPLAY_HZ: f32 = 10.0;
const MAX_DISPLAY_HZ: f32 = 1000.0;

/// 次の vsync までの待機秒数と、このフレームで送出する姿勢が表示されるまでの秒数（姿勢の予測に使用する）。
/// `hz` は表示周波数、`since` は直前の vsync からの経過秒数（取得できなければ `None`）、`photons` は vsync から表示までの秒数。
/// ドライバによっては表示周波数として範囲外の値を返す（Linux の null ドライバで実測）。そのような値は使わず、周波数は 90Hz、
/// 待機は 1 周期、表示までの遅れは 0 とみなす。
fn vsync_timing(hz: f32, since: Option<f32>, photons: f32) -> (f32, f32) {
    // ponytail: 周波数を取得できない場合は 90Hz とみなす。
    let period = if (MIN_DISPLAY_HZ..=MAX_DISPLAY_HZ).contains(&hz) {
        1.0 / hz
    } else {
        1.0 / 90.0
    };
    let left = since
        .filter(|s| s.is_finite())
        .map(|s| period - s.rem_euclid(period))
        .filter(|left| *left > 0.0 && *left <= period)
        .unwrap_or(period);
    // ここから描画して送出した画像は、コンポジタの次のフレームで表示される。
    let photons = if (0.0..=1.0).contains(&photons) {
        photons
    } else {
        0.0
    };
    (left, period + photons)
}

fn create_ring<T, E>(
    mut create: impl FnMut() -> Result<T, E>,
    mut destroy: impl FnMut(T),
) -> Result<Vec<T>, E> {
    let mut images = Vec::with_capacity(RING);
    for _ in 0..RING {
        match create() {
            Ok(image) => images.push(image),
            Err(e) => {
                for image in images {
                    destroy(image);
                }
                return Err(e);
            }
        }
    }
    Ok(images)
}

impl Drop for OpenVrBackend {
    fn drop(&mut self) {
        if let Some((settings, was_set)) = self.restore_global_priority.take() {
            restore_global_action_set_priority(unsafe { &*settings }, was_set);
        }
        for id in self.textures.keys().copied().collect::<Vec<_>>() {
            self.release(id);
        }
        self.prepare_mirror(false);
        self.client.shutdown();
        // この後、フィールドの gpu が Vulkan のデバイスを破棄する。
    }
}

impl VrBackend for OpenVrBackend {
    fn runtime(&self) -> Runtime {
        Runtime::OpenVr
    }

    fn eye_view(&self, eye: crate::Eye) -> Option<crate::EyeView> {
        let e = match eye {
            crate::Eye::Left => sys::EVREye_Eye_Left,
            crate::Eye::Right => sys::EVREye_Eye_Right,
        };
        let to_head = pose_from(&unsafe { f(self.system().GetEyeToHeadTransform)(e) }.m);
        let (mut l, mut r, mut t, mut b) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        unsafe { f(self.system().GetProjectionRaw)(e, &mut l, &mut r, &mut t, &mut b) };
        // OpenVR Driver API: pfTop は下端 (-Y)、pfBottom は上端 (+Y)。
        let (up, down) = (b, t);
        let valid = l < r && down < up;
        valid.then_some(crate::EyeView {
            to_head,
            left: l,
            right: r,
            up,
            down,
        })
    }

    #[cfg(windows)]
    fn prepare_mirror(&mut self, active: bool) {
        if active && self.mirror.is_none() {
            self.mirror = mirror::Mirror::new(self.system()).ok();
        }
        if let Some(m) = &mut self.mirror {
            m.prepare(unsafe { &*self.compositor }, active);
        }
    }

    fn hide_for_capture(&mut self, hide: bool) {
        if self.capturing != hide {
            self.capturing = hide;
            for &id in &self.shown {
                self.apply_visible(id);
            }
        }
    }

    fn can_mirror(&self) -> bool {
        cfg!(windows)
    }

    fn mirror(
        &mut self,
        eye: crate::Eye,
        region: [f32; 4],
    ) -> Result<(crate::MirrorImage, [f32; 4]), String> {
        self.begin_mirror(eye, region)?()
    }

    fn begin_mirror(
        &mut self,
        eye: crate::Eye,
        region: [f32; 4],
    ) -> Result<crate::MirrorRead, String> {
        let e = match eye {
            crate::Eye::Left => sys::EVREye_Eye_Left,
            crate::Eye::Right => sys::EVREye_Eye_Right,
        };
        #[cfg(windows)]
        {
            let compositor = unsafe { &*self.compositor };
            if self.mirror.is_none() {
                self.mirror = Some(mirror::Mirror::new(self.system())?);
            }
            let m = self.mirror.as_mut().expect("created above");
            m.read(compositor, e, region)
        }
        #[cfg(not(windows))]
        {
            let _ = (e, region, self.compositor);
            Err("reading the composed image needs Windows (SteamVR offers only OpenGL here)".into())
        }
    }

    fn fov(&self) -> Option<crate::Fov> {
        let eye = |e| {
            let (mut l, mut r, mut t, mut b) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            unsafe { f(self.system().GetProjectionRaw)(e, &mut l, &mut r, &mut t, &mut b) };
            // 正接で返る。上下はランタイムによって符号の向きが違うので、狭い方を上下の両方に使う。
            let v = t.abs().min(b.abs()).atan();
            crate::Fov {
                left: l.abs().atan(),
                right: r.abs().atan(),
                up: v,
                down: v,
            }
        };
        let fov = eye(sys::EVREye_Eye_Left).overlap(eye(sys::EVREye_Eye_Right));
        fov.valid().then_some(fov)
    }

    fn poll(&mut self) -> Frame {
        let predict = self.wait_vsync();
        // 読み終えた取り込みのバッファを、次の画像を待たずに表示サーバーへ返す。
        self.gpu.collect();
        let s = self.system();
        let mut quit = false;
        let mut event = MaybeUninit::<sys::VREvent_t>::zeroed();
        while unsafe { f(s.PollNextEvent)(event.as_mut_ptr(), size_of::<sys::VREvent_t>() as u32) }
        {
            quit |= unsafe { event.assume_init_ref() }.eventType == sys::EVREventType_VREvent_Quit;
        }
        let dashboard = unsafe { f(self.overlay().IsDashboardVisible)() };
        if dashboard != self.dashboard {
            self.dashboard = dashboard;
            for &id in &self.shown {
                self.apply_visible(id);
            }
        }
        // 関数表（`s`）が self を借りている間も書き足せるよう、手元に出しておく（最後に戻す）。
        let mut tips = std::mem::take(&mut self.tips);
        let s = self.system();

        let mut poses: [sys::TrackedDevicePose_t; MAX_DEVICES] =
            unsafe { MaybeUninit::zeroed().assume_init() };
        // 表示される時刻の姿勢を予測させる（0 だと今の姿勢で、表示時には 1〜2 フレーム遅れて見える）。
        unsafe {
            f(s.GetDeviceToAbsoluteTrackingPose)(
                sys::ETrackingUniverseOrigin_TrackingUniverseStanding,
                predict,
                poses.as_mut_ptr(),
                MAX_DEVICES as u32,
            )
        };

        let mut frame = Frame {
            quit,
            ..Frame::default()
        };
        let mut devices = HashMap::new();
        let hmd = &poses[sys::k_unTrackedDeviceIndex_Hmd as usize];
        frame.hmd_lost = !hmd.bPoseIsValid;
        if hmd.bPoseIsValid {
            frame.hmd = pose_from(&hmd.mDeviceToAbsoluteTracking.m);
            devices.insert(
                Device::Hmd,
                (sys::k_unTrackedDeviceIndex_Hmd as _, Pose::IDENTITY),
            );
        }
        for (device, pose) in poses.iter().enumerate().skip(1) {
            let device = device as u32;
            // 切断されていても「姿勢は有効」と申告するドライバがある（standable のボディトラッキング）。
            if !pose.bPoseIsValid || !pose.bDeviceIsConnected {
                continue;
            }
            if unsafe { f(s.GetTrackedDeviceClass)(device) }
                == sys::ETrackedDeviceClass_TrackedDeviceClass_GenericTracker
            {
                let serial = self
                    .string_property(device, sys::ETrackedDeviceProperty_Prop_SerialNumber_String);
                devices.insert(Device::Tracker(serial.clone()), (device, Pose::IDENTITY));
                frame
                    .trackers
                    .push((serial, pose_from(&pose.mDeviceToAbsoluteTracking.m)))
            }
        }
        if let Some(input) = &self.input {
            // SteamVR のメニューが開いている間は奪わない（奪うとメニューを操作できない）。
            if let Err(e) = input.update(self.block_input && !self.dashboard) {
                logger::warn!("failed to sync SteamVR Input state", error = e);
            }
            for (hand, device, aim, actions) in input.hands(predict) {
                let profile = profile(&self.string_property(
                    device,
                    sys::ETrackedDeviceProperty_Prop_ControllerType_String,
                ));
                // 生の姿勢と同じ時刻の予測なので、本体から見た tip は一定。
                let raw = poses.get(device as usize).filter(|p| p.bPoseIsValid);
                if let Some(raw) = raw {
                    let tip = pose_from(&raw.mDeviceToAbsoluteTracking.m).inverse() * aim;
                    devices.insert(Device::Controller(hand), (device, tip));
                    tips.insert(device, tip);
                }
                frame.hand_devices.push((hand, aim));
                frame.controllers.push(RawController {
                    hand,
                    profile: profile.into(),
                    model: self.string_property(
                        device,
                        sys::ETrackedDeviceProperty_Prop_RenderModelName_String,
                    ),
                    // バインディングの `/pose/tip`（SteamVR が機種ごとに定義するレーザーの出口）。
                    aim,
                    inputs: inputs(profile, hand, actions),
                });
            }
            frame.hands = input.skeletons(predict);
        }
        // 入力のアクションで取れなかった手も、手の役割に割り当たっているデバイスがあれば取り付け先にする
        // （ハンドトラッキングの手のデバイスなど。ほかのオーバーレイも役割のデバイスに付けて追従している）。
        for (hand, role) in [
            (
                Hand::Left,
                sys::ETrackedControllerRole_TrackedControllerRole_LeftHand,
            ),
            (
                Hand::Right,
                sys::ETrackedControllerRole_TrackedControllerRole_RightHand,
            ),
        ] {
            if devices.contains_key(&Device::Controller(hand)) {
                continue;
            }
            let device = unsafe { f(s.GetTrackedDeviceIndexForControllerRole)(role) };
            let Some(pose) = poses
                .get(device as usize)
                .filter(|p| p.bPoseIsValid && p.bDeviceIsConnected)
            else {
                continue;
            };
            let (entry, at) =
                role_device(&tips, device, pose_from(&pose.mDeviceToAbsoluteTracking.m));
            devices.insert(Device::Controller(hand), entry);
            frame.hand_devices.push((hand, at));
        }
        if self
            .batteries
            .0
            .is_none_or(|t| t.elapsed() >= BATTERY_INTERVAL)
        {
            self.batteries = (Some(Instant::now()), self.read_batteries(&devices));
        }
        frame.batteries.clone_from(&self.batteries.1);
        self.devices = devices;
        self.tips = tips;
        frame
    }

    fn block_app_input(&mut self, block: bool) {
        self.block_input = block;
        if block
            && let Some(settings) = self.settings.take()
            && let Some(was_set) = enable_global_action_set_priority(unsafe { &*settings })
        {
            self.restore_global_priority = Some((settings, was_set));
        }
    }

    fn scene_app(&mut self) -> Option<u32> {
        self.app.as_ref().and_then(App::scene_app)
    }

    fn auto_launch(&self) -> Option<bool> {
        self.app.as_ref().map(App::auto_launch)
    }

    fn set_auto_launch(&mut self, on: bool) {
        if let Some(app) = &mut self.app {
            log(app.set_auto_launch(on));
        }
    }

    fn device_names(&mut self) -> DeviceNames {
        let model = |this: &Self, device: u32| {
            let name = this.string_property(
                device,
                sys::ETrackedDeviceProperty_Prop_RenderModelName_String,
            );
            (!name.is_empty()).then_some(name)
        };
        let mut names = DeviceNames {
            hmd: model(self, sys::k_unTrackedDeviceIndex_Hmd as _),
            controllers: Vec::new(),
        };
        let s = self.system();
        for (hand, role) in [
            (
                Hand::Left,
                sys::ETrackedControllerRole_TrackedControllerRole_LeftHand,
            ),
            (
                Hand::Right,
                sys::ETrackedControllerRole_TrackedControllerRole_RightHand,
            ),
        ] {
            let device = unsafe { f(s.GetTrackedDeviceIndexForControllerRole)(role) };
            // `k_unTrackedDeviceIndexInvalid` は `u32::MAX`。
            if device == u32::MAX {
                continue;
            }
            if let Some(name) = model(self, device) {
                names.controllers.push((hand, name));
            }
        }
        names
    }

    fn display_interval(&self) -> Option<Duration> {
        let hz = self.hmd_float(sys::ETrackedDeviceProperty_Prop_DisplayFrequency_Float);
        (hz > 0.0).then(|| Duration::from_secs_f32(1.0 / hz))
    }

    fn max_overlays(&self) -> Option<usize> {
        // ランタイム全体（ほかのアプリの分も含む）の数。実際に作れる数はこれより少ないことがある。
        Some(sys::k_unMaxOverlayCount as usize)
    }

    fn create_overlay(&mut self, key: &str, width_m: f32) -> Result<OverlayId, VrError> {
        let o = self.overlay();
        let key = CString::new(key).map_err(|e| VrError::Runtime(e.to_string()))?;
        let mut handle = 0;
        unsafe {
            check(
                "CreateOverlay",
                // 名前（ダッシュボードに出る表示名）もキーで済ませる。
                f(o.CreateOverlay)(
                    key.as_ptr().cast_mut(),
                    key.as_ptr().cast_mut(),
                    &mut handle,
                ),
            )?;
            check(
                "SetOverlayWidthInMeters",
                f(o.SetOverlayWidthInMeters)(handle, width_m),
            )?;
            // GPUI の描画は透明な背景に合成した事前乗算アルファ。
            check(
                "SetOverlayFlag",
                f(o.SetOverlayFlag)(handle, sys::VROverlayFlags_IsPremultiplied, true),
            )?;
        }
        self.shown.insert(handle);
        self.apply_visible(handle);
        // OpenVR のハンドルをそのまま ID にする。
        Ok(OverlayId(handle))
    }

    fn destroy_overlay(&mut self, id: OverlayId) {
        self.relative.remove(&id.0);
        self.shown.remove(&id.0);
        unsafe {
            let _ = f(self.overlay().DestroyOverlay)(id.0);
        }
    }

    fn set_overlay_pose(&mut self, id: OverlayId, pose: Pose) {
        self.relative.remove(&id.0);
        self.place_absolute(id.0, pose);
    }

    fn set_overlay_pose_relative(&mut self, id: OverlayId, device: &Device, offset: Pose) -> bool {
        let Some(&(index, to_pose)) = self.devices.get(device) else {
            return false;
        };
        let want = (index, to_pose * offset);
        // tip（to_pose）は毎フレームの予測から求めるので、わずかに揺れる。それだけなら送り直さない。
        let same = self.relative.get(&id.0).is_some_and(|&(i, p)| {
            i == want.0
                && p.position.abs_diff_eq(want.1.position, 1e-4)
                && p.orientation.abs_diff_eq(want.1.orientation, 1e-4)
        });
        if same {
            return true;
        }
        let ok = self.attach(id.0, want.0, want.1).is_ok();
        if ok {
            self.relative.insert(id.0, want);
        }
        ok
    }

    fn set_overlay_width(&mut self, id: OverlayId, width_m: f32) {
        let e = unsafe { f(self.overlay().SetOverlayWidthInMeters)(id.0, width_m) };
        log(check("SetOverlayWidthInMeters", e));
        if let Some(size) = self.fixed.get_mut(&id.0) {
            size.0 = width_m;
            self.apply_height(id.0);
        }
    }

    fn set_overlay_height(&mut self, id: OverlayId, height_m: f32) {
        let width = self.fixed.get(&id.0).map_or(0.0, |s| s.0);
        let width = if width > 0.0 {
            width
        } else {
            let mut w = 0.0;
            unsafe { f(self.overlay().GetOverlayWidthInMeters)(id.0, &mut w) };
            w
        };
        self.fixed.insert(id.0, (width, height_m));
        self.apply_height(id.0);
    }

    fn set_overlay_visible(&mut self, id: OverlayId, visible: bool) -> bool {
        if visible {
            self.shown.insert(id.0);
        } else {
            self.shown.remove(&id.0);
        }
        self.apply_visible(id.0)
    }

    fn set_overlay_sort(&mut self, id: OverlayId, order: u32) {
        let e = unsafe { f(self.overlay().SetOverlaySortOrder)(id.0, order) };
        log(check("SetOverlaySortOrder", e));
    }

    fn set_overlay_alpha(&mut self, id: OverlayId, alpha: f32) -> bool {
        let e = unsafe { f(self.overlay().SetOverlayAlpha)(id.0, alpha.clamp(0.0, 1.0)) };
        log(check("SetOverlayAlpha", e));
        true
    }

    fn set_overlay_tint(&mut self, id: OverlayId, brightness: f32) -> bool {
        let b = brightness.clamp(0.0, 1.0);
        let e = unsafe { f(self.overlay().SetOverlayColor)(id.0, b, b, b) };
        log(check("SetOverlayColor", e));
        true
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
        let sent = log(self.submit(id.0, width, height, rgba));
        self.apply_height(id.0);
        sent
    }

    fn import_formats(&self) -> Option<crate::ImportFormats> {
        self.gpu.import_formats()
    }

    fn submit_overlay_external(
        &mut self,
        id: OverlayId,
        image: &std::sync::Arc<crate::ExternalImage>,
    ) -> Result<(), VrError> {
        self.submit_with(id.0, image.width(), image.height(), |gpu, target| {
            gpu.convert(target, image, vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
        })?;
        self.apply_height(id.0);
        Ok(())
    }
}

/// 疎通確認用: オーバーレイが今ランタイム側で持っている画像（幅, 高さ, RGBA）を読み戻す。
/// 同じプロセスで OpenVR に接続済みであること。
pub fn overlay_image(id: OverlayId) -> Result<(u32, u32, Vec<u8>), VrError> {
    let client = Client::load()?;
    let overlay =
        unsafe { &*client.interface::<sys::VR_IVROverlay_FnTable>(sys::IVROverlay_Version)? };
    let (mut w, mut h) = (0, 0);
    // まず大きさだけ問い合わせる（バッファが小さいと ArrayTooSmall で大きさが返る）。
    unsafe { f(overlay.GetOverlayImageData)(id.0, std::ptr::null_mut(), 0, &mut w, &mut h) };
    let mut buf = vec![0u8; (w * h * 4) as usize];
    check("GetOverlayImageData", unsafe {
        f(overlay.GetOverlayImageData)(
            id.0,
            buf.as_mut_ptr() as *mut c_void,
            buf.len() as u32,
            &mut w,
            &mut h,
        )
    })?;
    Ok((w, h, buf))
}

/// 実ランタイムテスト用: 最後に設定された（幅, 不透明度, 表示）を読み戻す。
pub fn overlay_state(id: OverlayId) -> Result<(f32, f32, bool), VrError> {
    let client = Client::load()?;
    let overlay =
        unsafe { &*client.interface::<sys::VR_IVROverlay_FnTable>(sys::IVROverlay_Version)? };
    let (mut width, mut alpha) = (0.0, 0.0);
    check("GetOverlayWidthInMeters", unsafe {
        f(overlay.GetOverlayWidthInMeters)(id.0, &mut width)
    })?;
    check("GetOverlayAlpha", unsafe {
        f(overlay.GetOverlayAlpha)(id.0, &mut alpha)
    })?;
    Ok((width, alpha, unsafe { f(overlay.IsOverlayVisible)(id.0) }))
}

fn check(what: &str, e: sys::EVROverlayError) -> Result<(), VrError> {
    if e == sys::EVROverlayError_VROverlayError_None {
        Ok(())
    } else {
        Err(VrError::Runtime(format!("{what}: EVROverlayError {e}")))
    }
}

/// 戻り値でエラーを返せないメソッド用。フレームは続けたいので記録だけして、成功したかを返す。
fn log(r: Result<(), VrError>) -> bool {
    r.inspect_err(|e| logger::warn!("OpenVR call failed", error = e))
        .is_ok()
}

/// オーバーレイのアクションセットの全体優先度でゲームの入力を止める仕組みは、SteamVR の開発者向け設定
/// 「Experimental overlay input overrides」（`steamvr/globalActionSetPriority`）が有効でないと働かない。無効なら有効にする。
/// 変更できたら、元の設定項目が存在したかを返す。
fn enable_global_action_set_priority(settings: &sys::VR_IVRSettings_FnTable) -> Option<bool> {
    let section = c"steamvr".as_ptr() as *mut c_char;
    let key = c"globalActionSetPriority".as_ptr() as *mut c_char;
    let mut err = sys::EVRSettingsError_VRSettingsError_None;
    let enabled = unsafe { f(settings.GetBool)(section, key, &mut err) };
    let was_set = match err {
        sys::EVRSettingsError_VRSettingsError_None => true,
        sys::EVRSettingsError_VRSettingsError_UnsetSettingHasNoDefault => false,
        _ => {
            logger::warn!("cannot read SteamVR's overlay input overrides", error = err);
            return None;
        }
    };
    if enabled {
        return None;
    }
    let mut err = sys::EVRSettingsError_VRSettingsError_None;
    unsafe { f(settings.SetBool)(section, key, true, &mut err) };
    if err == sys::EVRSettingsError_VRSettingsError_None {
        logger::info!(
            "enabled SteamVR's experimental overlay input overrides to block game input while the dashboard is open or a panel is pointed at"
        );
        Some(was_set)
    } else {
        logger::warn!(
            "cannot enable SteamVR's overlay input overrides",
            error = err
        );
        None
    }
}

fn restore_global_action_set_priority(settings: &sys::VR_IVRSettings_FnTable, was_set: bool) {
    let section = c"steamvr".as_ptr() as *mut c_char;
    let key = c"globalActionSetPriority".as_ptr() as *mut c_char;
    let mut err = sys::EVRSettingsError_VRSettingsError_None;
    if was_set {
        unsafe { f(settings.SetBool)(section, key, false, &mut err) };
    } else {
        unsafe { f(settings.RemoveKeyInSection)(section, key, &mut err) };
    }
    if err != sys::EVRSettingsError_VRSettingsError_None {
        logger::warn!(
            "cannot restore SteamVR's overlay input overrides",
            error = err
        );
    }
}

/// `Prop_ControllerType_String` を OpenXR のインタラクションプロファイル名に翻訳する。
fn profile(controller_type: &str) -> &'static str {
    match controller_type {
        "knuckles" => "valve/index_controller",
        "oculus_touch" => "oculus/touch_controller",
        "vive_controller" => "htc/vive_controller",
        // OpenXR に無いので独自の名前（入力層の `FRAME_PROFILE`）。
        "frame_controller" => "valve/frame_controller",
        _ => "khr/simple_controller",
    }
}

/// SteamVR Input のアクションを、入力層が機種ごとに引く OpenXR の入力名で表す。
fn inputs(profile: &str, hand: Hand, a: HandActions) -> Vec<(String, f32)> {
    let on = |b: bool| if b { 1.0 } else { 0.0 };
    // Index のメニューは B ボタン、Steam Frame は左の十字キーの上と右の B。他の機種の表では menu/click で引く。
    let menu = match (profile, hand) {
        ("valve/index_controller", _) | ("valve/frame_controller", Hand::Right) => "b/click",
        ("valve/frame_controller", Hand::Left) => "dpad_up/click",
        _ => "menu/click",
    };
    let (middle, right) = match hand {
        Hand::Left => ("y/touch", "x/touch"),
        Hand::Right => ("b/touch", "a/touch"),
    };
    [
        ("select/click", on(a.select)),
        ("trigger/value", a.trigger),
        (menu, on(a.menu)),
        (middle, on(a.middle_touch)),
        (right, on(a.right_touch)),
        (crate::DOUBLE_PRESS_INPUT, on(a.shortcut)),
        (crate::SHORTCUT_HOLD_INPUT, on(a.shortcut_hold)),
        ("thumbstick/x", a.scroll.x),
        ("thumbstick/y", a.scroll.y),
        ("trackpad/x", a.scroll.x),
        ("trackpad/y", a.scroll.y),
        (crate::RESIZE_INPUT, a.resize),
    ]
    .into_iter()
    // 握りのアクションが非アクティブなら出さない（放したのと区別できるように）。
    .chain((a.grab.into_iter()).flat_map(|g| [("squeeze/value", on(g)), ("squeeze/click", on(g))]))
    .map(|(n, v)| (n.to_owned(), v))
    .collect()
}

/// 入力のアクションで取れなかった手の、役割のデバイス `device`（生の姿勢 `raw`）を取り付け先にするときの
/// （[`OpenVrBackend::devices`] に入れる値, [`Frame::hand_devices`] の姿勢）。前に入力のアクションで tip が分かっていれば
/// それを使う。ダッシュボードの出し入れで入力の優先度を切り替えたフレームはアクションが一瞬取れないことがあり、本体そのものに
/// 付け直すと、手首の時計が tip と本体の差だけ一瞬ずれていた。分かっていなければ本体そのもの（ハンドトラッキングの手のデバイスなど）。
fn role_device(tips: &HashMap<u32, Pose>, device: u32, raw: Pose) -> ((u32, Pose), Pose) {
    let tip = tips.get(&device).copied().unwrap_or(Pose::IDENTITY);
    ((device, tip), raw * tip)
}

/// `HmdMatrix34_t`（行優先の 3x4。左 3 列が回転、右端の列が平行移動）から姿勢へ。
fn pose_from(m: &[[f32; 4]; 3]) -> Pose {
    let col = |c: usize| Vec3::new(m[0][c], m[1][c], m[2][c]);
    let rotation = Mat3::from_cols(col(0), col(1), col(2));
    Pose::new(col(3), Quat::from_mat3(&rotation).normalize())
}

fn matrix_from(pose: Pose) -> [[f32; 4]; 3] {
    let r = Mat3::from_quat(pose.orientation);
    let p = pose.position;
    std::array::from_fn(|row| {
        let r = r.row(row);
        [r.x, r.y, r.z, p[row]]
    })
}

#[cfg(test)]
mod tests {
    /// SteamVR が動いていれば、左目の見え方と合成の絵を読める（Windows）。`cargo test -p vr -- --ignored reads_the`。
    #[test]
    #[ignore = "needs SteamVR running with a headset"]
    fn reads_the_composed_image() {
        let mut vr = super::connect().expect("SteamVR is running");
        vr.poll();
        let view = vr.eye_view(crate::Eye::Left).expect("the eye view");
        assert!(view.left < 0.0 && view.right > 0.0 && view.down < 0.0 && view.up > 0.0);
        let image = vr.mirror(crate::Eye::Left, [0.0, 0.0, 1.0, 1.0]);
        if cfg!(windows) {
            let (image, _) = image.expect("the composed image");
            assert!(image.width > 0);
            assert_eq!(image.rgba.len(), (image.width * image.height * 4) as usize);
        } else {
            assert!(image.is_err());
        }
    }

    use super::*;

    /// 入力のアクションが一瞬取れなかったフレーム（ダッシュボードの出し入れで優先度を切り替えたとき）も、役割のデバイスへは
    /// 前に分かった tip で付ける（手首の時計の付け先が変わらない）。tip を知らないデバイスは本体そのもの。
    #[test]
    fn role_device_keeps_the_tip_learned_from_input() {
        let tip = Pose::new(Vec3::new(0.0, -0.015, -0.05), Quat::from_rotation_x(-0.7));
        let raw = Pose::new(Vec3::new(0.2, 1.1, -0.3), Quat::from_rotation_y(0.4));
        let tips = HashMap::from([(3, tip)]);
        let (entry, at) = role_device(&tips, 3, raw);
        assert_eq!(entry, (3, tip));
        assert!(at.position.abs_diff_eq((raw * tip).position, 1e-6));
        assert!(at.orientation.abs_diff_eq((raw * tip).orientation, 1e-6));
        assert_eq!(role_device(&tips, 4, raw).0, (4, Pose::IDENTITY));
    }

    /// 直前の vsync からの経過時間を周期で割った余りだけ待つ。ドライバが有限でない値を返しても待機は 1 周期以内で、
    /// 姿勢の予測も有限の値になる。
    #[test]
    fn vsync_timing_survives_bad_driver_values() {
        let period = 1.0 / 90.0;
        let close = |a: f32, b: f32| (a - b).abs() < 1e-5;
        let (left, predict) = vsync_timing(90.0, Some(0.004), 0.01);
        assert!(close(left, period - 0.004) && close(predict, period + 0.01));
        // 経過時間が 1 周期を超えて返るドライバ（Quest 系）では、余りを使う。
        let (left, _) = vsync_timing(90.0, Some(period * 3.0 + 0.002), 0.0);
        assert!(close(left, period - 0.002));
        for (hz, since, photons) in [
            (f32::NAN, Some(0.004), 0.01),
            (0.0, Some(f32::INFINITY), f32::NAN),
            (90.0, Some(f32::NAN), -1.0),
            (f32::INFINITY, None, f32::INFINITY),
            (1e-30, Some(0.004), 0.01),
        ] {
            let (left, predict) = vsync_timing(hz, since, photons);
            assert!(
                left.is_finite() && left > 0.0 && left <= period + 1e-6,
                "{hz} {since:?}"
            );
            assert!(predict.is_finite() && predict >= period, "{hz} {photons}");
        }
    }

    #[test]
    fn failed_ring_creation_releases_earlier_images() {
        let mut next = 0;
        let mut destroyed = Vec::new();
        let result = create_ring(
            || {
                next += 1;
                (next < RING).then_some(next).ok_or("out of memory")
            },
            |image| destroyed.push(image),
        );
        assert_eq!(result, Err("out of memory"));
        assert_eq!(destroyed, (1..RING).collect::<Vec<_>>());
    }

    fn value(v: &[(String, f32)], name: &str) -> Option<f32> {
        v.iter().find(|(n, _)| n == name).map(|(_, x)| *x)
    }

    #[test]
    fn matrix_roundtrip() {
        let pose = Pose::new(
            Vec3::new(0.3, 1.5, -0.8),
            Quat::from_rotation_y(0.9) * Quat::from_rotation_x(-0.4),
        );
        let back = pose_from(&matrix_from(pose));
        assert!(back.position.abs_diff_eq(pose.position, 1e-5));
        assert!(back.orientation.dot(pose.orientation).abs() > 1.0 - 1e-5);
    }

    #[test]
    fn matrix_layout_is_row_major_with_translation_last() {
        // 90° about the Y axis: local -Z (forward) points to world -X.
        let m = matrix_from(Pose::new(
            Vec3::new(1.0, 2.0, 3.0),
            Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
        ));
        assert_eq!([m[0][3], m[1][3], m[2][3]], [1.0, 2.0, 3.0]);
        assert!(pose_from(&m).forward().abs_diff_eq(Vec3::NEG_X, 1e-5));
    }

    #[test]
    fn controller_types_map_to_openxr_profiles() {
        assert_eq!(profile("knuckles"), "valve/index_controller");
        assert_eq!(profile("oculus_touch"), "oculus/touch_controller");
        assert_eq!(profile("vive_controller"), "htc/vive_controller");
        assert_eq!(profile("frame_controller"), "valve/frame_controller");
        assert_eq!(profile("unknown_thing"), "khr/simple_controller");
    }

    /// 押下を報告しない浅い引きでも、引き量はどの機種でも入力層へ届く。
    #[test]
    fn trigger_pull_reaches_every_profile() {
        let a = HandActions {
            trigger: 0.3,
            ..Default::default()
        };
        for profile in [
            "khr/simple_controller",
            "valve/index_controller",
            "oculus/touch_controller",
            "htc/vive_controller",
            "valve/frame_controller",
        ] {
            for hand in [Hand::Left, Hand::Right] {
                let v = inputs(profile, hand, a);
                assert_eq!(value(&v, "trigger/value"), Some(0.3), "{profile}");
                assert_eq!(value(&v, "select/click"), Some(0.0), "{profile}");
            }
        }
    }

    /// どの機種でも、アクションが入力層の表で引ける名前に出る。
    #[test]
    fn actions_map_to_each_profile() {
        let a = HandActions {
            select: true,
            trigger: 0.75,
            grab: Some(true),
            menu: true,
            middle_touch: true,
            right_touch: true,
            shortcut: true,
            shortcut_hold: true,
            scroll: crate::Vec2::new(0.5, -1.0),
            resize: -0.25,
        };
        let v = inputs("valve/index_controller", Hand::Right, a);
        assert_eq!(value(&v, "select/click"), Some(1.0));
        assert_eq!(value(&v, "trigger/value"), Some(0.75));
        assert_eq!(value(&v, "squeeze/value"), Some(1.0));
        assert_eq!(value(&v, "b/click"), Some(1.0));
        assert_eq!(value(&v, crate::DOUBLE_PRESS_INPUT), Some(1.0));
        assert_eq!(value(&v, crate::SHORTCUT_HOLD_INPUT), Some(1.0));
        // ボタンの押下そのものは渡さない（二回押しの数えはバインドの側）。
        assert_eq!(value(&v, "a/click"), None);
        assert_eq!(value(&v, "x/click"), None);
        assert_eq!(value(&v, "thumbstick/y"), Some(-1.0));
        assert_eq!(value(&v, crate::RESIZE_INPUT), Some(-0.25));
        let v = inputs("htc/vive_controller", Hand::Left, a);
        assert_eq!(value(&v, "menu/click"), Some(1.0));
        assert_eq!(value(&v, "squeeze/click"), Some(1.0));
        assert_eq!(value(&v, "trackpad/x"), Some(0.5));
        let left = inputs("oculus/touch_controller", Hand::Left, a);
        let right = inputs("oculus/touch_controller", Hand::Right, a);
        assert_eq!(value(&left, "x/touch"), Some(1.0));
        assert_eq!(value(&left, "a/touch"), None);
        assert_eq!(value(&right, "b/touch"), Some(1.0));
        assert_eq!(value(&right, "y/touch"), None);
        // Steam Frame のメニューは左の十字キーの上と右の B。
        let left = inputs("valve/frame_controller", Hand::Left, a);
        let right = inputs("valve/frame_controller", Hand::Right, a);
        assert_eq!(value(&left, "dpad_up/click"), Some(1.0));
        assert_eq!(value(&right, "b/click"), Some(1.0));
        assert_eq!(value(&left, crate::DOUBLE_PRESS_INPUT), Some(1.0));
    }
}
