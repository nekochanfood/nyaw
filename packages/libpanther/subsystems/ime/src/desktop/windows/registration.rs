//! テキスト サービスの登録。PC 全体の設定なので、管理者の許可が要る。
//!
//! 実行ファイルの隣の `panther-tsf/` に置いた DLL を、管理者だけが書ける所に写してから登録する。登録した DLL は権限の高いアプリの
//! プロセスにも読み込まれるので、ユーザーの権限で書き換えられる所（アプリのインストール先）のものは直接登録しない。ほかのアプリが
//! 読み込んでいる DLL は書き換えられないので、写しておけば、アプリの更新も妨げない。

use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
};

use windows::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_FILE_NOT_FOUND, WAIT_ABANDONED, WAIT_OBJECT_0, WIN32_ERROR,
        },
        Storage::FileSystem::{MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW},
        System::{
            Com::CoTaskMemFree,
            Registry::{
                HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_SET_VALUE, KEY_WOW64_32KEY,
                KEY_WOW64_64KEY, REG_BINARY, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_ROUTINE_FLAGS,
                REG_SAM_FLAGS, REG_SZ, REG_VALUE_TYPE, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD,
                RRF_RT_REG_SZ, RRF_SUBKEY_WOW6432KEY, RRF_SUBKEY_WOW6464KEY, RegCloseKey,
                RegCreateKeyExW, RegDeleteKeyExW, RegDeleteKeyValueW, RegGetValueW, RegSetValueExW,
            },
            Threading::{
                CreateMutexW, GetExitCodeProcess, INFINITE, ReleaseMutex, WaitForSingleObject,
            },
        },
        UI::{
            Input::KeyboardAndMouse::GetKeyboardLayoutList,
            Shell::{
                FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
                SHGetKnownFolderPath, ShellExecuteExW,
            },
            TextServices::{
                CLSID_TF_CategoryMgr, GUID_TFCAT_DISPLAYATTRIBUTEPROVIDER,
                GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT, GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT,
                GUID_TFCAT_TIPCAP_UIELEMENTENABLED, ITfCategoryMgr,
            },
            WindowsAndMessaging::SW_HIDE,
        },
    },
    core::HSTRING,
};

use super::*;

/// 必ず登録する言語（日本語）。登録するときに PC に入っている入力言語にも登録し（[`languages`]）、選択するときは今の入力言語の
/// ものを選ぶ。入力言語が違うプロファイルの選択は、入力言語が切り替わるまで保留されるためである。今の入力言語に登録して
/// いなければ（登録した後に入力言語を足した）、この言語のものを選ぶ。
pub(super) const LANGUAGE: u16 = 0x0411;

/// 登録した入力言語を書く値。
const LANGUAGES: &str = "Languages";

const CATEGORIES: [GUID; 5] = [
    GUID_TFCAT_TIP_KEYBOARD,
    GUID_TFCAT_DISPLAYATTRIBUTEPROVIDER,
    GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT,
    GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT,
    GUID_TFCAT_TIPCAP_UIELEMENTENABLED,
];

/// DLL と、それを登録するレジストリーの見え方（64ビットと32ビット）。
const LIBRARIES: [(&str, REG_SAM_FLAGS); 2] = [
    ("panther-tsf-x64.dll", KEY_WOW64_64KEY),
    ("panther-tsf-x86.dll", KEY_WOW64_32KEY),
];
/// [`LIBRARIES`] の見え方で読むときの指定。
const READ_VIEWS: [REG_ROUTINE_FLAGS; 2] = [RRF_SUBKEY_WOW6464KEY, RRF_SUBKEY_WOW6432KEY];

/// 登録した取り決めの版（[`PROTOCOL`]）を書く値。
const VERSION: &str = "Protocol";
/// 登録を解き始めたときに [`VERSION`] に書く値。解き終えられなかった登録は使わないが、登録しているとみなし（設定のスイッチは
/// 入ったまま）、ユーザーが解き直せるようにする。
const UNREGISTERING: u32 = 0;
/// 登録したアプリの実行ファイルを書く値。サービスは、この実行ファイルのウィンドウにだけ入力欄を通知する。
const HOST: &str = "Host";
/// 登録と解除を、プロセスをまたいで一度に一つずつ行うためのもの（設定とアンインストーラーが同時に動くことがある）。
const LOCK: &str = r"Global\PantherImeRegistration";

