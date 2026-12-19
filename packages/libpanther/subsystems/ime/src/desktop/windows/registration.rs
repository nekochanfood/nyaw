//! テキスト サービスの登録。PC 全体の設定なので、管理者の許可が要る。
//!
//! 登録した DLL は、権限の高いアプリのプロセスにも読み込まれる。利用者の権限で書き換えられる所（アプリのインストール先）のものを
//! 登録すると、ほかのプログラムが差し替えて管理者の権限を得られるので、管理者だけが書ける所に写してから登録する。

use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
};

use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, WIN32_ERROR},
        Storage::FileSystem::{MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW},
        System::{
            Com::CoTaskMemFree,
            Registry::{
                HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_SET_VALUE, KEY_WOW64_32KEY,
                KEY_WOW64_64KEY, REG_BINARY, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SAM_FLAGS,
                REG_SZ, REG_VALUE_TYPE, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
                RRF_SUBKEY_WOW6464KEY, RegCloseKey, RegCreateKeyExW, RegDeleteKeyExW,
                RegDeleteKeyValueW, RegGetValueW, RegSetValueExW,
            },
            Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject},
        },
        UI::{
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

/// 登録する言語（日本語）。選択するときは今の言語を問わないので、どの言語の文字を入れるときも、この 1 つを使う。
pub(super) const LANGUAGE: u16 = 0x0411;

const CATEGORIES: [GUID; 5] = [
    GUID_TFCAT_TIP_KEYBOARD,
    GUID_TFCAT_DISPLAYATTRIBUTEPROVIDER,
    GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT,
    GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT,
    GUID_TFCAT_TIPCAP_UIELEMENTENABLED,
];

/// DLL と、それを登録するレジストリーの見え方（64 ビットと 32 ビット）。
const LIBRARIES: [(&str, REG_SAM_FLAGS); 2] = [
    ("panther-tsf-x64.dll", KEY_WOW64_64KEY),
    ("panther-tsf-x86.dll", KEY_WOW64_32KEY),
];

/// 登録した取り決めの版（[`PROTOCOL`]）を書く値。
const VERSION: &str = "Protocol";

const SETTINGS: &str = r"Software\Panther\ImeDesktop";
const PREVIOUS: &str = "Previous";

fn class_key() -> String {
    format!(r"Software\Classes\CLSID\{{{CLSID:?}}}")
}

/// 今の版で登録しているか。登録する DLL がアプリに無ければ `None`。
pub(in super::super) fn registered() -> Option<bool> {
    sources()?;
    let version = read(HKEY_LOCAL_MACHINE, &class_key(), VERSION, RRF_RT_REG_DWORD);
    let current = version.is_some_and(|v| v == PROTOCOL.to_ne_bytes());
    Some(current && library().is_some_and(|path| path.is_file()))
}

/// 登録した 64 ビットの DLL。
fn library() -> Option<PathBuf> {
    let key = format!(r"{}\InprocServer32", class_key());
    let path = read(HKEY_LOCAL_MACHINE, &key, "", RRF_RT_REG_SZ)?;
    let units: Vec<u16> = path
        .as_chunks::<2>()
        .0
        .iter()
        .map(|unit| u16::from_ne_bytes(*unit))
        .take_while(|unit| *unit != 0)
        .collect();
    Some(String::from_utf16(&units).ok()?.into())
}

/// アプリに付属する DLL のあるディレクトリ。
fn sources() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let beside = exe.parent()?;
    // 試験の実行ファイルは target/<profile>/deps にあり、build.rs は target/<profile> に置く。配布版では探さない。
    let profile = beside
        .ancestors()
        .find(|dir| dir.file_name().is_some_and(|n| n == "deps" || n == "build"))
        .and_then(Path::parent)
        .filter(|_| cfg!(debug_assertions));
    [Some(beside), profile]
        .into_iter()
        .flatten()
        .map(|dir| dir.join("panther-tsf"))
        .find(|dir| LIBRARIES.iter().all(|(name, _)| dir.join(name).is_file()))
}

/// 管理者の許可を求めて、このアプリを起動し直し、[`run`] を行わせる。終わるまで待つ。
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
    let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let result = if on { register() } else { unregister() };
    if initialized.is_ok() {
        unsafe { CoUninitialize() };
    }
    result
}

