//! 検証: 偽の libmonado で、主アプリへの入力の遮断の設定・解除・残存の解除を確認する（Linux のみ、手元で実行する）。
//! 実行には `cc` が必要で、偽のライブラリを一時ディレクトリに作って読み込む。`cargo test -p monado --test block_input -- --ignored`
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]
#![cfg(target_os = "linux")]

use openxr_scene::{Clients, Primary};
use std::ffi::{CString, c_char, c_void};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

unsafe extern "C" {
    fn dlopen(filename: *const c_char, flag: i32) -> *mut c_void;
}

/// 偽の libmonado の C ソース。遮断の状態はライブラリの静的変数に持ち、接続を閉じても残る（実機の挙動に合わせる）。
const FAKE_MONADO: &str = r#"
#include <stdint.h>
#include <stdlib.h>
#include <stdio.h>
#include <string.h>

/* id 7 = FakeGame、id 8 = OtherGame（どちらかが主アプリ）、id 9 = FakeOverlay */
static uint32_t masks[3];
static int inited = 0;
static int slot(uint32_t id) { return id == 7 ? 0 : id == 8 ? 1 : id == 9 ? 2 : -1; }
static void init(void) {
    if (!inited) {
        inited = 1;
        const char *m = getenv("FAKE_INITIAL_MASK");
        masks[0] = m ? (uint32_t)atoi(m) : 0;
    }
}
static uint32_t primary_id(void) {
    const char *path = getenv("FAKE_PRIMARY_FILE");
    if (!path) return 7;
    FILE *f = fopen(path, "r");
    if (!f) return 7;
    int v = 7;
    if (fscanf(f, "%d", &v) != 1) v = 7;
    fclose(f);
    return (uint32_t)v;
}
static uint32_t flags_of(uint32_t id) {
    uint32_t mask = masks[slot(id)];
    uint32_t f = (id == primary_id()) ? 0x2fu : 0x12u;
    if (mask) f &= ~32u;
    if (mask & 1u) f |= 1u << 6;
    if (mask & 2u) f |= 1u << 7;
    if (mask & 4u) f |= 1u << 8;
    if (mask & 8u) f |= 1u << 9;
    return f;
}
int mnd_root_create(void **out_root) { init(); *out_root = malloc(1); return *out_root ? 0 : -4; }
int mnd_root_destroy(void **root_ptr) { free(*root_ptr); *root_ptr = NULL; return 0; }
int mnd_root_update_client_list(void *root) { (void)root; init(); return 0; }
int mnd_root_get_number_clients(void *root, uint32_t *out_num) { (void)root; *out_num = 3; return 0; }
int mnd_root_get_client_id_at_index(void *root, uint32_t index, uint32_t *out_id) {
    (void)root;
    static const uint32_t ids[3] = {7, 8, 9};
    if (index > 2) return -2;
    *out_id = ids[index];
    return 0;
}
int mnd_root_get_client_name(void *root, uint32_t id, const char **out_name) {
    (void)root;
    if (id == 7) *out_name = "FakeGame";
    else if (id == 8) *out_name = "OtherGame";
    else if (id == 9) *out_name = "FakeOverlay";
    else return -2;
    return 0;
}
int mnd_root_get_client_state(void *root, uint32_t id, uint32_t *out_flags) {
    (void)root;
    if (slot(id) < 0) return -2;
    *out_flags = flags_of(id);
    return 0;
}
int mnd_root_set_client_io_blocks(void *root, uint32_t id, uint32_t mask) {
    (void)root;
    int s = slot(id);
    if (s < 0) return -2;
    masks[s] = mask;
    const char *log = getenv("FAKE_LIBMONADO_LOG");
    if (log) {
        FILE *f = fopen(log, "a");
        if (f) { fprintf(f, "set id=%u mask=%u\n", id, mask); fclose(f); }
    }
    return 0;
}
"#;

const FAKE_OPENXR: &str = "int fake_openxr_dummy(void) { return 0; }\n";

