//! Monado 系の OpenXR ランタイム専用の処理。Monado 本体と、管理用ライブラリー（`libmonado` の API）を持つ派生（WiVRn など）が
//! 対象で、libmonado から主アプリの有無と名前、クライアントとデバイスの一覧、電池の残量を調べ、位置の基準や
//! 主アプリの切り替え、パススルーのクロマキーといった操作と、主アプリへの入力の遮断も行う。
//! ほかのランタイムの処理は入れない。
//!
//! libmonado のクライアントの識別子はプロセス ID ではないので、分かるのはアプリ名までである。プロセスへの対応づけは、
//! 呼び出し側（`openxr_scene`）が行う。

use libloading::{Library, Symbol};
use openxr_scene::{BlockOutcome, Primary, PrimaryProbe};
use std::ffi::{CStr, CString, c_char, c_void};
use std::path::Path;

/// クライアントの状態のうち、主アプリを示すビット（`MND_CLIENT_PRIMARY_APP`）。
const PRIMARY_APP: u32 = 1;
/// 同じく、オーバーレイのセッションを示すビット（`MND_CLIENT_SESSION_OVERLAY`）。
const SESSION_OVERLAY: u32 = 1 << 4;
/// 同じく、フォーカス中を示すビット（`MND_CLIENT_SESSION_FOCUSED`）。
const SESSION_FOCUSED: u32 = 1 << 3;
/// デバイス情報のプロパティーのうち、名前を示すもの（`MND_PROPERTY_NAME_STRING`）。
const PROPERTY_NAME: u32 = 0;
/// 遮断の種類のうち、入力を示すビット（`MND_IO_BLOCK_INPUTS`）。
const IO_BLOCK_INPUTS: u32 = 1 << 2;

type Create = unsafe extern "C" fn(*mut *mut c_void) -> i32;
type Destroy = unsafe extern "C" fn(*mut *mut c_void);
type Update = unsafe extern "C" fn(*mut c_void) -> i32;
type Count = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;
type IdAt = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
type ClientName = unsafe extern "C" fn(*mut c_void, u32, *mut *const c_char) -> i32;
type ClientState = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
type SetClient = unsafe extern "C" fn(*mut c_void, u32) -> i32;
type SetBlocks = unsafe extern "C" fn(*mut c_void, u32, u32) -> i32;
type DeviceCount = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;
type DeviceName = unsafe extern "C" fn(*mut c_void, u32, u32, *mut *const c_char) -> i32;
type DeviceInfoOld = unsafe extern "C" fn(*mut c_void, u32, *mut u32, *mut *const c_char) -> i32;
type DeviceFromRole = unsafe extern "C" fn(*mut c_void, *const c_char, *mut i32) -> i32;
type GetBattery = unsafe extern "C" fn(*mut c_void, u32, *mut bool, *mut bool, *mut f32) -> i32;
type Recenter = unsafe extern "C" fn(*mut c_void) -> i32;
type GetOffset = unsafe extern "C" fn(*mut c_void, u32, *mut FfiPose) -> i32;
type SetOffset = unsafe extern "C" fn(*mut c_void, u32, *const FfiPose) -> i32;
type OriginName = unsafe extern "C" fn(*mut c_void, u32, *mut *const c_char) -> i32;
type ChromaKeyFn = unsafe extern "C" fn(*mut c_void, FfiHsv, FfiHsv, f32, f32) -> i32;

/// `mnd_pose_t` と同じ並び（向きの四元数、位置）。
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FfiPose {
    orientation: [f32; 4],
    position: [f32; 3],
}

/// `mnd_colour_hsv` と同じ並び。
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FfiHsv {
    h: f32,
    s: f32,
    v: f32,
}

/// ランタイムが通知するクライアント（実行中のアプリ）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientInfo {
    /// ランタイム内部の識別子。プロセス ID ではない。
    pub id: u32,
    pub name: String,
    /// 主アプリとして選ばれている。
    pub primary: bool,
    /// オーバーレイのセッション。
    pub overlay: bool,
    /// フォーカスされている。
    pub focused: bool,
    /// 遮断中の入出力の種類（`mnd_io_block_flags_t` のビット列）。
    pub blocked: u32,
}

/// クライアントの状態から、現在設定されている遮断の種類（`mnd_io_block_flags_t`）を求める。
fn io_blocks(flags: u32) -> u32 {
    let mut blocks = 0;
    if flags & (1 << 6) != 0 {
        blocks |= 1 << 0;
    }
    if flags & (1 << 7) != 0 {
        blocks |= 1 << 1;
    }
    if flags & (1 << 8) != 0 {
        blocks |= IO_BLOCK_INPUTS;
    }
    if flags & (1 << 9) != 0 {
        blocks |= 1 << 3;
    }
    blocks
}

/// デバイスの役目（libmonado のロール名から決める）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Head,
    Eyes,
    Left,
    Right,
    Gamepad,
    /// ハンドトラッキング（左）。
    HandLeft,
    /// ハンドトラッキング（右）。
    HandRight,
}