/// アプリに付属する DLL のディレクトリー（`build.rs` とインストーラーが、実行ファイルの隣に置く）。フィーチャー `desktop` が無いか、
/// DLL が揃っていなければ `None`（登録できない）。フィーチャーも見るのは、前のビルドが置いた DLL が残っていることがあるためである。
fn bundled() -> Option<PathBuf> {
    if !cfg!(feature = "desktop") {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    // テストの実行ファイルは `target/<profile>` の下（場所は Cargo のバージョンで違う）にあり、`build.rs` は `target/<profile>` に置くので、
    // 上の階層も探す。配布版では隣だけを見る
    let depth = if cfg!(debug_assertions) {
        usize::MAX
    } else {
        1
    };
    exe.ancestors()
        .skip(1)
        .take(depth)
        .map(|directory| directory.join("panther-tsf"))
        .find(|directory| {
            LIBRARIES
                .iter()
                .all(|(library, _)| directory.join(library).is_file())
        })
}

const SETTINGS: &str = r"Software\Panther\ImeDesktop";
const PREVIOUS: &str = "Previous";
/// 選んでいるキーボードを表す字を書く値。サービスが読んで、タスクバーに出す。
const LABEL: &str = "Label";

fn class_key() -> String {
    format!(r"Software\Classes\CLSID\{{{CLSID:?}}}")
}

/// 登録しているか。付属する DLL（[`bundled`]）が無ければ `None`。使える登録（[`usable`]）のほかに、解き終えられ
/// なかった登録も、登録しているとみなす（ユーザーが解き直せるように）。
pub(in super::super) fn registered() -> Option<bool> {
    bundled()?;
    let unregistering = version() == Some(UNREGISTERING);
    Some(unregistering || usable())
}

/// 今のバージョンで登録していて、使えるか。64ビットと32ビットの DLL のどちらかが消えていれば、登録し直すまで使わない。バージョンが同じなら、
/// 付属する DLL と内容が違っても使い続ける（登録し直すたびに管理者の許可が要るので、DLL を直しただけでは頼まない。古い DLL を
/// 使い続けさせない直しでは [`PROTOCOL`] を上げる）。別の場所の実行ファイルで登録したものも使わない（DLL は、
/// 登録した実行ファイルにしか入力欄を知らせない）。
pub(in super::super) fn usable() -> bool {
    let placed = READ_VIEWS
        .iter()
        .all(|view| library(*view).is_some_and(|path| path.is_file()));
    let host = string(&class_key(), HOST, RRF_SUBKEY_WOW6464KEY);
    let ours = std::env::current_exe().is_ok_and(|exe| {
        host.is_some_and(|host| host.to_lowercase() == exe.to_string_lossy().to_lowercase())
    });
    bundled().is_some() && version() == Some(PROTOCOL) && ours && placed
}

/// 登録した取り決めの版。
fn version() -> Option<u32> {
    let bytes = read(HKEY_LOCAL_MACHINE, &class_key(), VERSION, RRF_RT_REG_DWORD)?;
    Some(u32::from_ne_bytes(bytes.try_into().ok()?))
}

/// 見え方 `view` で登録した DLL。
fn library(view: REG_ROUTINE_FLAGS) -> Option<PathBuf> {
    string(&format!(r"{}\InprocServer32", class_key()), "", view).map(Into::into)
}

/// 登録の鍵 `key` の文字列の値 `name`。
fn string(key: &str, name: &str, view: REG_ROUTINE_FLAGS) -> Option<String> {
    let value = read_in(HKEY_LOCAL_MACHINE, key, name, RRF_RT_REG_SZ, view)?;
    let units: Vec<u16> = value
        .as_chunks::<2>()
        .0
        .iter()
        .map(|unit| u16::from_ne_bytes(*unit))
        .take_while(|unit| *unit != 0)
        .collect();
    String::from_utf16(&units).ok()
}

/// 管理者の許可を求めて、このアプリを再起動し、[`run`] を行わせる。終わるまで待つ。
pub(in super::super) fn request(on: bool) -> Result<()> {
    let exe = HSTRING::from(std::env::current_exe()?.as_path());
    let arguments = HSTRING::from(format!("{REGISTER} {}", if on { "on" } else { "off" }));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(arguments.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    let mut code = 1;
    unsafe {
        ShellExecuteExW(&mut info)?;
        WaitForSingleObject(info.hProcess, INFINITE);
        let read = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        read?;
    }
    match code {
        0 => Ok(()),
        _ => Err(format!("the registration failed (exit code {code})").into()),
    }
}

/// 登録するか、登録を解く。管理者として動いているプロセスで呼ぶ。
pub(in super::super) fn run(on: bool) -> Result<()> {
    // ほかのプロセス（アンインストーラーや、もう1つの設定の操作）が登録を変えている間は待つ。
    let lock = unsafe { CreateMutexW(None, false, &HSTRING::from(LOCK)) }?;
    let waited = unsafe { WaitForSingleObject(lock, INFINITE) };
    // 前に持っていたプロセスが落ちていても（`WAIT_ABANDONED`）、持てている。
    if waited != WAIT_OBJECT_0 && waited != WAIT_ABANDONED {
        let _ = unsafe { CloseHandle(lock) };
        return Err("cannot wait for another registration to finish".into());
    }
    let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let result = if on { register() } else { unregister() };
    if initialized.is_ok() {
        unsafe { CoUninitialize() };
    }
    unsafe {
        let _ = ReleaseMutex(lock);
        let _ = CloseHandle(lock);
    }
    result
}

fn register() -> Result<()> {
    let bundled = bundled().ok_or("the text service is not next to the app")?;
    let bundled = [
        fs::read(bundled.join(LIBRARIES[0].0))?,
        fs::read(bundled.join(LIBRARIES[1].0))?,
    ];
    let place = place()?;
    // 読み込まれている DLL は書き換えられないので、内容ごとに別のディレクトリーに置く。
    let mut hash = DefaultHasher::new();
    bundled.hash(&mut hash);
    let directory = directory(&place, hash.finish(), &bundled)?;
    let host = std::env::current_exe()?;
    // 登録し直す間は、登録していないとみなす（途中で失敗したときに、前のバージョンのマーカーで書き換えかけの登録を使わない）。版は最後に書く。
    let (key, version) = (HSTRING::from(class_key()), HSTRING::from(VERSION));
    let gone = unsafe { RegDeleteKeyValueW(HKEY_LOCAL_MACHINE, &key, &version) };
    if gone != ERROR_FILE_NOT_FOUND {
        gone.ok()?;
    }
    let name = os::app().name;
    for (library, view) in LIBRARIES {
        let to = directory.join(library);
        let key = class_key();
        let server = format!(r"{key}\InprocServer32");
        write(&key, view, "", REG_SZ, &wide(name))?;
        write(&server, view, "", REG_SZ, &wide(&to))?;
        write(&server, view, "ThreadingModel", REG_SZ, &wide("Apartment"))?;
        write(&key, view, HOST, REG_SZ, &wide(&host))?;
    }
    let description: Vec<u16> = name.encode_utf16().collect();
    // タスクバーに、アプリのアイコンを出す。無いと、Windows は入力言語の名前（「日本」など）を出す。
    let icon: Vec<u16> = host.as_os_str().encode_wide().collect();
    let languages = installed();
    // 登録する前に、前に登録した入力言語と合わせて残す（途中で失敗しても、登録しかけた言語を解ける）。
    let mut listed = with_registered(&languages);
    listed.sort_unstable();
    listed.dedup();
    let listed: Vec<u8> = listed.iter().flat_map(|l| l.to_ne_bytes()).collect();
    write(
        &class_key(),
        KEY_WOW64_64KEY,
        LANGUAGES,
        REG_BINARY,
        &listed,
    )?;
    unsafe {
        let profiles = profiles()?;
        for &language in &languages {
            profiles.RegisterProfile(
                &CLSID,
                language,
                &PROFILE,
                &description,
                &icon,
                0,
                HKL::default(),
                0,
                false,
                0,
            )?;
        }
        let categories = categories()?;
        for category in &CATEGORIES {
            categories.RegisterCategory(&CLSID, category, &CLSID)?;
        }
    }
    // 版は最後に書く。途中で失敗すれば、登録していないとみなす。
    let version = PROTOCOL.to_ne_bytes();
    write(&class_key(), KEY_WOW64_64KEY, VERSION, REG_DWORD, &version)?;
    // 前の DLL が残っても、新しい登録は使える。
    let _ = remove_libraries(&place, Some(&directory));
    Ok(())
}

/// DLL を写すディレクトリー（内容 `hash` ごと）を用意し、付属する DLL の内容（`bundled`）を書く。読み込まれていて書き換えられない DLL が
/// 同じ内容なら、今の登録が指しているディレクトリーに限ってそのまま使う。ほかに残っているディレクトリーは使わない（登録を解いたときの
/// DLL は、次に Windows を起動したときに消える予約をしてあるので（[`remove_libraries`]）、書き直しても消える）。
fn directory(place: &Path, hash: u64, bundled: &[Vec<u8>; 2]) -> Result<PathBuf> {
    let current =
        library(RRF_SUBKEY_WOW6464KEY).and_then(|path| path.parent().map(Path::to_path_buf));
    let mut last = None;
    for attempt in 0..16 {
        let directory = match attempt {
            0 => place.join(format!("{hash:016x}")),
            n => place.join(format!("{hash:016x}-{n}")),
        };
        if directory.exists() && current.as_deref() != Some(directory.as_path()) {
            continue;
        }
        fs::create_dir_all(&directory)?;
        let written = LIBRARIES
            .iter()
            .zip(bundled)
            .try_for_each(|((library, _), bytes)| {
                let to = directory.join(library);
                match fs::write(&to, bytes) {
                    Ok(()) => Ok(()),
                    // 同じ内容のものを、今の登録で読み込んでいるプロセスがある。
                    Err(_)
                        if current.as_deref() == Some(directory.as_path())
                            && fs::read(&to).is_ok_and(|placed| placed == *bytes) =>
                    {
                        Ok(())
                    }
                    Err(e) => Err(e),
                }
            });
        match written {
            Ok(()) => return Ok(directory),
            Err(e) => last = Some(e),
        }
    }
    Err(last.map_or_else(|| "cannot place the text service".into(), Into::into))
}

fn unregister() -> Result<()> {
    // 解けなかったものがあっても残りを解き、最後に通知する（アンインストーラーは終了コードを見る）。既に無いものは解けたとみなす。
    // 解けなかったものがあれば、CLSID の鍵（登録した入力言語を含む）と DLL は残す。次に解くとき（アンインストーラーは CLSID の
    // 鍵があるかで決める）に、解けなかった入力言語も解き直せる。
    // 解き始めたら、解き終えるまで使わない（途中で失敗したら、残った登録で選び直さない）。解き直せるよう、登録しているとはみなす。
    if version().is_some() {
        let marker = UNREGISTERING.to_ne_bytes();
        write(&class_key(), KEY_WOW64_64KEY, VERSION, REG_DWORD, &marker)?;
    }
    let mut failed: Option<windows::core::Error> = None;
    let mut check = |result: windows::core::Result<()>| {
        if let Err(e) = result
            && e.code() != ERROR_FILE_NOT_FOUND.to_hresult()
        {
            failed.get_or_insert(e);
        }
    };
    unsafe {
        let categories = categories()?;
        for category in &CATEGORIES {
            check(categories.UnregisterCategory(&CLSID, category, &CLSID));
        }
        let profiles = profiles()?;
        for language in languages() {
            check(profiles.UnregisterProfile(&CLSID, language, &PROFILE, 0));
        }
    }
    if let Some(e) = failed {
        return Err(e.into());
    }
    // 消せず、消す予約もできなかった DLL があれば、CLSID の鍵を残し、解き直せるようにする。
    let place = place()?;
    remove_libraries(&place, None)?;
    for (_, view) in LIBRARIES {
        for key in [format!(r"{}\InprocServer32", class_key()), class_key()] {
            let gone =
                unsafe { RegDeleteKeyExW(HKEY_LOCAL_MACHINE, &HSTRING::from(key), view.0, None) };
            if gone != ERROR_FILE_NOT_FOUND {
                gone.ok()?;
            }
        }
    }
    // 空になったものだけ消える。
    let _ = fs::remove_dir(&place);
    if let Some(parent) = place.parent() {
        let _ = fs::remove_dir(parent);
    }
    Ok(())
}

/// PC に入っている入力言語と [`LANGUAGE`]。
fn installed() -> Vec<u16> {
    let count = unsafe { GetKeyboardLayoutList(None) }.max(0) as usize;
    let mut layouts = vec![HKL::default(); count];
    let count = unsafe { GetKeyboardLayoutList(Some(&mut layouts)) }.max(0) as usize;
    let mut languages: Vec<u16> = layouts[..count.min(layouts.len())]
        .iter()
        .map(|layout| (layout.0 as usize & 0xffff) as u16)
        .chain([LANGUAGE])
        .collect();
    languages.sort_unstable();
    languages.dedup();
    languages
}

/// 前に登録した入力言語と、これから登録する `adding`。
fn with_registered(adding: &[u16]) -> Vec<u16> {
    languages()
        .into_iter()
        .chain(adding.iter().copied())
        .collect()
}

/// 登録した入力言語（[`LANGUAGE`] を含む）。
pub(super) fn languages() -> Vec<u16> {
    let listed = read(
        HKEY_LOCAL_MACHINE,
        &class_key(),
        LANGUAGES,
        RRF_RT_REG_BINARY,
    );
    let mut languages: Vec<u16> = listed
        .unwrap_or_default()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|l| u16::from_ne_bytes(*l))
        .chain([LANGUAGE])
        .collect();
    languages.sort_unstable();
    languages.dedup();
    languages
}

/// DLL を写す先。`%ProgramFiles%` はユーザーが環境変数で変えられるので、Windows に問い合わせる。
fn place() -> Result<PathBuf> {
    let path = unsafe { SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None) }?;
    let programs = unsafe { path.to_string() };
    unsafe { CoTaskMemFree(Some(path.0.cast())) };
    Ok(Path::new(&programs?).join(os::app().name).join("ime"))
}

