//! フェイクの `libmonado` をビルドして読み込み、[`monado::Connection`] の FFI をすべて通す検証。
//! 実ランタイムが無くても、シンボル名・呼び出し規約・構造体の並びが `monado.h` と合うか確認する。
//! 実行には C コンパイラが必要なため既定では無効にし、明示したときだけ実行する。
//! フェイクライブラリーの場所を `FAKE_LIBMONADO` で指定することもできる（その場合はビルドしない）。

use std::path::PathBuf;
use std::process::Command;

/// フェイクの `libmonado`。クライアント3件（VRChat が主アプリ）、デバイス5件
/// （HMD は充電中、左コントローラーは42%、右は残量なし、手は取得失敗、Tracker は数値でない残量）を返す。
const FAKE: &str = r#"
#include <stdlib.h>
#include <string.h>
#include <stdbool.h>
#include <math.h>
#include <stdatomic.h>

static const unsigned int client_ids[3] = {11, 22, 33};
static const char *client_names[3] = {"VRChat", "test", "wayvr"};
static const int client_overlay[3] = {0, 1, 1};
static _Atomic unsigned int primary_id = 11;
static _Atomic unsigned int focused_id = 11;
static int recenter_count = 0;
static _Atomic unsigned int io_masks[3] = {0, 0, 0};
static _Atomic int gone[3] = {0, 0, 0};
static _Atomic int fail_update = 0;
static _Atomic int fail_blocks = 0;
static _Atomic int failed_updates = 0;
static _Atomic int update_calls = 0;
static _Atomic int fail_update_at = -1;

struct pose { float orientation[4]; float position[3]; };
static struct pose ref_offsets[5];
static struct pose origin_offsets[2];
static float chroma_values[9] = {0};
static int ref_set_count = 0;

int mnd_root_create(void **out_root) { *out_root = malloc(1); return *out_root ? 0 : -3; }
void mnd_root_destroy(void **root_ptr) { free(*root_ptr); *root_ptr = 0; }
int mnd_root_update_client_list(void *root) {
    (void)root;
    int call = atomic_fetch_add(&update_calls, 1);
    if (atomic_load(&fail_update) || call == atomic_load(&fail_update_at)) {
        atomic_fetch_add(&failed_updates, 1);
        return -4;
    }
    return 0;
}
int fake_update_calls(void) { return atomic_load(&update_calls); }
int fake_failed_updates(void) { return atomic_load(&failed_updates); }
void fake_fail_update_at(int at) { atomic_store(&fail_update_at, at); }
int mnd_root_get_number_clients(void *root, unsigned int *out_num) {
    (void)root; int n = 0; for (int i = 0; i < 3; i++) if (!atomic_load(&gone[i])) n++;
    *out_num = (unsigned int)n; return 0;
}
int mnd_root_get_client_id_at_index(void *root, unsigned int index, unsigned int *out_id) {
    (void)root;
    for (int i = 0; i < 3; i++) {
        if (atomic_load(&gone[i])) continue;
        if (index == 0) { *out_id = client_ids[i]; return 0; }
        index--;
    }
    return -2;
}
void fake_remove(unsigned int id) {
    for (int i = 0; i < 3; i++) if (client_ids[i] == id) atomic_store(&gone[i], 1);
}
void fake_fail_update(int fail) { atomic_store(&fail_update, fail); }
static int client_index(unsigned int id) {
    for (int i = 0; i < 3; i++) if (client_ids[i] == id) return i;
    return -1;
}
int mnd_root_get_client_name(void *root, unsigned int id, const char **out_name) {
    (void)root; int i = client_index(id); if (i < 0) return -2; *out_name = client_names[i]; return 0;
}
int mnd_root_get_client_state(void *root, unsigned int id, unsigned int *out_flags) {
    (void)root; int i = client_index(id); if (i < 0) return -2;
    unsigned int flags = 0;
    if (id == atomic_load(&primary_id)) flags |= 1u;
    if (id == atomic_load(&focused_id)) flags |= 1u << 3;
    if (client_overlay[i]) flags |= 1u << 4;
    unsigned int mask = atomic_load(&io_masks[i]);
    if (mask & 1u) flags |= 1u << 6;
    if (mask & 2u) flags |= 1u << 7;
    if (mask & 4u) flags |= 1u << 8;
    if (mask & 8u) flags |= 1u << 9;
    *out_flags = flags; return 0;
}
int mnd_root_set_client_io_blocks(void *root, unsigned int id, unsigned int mask) {
    (void)root; if (atomic_load(&fail_blocks)) return -5;
    int i = client_index(id); if (i < 0) return -2;
    atomic_store(&io_masks[i], mask); return 0;
}
void fake_fail_blocks(int fail) { atomic_store(&fail_blocks, fail); }
unsigned int fake_io_mask(unsigned int id) {
    int i = client_index(id); return i < 0 ? 0 : atomic_load(&io_masks[i]);
}
void fake_set_primary(unsigned int id) { atomic_store(&primary_id, id); }
int mnd_root_set_client_primary(void *root, unsigned int id) {
    (void)root; if (client_index(id) < 0) return -2; atomic_store(&primary_id, id); return 0;
}
int mnd_root_set_client_focused(void *root, unsigned int id) {
    (void)root; if (client_index(id) < 0) return -2; atomic_store(&focused_id, id); return 0;
}
int mnd_root_recenter_local_spaces(void *root) { (void)root; recenter_count++; return 0; }
int fake_recenter_count(void) { return recenter_count; }