impl Role {
    /// その役目のデバイス番号を調べるときのロール名。ハンドトラッキングは非閉塞側を先に試す
    /// （閉塞側の名前も同じ役目に数える）。
    const QUERIES: [(&str, Role); 9] = [
        ("head", Role::Head),
        ("eyes", Role::Eyes),
        ("left", Role::Left),
        ("right", Role::Right),
        ("gamepad", Role::Gamepad),
        ("hand-tracking-unobstructed-left", Role::HandLeft),
        ("hand-tracking-unobstructed-right", Role::HandRight),
        ("hand-tracking-conforming-left", Role::HandLeft),
        ("hand-tracking-conforming-right", Role::HandRight),
    ];
}

/// デバイスの電池の残量。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BatteryStatus {
    /// 残量（0〜1）。
    pub charge: f32,
    pub charging: bool,
}

/// ランタイムが認識しているデバイス。
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceInfo {
    pub name: String,
    /// 役目が割り当てられていればその役目（ランタイムによっては分からない）。
    pub role: Option<Role>,
    /// 電池の残量を申告していればその残量。
    pub battery: Option<BatteryStatus>,
}

/// 姿勢（向きの四元数 xyzw と位置）。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Pose {
    pub orientation: [f32; 4],
    pub position: [f32; 3],
}

impl Pose {
    fn finite(&self) -> bool {
        self.orientation
            .iter()
            .chain(&self.position)
            .all(|v| v.is_finite())
    }

    /// libmonado の並びへの写し。
    fn to_ffi(self) -> FfiPose {
        FfiPose {
            orientation: self.orientation,
            position: self.position,
        }
    }
}

impl From<FfiPose> for Pose {
    fn from(p: FfiPose) -> Self {
        Self {
            orientation: p.orientation,
            position: p.position,
        }
    }
}

/// 位置の基準の種類（`mnd_reference_space_type_t`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceSpace {
    View,
    Local,
    LocalFloor,
    Stage,
    Unbounded,
}

impl ReferenceSpace {
    fn code(self) -> u32 {
        match self {
            Self::View => 0,
            Self::Local => 1,
            Self::LocalFloor => 2,
            Self::Stage => 3,
            Self::Unbounded => 4,
        }
    }
}

/// トラッキング原点。
#[derive(Debug, Clone, PartialEq)]
pub struct TrackingOrigin {
    pub name: String,
    /// 現在の補正（読めなければ `None`）。
    pub offset: Option<Pose>,
}

/// パススルーのクロマキー。HSV はどれも0〜1で、色相は1で一周する。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ChromaKey {
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// 透明度への落とし方の強さ。0で無効。
    pub curve: f32,
    /// こぼれ色の除去の強さ（0〜1）。
    pub despill: f32,
}

impl ChromaKey {
    /// 範囲に収めたパラメーター。数値でないものがあれば `None`（送らない）。
    fn sanitized(&self) -> Option<Self> {
        let all = self
            .min
            .iter()
            .chain(&self.max)
            .chain([&self.curve, &self.despill]);
        if !all.into_iter().all(|v| v.is_finite()) {
            return None;
        }
        let hsv = |v: [f32; 3]| {
            [
                v[0].rem_euclid(1.0),
                v[1].clamp(0.0, 1.0),
                v[2].clamp(0.0, 1.0),
            ]
        };
        Some(Self {
            min: hsv(self.min),
            max: hsv(self.max),
            curve: self.curve.max(0.0),
            despill: self.despill.clamp(0.0, 1.0),
        })
    }
}

/// `openxr_scene::Opener`。Monado 系のランタイムなら、libmonado に接続した [`PrimaryProbe`] を返す。
/// ランタイムのライブラリーのそばの `libmonado`（WiVRn は `libmonado_wivrn.so`）か、システムの `libmonado` を読み込む。
pub fn open(runtime_library: &Path) -> Option<Box<dyn PrimaryProbe>> {
    connect_runtime(runtime_library).map(|c| Box::new(c) as Box<dyn PrimaryProbe>)
}

/// 使用中のランタイムのライブラリーのそばの `libmonado` か、システムの `libmonado` に接続する。
/// システムの `libmonado` は Monado 系のランタイムのときだけ使う（別のランタイムで Monado サービスへ書き込まないため）。
pub fn connect_runtime(runtime_library: &Path) -> Option<Connection> {
    let file_name = runtime_library.file_name()?.to_str()?;
    let sibling = file_name.replace("libopenxr_", "libmonado_");
    let near = runtime_library.with_file_name(sibling);
    let mut candidates = vec![near.to_string_lossy().into_owned()];
    if system_libmonado_allowed(file_name) {
        candidates.push("libmonado.so.1".to_owned());
        candidates.push("libmonado.so".to_owned());
    }
    candidates.iter().find_map(|path| Connection::connect(path))
}

/// システムの `libmonado` を探してよいランタイムか（Monado 本体と WiVRn のライブラリー名から判定する）。
fn system_libmonado_allowed(runtime_library_name: &str) -> bool {
    let lower = runtime_library_name.to_lowercase();
    lower.contains("monado") || lower.contains("wivrn")
}

/// このプロセスが読み込んだランタイムから libmonado に接続する（Linux のみ。
/// ほかの環境では、`open` のようにランタイムのライブラリーのパスを渡す側で接続する）。
pub fn connect_loaded() -> Option<Connection> {
    connect_runtime(&openxr_scene::loaded_runtime_library()?)
}