/// `place` の下に置いた DLL を、`keep` を除いて消す。読み込まれていて消せないものは、次に Windows を起動したときに消える。
/// その予約もできないものや、一覧から読めない項目があれば、残りを消してから失敗を返す。
fn remove_libraries(place: &Path, keep: Option<&Path>) -> Result<()> {
    let mut failed: Result<()> = Ok(());
    let mut remove = |path: &Path, result: io::Result<()>| {
        if result.is_err() && path.exists() {
            let path = HSTRING::from(path);
            if let Err(e) = unsafe { MoveFileExW(&path, None, MOVEFILE_DELAY_UNTIL_REBOOT) } {
                failed = Err(e.into());
            }
        }
    };
    let directories = match fs::read_dir(place) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        directories => directories?,
    };
    let mut unreadable = Ok(());
    for directory in directories {
        let directory = match directory {
            Ok(directory) => directory.path(),
            Err(e) => {
                unreadable = Err(e);
                continue;
            }
        };
        if Some(directory.as_path()) == keep {
            continue;
        }
        for (name, _) in LIBRARIES {
            let library = directory.join(name);
            remove(&library, fs::remove_file(&library));
        }
        remove(&directory, fs::remove_dir(&directory));
    }
    failed?;
    Ok(unreadable?)
}

