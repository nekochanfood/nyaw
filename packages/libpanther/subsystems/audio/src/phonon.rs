//! Steam Audio（phonon）の最小限 FFI バインディング。ライブラリーは実行時に動的読み込みし、不在時は呼び出し側がパンニングにフォールバックする。
//! bindgen（clang）をビルド要件にしないため、使用する型と関数のみを `phonon.h`（4.8）から転記している。

use glam::Vec3;
use libloading::Library;
use std::ffi::{c_char, c_void};
use std::ptr;

type Handle = *mut c_void;

/// 要求する API バージョン（`STEAMAUDIO_VERSION`）。同一メジャーかつマイナー・パッチがこの値以上であれば互換とみなす。
const VERSION: u32 = (4 << 16) | (8 << 8);
const STATUS_SUCCESS: i32 = 0;
const SIMD_AVX2: i32 = 3;
const HRTF_DEFAULT: i32 = 0;
const HRTF_NORM_NONE: i32 = 0;
const INTERPOLATION_NEAREST: i32 = 0;

#[repr(C)]
struct ContextSettings {
    version: u32,
    log_callback: Option<unsafe extern "system" fn(i32, *const c_char)>,
    allocate_callback: *const c_void,
    free_callback: *const c_void,
    simd_level: i32,
    flags: i32,
}

#[repr(C)]
struct AudioSettings {
    sampling_rate: i32,
    frame_size: i32,
}

#[repr(C)]
struct HrtfSettings {
    kind: i32,
    sofa_file_name: *const c_char,
    sofa_data: *const u8,
    sofa_data_size: i32,
    volume: f32,
    norm_type: i32,
}

#[repr(C)]
struct BinauralEffectSettings {
    hrtf: Handle,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Vector3 {
    x: f32,
    y: f32,
    z: f32,
}

#[repr(C)]
struct BinauralEffectParams {
    direction: Vector3,
    interpolation: i32,
    spatial_blend: f32,
    hrtf: Handle,
    peak_delays: *mut f32,
}

#[repr(C)]
struct AudioBuffer {
    num_channels: i32,
    num_samples: i32,
    data: *mut *mut f32,
}

type ContextCreate = unsafe extern "system" fn(*mut ContextSettings, *mut Handle) -> i32;
type Release = unsafe extern "system" fn(*mut Handle);
type HrtfCreate =
    unsafe extern "system" fn(Handle, *mut AudioSettings, *mut HrtfSettings, *mut Handle) -> i32;
type BinauralCreate = unsafe extern "system" fn(
    Handle,
    *mut AudioSettings,
    *mut BinauralEffectSettings,
    *mut Handle,
) -> i32;
type BinauralReset = unsafe extern "system" fn(Handle);
type BinauralApply = unsafe extern "system" fn(
    Handle,
    *mut BinauralEffectParams,
    *mut AudioBuffer,
    *mut AudioBuffer,
) -> i32;

/// 読み込み済みの Steam Audio ライブラリーおよびコンテキスト・HRTF。
pub(crate) struct Phonon {
    context: Handle,
    hrtf: Handle,
    settings: (i32, i32),
    context_release: Release,
    hrtf_release: Release,
    binaural_create: BinauralCreate,
    binaural_release: Release,
    binaural_reset: BinauralReset,
    binaural_apply: BinauralApply,
    // 関数ポインターより後に解放される（フィールド宣言順に Drop が実行される）。
    _lib: Library,
}

// SAFETY: Steam Audio のコンテキスト・HRTF・エフェクトはスレッド間で移動可能（同時アクセスがない限り安全）。
// Phonon はミキサーが排他的に所有し、常に単一スレッドからのみアクセスする。
unsafe impl Send for Phonon {}

/// 音源1つ分の HRTF 畳み込み状態。[`Phonon::binaural`] で生成し、同一 `Phonon` に返却して解放する。
pub(crate) struct Binaural(Handle);

// SAFETY: Phonon と同じ。
unsafe impl Send for Binaural {}

/// ライブラリーの検索名。`PANTHER_PHONON` 環境変数でパスを指定可能。未設定時は OS の既定の検索順序に従う（Windows は実行ファイルと同一ディレクトリーが最優先）。
/// Linux の `dlopen` は実行ファイルのディレクトリーを探索しないため、そこに同梱したライブラリーがあればそのパスを指定する。
fn library_name() -> std::ffi::OsString {
    if let Some(path) = std::env::var_os("PANTHER_PHONON") {
        return path;
    }
    let name = format!(
        "{}phonon{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_SUFFIX
    );
    if cfg!(not(windows))
        && let Some(bundled) = std::env::current_exe()
            .ok()
            .and_then(|exe| Some(exe.parent()?.join(&name)))
            .filter(|p| p.exists())
    {
        return bundled.into();
    }
    name.into()
}

unsafe extern "system" fn log(level: i32, message: *const c_char) {
    // SAFETY: Steam Audio は NUL 終端文字列を渡す。
    let message = unsafe { std::ffi::CStr::from_ptr(message) }.to_string_lossy();
    match level {
        2 => logger::error!("steam audio", message = message.trim_end()),
        1 => logger::warn!("steam audio", message = message.trim_end()),
        _ => logger::debug!("steam audio", message = message.trim_end()),
    }
}

impl Phonon {
    /// Steam Audio を読み込み、既定の HRTF を作成する。`frame_size` は [`Self::apply`] に渡す1回分のサンプル数。
    pub(crate) fn load(sampling_rate: u32, frame_size: usize) -> Result<Self, String> {
        Self::load_from(
            std::path::Path::new(&library_name()),
            sampling_rate,
            frame_size,
        )
    }