fn register() -> Result<()> {
    let sources = sources().ok_or("the text service is not installed with the app")?;
    let place = place()?;
    // 読み込まれている DLL は書き換えられないので、内容ごとに別のディレクトリに置く。
    let mut hash = DefaultHasher::new();
    for (name, _) in LIBRARIES {
        fs::read(sources.join(name))?.hash(&mut hash);
    }
    let directory = place.join(format!("{:016x}", hash.finish()));
    fs::create_dir_all(&directory)?;
    let name = os::app().name;
    for (library, view) in LIBRARIES {
        let to = directory.join(library);
        if let Err(e) = fs::copy(sources.join(library), &to) {
            // 同じ内容のものを、もう読み込んでいるプロセスがある。
            if fs::read(&to).ok() != Some(fs::read(sources.join(library))?) {
                return Err(e.into());
            }
        }
        let key = class_key();
        let server = format!(r"{key}\InprocServer32");
        write(&key, view, "", REG_SZ, &wide(name))?;
        write(&server, view, "", REG_SZ, &wide(&to))?;
        write(&server, view, "ThreadingModel", REG_SZ, &wide("Apartment"))?;
    }
    let description: Vec<u16> = name.encode_utf16().collect();
    unsafe {
        profiles()?.RegisterProfile(
            &CLSID,
            LANGUAGE,
            &PROFILE,
            &description,
            &[],
            0,
            HKL::default(),
            0,
            false,
            0,
        )?;
        let categories = categories()?;
        for category in &CATEGORIES {
            categories.RegisterCategory(&CLSID, category, &CLSID)?;
        }
    }
    // 版は最後に書く。途中で失敗すれば、登録していないとみなす。
    let version = PROTOCOL.to_ne_bytes();
    write(&class_key(), KEY_WOW64_64KEY, VERSION, REG_DWORD, &version)?;
    remove_libraries(&place, Some(&directory));
    Ok(())
}

fn unregister() -> Result<()> {
    unsafe {
        let categories = categories()?;
        for category in &CATEGORIES {
            let _ = categories.UnregisterCategory(&CLSID, category, &CLSID);
        }
        let _ = profiles()?.UnregisterProfile(&CLSID, LANGUAGE, &PROFILE, 0);
    }
    for (_, view) in LIBRARIES {
        for key in [format!(r"{}\InprocServer32", class_key()), class_key()] {
            let gone =
                unsafe { RegDeleteKeyExW(HKEY_LOCAL_MACHINE, &HSTRING::from(key), view.0, None) };
            if gone != ERROR_FILE_NOT_FOUND {
                gone.ok()?;
            }
        }
    }
    let place = place()?;
    remove_libraries(&place, None);
    // 空になったものだけ消える。
    let _ = fs::remove_dir(&place);
    if let Some(parent) = place.parent() {
        let _ = fs::remove_dir(parent);
    }
    Ok(())
}

/// DLL を写す先。`%ProgramFiles%` は利用者が環境変数で変えられるので、Windows に尋ねる。
fn place() -> Result<PathBuf> {
    let path = unsafe { SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None) }?;
    let programs = unsafe { path.to_string() };
    unsafe { CoTaskMemFree(Some(path.0.cast())) };
    Ok(Path::new(&programs?).join(os::app().name).join("ime"))
}

/// `place` の下に置いた DLL を、`keep` を除いて消す。読み込まれていて消せないものは、次に Windows を起動したときに消える。
fn remove_libraries(place: &Path, keep: Option<&Path>) {
    let remove = |path: &Path, result: io::Result<()>| {
        if result.is_err() && path.exists() {
            let path = HSTRING::from(path);
            let _ = unsafe { MoveFileExW(&path, None, MOVEFILE_DELAY_UNTIL_REBOOT) };
        }
    };
    for directory in fs::read_dir(place).into_iter().flatten().flatten() {
        let directory = directory.path();
        if Some(directory.as_path()) == keep {
            continue;
        }
        for (name, _) in LIBRARIES {
            let library = directory.join(name);
            remove(&library, fs::remove_file(&library));
        }
        remove(&directory, fs::remove_dir(&directory));
    }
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

/// 終わりの 0 を含めた UTF-16 の並び。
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

/// 64 ビットの見え方で値を読む。無ければ `None`。
fn read(
    root: HKEY,
    key: &str,
    name: &str,
    kind: windows::Win32::System::Registry::REG_ROUTINE_FLAGS,
) -> Option<Vec<u8>> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let mut bytes = vec![0; 2048];
    let mut size = bytes.len() as u32;
    let result: WIN32_ERROR = unsafe {
        RegGetValueW(
            root,
            &key,
            &name,
            kind | RRF_SUBKEY_WOW6464KEY,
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
