//! Monado 系の OpenXR ランタイム専用の処理。Monado 本体と、管理用ライブラリ（libmonado の API）を持つ派生（WiVRn など）が
//! 対象で、libmonado から主アプリの有無と名前を調べる。ほかのランタイムの処理は入れない。
//!
//! libmonado のクライアントの識別子はプロセス ID ではないので、分かるのはアプリ名までである。プロセスへの対応づけは、
//! 呼び出し側（`openxr_scene`）が行う。

use libloading::{Library, Symbol};
use openxr_scene::{Primary, PrimaryProbe};
use std::ffi::{CStr, c_char, c_void};
use std::path::Path;

/// クライアントの状態のうち、主アプリを示すビット（`MND_CLIENT_PRIMARY_APP`）。
const PRIMARY_APP: u32 = 1;

type Create = unsafe extern "C" fn(*mut *mut c_void) -> i32;
type Destroy = unsafe extern "C" fn(*mut *mut c_void);
type Update = unsafe extern "C" fn(*mut c_void) -> i32;
type Count = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;
type IdAt = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
type Name = unsafe extern "C" fn(*mut c_void, u32, *mut *const c_char) -> i32;
type State = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;

/// `openxr_scene::Opener`。Monado 系のランタイムなら、libmonado に接続した [`PrimaryProbe`] を返す。
/// ランタイムのライブラリのそばの libmonado（WiVRn は `libmonado_wivrn.so`）か、システムの `libmonado` を読み込む。
pub fn open(runtime_library: &Path) -> Option<Box<dyn PrimaryProbe>> {
    let sibling = runtime_library
        .file_name()?
        .to_str()?
        .replace("libopenxr_", "libmonado_");
    let near = runtime_library.with_file_name(sibling);
    let candidates = [
        near.to_string_lossy().into_owned(),
        "libmonado.so.1".to_owned(),
        "libmonado.so".to_owned(),
    ];
    candidates
        .iter()
        .find_map(|path| Monado::connect(path))
        .map(|m| Box::new(m) as Box<dyn PrimaryProbe>)
}

/// libmonado への接続。
struct Monado {
    root: *mut c_void,
    // `root` を使う関数の持ち主。解放されないよう保持する。
    library: Library,
}

// SAFETY: `root` は libmonado の接続の持ち主で、`Monado` を持つスレッドだけが使う（共有しない）。
unsafe impl Send for Monado {}

impl Monado {
    fn connect(path: &str) -> Option<Self> {
        // SAFETY: 管理用ライブラリで、読み込み時に実行する初期化処理は、ランタイムの管理用の処理だけである。
        let library = unsafe { Library::new(path) }.ok()?;
        let mut root = std::ptr::null_mut();
        // SAFETY: `mnd_root_create` の宣言は monado.h と同じ。`root` は書き込み先として有効。
        let created = unsafe {
            let create: Symbol<Create> = library.get(b"mnd_root_create\0").ok()?;
            create(&mut root)
        };
        (created == 0 && !root.is_null()).then_some(Self { root, library })
    }

    fn query(&mut self) -> Option<Primary> {
        let root = self.root;
        // SAFETY: 各関数の宣言は monado.h と同じ。`root` は `mnd_root_create` が返したもので、`self` が破棄するまで有効。
        // 名前の文字列は、次の呼び出しまで有効なので、すぐに複製する。
        unsafe {
            let update: Symbol<Update> = self.library.get(b"mnd_root_update_client_list\0").ok()?;
            let count: Symbol<Count> = self.library.get(b"mnd_root_get_number_clients\0").ok()?;
            let id_at: Symbol<IdAt> = self
                .library
                .get(b"mnd_root_get_client_id_at_index\0")
                .ok()?;
            let name: Symbol<Name> = self.library.get(b"mnd_root_get_client_name\0").ok()?;
            let state: Symbol<State> = self.library.get(b"mnd_root_get_client_state\0").ok()?;
            if update(root) != 0 {
                return None;
            }
            let mut n = 0;
            if count(root, &mut n) != 0 {
                return None;
            }
            for index in 0..n {
                let mut id = 0;
                let mut flags = 0;
                if id_at(root, index, &mut id) != 0 || state(root, id, &mut flags) != 0 {
                    continue;
                }
                if flags & PRIMARY_APP == 0 {
                    continue;
                }
                let mut text = std::ptr::null();
                let named = name(root, id, &mut text) == 0 && !text.is_null();
                return Some(match named {
                    true => Primary::Named(CStr::from_ptr(text).to_string_lossy().into_owned()),
                    false => Primary::Unknown,
                });
            }
            Some(Primary::Absent)
        }
    }
}

impl PrimaryProbe for Monado {
    fn primary(&mut self) -> Primary {
        self.query().unwrap_or(Primary::Unknown)
    }
}

impl Drop for Monado {
    fn drop(&mut self) {
        // SAFETY: `root` は 1 度だけ解放する。`library` はこの後に破棄される。
        unsafe {
            if let Ok(destroy) = self.library.get::<Destroy>(b"mnd_root_destroy\0") {
                destroy(&mut self.root);
            }
        }
    }
}