fn categories() -> Result<ITfCategoryMgr> {
    Ok(unsafe { CoCreateInstance(&CLSID_TF_CategoryMgr, None, CLSCTX_INPROC_SERVER) }?)
}

/// サービスを選択する前のキーボードを残す（`None` なら消す）。サービスが、戻す先として読む。
pub(super) fn remember(previous: Option<&TF_INPUTPROCESSORPROFILE>) -> Result<()> {
    let Some(previous) = previous else {
        let (key, name) = (HSTRING::from(SETTINGS), HSTRING::from(PREVIOUS));
        let gone = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, &name) };
        return Ok(gone.ok()?);
    };
    let mut bytes = Vec::new();
    bytes.extend(previous.dwProfileType.to_ne_bytes());
    bytes.extend(u32::from(previous.langid).to_ne_bytes());
    for guid in [previous.clsid, previous.guidProfile] {
        bytes.extend(guid.data1.to_ne_bytes());
        bytes.extend(guid.data2.to_ne_bytes());
        bytes.extend(guid.data3.to_ne_bytes());
        bytes.extend(guid.data4);
    }
    bytes.extend((previous.hkl.0 as u64).to_ne_bytes());
    set(
        HKEY_CURRENT_USER,
        SETTINGS,
        REG_SAM_FLAGS(0),
        PREVIOUS,
        REG_BINARY,
        &bytes,
    )
}