int mnd_root_get_device_count(void *root, unsigned int *out_count) { (void)root; *out_count = 5; return 0; }
int mnd_root_get_device_info_string(void *root, unsigned int index, unsigned int prop, const char **out) {
    static const char *names[5] = {"HMD", "Controller L", "Controller R", "Hand", "Tracker"};
    (void)root;
    if (prop != 0 || index >= 5) return -6;
    // 4 件目（Hand）は新しい取得を失敗させ、非推奨の取得への置き換えを通す。
    if (index == 3) return -6;
    *out = names[index]; return 0;
}
int mnd_root_get_device_info(void *root, unsigned int index, unsigned int *out_id, const char **out) {
    static const char *names[5] = {"HMD", "Controller L", "Controller R", "Hand", "Tracker"};
    (void)root; if (index >= 5) return -6; *out_id = 100 + index; *out = names[index]; return 0;
}
int mnd_root_get_device_from_role(void *root, const char *name, int *out_index) {
    (void)root;
    if (!strcmp(name, "head")) *out_index = 0;
    else if (!strcmp(name, "left")) *out_index = 1;
    else if (!strcmp(name, "right")) *out_index = 2;
    else if (!strcmp(name, "hand-tracking-unobstructed-left")) *out_index = 3;
    else if (!strcmp(name, "eyes") || !strcmp(name, "gamepad")) *out_index = -1;
    else if (!strcmp(name, "hand-tracking-unobstructed-right")) *out_index = -1;
    else if (!strcmp(name, "hand-tracking-conforming-left")) *out_index = -1;
    // hand-tracking-conforming-right は成功を返さない（取得できない役目として落とされる）。
    else return -2;
    return 0;
}
int mnd_root_get_device_battery_status(void *root, unsigned int index, bool *present, bool *charging, float *charge) {
    (void)root;
    switch (index) {
        // 範囲を超えた残量は 1 に収められる。
        case 0: *present = true; *charging = true; *charge = 1.5f; return 0;
        case 1: *present = true; *charging = false; *charge = 0.42f; return 0;
        case 2: *present = false; *charging = false; *charge = 0.0f; return 0;
        case 4: *present = true; *charging = false; *charge = NAN; return 0;
        default: return -4;
    }
}
int mnd_root_get_reference_space_offset(void *root, unsigned int type, struct pose *out) {
    (void)root; if (type >= 5) return -7; *out = ref_offsets[type]; return 0;
}
int mnd_root_set_reference_space_offset(void *root, unsigned int type, const struct pose *offset) {
    (void)root; if (type >= 5) return -7; ref_offsets[type] = *offset; ref_set_count++; return 0;
}
int fake_ref_set_count(void) { return ref_set_count; }
int mnd_root_get_tracking_origin_count(void *root, unsigned int *out_count) { (void)root; *out_count = 2; return 0; }
int mnd_root_get_tracking_origin_name(void *root, unsigned int index, const char **out) {
    static const char *names[2] = {"local", "stage"};
    (void)root; if (index >= 2) return -2; *out = names[index]; return 0;
}
int mnd_root_get_tracking_origin_offset(void *root, unsigned int index, struct pose *out) {
    (void)root; if (index >= 2) return -2; *out = origin_offsets[index]; return 0;
}
int mnd_root_set_tracking_origin_offset(void *root, unsigned int index, const struct pose *offset) {
    (void)root; if (index >= 2) return -2; origin_offsets[index] = *offset; return 0;
}
struct hsv { float h, s, v; };
int mnd_root_set_chroma_key_params(void *root, struct hsv hsv_min, struct hsv hsv_max, float curve, float despill) {
    (void)root;
    chroma_values[0] = hsv_min.h; chroma_values[1] = hsv_min.s; chroma_values[2] = hsv_min.v;
    chroma_values[3] = hsv_max.h; chroma_values[4] = hsv_max.s; chroma_values[5] = hsv_max.v;
    chroma_values[6] = curve; chroma_values[7] = despill; chroma_values[8] = 1.0f;
    return 0;
}
void fake_chroma(float *out) { for (int i = 0; i < 9; i++) out[i] = chroma_values[i]; }
"#;

/// シンボルの少ない古いフェイクの `libmonado`。デバイス名は非推奨の取得だけを持ち、2件目では失敗する。
/// 役目・電池・書き込み系・トラッキング原点の名前と補正の記号が無い。
const LEGACY: &str = r#"
#include <stdlib.h>
int mnd_root_create(void **out_root) { *out_root = malloc(1); return *out_root ? 0 : -3; }
void mnd_root_destroy(void **root_ptr) { free(*root_ptr); *root_ptr = 0; }
int mnd_root_update_client_list(void *root) { (void)root; return 0; }
int mnd_root_get_number_clients(void *root, unsigned int *out_num) { (void)root; *out_num = 1; return 0; }
int mnd_root_get_client_id_at_index(void *root, unsigned int index, unsigned int *out_id) { (void)root; (void)index; *out_id = 55; return 0; }
int mnd_root_get_client_name(void *root, unsigned int id, const char **out_name) { (void)root; (void)id; (void)out_name; return -2; }
int mnd_root_get_client_state(void *root, unsigned int id, unsigned int *out_flags) { (void)root; (void)id; *out_flags = 0; return 0; }
int mnd_root_get_device_count(void *root, unsigned int *out_count) { (void)root; *out_count = 2; return 0; }
int mnd_root_get_device_info(void *root, unsigned int index, unsigned int *out_id, const char **out) {
    (void)root;
    if (index != 0) return -2;
    *out_id = 7; *out = "OldHMD"; return 0;
}
int mnd_root_get_tracking_origin_count(void *root, unsigned int *out_count) { (void)root; *out_count = 1; return 0; }
"#;