/// libmonado への接続。主アプリの判別（背景のスレッド）と、バックエンドからの操作の両方に使う。
pub struct Connection {
    root: *mut c_void,
    /// 入力の遮断の対象にしているクライアント。設定に失敗した場合もここに残し、再試行する。
    target: Option<u32>,
    /// 対象の入力遮断ビットを自分が追加したか（解除は所有するときだけ行う）。
    owned: bool,
    /// 主アプリの入れ替わりで解除しきれず、再試行を残しているクライアント。
    pending_clears: Vec<u32>,
    /// 起動時の残存解除に失敗し、再試行を残しているクライアント。
    leftover: Option<u32>,
    /// 起動時の残存解除で一覧が読めず、次回に発見から再試行するフラグ。
    leftover_unknown: bool,
    /// 遮断を設定できないことを一度だけ通知するためのフラグ。
    blocks_warned: bool,
    // `root` を使う関数の持ち主。解放されないよう保持する。
    library: Library,
}

// SAFETY: `root` は libmonado の接続の持ち主で、`Connection` を持つスレッドだけが使う（共有しない）。
unsafe impl Send for Connection {}

impl Connection {
    fn connect(path: &str) -> Option<Self> {
        // SAFETY: 管理用ライブラリーで、読み込み時に実行する初期化処理は、ランタイムの管理用の処理だけである。
        let library = unsafe { Library::new(path) }.ok()?;
        let mut root = std::ptr::null_mut();
        // SAFETY: `mnd_root_create` の宣言は monado.h と同じ。`root` は書き込み先として有効。
        let created = unsafe {
            let create: Symbol<Create> = library.get(b"mnd_root_create\0").ok()?;
            create(&mut root)
        };
        (created == 0 && !root.is_null()).then_some(Self {
            root,
            target: None,
            owned: false,
            pending_clears: Vec::new(),
            leftover: None,
            leftover_unknown: false,
            blocks_warned: false,
            library,
        })
    }