fn build(dir: &Path, name: &str, source: &str) -> PathBuf {
    let src = dir.join(format!("{name}.c"));
    let lib = dir.join(format!("lib{name}.so"));
    std::fs::write(&src, source).unwrap();
    let out = std::process::Command::new("cc")
        .args(["-shared", "-fPIC", "-o"])
        .arg(&lib)
        .arg(&src)
        .output()
        .expect("cc is required to build the fake libraries");
    assert!(
        out.status.success(),
        "cc failed for {name}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    lib
}

fn log_text(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn wait_for_log(path: &Path, needle: &str) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let text = log_text(path);
        if text.contains(needle) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {needle:?}; log so far:\n{text}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
#[ignore = "fake libmonado による遮断の検証（Linux、手元で cc を使って実行する）"]
fn blocking_the_primary_app_input_round_trips_through_libmonado() {
    let dir = std::env::temp_dir().join(format!("nyaw-fake-libmonado-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let monado_lib = build(&dir, "monado_wivrn", FAKE_MONADO);
    let xr_lib = build(&dir, "openxr_wivrn", FAKE_OPENXR);
    assert!(monado_lib.exists() && xr_lib.exists());

    let log = dir.join("blocks.log");
    let primary_file = dir.join("primary.txt");
    std::fs::write(&primary_file, "7").unwrap();
    // SAFETY: 背景のスレッドをまだ作っていないので、環境変数の読み手と競合しない。
    unsafe {
        std::env::set_var("FAKE_LIBMONADO_LOG", &log);
        // 主アプリには姿勢の遮断（1）が最初から設定されている想定にする。
        std::env::set_var("FAKE_INITIAL_MASK", "1");
        std::env::set_var("FAKE_PRIMARY_FILE", &primary_file);
    }

    // ランタイムのライブラリを読み込んだ状態にする（openxr_scene が /proc/self/maps から探す）。
    let xr_path = CString::new(xr_lib.to_str().unwrap()).unwrap();
    let handle = unsafe { dlopen(xr_path.as_ptr(), 2) };
    assert!(
        !handle.is_null(),
        "dlopen of the fake OpenXR runtime failed"
    );

    let clients = Clients::watch(&[monado::open]);
    std::thread::sleep(Duration::from_millis(500));
    // 起動時: 入力の遮断は無く、姿勢の遮断だけなので、nyaw は何も設定しない。
    assert_eq!(log_text(&log), "", "startup wrote: {}", log_text(&log));

    // 遮断する: 入力（4）が足され、姿勢（1）は残る。
    clients.set_blocked(true);
    wait_for_log(&log, "set id=7 mask=5\n");

    // 別の接続から見ても遮断が残っている（サーバー側の状態であること）。
    let mut probe = monado::open(&xr_lib).expect("fake libmonado did not open");
    assert_eq!(probe.primary(), Primary::Named("FakeGame".into()));
    assert!(probe.primary_input_blocked());
    drop(probe);

    // 解除する: 入力だけが戻り、姿勢の遮断は残る。
    clients.set_blocked(false);
    wait_for_log(&log, "set id=7 mask=1\n");

    // 主アプリが入れ替わったら、古い側を解除して新しい側へ設定し直す。
    clients.set_blocked(true);
    wait_for_log(&log, "set id=7 mask=5\n");
    std::fs::write(&primary_file, "8").unwrap();
    wait_for_log(&log, "set id=8 mask=4\n");
    wait_for_log(&log, "set id=7 mask=1\n");

    // 破棄すると、自分が設定した遮断を解除してから終わる。
    drop(clients);
    assert!(
        log_text(&log).contains("set id=8 mask=0\n"),
        "{}",
        log_text(&log)
    );

    // 異常終了の再現: 遮断を設定した接続を解除せずに捨て、次に起動した nyaw が残存を解除する。
    {
        let mut crashed = monado::open(&xr_lib).expect("fake libmonado did not open");
        crashed.set_primary_input_blocked(true);
        wait_for_log(&log, "set id=8 mask=4\n");
        std::mem::forget(crashed);
    }
    let clients = Clients::watch(&[monado::open]);
    wait_for_log(&log, "set id=8 mask=0\n");
    drop(clients);
}