/// 一覧の取得がすべて失敗するフェイクの `libmonado`。
const BROKEN: &str = r#"
#include <stdlib.h>
int mnd_root_create(void **out_root) { *out_root = malloc(1); return *out_root ? 0 : -3; }
void mnd_root_destroy(void **root_ptr) { free(*root_ptr); *root_ptr = 0; }
int mnd_root_update_client_list(void *root) { (void)root; return -1; }
int mnd_root_get_number_clients(void *root, unsigned int *out_num) { (void)root; *out_num = 0; return 0; }
int mnd_root_get_client_id_at_index(void *root, unsigned int index, unsigned int *out_id) { (void)root; (void)index; (void)out_id; return -2; }
int mnd_root_get_client_name(void *root, unsigned int id, const char **out_name) { (void)root; (void)id; (void)out_name; return -2; }
int mnd_root_get_client_state(void *root, unsigned int id, unsigned int *out_flags) { (void)root; (void)id; (void)out_flags; return -2; }
int mnd_root_get_device_count(void *root, unsigned int *out_count) { (void)root; (void)out_count; return -1; }
int mnd_root_get_tracking_origin_count(void *root, unsigned int *out_count) { (void)root; (void)out_count; return -1; }
"#;

/// 検証用のディレクトリーを、最初から他者に見えない権限で作る。
fn create_private_dir(dir: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(0o700).create(dir).unwrap();
    }
    #[cfg(not(unix))]
    std::fs::create_dir(dir).unwrap();
}

/// フェイクの `libmonado` をビルドする（`FAKE_LIBMONADO` があればそれを使う）。
fn fake_library() -> PathBuf {
    if let Ok(path) = std::env::var("FAKE_LIBMONADO") {
        return PathBuf::from(path);
    }
    build_fake("fake", FAKE)
}

/// `source` のフェイクの `libmonado` をビルドして、そのパスを返す。ファイル名は `tag` で区別する。
fn build_fake(tag: &str, source: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("test-fake-monado-{}-{tag}", std::process::id()));
    // 既存のディレクトリーを流用しない（予測できる一時パスに他者のファイルを置かせないため）。
    match std::fs::remove_dir_all(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => panic!("cannot remove {}: {e}", dir.display()),
    }
    create_private_dir(&dir);
    let source_path = dir.join(format!("fake_monado_{tag}.c"));
    std::fs::write(&source_path, source).unwrap();
    let (name, shared_arg) = if cfg!(windows) {
        (format!("libmonado_{tag}.dll"), "-shared")
    } else {
        (format!("libmonado_{tag}.so"), "-shared")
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
        cmd.arg(shared_arg);
        if !cfg!(windows) {
            cmd.arg("-fPIC");
        }
        cmd.arg("-o").arg(&out).arg(&source_path);
        match cmd.output() {
            Ok(output) if output.status.success() => {
                built = Some(out.clone());
                break;
            }
            Ok(output) => {
                panic!(
                    "{compiler} failed: {}",
                    String::from_utf8_lossy(&output.stderr)
                )
            }
            Err(_) => continue,
        }
    }
    built.expect("no C compiler (cc/gcc/clang) found to build the fake libmonado")
}

/// フェイクライブラリーの隣にあるランタイムライブラリーのパス（名前の置き換えでフェイク側を探させる）。
/// ファイル名の `libmonado_` を `libopenxr_` に置き換える（`connect_runtime` の置き換えと対になる）。
fn runtime_beside(library_path: &std::path::Path) -> PathBuf {
    let file = library_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name = if let Some(rest) = file.strip_prefix("libmonado_") {
        format!("libopenxr_{rest}")
    } else if cfg!(windows) {
        "libopenxr_fake.dll".to_owned()
    } else {
        "libopenxr_fake.so".to_owned()
    };
    library_path.with_file_name(name)
}

/// フェイクの `libmonado` に接続する（`connect_runtime` の名前の置き換えも通す）。
fn connect_fake(library_path: &std::path::Path) -> monado::Connection {
    monado::connect_runtime(&runtime_beside(library_path)).expect("connect to the fake libmonado")
}

/// フェイクライブラリーにある検証専用のシンボルを呼ぶ。
fn fake_value<T>(library: &libloading::Library, name: &[u8]) -> T
where
    T: Copy,
{
    // SAFETY: フェイクライブラリーの検証専用のシンボルは、名前と型がここで決めた形と一致する。
    unsafe {
        let symbol = library
            .get::<unsafe extern "C" fn() -> T>(name)
            .expect("fake symbol");
        symbol()
    }
}

/// フェイク側の遮断の種類を直接設定する（ほかのソフトの設定を再現する）。
fn fake_set_blocks(library: &libloading::Library, id: u32, mask: u32) {
    // SAFETY: フェイクライブラリーのシンボルで、形は `mnd_root_set_client_io_blocks` と一致する。
    unsafe {
        let set = library
            .get::<unsafe extern "C" fn(*mut std::ffi::c_void, u32, u32) -> i32>(
                b"mnd_root_set_client_io_blocks\0",
            )
            .expect("fake io blocks");
        assert_eq!(set(std::ptr::null_mut(), id, mask), 0);
    }
}