/// 選んでいるキーボードを表す字を残す。
pub(super) fn label(text: &str) -> Result<()> {
    set(
        HKEY_CURRENT_USER,
        SETTINGS,
        REG_SAM_FLAGS(0),
        LABEL,
        REG_SZ,
        &wide(text),
    )
}

/// [`remember`] で残したキーボード。
pub(super) fn previous() -> Option<TF_INPUTPROCESSORPROFILE> {
    let bytes = read(HKEY_CURRENT_USER, SETTINGS, PREVIOUS, RRF_RT_REG_BINARY)?;
    let bytes: [u8; 48] = bytes.try_into().ok()?;
    let number = |at: usize| u32::from_ne_bytes(bytes[at..at + 4].try_into().unwrap());
    let half = |at: usize| u16::from_ne_bytes(bytes[at..at + 2].try_into().unwrap());
    let guid = |at: usize| GUID {
        data1: number(at),
        data2: half(at + 4),
        data3: half(at + 6),
        data4: bytes[at + 8..at + 16].try_into().unwrap(),
    };
    Some(TF_INPUTPROCESSORPROFILE {
        dwProfileType: number(0),
        langid: number(4) as u16,
        clsid: guid(8),
        guidProfile: guid(24),
        hkl: HKL(u64::from_ne_bytes(bytes[40..48].try_into().unwrap()) as *mut _),
        ..Default::default()
    })
}

