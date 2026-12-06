//! 偽の libmonado をビルドして読み込み、[`monado::Connection`] の FFI をすべて通す検証。
//! 実ランタイムが無くても、記号名・呼び出し規約・構造体の並びが monado.h と合うかを確かめる。
//! 実行には C コンパイラが要るため既定では無効にし、明示したときだけ動かす。
//! 偽のライブラリの場所を `FAKE_LIBMONADO` で指定することもできる（その場合はビルドしない）。

use std::path::PathBuf;
use std::process::Command;

/// 偽の libmonado。クライアント 3 件（VRChat が主アプリ）、デバイス 4 件
/// （HMD は充電中 100%、左コントローラは 42%、右は残量なし、手は取得失敗）を返す。
const FAKE: &str = r#"
#include <stdlib.h>
#include <string.h>
#include <stdbool.h>

static const unsigned int client_ids[3] = {11, 22, 33};
static const char *client_names[3] = {"VRChat", "nyaw", "wayvr"};
static const int client_overlay[3] = {0, 1, 1};
static unsigned int primary_id = 11;
static unsigned int focused_id = 11;
static int recenter_count = 0;

struct pose { float orientation[4]; float position[3]; };
static struct pose ref_offsets[5];
static struct pose origin_offsets[2];
static float chroma_values[9] = {0};
static int ref_set_count = 0;

int mnd_root_create(void **out_root) { *out_root = malloc(1); return *out_root ? 0 : -3; }
void mnd_root_destroy(void **root_ptr) { free(*root_ptr); *root_ptr = 0; }
int mnd_root_update_client_list(void *root) { (void)root; return 0; }
int mnd_root_get_number_clients(void *root, unsigned int *out_num) { (void)root; *out_num = 3; return 0; }
int mnd_root_get_client_id_at_index(void *root, unsigned int index, unsigned int *out_id) {
    (void)root; if (index >= 3) return -2; *out_id = client_ids[index]; return 0;
}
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
    if (id == primary_id) flags |= 1u;
    if (id == focused_id) flags |= 1u << 3;
    if (client_overlay[i]) flags |= 1u << 4;
    *out_flags = flags; return 0;
}
int mnd_root_set_client_primary(void *root, unsigned int id) {
    (void)root; if (client_index(id) < 0) return -2; primary_id = id; return 0;
}
int mnd_root_set_client_focused(void *root, unsigned int id) {
    (void)root; if (client_index(id) < 0) return -2; focused_id = id; return 0;
}
int mnd_root_recenter_local_spaces(void *root) { (void)root; recenter_count++; return 0; }
int fake_recenter_count(void) { return recenter_count; }

int mnd_root_get_device_count(void *root, unsigned int *out_count) { (void)root; *out_count = 4; return 0; }
int mnd_root_get_device_info_string(void *root, unsigned int index, unsigned int prop, const char **out) {
    static const char *names[4] = {"HMD", "Controller L", "Controller R", "Hand"};
    (void)root; if (prop != 0 || index >= 4) return -6; *out = names[index]; return 0;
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
    else if (!strcmp(name, "hand-tracking-conforming-right")) *out_index = -1;
    else return -2;
    return 0;
}
int mnd_root_get_device_battery_status(void *root, unsigned int index, bool *present, bool *charging, float *charge) {
    (void)root;
    switch (index) {
        case 0: *present = true; *charging = true; *charge = 1.0f; return 0;
        case 1: *present = true; *charging = false; *charge = 0.42f; return 0;
        case 2: *present = false; *charging = false; *charge = 0.0f; return 0;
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

/// 偽の libmonado をビルドする（`FAKE_LIBMONADO` があればそれを使う）。
fn fake_library() -> PathBuf {
    if let Ok(path) = std::env::var("FAKE_LIBMONADO") {
        return PathBuf::from(path);
    }
    let dir = std::env::temp_dir().join(format!("nyaw-fake-monado-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("fake_monado.c");
    std::fs::write(&source, FAKE).unwrap();
    let (name, shared_arg) = if cfg!(windows) {
        ("libmonado_fake.dll", "-shared")
    } else {
        ("libmonado_fake.so", "-shared")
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
        cmd.arg("-o").arg(&out).arg(&source);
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

/// 偽のライブラリにある検証専用の記号を呼ぶ。
fn fake_value<T>(library: &libloading::Library, name: &[u8]) -> T
where
    T: Copy,
{
    // SAFETY: 偽のライブラリの検証専用の記号は、名前と型がここで決めた形と一致する。
    unsafe {
        let symbol = library
            .get::<unsafe extern "C" fn() -> T>(name)
            .expect("fake symbol");
        symbol()
    }
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
#[ignore = "builds a fake libmonado with a C compiler and exercises every FFI entry point"]
fn the_connection_talks_to_the_fake_libmonado() {
    use monado::{ChromaKey, Pose, ReferenceSpace, Role};
    use openxr_scene::{Primary, PrimaryProbe};

    let library_path = fake_library();
    // ランタイムのライブラリの隣にある libmonado として探させる（名前の置き換えも確かめる）。
    let runtime = library_path.with_file_name("libopenxr_fake.so");
    let mut conn = monado::connect_runtime(&runtime).expect("connect to the fake libmonado");

    // クライアントの一覧と主アプリの判別。
    let clients = conn.clients().expect("clients");
    assert_eq!(clients.len(), 3);
    assert_eq!(clients[0].name, "VRChat");
    assert!(clients[0].primary && clients[0].focused && !clients[0].overlay);
    assert!(clients[1].overlay && clients[2].overlay);
    assert_eq!(conn.primary(), Primary::Named("VRChat".into()));

    // デバイスの一覧・役目・電池。
    let devices = conn.devices().expect("devices");
    assert_eq!(devices.len(), 4);
    assert_eq!(devices[0].name, "HMD");
    assert_eq!(devices[0].role, Some(Role::Head));
    assert_eq!(devices[1].role, Some(Role::Left));
    assert_eq!(devices[2].role, Some(Role::Right));
    assert_eq!(devices[3].role, Some(Role::HandLeft));
    let hmd = devices[0].battery.expect("hmd battery");
    assert!(near(hmd.charge, 1.0) && hmd.charging);
    let left = devices[1].battery.expect("left battery");
    assert!(near(left.charge, 0.42) && !left.charging);
    // 申告なしと取得失敗はどちらも電池なしになる。
    assert_eq!(devices[2].battery, None);
    assert_eq!(devices[3].battery, None);

    // 主アプリとフォーカスの切り替え。
    assert!(conn.set_primary_by_name("nyaw"));
    assert!(!conn.set_primary_by_name("missing"));
    assert!(conn.set_focused_by_name("wayvr"));
    let clients = conn.clients().expect("clients after switching");
    assert!(clients[1].primary && !clients[0].primary);
    assert!(clients[2].focused && !clients[0].focused);
    assert_eq!(conn.primary(), Primary::Named("nyaw".into()));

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

    // 偽の側に残った記録で、実際に送られた値を確かめる。
    // SAFETY: 偽のライブラリであり、読み込み時の初期化は検証用の記録だけである。
    let fake = unsafe { libloading::Library::new(&library_path) }.expect("load the fake again");
    assert_eq!(fake_value::<i32>(&fake, b"fake_recenter_count\0"), 1);
    assert_eq!(fake_value::<i32>(&fake, b"fake_ref_set_count\0"), 1);
    // SAFETY: `fake_chroma` は決まった形で 9 個の float を書く。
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