    /// 記号を取り出す。無い古い libmonado では `None` になり、その操作は行わない。
    ///
    /// # Safety
    ///
    /// 呼び出し側は、シンボル名と型 `F` のペアが `monado.h` の宣言と一致することを確認する。
    unsafe fn symbol<F>(&self, name: &[u8]) -> Option<Symbol<'_, F>> {
        // SAFETY: 呼び出し側の保証により、記号名と型が一致する。
        unsafe { self.library.get(name).ok() }
    }

    /// クライアントの一覧。読めなければ `None`。名前の文字列は、次の呼び出しまでしか有効ではないので複製する。
    pub fn clients(&mut self) -> Option<Vec<ClientInfo>> {
        let root = self.root;
        // SAFETY: 各関数の宣言は monado.h と同じ。`root` は `mnd_root_create` が返したもので、
        // `self` が破棄するまで有効。
        unsafe {
            let update: Symbol<Update> = self.symbol(b"mnd_root_update_client_list\0")?;
            let count: Symbol<Count> = self.symbol(b"mnd_root_get_number_clients\0")?;
            let id_at: Symbol<IdAt> = self.symbol(b"mnd_root_get_client_id_at_index\0")?;
            let name: Symbol<ClientName> = self.symbol(b"mnd_root_get_client_name\0")?;
            let state: Symbol<ClientState> = self.symbol(b"mnd_root_get_client_state\0")?;
            if update(root) != 0 {
                return None;
            }
            let mut n = 0;
            if count(root, &mut n) != 0 {
                return None;
            }
            let mut clients = Vec::with_capacity(n as usize);
            for index in 0..n {
                let mut id = 0;
                let mut flags = 0;
                if id_at(root, index, &mut id) != 0 || state(root, id, &mut flags) != 0 {
                    continue;
                }
                let mut text = std::ptr::null();
                let named = name(root, id, &mut text) == 0 && !text.is_null();
                clients.push(ClientInfo {
                    id,
                    name: match named {
                        true => CStr::from_ptr(text).to_string_lossy().into_owned(),
                        false => String::new(),
                    },
                    primary: flags & PRIMARY_APP != 0,
                    overlay: flags & SESSION_OVERLAY != 0,
                    focused: flags & SESSION_FOCUSED != 0,
                    blocked: io_blocks(flags),
                });
            }
            Some(clients)
        }
    }

    /// デバイスの一覧。名前と役目、電池の残量をまとめて読む。読めなければ `None`。
    /// デバイスの一覧自体は接続時に固定される（ランタイムの仕様）ため、役目と電池だけが新しくなる。
    pub fn devices(&mut self) -> Option<Vec<DeviceInfo>> {
        let root = self.root;
        // SAFETY: 各関数の宣言は monado.h と同じ。`root` は有効で、文字列はすぐに複製する。
        unsafe {
            let count: Symbol<DeviceCount> = self.symbol(b"mnd_root_get_device_count\0")?;
            let mut n = 0;
            if count(root, &mut n) != 0 {
                return None;
            }
            let roles = self.roles();
            let mut devices = Vec::with_capacity(n as usize);
            for index in 0..n {
                let Some(name) = self.device_name(index) else {
                    continue;
                };
                devices.push(DeviceInfo {
                    name,
                    role: role_at(&roles, index),
                    battery: self.battery(index),
                });
            }
            Some(devices)
        }
    }

    /// デバイスの名前。新しいプロパティーの取得を先に試し、無ければ非推奨の取得に替える。
    fn device_name(&self, index: u32) -> Option<String> {
        let root = self.root;
        // SAFETY: 宣言は monado.h と同じ。戻りの文字列は次の呼び出しまで有効なので複製する。
        unsafe {
            if let Some(get) = self.symbol::<DeviceName>(b"mnd_root_get_device_info_string\0") {
                let mut text = std::ptr::null();
                if get(root, index, PROPERTY_NAME, &mut text) == 0 && !text.is_null() {
                    return Some(CStr::from_ptr(text).to_string_lossy().into_owned());
                }
            }
            let old: Symbol<DeviceInfoOld> = self.symbol(b"mnd_root_get_device_info\0")?;
            let mut id = 0;
            let mut text = std::ptr::null();
            (old(root, index, &mut id, &mut text) == 0 && !text.is_null())
                .then(|| CStr::from_ptr(text).to_string_lossy().into_owned())
        }
    }

    /// 電池の残量。申告していないデバイスや、取得に失敗したデバイスは `None`。
    fn battery(&self, index: u32) -> Option<BatteryStatus> {
        let root = self.root;
        // SAFETY: 宣言は monado.h と同じ。`bool` は C の `_Bool` と同じ大きさである。
        unsafe {
            let get: Symbol<GetBattery> = self.symbol(b"mnd_root_get_device_battery_status\0")?;
            let (mut present, mut charging, mut charge) = (false, false, 0.0f32);
            if get(root, index, &mut present, &mut charging, &mut charge) != 0 || !present {
                return None;
            }
            charge.is_finite().then_some(BatteryStatus {
                charge: charge.clamp(0.0, 1.0),
                charging,
            })
        }
    }

    /// すべての役目について、割り当てられたデバイス番号（-1 は未割り当て。取得できなければ項目を落とす）。
    fn roles(&self) -> Vec<(Role, i32)> {
        let root = self.root;
        // SAFETY: 宣言は monado.h と同じ。ロール名は呼び出しの間だけ使われる。
        unsafe {
            let Some(get): Option<Symbol<DeviceFromRole>> =
                self.symbol(b"mnd_root_get_device_from_role\0")
            else {
                return Vec::new();
            };
            Role::QUERIES
                .iter()
                .filter_map(|(name, role)| {
                    let c_name = CString::new(*name).ok()?;
                    let mut index = -1;
                    (get(root, c_name.as_ptr(), &mut index) == 0).then_some((*role, index))
                })
                .collect()
        }
    }

    /// クライアントを主アプリにする。成功したら `true`。
    pub fn set_client_primary(&mut self, id: u32) -> bool {
        self.set_client(b"mnd_root_set_client_primary\0", id)
    }

    /// クライアントをフォーカスする。成功したら `true`。
    pub fn set_client_focused(&mut self, id: u32) -> bool {
        self.set_client(b"mnd_root_set_client_focused\0", id)
    }

    fn set_client(&mut self, symbol: &[u8], id: u32) -> bool {
        let root = self.root;
        // SAFETY: 宣言は monado.h と同じ。
        unsafe {
            self.symbol::<SetClient>(symbol)
                .is_some_and(|f| f(root, id) == 0)
        }
    }

    /// プロセス名（`comm`。15文字で切られることがある）からクライアントを選び、主アプリにする。
    /// ちょうど1つに一致するときだけ行う（複数に一致する名前では切り替え先を決められないため）。
    pub fn set_primary_by_name(&mut self, comm: &str) -> bool {
        self.set_by_name(comm, Connection::set_client_primary)
    }

    /// プロセス名からクライアントを選び、フォーカスする。挙動は [`Connection::set_primary_by_name`] と同じ。
    pub fn set_focused_by_name(&mut self, comm: &str) -> bool {
        self.set_by_name(comm, Connection::set_client_focused)
    }

    fn set_by_name(&mut self, comm: &str, set: fn(&mut Connection, u32) -> bool) -> bool {
        let Some(clients) = self.clients() else {
            return false;
        };
        find_client(&clients, comm).is_some_and(|id| set(self, id))
    }

    /// ローカル空間の位置の基準を、いまの向きで再取得する。成功したら `true`。
    pub fn recenter(&mut self) -> bool {
        let root = self.root;
        // SAFETY: 宣言は monado.h と同じ。
        unsafe {
            self.symbol::<Recenter>(b"mnd_root_recenter_local_spaces\0")
                .is_some_and(|f| f(root) == 0)
        }
    }

    /// 位置の基準の現在の補正。
    pub fn reference_space_offset(&mut self, space: ReferenceSpace) -> Option<Pose> {
        let root = self.root;
        // SAFETY: 宣言は monado.h と同じ。`out` は書き込み先として有効。
        unsafe {
            let get: Symbol<GetOffset> = self.symbol(b"mnd_root_get_reference_space_offset\0")?;
            let mut out = FfiPose {
                orientation: [0.0, 0.0, 0.0, 1.0],
                ..FfiPose::default()
            };
            (get(root, space.code(), &mut out) == 0).then(|| Pose::from(out))
        }
    }

    /// 位置の基準に補正を掛ける。成功したら `true`。
    pub fn set_reference_space_offset(&mut self, space: ReferenceSpace, offset: Pose) -> bool {
        if !offset.finite() {
            return false;
        }
        let root = self.root;
        let ffi = offset.to_ffi();
        // SAFETY: 宣言は monado.h と同じ。`ffi` は呼び出しの間だけ使われる。
        unsafe {
            self.symbol::<SetOffset>(b"mnd_root_set_reference_space_offset\0")
                .is_some_and(|f| f(root, space.code(), &ffi) == 0)
        }
    }

    /// トラッキング原点の一覧と、それぞれの現在の補正。記号が無ければ `None`。
    pub fn tracking_origins(&mut self) -> Option<Vec<TrackingOrigin>> {
        let root = self.root;
        // SAFETY: 宣言は monado.h と同じ。名前はすぐに複製する。
        unsafe {
            let count: Symbol<Count> = self.symbol(b"mnd_root_get_tracking_origin_count\0")?;
            let mut n = 0;
            if count(root, &mut n) != 0 {
                return None;
            }
            let name: Option<Symbol<OriginName>> =
                self.symbol(b"mnd_root_get_tracking_origin_name\0");
            let mut origins = Vec::with_capacity(n as usize);
            for index in 0..n {
                let named = name.as_ref().and_then(|get| {
                    let mut text = std::ptr::null();
                    (get(root, index, &mut text) == 0 && !text.is_null())
                        .then(|| CStr::from_ptr(text).to_string_lossy().into_owned())
                });
                origins.push(TrackingOrigin {
                    name: named.unwrap_or_default(),
                    offset: self.tracking_origin_offset(index),
                });
            }
            Some(origins)
        }
    }

    fn tracking_origin_offset(&self, index: u32) -> Option<Pose> {
        let root = self.root;
        // SAFETY: 宣言は monado.h と同じ。`out` は書き込み先として有効。
        unsafe {
            let get: Symbol<GetOffset> = self.symbol(b"mnd_root_get_tracking_origin_offset\0")?;
            let mut out = FfiPose {
                orientation: [0.0, 0.0, 0.0, 1.0],
                ..FfiPose::default()
            };
            (get(root, index, &mut out) == 0).then(|| Pose::from(out))
        }
    }

    /// トラッキング原点 `index` に補正を掛ける。成功したら `true`。
    pub fn set_tracking_origin_offset(&mut self, index: u32, offset: Pose) -> bool {
        if !offset.finite() {
            return false;
        }
        let root = self.root;
        let ffi = offset.to_ffi();
        // SAFETY: 宣言は monado.h と同じ。`ffi` は呼び出しの間だけ使われる。
        unsafe {
            self.symbol::<SetOffset>(b"mnd_root_set_tracking_origin_offset\0")
                .is_some_and(|f| f(root, index, &ffi) == 0)
        }
    }

    /// クライアント `id` へ遮断の種類 `mask` を設定する。記号が無い古い libmonado（API 1.6 未満）では非対応を返す。
    fn set_blocks(&mut self, id: u32, mask: u32) -> BlockOutcome {
        let root = self.root;
        // SAFETY: 宣言は monado.h と同じ。
        let outcome = unsafe {
            match self.symbol::<SetBlocks>(b"mnd_root_set_client_io_blocks\0") {
                Some(f) if f(root, id, mask) == 0 => BlockOutcome::Done,
                Some(_) => BlockOutcome::Retry,
                None => BlockOutcome::Unsupported,
            }
        };
        if outcome != BlockOutcome::Done {
            self.warn_blocks();
        }
        outcome
    }

    fn warn_blocks(&mut self) {
        if !self.blocks_warned {
            self.blocks_warned = true;
            logger::warn!("cannot block the primary app input with this libmonado");
        }
    }

    /// クライアントへ入力の遮断を設定する。すでに立っていれば所有せず、設定したら所有する。
    /// 失敗しても対象は保持しておき、次に設定し直せるようにする。
    fn apply_to(&mut self, client: &ClientInfo) -> BlockOutcome {
        if client.blocked & IO_BLOCK_INPUTS != 0 {
            let mine = self.target == Some(client.id) && self.owned;
            self.target = Some(client.id);
            self.owned = mine;
            return BlockOutcome::Done;
        }
        match self.set_blocks(client.id, client.blocked | IO_BLOCK_INPUTS) {
            BlockOutcome::Done => {
                self.target = Some(client.id);
                self.owned = true;
                BlockOutcome::Done
            }
            other => {
                self.target = Some(client.id);
                self.owned = false;
                other
            }
        }
    }

    /// 所有しているクライアントの入力遮断を解除する。相手が消えていれば完了とする。
    fn clear_owned(&mut self, id: u32, clients: &[ClientInfo]) -> BlockOutcome {
        let Some(client) = clients.iter().find(|c| c.id == id) else {
            return BlockOutcome::Done;
        };
        if client.blocked & IO_BLOCK_INPUTS == 0 {
            return BlockOutcome::Done;
        }
        self.set_blocks(id, client.blocked & !IO_BLOCK_INPUTS)
    }

    /// 前の主アプリで解除しきれなかった分を再試行する。
    fn retry_pending_clears(&mut self, clients: &[ClientInfo]) -> BlockOutcome {
        let pending = std::mem::take(&mut self.pending_clears);
        let mut outcome = BlockOutcome::Done;
        for id in pending {
            match self.clear_owned(id, clients) {
                BlockOutcome::Done => {}
                BlockOutcome::Retry => {
                    self.pending_clears.push(id);
                    outcome = BlockOutcome::Retry;
                }
                BlockOutcome::Unsupported => outcome = combine(outcome, BlockOutcome::Unsupported),
            }
        }
        outcome
    }

    /// 主アプリへの入力の遮断を設定する。他の種類の遮断は残す。
    /// 対象が変わる場合は、前の対象の解除義務を引き継いでから新しい対象へ移る。
    fn block_primary(&mut self) -> BlockOutcome {
        let Some(clients) = self.clients() else {
            return BlockOutcome::Retry;
        };
        let Some(primary) = clients.iter().find(|c| c.primary).cloned() else {
            return self.release();
        };
        if self.owned && self.target.is_some_and(|old| old != primary.id) {
            let old = self.target.unwrap();
            self.owned = false;
            if self.clear_owned(old, &clients) == BlockOutcome::Retry {
                self.pending_clears.push(old);
            }
        }
        self.apply_to(&primary)
    }

    /// 起動時の残存解除の再試行（成功するまで主アプリの判別のたびに試みる）。
    fn retry_leftover(&mut self, clients: &[ClientInfo]) {
        if self.leftover_unknown {
            self.leftover_unknown = false;
            if let Some(id) = leftover_candidate(clients, self.target, self.owned) {
                self.leftover = Some(id);
            }
        }
        let Some(id) = self.leftover else {
            return;
        };
        if mine(self.target, self.owned, id) {
            // 現行要求でこの接続が設定したビットは残存ではない（解除は所有側の経路で行う）。
            self.leftover = None;
            return;
        }
        let Some(client) = clients.iter().find(|c| c.id == id) else {
            self.leftover = None;
            return;
        };
        if client.blocked & IO_BLOCK_INPUTS == 0 {
            self.leftover = None;
            return;
        }
        match self.set_blocks(id, client.blocked & !IO_BLOCK_INPUTS) {
            BlockOutcome::Retry => {}
            BlockOutcome::Done | BlockOutcome::Unsupported => self.leftover = None,
        }
    }

    /// 自分が追加した主アプリへの入力の遮断だけを解除する。失敗したら対象を保持し、再試行できるようにする。
    fn release(&mut self) -> BlockOutcome {
        let mut outcome = BlockOutcome::Done;
        if !self.pending_clears.is_empty() {
            let Some(clients) = self.clients() else {
                return BlockOutcome::Retry;
            };
            outcome = self.retry_pending_clears(&clients);
        }
        let Some(id) = self.target else {
            return outcome;
        };
        if !self.owned {
            self.target = None;
            return outcome;
        }
        let Some(clients) = self.clients() else {
            return BlockOutcome::Retry;
        };
        match self.clear_owned(id, &clients) {
            BlockOutcome::Done => {
                self.target = None;
                self.owned = false;
                outcome
            }
            BlockOutcome::Retry => BlockOutcome::Retry,
            BlockOutcome::Unsupported => {
                self.target = None;
                self.owned = false;
                combine(outcome, BlockOutcome::Unsupported)
            }
        }
    }

    /// パススルーにクロマキーを掛ける（主アプリに適用される）。成功したら `true`。
    /// `curve` を0にすると無効化できる。
    pub fn set_chroma_key(&mut self, key: ChromaKey) -> bool {
        let Some(key) = key.sanitized() else {
            return false;
        };
        let root = self.root;
        let (min, max) = (
            FfiHsv {
                h: key.min[0],
                s: key.min[1],
                v: key.min[2],
            },
            FfiHsv {
                h: key.max[0],
                s: key.max[1],
                v: key.max[2],
            },
        );
        // SAFETY: 宣言は monado.h と同じ。HSV の構造体は値で渡す。
        unsafe {
            self.symbol::<ChromaKeyFn>(b"mnd_root_set_chroma_key_params\0")
                .is_some_and(|f| f(root, min, max, key.curve, key.despill) == 0)
        }
    }
}