/// 終わりの0を含めた UTF-16 の並び。
fn wide(text: impl AsRef<std::ffi::OsStr>) -> Vec<u8> {
    let units = text.as_ref().encode_wide().chain([0]);
    units.flat_map(u16::to_ne_bytes).collect()
}

fn write(
    key: &str,
    view: REG_SAM_FLAGS,
    name: &str,
    kind: REG_VALUE_TYPE,
    bytes: &[u8],
) -> Result<()> {
    set(HKEY_LOCAL_MACHINE, key, view, name, kind, bytes)
}

fn set(
    root: HKEY,
    key: &str,
    view: REG_SAM_FLAGS,
    name: &str,
    kind: REG_VALUE_TYPE,
    bytes: &[u8],
) -> Result<()> {
    let mut opened = HKEY::default();
    unsafe {
        RegCreateKeyExW(
            root,
            &HSTRING::from(key),
            None,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE | view,
            None,
            &mut opened,
            None,
        )
        .ok()?;
        let written = RegSetValueExW(opened, &HSTRING::from(name), None, kind, Some(bytes));
        let _ = RegCloseKey(opened);
        Ok(written.ok()?)
    }
}

/// 64ビットの見え方で値を読む。無ければ `None`。
fn read(root: HKEY, key: &str, name: &str, kind: REG_ROUTINE_FLAGS) -> Option<Vec<u8>> {
    read_in(root, key, name, kind, RRF_SUBKEY_WOW6464KEY)
}

/// 見え方 `view`（`RRF_SUBKEY_WOW6464KEY` か `RRF_SUBKEY_WOW6432KEY`）で値を読む。無ければ `None`。
fn read_in(
    root: HKEY,
    key: &str,
    name: &str,
    kind: REG_ROUTINE_FLAGS,
    view: REG_ROUTINE_FLAGS,
) -> Option<Vec<u8>> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let mut bytes = vec![0; 2048];
    let mut size = bytes.len() as u32;
    let result: WIN32_ERROR = unsafe {
        RegGetValueW(
            root,
            &key,
            &name,
            kind | view,
            None,
            Some(bytes.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    result.is_ok().then(|| {
        bytes.truncate(size as usize);
        bytes
    })
}