    /// `name` の Steam Audio を読み込む。テストがフェイクのライブラリーを直接指定するために使う。
    fn load_from(
        name: &std::path::Path,
        sampling_rate: u32,
        frame_size: usize,
    ) -> Result<Self, String> {
        // SAFETY: Steam Audio ライブラリーの読み込みのみ（初期化時に副作用のある処理は実行されない）。
        let lib = unsafe { Library::new(name) }
            .map_err(|e| format!("{}: {e}", name.to_string_lossy()))?;
        // SAFETY: シンボルの型は phonon.h の宣言と一致する。
        unsafe {
            let sym = |n: &[u8]| -> Result<*const c_void, String> {
                lib.get::<*const c_void>(n)
                    .map(|s| *s)
                    .map_err(|e| format!("{}: {e}", String::from_utf8_lossy(n)))
            };
            let context_create: ContextCreate = std::mem::transmute(sym(b"iplContextCreate\0")?);
            let context_release: Release = std::mem::transmute(sym(b"iplContextRelease\0")?);
            let hrtf_create: HrtfCreate = std::mem::transmute(sym(b"iplHRTFCreate\0")?);
            let hrtf_release: Release = std::mem::transmute(sym(b"iplHRTFRelease\0")?);
            let binaural_create: BinauralCreate =
                std::mem::transmute(sym(b"iplBinauralEffectCreate\0")?);
            let binaural_release: Release =
                std::mem::transmute(sym(b"iplBinauralEffectRelease\0")?);
            let binaural_reset: BinauralReset =
                std::mem::transmute(sym(b"iplBinauralEffectReset\0")?);
            let binaural_apply: BinauralApply =
                std::mem::transmute(sym(b"iplBinauralEffectApply\0")?);

            let mut context = ptr::null_mut();
            let mut cs = ContextSettings {
                version: VERSION,
                log_callback: Some(log),
                allocate_callback: ptr::null(),
                free_callback: ptr::null(),
                // AVX512 はクロック低下により性能劣化する場合がある（phonon.h の注意事項）。
                simd_level: SIMD_AVX2,
                flags: 0,
            };
            let status = context_create(&mut cs, &mut context);
            if status != STATUS_SUCCESS {
                return Err(format!("iplContextCreate failed: {status}"));
            }
            let settings = (sampling_rate as i32, frame_size as i32);
            let mut audio = AudioSettings {
                sampling_rate: settings.0,
                frame_size: settings.1,
            };
            let mut hs = HrtfSettings {
                kind: HRTF_DEFAULT,
                sofa_file_name: ptr::null(),
                sofa_data: ptr::null(),
                sofa_data_size: 0,
                volume: 1.0,
                norm_type: HRTF_NORM_NONE,
            };
            let mut hrtf = ptr::null_mut();
            let status = hrtf_create(context, &mut audio, &mut hs, &mut hrtf);
            if status != STATUS_SUCCESS {
                context_release(&mut context);
                return Err(format!("iplHRTFCreate failed: {status}"));
            }
            Ok(Self {
                context,
                hrtf,
                settings,
                context_release,
                hrtf_release,
                binaural_create,
                binaural_release,
                binaural_reset,
                binaural_apply,
                _lib: lib,
            })
        }
    }