/// クライアント `id` の入力ビットをこの接続が現行要求で設定したか（所有しているときだけ真）。
fn mine(target: Option<u32>, owned: bool, id: u32) -> bool {
    owned && target == Some(id)
}

/// 起動時に残っていた可能性がある主アプリ。現行要求でこの接続が設定したビットは含めない
/// （起動前から立っていたビットは、従来どおり残存解除の対象とする）。
fn leftover_candidate(clients: &[ClientInfo], target: Option<u32>, owned: bool) -> Option<u32> {
    let primary = clients
        .iter()
        .find(|c| c.primary && c.blocked & IO_BLOCK_INPUTS != 0)?;
    (!mine(target, owned, primary.id)).then_some(primary.id)
}

/// 二つの結果のうち、再試行が要る方を優先する。
fn combine(a: BlockOutcome, b: BlockOutcome) -> BlockOutcome {
    match (a, b) {
        (BlockOutcome::Retry, _) | (_, BlockOutcome::Retry) => BlockOutcome::Retry,
        (BlockOutcome::Unsupported, _) | (_, BlockOutcome::Unsupported) => {
            BlockOutcome::Unsupported
        }
        _ => BlockOutcome::Done,
    }
}

impl PrimaryProbe for Connection {
    fn primary(&mut self) -> Primary {
        let Some(mut clients) = self.clients() else {
            return Primary::Unknown;
        };
        if !self.pending_clears.is_empty() {
            self.retry_pending_clears(&clients);
            // 解除した分が混ざった古い一覧で設定を省略しないよう、再読み込みする。
            let Some(fresh) = self.clients() else {
                return Primary::Unknown;
            };
            clients = fresh;
        }
        if self.leftover_unknown || self.leftover.is_some() {
            self.retry_leftover(&clients);
            // 残存解除で変わった一覧で次の判定をしないよう、再読み込みする。
            let Some(fresh) = self.clients() else {
                return Primary::Unknown;
            };
            clients = fresh;
        }
        let primary = clients.iter().find(|c| c.primary).cloned();
        // 遮断中に主アプリが入れ替わったら、古い側の遮断を解除してから新しい側へ設定し直す。
        if let Some(old) = self.target {
            match &primary {
                Some(p) if p.id == old => {
                    // ビットが消えていたら（外部の解除、または前回の設定の失敗）設定し直す。
                    if p.blocked & IO_BLOCK_INPUTS == 0 {
                        self.apply_to(p);
                    }
                }
                _ => {
                    self.target = None;
                    if self.owned {
                        self.owned = false;
                        if self.clear_owned(old, &clients) == BlockOutcome::Retry {
                            self.pending_clears.push(old);
                        }
                    }
                    if let Some(p) = &primary {
                        self.apply_to(p);
                    }
                }
            }
        }
        primary_of(&clients)
    }