/// フェイク側で保持している、クライアント `id` の遮断の種類。
fn fake_mask(library: &libloading::Library, id: u32) -> u32 {
    // SAFETY: フェイクライブラリーの検証専用のシンボルは、名前と型がここで決めた形と一致する。
    unsafe {
        let symbol = library
            .get::<unsafe extern "C" fn(u32) -> u32>(b"fake_io_mask\0")
            .expect("fake io mask");
        symbol(id)
    }
}

/// フェイク側の一覧取得の失敗フラグを設定する。
fn fake_fail_update(library: &libloading::Library, fail: i32) {
    // SAFETY: フェイクライブラリーの検証専用のシンボルで、形はここで決めたものと一致する。
    unsafe {
        let set = library
            .get::<unsafe extern "C" fn(i32)>(b"fake_fail_update\0")
            .expect("fake fail update");
        set(fail);
    }
}

/// フェイク側の遮断設定の失敗フラグを設定する。
fn fake_fail_blocks(library: &libloading::Library, fail: i32) {
    // SAFETY: フェイクライブラリーの検証専用のシンボルで、形はここで決めたものと一致する。
    unsafe {
        let set = library
            .get::<unsafe extern "C" fn(i32)>(b"fake_fail_blocks\0")
            .expect("fake fail blocks");
        set(fail);
    }
}