    pub(crate) fn binaural(&self) -> Option<Binaural> {
        let mut audio = AudioSettings {
            sampling_rate: self.settings.0,
            frame_size: self.settings.1,
        };
        let mut es = BinauralEffectSettings { hrtf: self.hrtf };
        let mut effect = ptr::null_mut();
        // SAFETY: 有効なコンテキストと HRTF を渡す。
        let status =
            unsafe { (self.binaural_create)(self.context, &mut audio, &mut es, &mut effect) };
        (status == STATUS_SUCCESS).then_some(Binaural(effect))
    }

    /// 前の音声の残響（畳み込みテール）をクリアする。別の音声に再利用する前に呼び出す。
    pub(crate) fn reset(&self, effect: &mut Binaural) {
        // SAFETY: このコンテキストで生成したエフェクト。
        unsafe { (self.binaural_reset)(effect.0) }
    }

    pub(crate) fn release(&self, mut effect: Binaural) {
        // SAFETY: このコンテキストで生成したエフェクトを一度だけ解放する。
        unsafe { (self.binaural_release)(&mut effect.0) }
    }

    /// モノラルの `input` を、リスナーから見た方向 `direction`（リスナー座標系。右 +X・上 +Y・前 -Z の単位ベクトル）から
    /// 聞こえるよう HRTF で畳み込み、`left` / `right` に書き込む。すべての長さは `frame_size`。
    pub(crate) fn apply(
        &self,
        effect: &mut Binaural,
        direction: Vec3,
        input: &mut [f32],
        left: &mut [f32],
        right: &mut [f32],
    ) {
        let n = self.settings.1 as usize;
        debug_assert!(input.len() == n && left.len() == n && right.len() == n);
        let mut params = BinauralEffectParams {
            direction: Vector3 {
                x: direction.x,
                y: direction.y,
                z: direction.z,
            },
            interpolation: INTERPOLATION_NEAREST,
            spatial_blend: 1.0,
            hrtf: self.hrtf,
            peak_delays: ptr::null_mut(),
        };
        let mut in_ptrs = [input.as_mut_ptr()];
        let mut out_ptrs = [left.as_mut_ptr(), right.as_mut_ptr()];
        let mut inb = AudioBuffer {
            num_channels: 1,
            num_samples: n as i32,
            data: in_ptrs.as_mut_ptr(),
        };
        let mut outb = AudioBuffer {
            num_channels: 2,
            num_samples: n as i32,
            data: out_ptrs.as_mut_ptr(),
        };
        // SAFETY: バッファーは `frame_size` 分の長さがあり、呼び出し期間中のみ借用する。
        unsafe { (self.binaural_apply)(effect.0, &mut params, &mut inb, &mut outb) };
    }
}

impl Drop for Phonon {
    fn drop(&mut self) {
        // SAFETY: 生成した順序の逆順に1回ずつ解放する。エフェクトは事前に返却済み。
        unsafe {
            (self.hrtf_release)(&mut self.hrtf);
            (self.context_release)(&mut self.context);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::process::Command;

    /// フェイクの phonon。`ipl*` の8記号を実装し、受け取った設定と呼び出しを検証用の記号で読めるようにする。
    /// variant は `-D` で切り替える（`FAKE_FAIL_CONTEXT` / `FAKE_FAIL_HRTF` / `FAKE_FAIL_BINAURAL` は
    /// 失敗ステータス、`FAKE_OMIT_APPLY` は `iplBinauralEffectApply` を欠く）。
    const FAKE: &str = r#"
#include <stddef.h>
#ifdef _WIN32
#define EXPORT __declspec(dllexport)
#else
#define EXPORT __attribute__((visibility("default")))
#endif

typedef void *Handle;
typedef void (*LogFn)(int, const char*);
struct ContextSettings { unsigned int version; LogFn log_callback; void *allocate_callback; void *free_callback; int simd_level; int flags; };
struct AudioSettings { int sampling_rate; int frame_size; };
struct HrtfSettings { int kind; const char *sofa_file_name; const unsigned char *sofa_data; int sofa_data_size; float volume; int norm_type; };
struct BinauralEffectSettings { Handle hrtf; };
struct Vector3 { float x, y, z; };
struct BinauralEffectParams { struct Vector3 direction; int interpolation; float spatial_blend; Handle hrtf; float *peak_delays; };
struct AudioBuffer { int num_channels; int num_samples; float **data; };

static int fake_context_obj;
static int fake_hrtf_obj;
static int fake_effect_objs[16];
static int fake_effect_next;

static unsigned int rec_version;
static int rec_simd_level, rec_flags, rec_log_callback_set;
static int rec_sampling_rate, rec_frame_size;
static int rec_hrtf_kind, rec_sofa_file_null, rec_sofa_data_null, rec_sofa_size, rec_norm;
static float rec_hrtf_volume;
static int rec_context_matches, rec_binaural_hrtf_matches, rec_params_hrtf_matches;
static int rec_interpolation, rec_peak_delays_null;
static float rec_dir_x, rec_dir_y, rec_dir_z, rec_spatial_blend;
static int rec_in_channels, rec_in_samples, rec_out_channels, rec_out_samples;
static int count_context_create, count_context_release, count_hrtf_create, count_hrtf_release;
static int count_binaural_create, count_binaural_reset, count_binaural_release, count_apply;
static int release_seq[16];
static int release_seq_len;

static void release_common(Handle *handle, int code) {
    if (handle && *handle) {
        if (release_seq_len < 16) release_seq[release_seq_len++] = code;
        *handle = NULL;
    }
}

EXPORT int iplContextCreate(struct ContextSettings *settings, Handle *out) {
    rec_version = settings->version;
    rec_simd_level = settings->simd_level;
    rec_flags = settings->flags;
    rec_log_callback_set = settings->log_callback != NULL;
    count_context_create++;
#ifdef FAKE_FAIL_CONTEXT
    return FAKE_FAIL_CONTEXT;
#endif
    *out = &fake_context_obj;
    return 0;
}
EXPORT void iplContextRelease(Handle *handle) { count_context_release++; release_common(handle, 1); }
EXPORT int iplHRTFCreate(Handle context, struct AudioSettings *audio, struct HrtfSettings *settings, Handle *out) {
    rec_context_matches = context == &fake_context_obj;
    rec_sampling_rate = audio->sampling_rate;
    rec_frame_size = audio->frame_size;
    rec_hrtf_kind = settings->kind;
    rec_sofa_file_null = settings->sofa_file_name == NULL;
    rec_sofa_data_null = settings->sofa_data == NULL;
    rec_sofa_size = settings->sofa_data_size;
    rec_hrtf_volume = settings->volume;
    rec_norm = settings->norm_type;
    count_hrtf_create++;
#ifdef FAKE_FAIL_HRTF
    return FAKE_FAIL_HRTF;
#endif
    *out = &fake_hrtf_obj;
    return 0;
}
EXPORT void iplHRTFRelease(Handle *handle) { count_hrtf_release++; release_common(handle, 2); }
EXPORT int iplBinauralEffectCreate(Handle context, struct AudioSettings *audio, struct BinauralEffectSettings *settings, Handle *out) {
    (void)context;
    rec_sampling_rate = audio->sampling_rate;
    rec_frame_size = audio->frame_size;
    rec_binaural_hrtf_matches = settings->hrtf == &fake_hrtf_obj;
    count_binaural_create++;
#ifdef FAKE_FAIL_BINAURAL
    return FAKE_FAIL_BINAURAL;
#endif
    *out = &fake_effect_objs[fake_effect_next++ % 16];
    return 0;
}
EXPORT void iplBinauralEffectReset(Handle effect) { (void)effect; count_binaural_reset++; }
EXPORT void iplBinauralEffectRelease(Handle *handle) { count_binaural_release++; release_common(handle, 3); }
#ifndef FAKE_OMIT_APPLY
EXPORT int iplBinauralEffectApply(Handle effect, struct BinauralEffectParams *params, struct AudioBuffer *input, struct AudioBuffer *output) {
    (void)effect;
    rec_dir_x = params->direction.x;
    rec_dir_y = params->direction.y;
    rec_dir_z = params->direction.z;
    rec_interpolation = params->interpolation;
    rec_spatial_blend = params->spatial_blend;
    rec_params_hrtf_matches = params->hrtf == &fake_hrtf_obj;
    rec_peak_delays_null = params->peak_delays == NULL;
    rec_in_channels = input->num_channels;
    rec_in_samples = input->num_samples;
    rec_out_channels = output->num_channels;
    rec_out_samples = output->num_samples;
    count_apply++;
    for (int i = 0; i < input->num_samples; i++) {
        float v = input->data[0][i];
        output->data[0][i] = v;
        if (output->num_channels > 1) output->data[1][i] = v;
    }
    return 0;
}
#endif

EXPORT unsigned int fake_context_version(void) { return rec_version; }
EXPORT int fake_simd_level(void) { return rec_simd_level; }
EXPORT int fake_flags(void) { return rec_flags; }
EXPORT int fake_log_callback_set(void) { return rec_log_callback_set; }
EXPORT int fake_sampling_rate(void) { return rec_sampling_rate; }
EXPORT int fake_frame_size(void) { return rec_frame_size; }
EXPORT int fake_hrtf_kind(void) { return rec_hrtf_kind; }
EXPORT int fake_sofa_file_null(void) { return rec_sofa_file_null; }
EXPORT int fake_sofa_data_null(void) { return rec_sofa_data_null; }
EXPORT int fake_sofa_size(void) { return rec_sofa_size; }
EXPORT float fake_hrtf_volume(void) { return rec_hrtf_volume; }
EXPORT int fake_hrtf_norm(void) { return rec_norm; }
EXPORT int fake_context_matches(void) { return rec_context_matches; }
EXPORT int fake_binaural_hrtf_matches(void) { return rec_binaural_hrtf_matches; }
EXPORT int fake_params_hrtf_matches(void) { return rec_params_hrtf_matches; }
EXPORT float fake_dir_x(void) { return rec_dir_x; }
EXPORT float fake_dir_y(void) { return rec_dir_y; }
EXPORT float fake_dir_z(void) { return rec_dir_z; }
EXPORT int fake_interpolation(void) { return rec_interpolation; }
EXPORT float fake_spatial_blend(void) { return rec_spatial_blend; }
EXPORT int fake_peak_delays_null(void) { return rec_peak_delays_null; }
EXPORT int fake_in_channels(void) { return rec_in_channels; }
EXPORT int fake_in_samples(void) { return rec_in_samples; }
EXPORT int fake_out_channels(void) { return rec_out_channels; }
EXPORT int fake_out_samples(void) { return rec_out_samples; }
EXPORT int fake_context_create_count(void) { return count_context_create; }
EXPORT int fake_context_release_count(void) { return count_context_release; }
EXPORT int fake_hrtf_create_count(void) { return count_hrtf_create; }
EXPORT int fake_hrtf_release_count(void) { return count_hrtf_release; }
EXPORT int fake_binaural_create_count(void) { return count_binaural_create; }
EXPORT int fake_binaural_reset_count(void) { return count_binaural_reset; }
EXPORT int fake_binaural_release_count(void) { return count_binaural_release; }
EXPORT int fake_apply_count(void) { return count_apply; }
EXPORT int fake_release_len(void) { return release_seq_len; }
EXPORT int fake_release_at(int index) { return (index >= 0 && index < release_seq_len) ? release_seq[index] : -1; }
"#;

    /// 検証専用の一時ディレクトリーを排他的に作成する。既存のディレクトリーには書き込まない。
    fn fresh_dir(variant: &str) -> PathBuf {
        for attempt in 0..100u32 {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0);
            let dir = std::env::temp_dir().join(format!(
                "test-fake-phonon-{}-{variant}-{nanos}-{attempt}",
                std::process::id()
            ));
            match std::fs::create_dir(&dir) {
                Ok(()) => {
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let _ =
                            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
                    }
                    return dir;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("cannot create {dir:?}: {e}"),
            }
        }
        panic!("cannot create a fresh directory for the fake phonon")
    }

    /// フェイクの phonon をビルドして読み込む（`FAKE_PHONON_<VARIANT>` があればそれを使う）。
    /// 返した `Library` は検証の間保持する。保持しないと `Phonon` の解放でライブラリーが
    /// アンロードされ、フェイク側に記録された状態が読めなくなる。
    fn fake_library(variant: &str, defines: &[&str]) -> (PathBuf, Library) {
        let env_name = format!("FAKE_PHONON_{}", variant.to_uppercase());
        let path = match std::env::var_os(&env_name) {
            Some(path) => PathBuf::from(path),
            None => {
                let dir = fresh_dir(variant);
                let source = dir.join("fake_phonon.c");
                std::fs::write(&source, FAKE).unwrap();
                let name = if cfg!(windows) {
                    "phonon_fake.dll"
                } else {
                    "libphonon_fake.so"
                };
                let out = dir.join(name);
                let compilers: &[&str] = if cfg!(windows) {
                    &["gcc", "cc", "clang"]
                } else {
                    &["cc", "gcc", "clang"]
                };
                let mut built = None;
                for compiler in compilers {
                    let mut cmd = Command::new(compiler);
                    cmd.arg("-shared");
                    if !cfg!(windows) {
                        cmd.arg("-fPIC");
                    }
                    for define in defines {
                        cmd.arg(format!("-D{define}"));
                    }
                    cmd.arg("-o").arg(&out).arg(&source);
                    match cmd.output() {
                        Ok(output) if output.status.success() => {
                            built = Some(out.clone());
                            break;
                        }
                        Ok(output) => panic!(
                            "{compiler} failed: {}",
                            String::from_utf8_lossy(&output.stderr)
                        ),
                        Err(_) => continue,
                    }
                }
                built.expect("no C compiler (cc/gcc/clang) found to build the fake phonon")
            }
        };
        // SAFETY: フェイクのライブラリーであり、読み込み時の初期化は検証用の記録だけである。
        let library = unsafe { Library::new(&path) }.expect("load the fake phonon");
        (path, library)
    }

    /// フェイクのライブラリーにある検証専用の記号を呼ぶ。
    fn fake_value<T>(library: &Library, name: &[u8]) -> T
    where
        T: Copy,
    {
        // SAFETY: 検証専用の記号は、名前と型がここで決めた形と一致する。
        unsafe {
            let symbol = library
                .get::<unsafe extern "C" fn() -> T>(name)
                .expect("fake symbol");
            symbol()
        }
    }

    fn count(library: &Library, name: &[u8]) -> i32 {
        fake_value::<i32>(library, name)
    }

    /// 解放順序の記録を読む（1=コンテキスト、2=HRTF、3=エフェクト）。
    fn release_at(library: &Library, index: i32) -> i32 {
        // SAFETY: `fake_release_at` は決まった形で順序の記録を読む。
        unsafe {
            let symbol = library
                .get::<unsafe extern "C" fn(i32) -> i32>(b"fake_release_at\0")
                .expect("fake symbol");
            symbol(index)
        }
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    #[ignore = "builds a fake phonon with a C compiler and exercises Phonon load/apply/release"]
    fn fake_phonon_load_apply_release_and_failures() {
        // 正常系: 設定の受け渡し、`apply` のバッファー配線、解放の順序。
        let (path, fake) = fake_library("normal", &[]);
        let phonon = Phonon::load_from(&path, 48_000, 256).expect("load the fake phonon");
        assert_eq!(fake_value::<u32>(&fake, b"fake_context_version\0"), VERSION);
        assert_eq!(count(&fake, b"fake_simd_level\0"), SIMD_AVX2);
        assert_eq!(count(&fake, b"fake_flags\0"), 0);
        assert_eq!(count(&fake, b"fake_log_callback_set\0"), 1);
        assert_eq!(count(&fake, b"fake_sampling_rate\0"), 48_000);
        assert_eq!(count(&fake, b"fake_frame_size\0"), 256);
        assert_eq!(count(&fake, b"fake_context_matches\0"), 1);
        assert_eq!(count(&fake, b"fake_hrtf_kind\0"), HRTF_DEFAULT);
        assert_eq!(count(&fake, b"fake_sofa_file_null\0"), 1);
        assert_eq!(count(&fake, b"fake_sofa_data_null\0"), 1);
        assert_eq!(count(&fake, b"fake_sofa_size\0"), 0);
        assert!(near(fake_value::<f32>(&fake, b"fake_hrtf_volume\0"), 1.0));
        assert_eq!(count(&fake, b"fake_hrtf_norm\0"), HRTF_NORM_NONE);
        assert_eq!(count(&fake, b"fake_context_create_count\0"), 1);
        assert_eq!(count(&fake, b"fake_hrtf_create_count\0"), 1);
        assert_eq!(count(&fake, b"fake_release_len\0"), 0);

        let mut effect = phonon.binaural().expect("create a binaural effect");
        assert_eq!(count(&fake, b"fake_binaural_create_count\0"), 1);
        assert_eq!(count(&fake, b"fake_binaural_hrtf_matches\0"), 1);

        let input: Vec<f32> = (0..256).map(|i| i as f32 * 0.001 - 0.1).collect();
        let mut mono = input.clone();
        let mut left = vec![0.0f32; 256];
        let mut right = vec![0.0f32; 256];
        phonon.apply(
            &mut effect,
            Vec3::new(0.5, -0.25, 2.0),
            &mut mono,
            &mut left,
            &mut right,
        );
        assert!(near(fake_value::<f32>(&fake, b"fake_dir_x\0"), 0.5));
        assert!(near(fake_value::<f32>(&fake, b"fake_dir_y\0"), -0.25));
        assert!(near(fake_value::<f32>(&fake, b"fake_dir_z\0"), 2.0));
        assert_eq!(count(&fake, b"fake_interpolation\0"), INTERPOLATION_NEAREST);
        assert!(near(fake_value::<f32>(&fake, b"fake_spatial_blend\0"), 1.0));
        assert_eq!(count(&fake, b"fake_params_hrtf_matches\0"), 1);
        assert_eq!(count(&fake, b"fake_peak_delays_null\0"), 1);
        assert_eq!(count(&fake, b"fake_in_channels\0"), 1);
        assert_eq!(count(&fake, b"fake_in_samples\0"), 256);
        assert_eq!(count(&fake, b"fake_out_channels\0"), 2);
        assert_eq!(count(&fake, b"fake_out_samples\0"), 256);
        assert_eq!(count(&fake, b"fake_apply_count\0"), 1);
        // フェイクの `apply` はモノラル入力を左右へそのまま写す。音響特性ではなくバッファーの配線を確認する。
        assert_eq!(left, input);
        assert_eq!(right, input);

        phonon.reset(&mut effect);
        assert_eq!(count(&fake, b"fake_binaural_reset_count\0"), 1);
        phonon.release(effect);
        assert_eq!(count(&fake, b"fake_binaural_release_count\0"), 1);
        assert_eq!(count(&fake, b"fake_release_len\0"), 1);
        assert_eq!(release_at(&fake, 0), 3);
        drop(phonon);
        assert_eq!(count(&fake, b"fake_hrtf_release_count\0"), 1);
        assert_eq!(count(&fake, b"fake_context_release_count\0"), 1);
        // 解放の順序: エフェクト、HRTF、コンテキスト。
        assert_eq!(count(&fake, b"fake_release_len\0"), 3);
        assert_eq!(release_at(&fake, 1), 2);
        assert_eq!(release_at(&fake, 2), 1);

        // コンテキスト作成の失敗: 後続は呼ばれず、解放もされない。
        let (path, fake) = fake_library("fail_context", &["FAKE_FAIL_CONTEXT=7"]);
        let err = match Phonon::load_from(&path, 48_000, 256) {
            Ok(_) => panic!("context creation must fail"),
            Err(e) => e,
        };
        assert!(err.contains("iplContextCreate failed: 7"), "{err}");
        assert_eq!(count(&fake, b"fake_context_create_count\0"), 1);
        assert_eq!(count(&fake, b"fake_hrtf_create_count\0"), 0);
        assert_eq!(count(&fake, b"fake_context_release_count\0"), 0);

        // HRTF 作成の失敗: コンテキストだけが解放される。
        let (path, fake) = fake_library("fail_hrtf", &["FAKE_FAIL_HRTF=3"]);
        let err = match Phonon::load_from(&path, 48_000, 256) {
            Ok(_) => panic!("HRTF creation must fail"),
            Err(e) => e,
        };
        assert!(err.contains("iplHRTFCreate failed: 3"), "{err}");
        assert_eq!(count(&fake, b"fake_hrtf_create_count\0"), 1);
        assert_eq!(count(&fake, b"fake_context_release_count\0"), 1);
        assert_eq!(count(&fake, b"fake_hrtf_release_count\0"), 0);
        assert_eq!(count(&fake, b"fake_release_len\0"), 1);
        assert_eq!(release_at(&fake, 0), 1);

        // エフェクト作成の失敗: 読み込みは成功し、エフェクトだけが作れない。
        let (path, fake) = fake_library("fail_binaural", &["FAKE_FAIL_BINAURAL=5"]);
        let phonon =
            Phonon::load_from(&path, 48_000, 256).expect("load with a failing binaural create");
        assert!(phonon.binaural().is_none());
        assert_eq!(count(&fake, b"fake_binaural_create_count\0"), 1);
        drop(phonon);
        assert_eq!(count(&fake, b"fake_release_len\0"), 2);
        assert_eq!(release_at(&fake, 0), 2);
        assert_eq!(release_at(&fake, 1), 1);

        // 記号の欠落: 読み込みエラーに欠けた記号名が含まれる。
        let (path, _fake) = fake_library("omit_apply", &["FAKE_OMIT_APPLY=1"]);
        let err = match Phonon::load_from(&path, 48_000, 256) {
            Ok(_) => panic!("a missing symbol must fail"),
            Err(e) => e,
        };
        assert!(err.contains("iplBinauralEffectApply"), "{err}");
    }
}