    fn set_primary_input_blocked(&mut self, blocked: bool) -> BlockOutcome {
        if blocked {
            self.block_primary()
        } else {
            self.release()
        }
    }

    fn primary_input_blocked(&mut self) -> bool {
        self.clients().is_some_and(|clients| {
            clients
                .iter()
                .find(|c| c.primary)
                .is_some_and(|c| c.blocked & IO_BLOCK_INPUTS != 0)
        })
    }

    fn clear_leftover_input_block(&mut self) {
        // 起動前に設定された遮断は、誰が設定したか区別できない。入力のビットだけを戻し、他の種類は残す。
        // 失敗したら対象を覚え、主アプリの判別のたびに再試行する。
        let Some(clients) = self.clients() else {
            self.leftover_unknown = true;
            return;
        };
        let Some(primary) = clients
            .iter()
            .find(|c| c.primary && c.blocked & IO_BLOCK_INPUTS != 0)
        else {
            return;
        };
        let (id, mask) = (primary.id, primary.blocked & !IO_BLOCK_INPUTS);
        if self.set_blocks(id, mask) == BlockOutcome::Retry {
            self.leftover = Some(id);
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        // 自分が設定した遮断を残さない（遮断は接続を閉じてもサーバー側に残るため）。
        self.release();
        // SAFETY: `root` は1度だけ解放する。`library` はこの後に破棄される。
        unsafe {
            if let Ok(destroy) = self.library.get::<Destroy>(b"mnd_root_destroy\0") {
                destroy(&mut self.root);
            }
        }
    }
}

/// クライアントの一覧から、主アプリの状態を求める。
fn primary_of(clients: &[ClientInfo]) -> Primary {
    match clients.iter().find(|c| c.primary) {
        None => Primary::Absent,
        Some(c) if c.name.is_empty() => Primary::Unknown,
        Some(c) => Primary::Named(c.name.clone()),
    }
}

/// プロセス名に一致するクライアントがちょうど1つあれば、その識別子を返す。
fn find_client(clients: &[ClientInfo], comm: &str) -> Option<u32> {
    let mut matching = clients
        .iter()
        .filter(|c| openxr_scene::same_app(&c.name, comm));
    match (matching.next(), matching.next()) {
        (Some(client), None) => Some(client.id),
        _ => None,
    }
}

/// デバイス番号を持つ役目。未割り当て（-1）の項目は数えない。
fn role_at(roles: &[(Role, i32)], index: u32) -> Option<Role> {
    roles
        .iter()
        .find(|(_, at)| *at >= 0 && *at as u32 == index)
        .map(|(role, _)| *role)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(id: u32, name: &str, primary: bool) -> ClientInfo {
        ClientInfo {
            id,
            name: name.into(),
            primary,
            overlay: false,
            focused: false,
            blocked: 0,
        }
    }

    #[test]
    fn the_system_libmonado_is_only_for_monado_family_runtimes() {
        assert!(system_libmonado_allowed("libopenxr_monado.so"));
        assert!(system_libmonado_allowed("libopenxr_wivrn.so"));
        assert!(system_libmonado_allowed("LIBOPENXR_MONADO.DLL"));
        assert!(!system_libmonado_allowed("libopenxr_steamvr.so"));
        assert!(!system_libmonado_allowed("libopenxr_loader.so"));
    }

    #[test]
    fn combine_prefers_retry_then_unsupported() {
        use BlockOutcome::*;
        assert_eq!(combine(Done, Done), Done);
        assert_eq!(combine(Done, Unsupported), Unsupported);
        assert_eq!(combine(Unsupported, Done), Unsupported);
        assert_eq!(combine(Retry, Unsupported), Retry);
        assert_eq!(combine(Unsupported, Retry), Retry);
        assert_eq!(combine(Retry, Done), Retry);
    }

    #[test]
    fn a_bit_set_by_the_current_request_is_not_a_leftover() {
        let blocked = |id: u32, name: &str, primary: bool| ClientInfo {
            blocked: IO_BLOCK_INPUTS,
            ..client(id, name, primary)
        };
        let clients = vec![blocked(11, "VRChat", true), client(22, "test", false)];
        // 起動前に立っていたビットは、対象が無くても残存として扱う。
        assert_eq!(leftover_candidate(&clients, None, false), Some(11));
        // 現行要求でこの接続が設定したビットは残存ではない。
        assert_eq!(leftover_candidate(&clients, Some(11), true), None);
        // 対象でも所有していなければ（起動前から立っていた）残存として扱う。
        assert_eq!(leftover_candidate(&clients, Some(11), false), Some(11));
        // 別の対象を所有していても、この主アプリのビットは残存として扱う。
        assert_eq!(leftover_candidate(&clients, Some(22), true), Some(11));
        // 主アプリでないクライアントのビットや、遮断の無い主アプリは対象にしない。
        assert_eq!(
            leftover_candidate(&[blocked(22, "test", false)], None, false),
            None
        );
        assert_eq!(
            leftover_candidate(&[client(11, "VRChat", true)], None, false),
            None
        );
        assert_eq!(leftover_candidate(&[], None, false), None);
    }

    #[test]
    fn io_blocks_reads_the_blocked_kinds_from_client_flags() {
        // 遮断なしの主アプリ（主アプリ・有効・表示中・フォーカス・IO 有効）。
        assert_eq!(io_blocks(0x2f), 0);
        // 入力だけ遮断した主アプリ。io_blocks は入力のビットだけになる。
        assert_eq!(io_blocks(0x10f), IO_BLOCK_INPUTS);
        // 姿勢・ハンドトラッキング・出力の遮断もそれぞれに対応する。
        assert_eq!(io_blocks((1 << 6) | (1 << 7) | (1 << 9)), 0b1011);
        assert_eq!(io_blocks((1 << 6) | (1 << 7) | (1 << 8) | (1 << 9)), 0b1111);
        // 主アプリなどの種別ビットは遮断の種類に含めない。
        assert_eq!(io_blocks(PRIMARY_APP | (1 << 4)), 0);
    }

    #[test]
    fn primary_of_reads_the_primary_client() {
        assert_eq!(primary_of(&[]), Primary::Absent);
        assert_eq!(primary_of(&[client(1, "wayvr", false)]), Primary::Absent);
        assert_eq!(
            primary_of(&[client(1, "wayvr", false), client(2, "VRChat", true)]),
            Primary::Named("VRChat".into())
        );
        // 名前が読めなければ、分けようがないので Unknown のままにする。
        assert_eq!(primary_of(&[client(1, "", true)]), Primary::Unknown);
    }

    #[test]
    fn a_client_is_picked_only_when_the_name_matches_one_client() {
        let clients = vec![client(11, "VRChat", true), client(22, "test", false)];
        assert_eq!(find_client(&clients, "VRChat.exe"), Some(11));
        assert_eq!(find_client(&clients, "vrchat"), Some(11));
        assert_eq!(find_client(&clients, "missing"), None);
        // 同じ名前のクライアントが複数あるときは選ばない。
        let clients = vec![client(11, "Game", true), client(22, "Game", false)];
        assert_eq!(find_client(&clients, "Game"), None);
        // プロセス名は15文字で切られる。長いアプリ名にも先頭一致で合わせる。
        let clients = vec![client(11, "Resonite Platform", true)];
        assert_eq!(find_client(&clients, "resonite platfo"), Some(11));
    }

    #[test]
    fn roles_match_by_device_index() {
        let roles = [(Role::Head, 0), (Role::Left, 1), (Role::Gamepad, -1)];
        assert_eq!(role_at(&roles, 0), Some(Role::Head));
        assert_eq!(role_at(&roles, 1), Some(Role::Left));
        assert_eq!(role_at(&roles, 2), None);
    }

    #[test]
    fn chroma_key_is_sanitized_to_the_valid_range() {
        let key = ChromaKey {
            min: [-0.25, 1.4, -0.2],
            max: [1.25, 0.5, 0.9],
            curve: -1.0,
            despill: 2.0,
        }
        .sanitized()
        .unwrap();
        assert_eq!(key.min, [0.75, 1.0, 0.0]);
        assert_eq!(key.max, [0.25, 0.5, 0.9]);
        assert_eq!(key.curve, 0.0);
        assert_eq!(key.despill, 1.0);
        let bad = ChromaKey {
            min: [f32::NAN, 0.0, 0.0],
            ..ChromaKey::default()
        };
        assert_eq!(bad.sanitized(), None);
    }

    #[test]
    fn nothing_is_loaded_so_there_is_nowhere_to_connect() {
        // テストバイナリは OpenXR ランタイムを読み込んでいないため、接続先が無い。
        assert!(connect_loaded().is_none());
    }

    #[test]
    fn reference_spaces_use_the_monado_numbering() {
        assert_eq!(ReferenceSpace::View.code(), 0);
        assert_eq!(ReferenceSpace::Local.code(), 1);
        assert_eq!(ReferenceSpace::LocalFloor.code(), 2);
        assert_eq!(ReferenceSpace::Stage.code(), 3);
        assert_eq!(ReferenceSpace::Unbounded.code(), 4);
    }
}