/// フェイク側で、通し番号 `at` の一覧取得だけを失敗させる（-1 で解除）。
fn fake_fail_update_at(library: &libloading::Library, at: i32) {
    // SAFETY: フェイクライブラリーの検証専用のシンボルで、形はここで決めたものと一致する。
    unsafe {
        let set = library
            .get::<unsafe extern "C" fn(i32)>(b"fake_fail_update_at\0")
            .expect("fake fail update at");
        set(at);
    }
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
#[ignore = "builds a fake libmonado with a C compiler and exercises every FFI entry point"]
fn the_connection_talks_to_the_fake_libmonado() {
    use monado::{ChromaKey, Pose, ReferenceSpace, Role};
    use openxr_scene::{BlockOutcome, Primary, PrimaryProbe};

    let library_path = fake_library();
    // ランタイムライブラリーの隣にある `libmonado` として探させる（名前の置き換えも確認する）。
    let runtime = runtime_beside(&library_path);
    let mut conn = monado::connect_runtime(&runtime).expect("connect to the fake libmonado");
    // `Opener` としての接続も、同じ探し方で主アプリを判別できる。
    let mut probe = monado::open(&runtime).expect("open the fake libmonado");
    assert_eq!(probe.primary(), Primary::Named("VRChat".into()));
    drop(probe);

    // クライアントの一覧と主アプリの判別。
    let clients = conn.clients().expect("clients");
    assert_eq!(clients.len(), 3);
    assert_eq!(clients[0].name, "VRChat");
    assert!(clients[0].primary && clients[0].focused && !clients[0].overlay);
    assert!(clients[1].overlay && clients[2].overlay);
    assert_eq!(conn.primary(), Primary::Named("VRChat".into()));

    // デバイスの一覧・役目・電池。
    let devices = conn.devices().expect("devices");
    assert_eq!(devices.len(), 5);
    assert_eq!(devices[0].name, "HMD");
    assert_eq!(devices[0].role, Some(Role::Head));
    assert_eq!(devices[1].role, Some(Role::Left));
    assert_eq!(devices[2].role, Some(Role::Right));
    // 新しい取得が失敗する4件目は、非推奨の取得から名前を読む。
    assert_eq!(devices[3].name, "Hand");
    assert_eq!(devices[3].role, Some(Role::HandLeft));
    assert_eq!(devices[4].name, "Tracker");
    assert_eq!(devices[4].role, None);
    let hmd = devices[0].battery.expect("hmd battery");
    assert!(near(hmd.charge, 1.0) && hmd.charging);
    let left = devices[1].battery.expect("left battery");
    assert!(near(left.charge, 0.42) && !left.charging);
    // 申告なし、取得失敗、数値でない残量は、どれも電池なしになる。
    assert_eq!(devices[2].battery, None);
    assert_eq!(devices[3].battery, None);
    assert_eq!(devices[4].battery, None);

    // 主アプリとフォーカスの切り替え。
    assert!(conn.set_primary_by_name("test"));
    assert!(!conn.set_primary_by_name("missing"));
    assert!(conn.set_focused_by_name("wayvr"));
    let clients = conn.clients().expect("clients after switching");
    assert!(clients[1].primary && !clients[0].primary);
    assert!(clients[2].focused && !clients[0].focused);
    assert_eq!(conn.primary(), Primary::Named("test".into()));

    // 位置の基準と原点。
    assert!(conn.recenter());
    let offset = Pose {
        orientation: [0.0, 1.0, 0.0, 0.0],
        position: [0.1, -0.2, 0.3],
    };
    assert!(conn.set_reference_space_offset(ReferenceSpace::Stage, offset));
    let got = conn
        .reference_space_offset(ReferenceSpace::Stage)
        .expect("stage offset");
    assert_eq!(got.orientation, offset.orientation);
    assert_eq!(got.position, offset.position);
    let nan = Pose {
        orientation: [f32::NAN, 0.0, 0.0, 1.0],
        position: [0.0; 3],
    };
    assert!(!conn.set_reference_space_offset(ReferenceSpace::Stage, nan));

    let origins = conn.tracking_origins().expect("tracking origins");
    assert_eq!(origins.len(), 2);
    assert_eq!(origins[0].name, "local");
    assert_eq!(origins[1].name, "stage");
    assert!(conn.set_tracking_origin_offset(1, offset));
    let origins = conn
        .tracking_origins()
        .expect("tracking origins after setting");
    assert_eq!(origins[1].offset, Some(offset));

    // クロマキー（構造体を値で渡す）。
    let key = ChromaKey {
        min: [0.3, 0.5, 0.5],
        max: [0.4, 1.0, 1.0],
        curve: 1.5,
        despill: 0.25,
    };
    assert!(conn.set_chroma_key(key));
    let bad = ChromaKey {
        curve: f32::NAN,
        ..key
    };
    assert!(!conn.set_chroma_key(bad));

    // 入力の遮断。姿勢の遮断（1）を先に置き、設定と解除でそれが残ることを確認する。
    assert!(conn.set_client_primary(11));
    // SAFETY: フェイクライブラリーであり、読み込み時の初期化は検証用の記録だけである。
    let fake = unsafe { libloading::Library::new(&library_path) }.expect("load the fake again");

    // ほかのソフトが先に同じビットを立てていたら、解除してもそのビットは残す。
    fake_set_blocks(&fake, 11, 1 | 4);
    assert_eq!(conn.set_primary_input_blocked(true), BlockOutcome::Done);
    assert_eq!(fake_mask(&fake, 11), 1 | 4);
    assert_eq!(conn.set_primary_input_blocked(false), BlockOutcome::Done);
    assert_eq!(fake_mask(&fake, 11), 1 | 4);
    // 遮断したまま外部で解除されたら、判別で設定し直し、今度は所有する。
    fake_set_blocks(&fake, 11, 1 | 4);
    assert_eq!(conn.set_primary_input_blocked(true), BlockOutcome::Done);
    fake_set_blocks(&fake, 11, 1);
    assert_eq!(conn.primary(), Primary::Named("VRChat".into()));
    assert_eq!(fake_mask(&fake, 11), 1 | 4);
    assert_eq!(conn.set_primary_input_blocked(false), BlockOutcome::Done);
    assert_eq!(fake_mask(&fake, 11), 1);

    // 所有権を失ったあとで設定し直すと、再び所有する。
    fake_set_blocks(&fake, 11, 1);
    assert_eq!(fake_mask(&fake, 11), 1);
    assert_eq!(conn.clients().expect("clients")[0].blocked, 1);
    conn.set_primary_input_blocked(true);
    assert_eq!(fake_mask(&fake, 11), 1 | 4);
    assert!(conn.primary_input_blocked());

    // 主アプリが入れ替わったら、古い側を解除して新しい側へ設定し直す。
    assert!(conn.set_client_primary(22));
    assert_eq!(conn.primary(), Primary::Named("test".into()));
    assert_eq!(fake_mask(&fake, 11), 1);
    assert_eq!(fake_mask(&fake, 22), 4);

    // 主アプリが無くなったら遮断を解除し、主アプリが無いまま設定しても何も起きない。
    // SAFETY: フェイクライブラリーの検証専用のシンボルであり、形はここで決めたものと一致する。
    unsafe {
        let set_primary = fake
            .get::<unsafe extern "C" fn(u32)>(b"fake_set_primary\0")
            .expect("fake set primary");
        set_primary(0);
        assert_eq!(conn.primary(), Primary::Absent);
        assert_eq!(fake_mask(&fake, 22), 0);
        conn.set_primary_input_blocked(true);
        assert_eq!(fake_mask(&fake, 22), 0);
        set_primary(11);
    }
    conn.set_primary_input_blocked(true);
    assert_eq!(fake_mask(&fake, 11), 1 | 4);
    conn.set_primary_input_blocked(false);
    assert_eq!(fake_mask(&fake, 11), 1);

    // 接続を閉じるときに、自分が設定した遮断を解除する。
    let mut conn2 = monado::connect_runtime(&runtime).expect("second connection");
    conn2.set_primary_input_blocked(true);
    assert_eq!(fake_mask(&fake, 11), 1 | 4);
    drop(conn2);
    assert_eq!(fake_mask(&fake, 11), 1);

    // 異常終了の残存。設定した接続を解除せずに捨て、次で残存を解除する。
    let mut conn3 = monado::connect_runtime(&runtime).expect("third connection");
    conn3.set_primary_input_blocked(true);
    assert_eq!(fake_mask(&fake, 11), 1 | 4);
    std::mem::forget(conn3);
    let mut conn4 = monado::connect_runtime(&runtime).expect("fourth connection");
    conn4.clear_leftover_input_block();
    assert_eq!(fake_mask(&fake, 11), 1);

    // ほかのソフトが遮断だけを解除していたら、主アプリの判別で設定し直す。
    conn.set_primary_input_blocked(true);
    assert_eq!(fake_mask(&fake, 11), 1 | 4);
    fake_set_blocks(&fake, 11, 1);
    assert_eq!(conn.primary(), Primary::Named("VRChat".into()));
    assert_eq!(fake_mask(&fake, 11), 1 | 4);

    // 一覧が読めない間は設定も解除もできず、戻ったら再試行で進められる。
    // SAFETY: フェイクライブラリーの検証専用のシンボルであり、形はここで決めたものと一致する。
    unsafe {
        let fail = fake
            .get::<unsafe extern "C" fn(i32)>(b"fake_fail_update\0")
            .expect("fake fail update");
        fail(1);
        assert_eq!(conn.set_primary_input_blocked(true), BlockOutcome::Retry);
        fail(0);
    }
    assert_eq!(conn.set_primary_input_blocked(true), BlockOutcome::Done);
    assert_eq!(fake_mask(&fake, 11), 1 | 4);
    // SAFETY: フェイクライブラリーの検証専用のシンボルであり、形はここで決めたものと一致する。
    unsafe {
        let fail = fake
            .get::<unsafe extern "C" fn(i32)>(b"fake_fail_update\0")
            .expect("fake fail update");
        fail(1);
        assert_eq!(conn.set_primary_input_blocked(false), BlockOutcome::Retry);
        fail(0);
    }
    assert_eq!(conn.set_primary_input_blocked(false), BlockOutcome::Done);
    assert_eq!(fake_mask(&fake, 11), 1);
    // 再設定してから切断のケースへ進む。
    assert_eq!(conn.set_primary_input_blocked(true), BlockOutcome::Done);
    assert_eq!(fake_mask(&fake, 11), 1 | 4);

    // 解除に失敗したまま主アプリが入れ替わり、再び遮断を要求されたら、
    // 前の対象の解除を引き継いでから新しい対象へ移る。
    // SAFETY: フェイクライブラリーの検証専用のシンボルであり、形はここで決めたものと一致する。
    unsafe {
        let fail = fake
            .get::<unsafe extern "C" fn(i32)>(b"fake_fail_update\0")
            .expect("fake fail update");
        fail(1);
        assert_eq!(conn.set_primary_input_blocked(false), BlockOutcome::Retry);
        assert!(conn.set_client_primary(22));
        fail(0);
    }
    assert_eq!(conn.set_primary_input_blocked(true), BlockOutcome::Done);
    assert_eq!(fake_mask(&fake, 11), 1);
    assert_eq!(fake_mask(&fake, 22), 4);
    assert_eq!(conn.set_primary_input_blocked(false), BlockOutcome::Done);
    assert_eq!(fake_mask(&fake, 22), 0);
    assert!(conn.set_client_primary(11));
    assert_eq!(conn.set_primary_input_blocked(true), BlockOutcome::Done);
    assert_eq!(fake_mask(&fake, 11), 1 | 4);

    // 切断された主アプリへの遮断は戻せない。主アプリの判別は不在になる。
    // SAFETY: フェイクライブラリーの検証専用のシンボルであり、形はここで決めたものと一致する。
    unsafe {
        let remove = fake
            .get::<unsafe extern "C" fn(u32)>(b"fake_remove\0")
            .expect("fake remove");
        remove(11);
    }
    assert_eq!(conn.primary(), Primary::Absent);

    // 一覧の取得に失敗したら判別は不明になり、遮断の設定も行わない。
    // SAFETY: フェイクライブラリーの検証専用のシンボルであり、形はここで決めたものと一致する。
    unsafe {
        let fail = fake
            .get::<unsafe extern "C" fn(i32)>(b"fake_fail_update\0")
            .expect("fake fail update");
        fail(1);
        assert_eq!(conn.primary(), Primary::Unknown);
        assert_eq!(conn.set_primary_input_blocked(true), BlockOutcome::Retry);
        assert!(!conn.primary_input_blocked());
        fail(0);
    }

    // フェイク側に残った記録で、実際に送られた値を確認する。
    // SAFETY: フェイクライブラリーであり、読み込み時の初期化は検証用の記録だけである。
    let fake = unsafe { libloading::Library::new(&library_path) }.expect("load the fake again");
    assert_eq!(fake_value::<i32>(&fake, b"fake_recenter_count\0"), 1);
    assert_eq!(fake_value::<i32>(&fake, b"fake_ref_set_count\0"), 1);
    // SAFETY: `fake_chroma` は決まった形で9個の `float` を書く。
    unsafe {
        let read = fake
            .get::<unsafe extern "C" fn(*mut f32)>(b"fake_chroma\0")
            .expect("fake chroma");
        let mut values = [0.0f32; 9];
        read(values.as_mut_ptr());
        for (index, want) in [0.3, 0.5, 0.5, 0.4, 1.0, 1.0, 1.5, 0.25].iter().enumerate() {
            assert!(
                near(values[index], *want),
                "{index}: {} != {want}",
                values[index]
            );
        }
    }
}

/// 記号の少ない古い libmonado では、読めるものだけを読み、書き込み系はすべて失敗として扱う。
#[test]
#[ignore = "builds a fake libmonado with a C compiler and exercises every FFI entry point"]
fn an_old_libmonado_without_the_new_symbols_is_read_partly_and_writes_fail() {
    use monado::{ChromaKey, Pose, ReferenceSpace};
    use openxr_scene::PrimaryProbe;

    let mut conn = connect_fake(&build_fake("legacy", LEGACY));

    // クライアントは1件あるが名前が読めず、主アプリでもないため、判別は不在のままになる。
    let clients = conn.clients().expect("clients");
    assert_eq!(clients.len(), 1);
    assert_eq!(clients[0].id, 55);
    assert_eq!(clients[0].name, "");
    assert!(!clients[0].primary && !clients[0].overlay && !clients[0].focused);
    assert_eq!(conn.primary(), openxr_scene::Primary::Absent);

    // デバイス名は非推奨の取得から読み、名前の読めない2件目は落とす。役目と電池は分からない。
    let devices = conn.devices().expect("devices");
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].name, "OldHMD");
    assert_eq!(devices[0].role, None);
    assert_eq!(devices[0].battery, None);

    // 書き込み系の記号が無いので、どれも行わない。
    assert!(!conn.set_client_primary(1));
    assert!(!conn.set_client_focused(1));
    assert!(!conn.set_primary_by_name("test"));
    assert!(!conn.set_focused_by_name("test"));
    assert!(!conn.recenter());
    assert_eq!(conn.reference_space_offset(ReferenceSpace::Local), None);
    assert!(!conn.set_reference_space_offset(ReferenceSpace::Local, Pose::default()));
    assert!(!conn.set_tracking_origin_offset(0, Pose::default()));
    assert!(!conn.set_tracking_origin_offset(
        0,
        Pose {
            orientation: [f32::NAN, 0.0, 0.0, 1.0],
            position: [0.0; 3],
        }
    ));
    assert!(!conn.set_chroma_key(ChromaKey {
        curve: 1.0,
        ..ChromaKey::default()
    }));

    // トラッキング原点の名前と補正の記号が無いので、名前は空、補正はなしになる。
    let origins = conn.tracking_origins().expect("tracking origins");
    assert_eq!(origins.len(), 1);
    assert_eq!(origins[0].name, "");
    assert_eq!(origins[0].offset, None);
}

/// 一覧の取得が失敗する libmonado では、読み取りはすべてなしとして扱う。
#[test]
#[ignore = "builds a fake libmonado with a C compiler and exercises every FFI entry point"]
fn a_failing_libmonado_answers_no_client_device_or_origin() {
    use openxr_scene::{Primary, PrimaryProbe};

    let mut conn = connect_fake(&build_fake("broken", BROKEN));

    assert_eq!(conn.clients(), None);
    assert_eq!(conn.devices(), None);
    assert_eq!(conn.tracking_origins(), None);
    assert_eq!(conn.primary(), Primary::Unknown);
    assert!(!conn.set_primary_by_name("test"));
    assert!(!conn.set_focused_by_name("test"));
}

/// Linux 用: 共有ライブラリーをビルドする。
#[cfg(target_os = "linux")]
fn build_shared(dir: &std::path::Path, out_name: &str, source: &str, defines: &[&str]) -> PathBuf {
    let src = dir.join(format!("{out_name}.c"));
    let out = dir.join(out_name);
    std::fs::write(&src, source).unwrap();
    for compiler in ["cc", "gcc", "clang"] {
        let mut cmd = Command::new(compiler);
        cmd.arg("-shared").arg("-fPIC");
        for define in defines {
            cmd.arg(format!("-D{define}"));
        }
        cmd.arg("-o").arg(&out).arg(&src);
        match cmd.output() {
            Ok(output) if output.status.success() => return out,
            Ok(output) => panic!(
                "{compiler} failed: {}",
                String::from_utf8_lossy(&output.stderr)
            ),
            Err(_) => continue,
        }
    }
    panic!("no C compiler (cc/gcc/clang) found to build {out_name}")
}

/// Linux 用: フェイク側の遮断の種類が望む値になるまで待つ。
#[cfg(target_os = "linux")]
fn wait_mask(library: &libloading::Library, id: u32, want: u32) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        let got = fake_mask(library, id);
        if got == want {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "id {id}: mask {got} != {want}"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Linux 用: 失敗した一覧取得が `at_least` 回以上になるまで待つ。
#[cfg(target_os = "linux")]
fn wait_failed_updates(library: &libloading::Library, at_least: i32) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        let got = fake_value::<i32>(library, b"fake_failed_updates\0");
        if got >= at_least {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "failed updates {got} < {at_least}"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Linux 用: 背景のスレッド（`openxr_scene::Clients`）を通して、遮断の設定・解除・
/// 主アプリの入れ替わり・破棄時の解除・起動時の残存の解除を確認する。
#[test]
#[ignore = "builds fake libraries with a C compiler and drives the watch thread (Linux)"]
#[cfg(target_os = "linux")]
fn the_watch_thread_blocks_the_primary_and_clears_leftovers() {
    use openxr_scene::{Clients, PrimaryProbe};

    let dir = std::env::temp_dir().join(format!("test-fake-monado-watch-{}", std::process::id()));
    // 既存のディレクトリーを流用しない（予測できる一時パスに他者のファイルを置かせないため）。
    match std::fs::remove_dir_all(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => panic!("cannot remove {}: {e}", dir.display()),
    }
    create_private_dir(&dir);
    let monado_lib = build_shared(&dir, "libmonado_wivrn.so", FAKE, &[]);
    let xr_lib = build_shared(
        &dir,
        "libopenxr_wivrn.so",
        "int fake_openxr_dummy(void) { return 0; }\n",
        &[],
    );
    // ランタイムのライブラリーを読み込んだ状態にする（`openxr_scene` が `/proc/self/maps` から探す）。
    // SAFETY: フェイクライブラリーであり、読み込み時の初期化は何もしない。
    let _xr = unsafe { libloading::Library::new(&xr_lib) }.expect("load the fake OpenXR runtime");
    // SAFETY: フェイクライブラリーであり、読み込み時の初期化は検証用の記録だけである。
    let fake = unsafe { libloading::Library::new(&monado_lib) }.expect("load the fake again");

    let clients = Clients::watch(&[monado::open], true);
    clients.set_blocked(true);
    wait_mask(&fake, 11, 4);
    clients.set_blocked(false);
    wait_mask(&fake, 11, 0);

    // 主アプリが入れ替わったら、背景のスレッドが設定し直す。
    clients.set_blocked(true);
    wait_mask(&fake, 11, 4);
    // SAFETY: フェイクライブラリーの検証専用のシンボルであり、形はここで決めたものと一致する。
    unsafe {
        let set_primary = fake
            .get::<unsafe extern "C" fn(u32)>(b"fake_set_primary\0")
            .expect("fake set primary");
        set_primary(22);
    }
    wait_mask(&fake, 22, 4);
    wait_mask(&fake, 11, 0);

    // 破棄すると、自分が設定した遮断を解除してから終わる。
    drop(clients);
    assert_eq!(fake_mask(&fake, 22), 0);

    // 異常終了の残存。設定した接続を解除せずに捨て、次に起動したとき背景のスレッドが解除する。
    let mut crashed = monado::connect_runtime(&xr_lib).expect("connect to the fake libmonado");
    crashed.set_primary_input_blocked(true);
    wait_mask(&fake, 22, 4);
    std::mem::forget(crashed);
    // 起動時の残存解除が一時的に失敗しても、判別のたびに再試行して解除する。
    // 失敗フラグを読んだことをフェイク側の記録で確認してから復旧させる（固定の待機では、
    // 監視スレッドが復旧後に始まって再試行なしに解除できてしまい、再試行を確認できない）。
    fake_fail_update(&fake, 1);
    let failed_before = fake_value::<i32>(&fake, b"fake_failed_updates\0");
    let clients = Clients::watch(&[monado::open], true);
    wait_failed_updates(&fake, failed_before + 1);
    fake_fail_update(&fake, 0);
    wait_mask(&fake, 22, 0);
    drop(clients);
}

/// 起動時の残存の発見・再試行の前に現行要求で設定した遮断は、残存として解除されない。
/// 残存解除の直後の一覧の再読み込みが失敗しても、遮断は残ったままである。
#[test]
#[ignore = "builds a fake libmonado with a C compiler and exercises every FFI entry point"]
fn a_live_block_is_not_cleared_as_a_startup_leftover() {
    use openxr_scene::{BlockOutcome, Primary, PrimaryProbe};

    let library_path = build_fake("liveblock", FAKE);
    // SAFETY: フェイクライブラリーであり、読み込み時の初期化は検証用の記録だけである。
    let fake = unsafe { libloading::Library::new(&library_path) }.expect("load the fake again");
    let mut conn = connect_fake(&library_path);

    // 起動時の一覧取得に失敗して対象が未確定のまま、現行要求で遮断を設定する。
    // 姿勢の遮断（1）は残したまま、入力（4）だけが足される。
    fake_set_blocks(&fake, 11, 1);
    fake_fail_update(&fake, 1);
    conn.clear_leftover_input_block();
    fake_fail_update(&fake, 0);
    assert_eq!(conn.set_primary_input_blocked(true), BlockOutcome::Done);
    assert_eq!(fake_mask(&fake, 11), 1 | 4);
    // 次の判別で残存解除を試みた直後の一覧の再読み込みだけを失敗させる。
    // 設定し直す前に戻るため、残存とみなして解除していれば入力ビットが消える。
    let calls = fake_value::<i32>(&fake, b"fake_update_calls\0");
    fake_fail_update_at(&fake, calls + 1);
    let _ = conn.primary();
    assert_eq!(fake_mask(&fake, 11), 1 | 4);
    fake_fail_update_at(&fake, -1);
    assert_eq!(conn.primary(), Primary::Named("VRChat".into()));
    assert_eq!(fake_mask(&fake, 11), 1 | 4);
    assert_eq!(conn.set_primary_input_blocked(false), BlockOutcome::Done);
    assert_eq!(fake_mask(&fake, 11), 1);

    // 起動時の残存として対象を保持したあと、外部の解除と現行要求の設定が先に来た場合も同じである。
    fake_set_blocks(&fake, 11, 1 | 4);
    fake_fail_blocks(&fake, 1);
    conn.clear_leftover_input_block();
    fake_fail_blocks(&fake, 0);
    fake_set_blocks(&fake, 11, 1);
    assert_eq!(conn.set_primary_input_blocked(true), BlockOutcome::Done);
    assert_eq!(fake_mask(&fake, 11), 1 | 4);
    let calls = fake_value::<i32>(&fake, b"fake_update_calls\0");
    fake_fail_update_at(&fake, calls + 1);
    let _ = conn.primary();
    assert_eq!(fake_mask(&fake, 11), 1 | 4);
    fake_fail_update_at(&fake, -1);
    assert_eq!(conn.primary(), Primary::Named("VRChat".into()));
    assert_eq!(fake_mask(&fake, 11), 1 | 4);
    assert_eq!(conn.set_primary_input_blocked(false), BlockOutcome::Done);
    assert_eq!(fake_mask(&fake, 11), 1);
}

/// 遮断の記号が無い libmonado では、遮断の設定も残存の解除も行わない。
#[test]
#[ignore = "builds a fake libmonado with a C compiler and exercises every FFI entry point"]
fn blocking_is_a_no_op_without_the_symbol_in_libmonado() {
    use openxr_scene::{BlockOutcome, Primary, PrimaryProbe};

    let source = FAKE.replace("mnd_root_set_client_io_blocks", "fake_io_blocks_unused");
    let mut conn = connect_fake(&build_fake("noblocks", &source));
    assert_eq!(
        conn.set_primary_input_blocked(true),
        BlockOutcome::Unsupported
    );
    assert!(!conn.primary_input_blocked());
    conn.clear_leftover_input_block();
    assert!(!conn.primary_input_blocked());
    assert_eq!(conn.primary(), Primary::Named("VRChat".into()));
}
