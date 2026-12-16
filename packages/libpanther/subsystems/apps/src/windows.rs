//! Windows のアプリ解決と起動（`shell:AppsFolder`）。シェル項目の取得は STA スレッドで行う。

use super::{Error, Icon, InstalledApp};
use ::windows::{
    Win32::{
        Foundation::SIZE,
        Graphics::Gdi::{
            BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC,
            GetDIBits, GetObjectW, HBITMAP, ReleaseDC,
        },
        Storage::EnhancedStorage::{PKEY_AppUserModel_ID, PKEY_Link_TargetParsingPath},
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree},
        UI::Shell::{
            BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, IShellItem2,
            IShellItemImageFactory, KF_FLAG_DEFAULT, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC,
            SHCreateItemFromParsingName, SHELLEXECUTEINFOW, SHGetKnownFolderItem,
            SIGDN_NORMALDISPLAY, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY, ShellExecuteExW,
        },
        UI::WindowsAndMessaging::SW_SHOWNORMAL,
    },
    core::{Interface, PCWSTR, PWSTR},
};
use std::mem::size_of;

impl From<::windows::core::Error> for Error {
    fn from(e: ::windows::core::Error) -> Self {
        Self(e.to_string())
    }
}

/// ビットマップをトップダウン順の BGRA として読み出す（一辺 256px 以下に限定）。
unsafe fn bitmap_bgra(bitmap: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
    {
        let mut bm = BITMAP::default();
        let got = unsafe {
            GetObjectW(
                bitmap.into(),
                size_of::<BITMAP>() as i32,
                Some(&mut bm as *mut _ as _),
            )
        };
        let (w, h) = (bm.bmWidth, bm.bmHeight);
        if got == 0 || w <= 0 || h <= 0 || w > 256 || h > 256 {
            return None;
        }
        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                // 負の高さを指定してトップダウン順にする
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        let dc = unsafe { GetDC(None) };
        let lines = unsafe {
            GetDIBits(
                dc,
                bitmap,
                0,
                h as u32,
                Some(bgra.as_mut_ptr() as _),
                &mut bmi,
                DIB_RGB_COLORS,
            )
        };
        unsafe { ReleaseDC(None, dc) };
        (lines == h).then_some((w as u32, h as u32, bgra))
    }
}

/// スタートメニューのアプリ（`shell:AppsFolder`）を列挙する。名前・AppUserModelId・ショートカット先の実行ファイル名、
/// およびアイコン（64px）を取得する。
pub(super) fn installed_apps() -> Result<Vec<InstalledApp>, Error> {
    // シェル項目は STA で取得する（このワーカースレッド内でのみ使用）
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let folder: IShellItem =
        unsafe { SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) }?;
    let items: IEnumShellItems = unsafe { folder.BindToHandler(None, &BHID_EnumItems) }?;
    let mut apps = Vec::new();
    loop {
        let mut item = [None];
        let mut fetched = 0u32;
        if unsafe { items.Next(&mut item, Some(&mut fetched as *mut u32)) }.is_err() || fetched == 0
        {
            break;
        }
        if let Some(app) = item[0]
            .take()
            .and_then(|i| i.cast::<IShellItem2>().ok())
            .and_then(|i| app_of(&i, None))
        {
            apps.push(app);
        }
    }
    Ok(apps)
}

/// AppUserModelId `id` のスタートメニューのアプリ。シェル項目の取得に STA が必要なため、専用スレッドで実行する（[`sta`]）。
pub(super) fn installed_app(id: &str) -> Option<InstalledApp> {
    sta(|| {
        let path = ::windows::core::HSTRING::from(format!("shell:AppsFolder\\{id}"));
        let item: IShellItem2 = unsafe { SHCreateItemFromParsingName(&path, None) }.ok()?;
        app_of(&item, Some(id.to_owned()))
    })
    .flatten()
}

/// シェル項目 `item` のアプリ。ID は `id`（`None` なら項目の AppUserModelId）。名前か ID が無ければ `None`。
fn app_of(item: &IShellItem2, id: Option<String>) -> Option<InstalledApp> {
    let name = take(unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) })?;
    let id = id.or_else(|| take(unsafe { item.GetString(&PKEY_AppUserModel_ID) }))?;
    let exe = take(unsafe { item.GetString(&PKEY_Link_TargetParsingPath) })
        .filter(|p| p.to_ascii_lowercase().ends_with(".exe"))
        .and_then(|p| p.rsplit('\\').next().map(str::to_owned));
    Some(InstalledApp {
        name,
        id,
        exe,
        icon: shell_icon(item),
    })
}

/// シェルが確保した文字列を読み取り、解放する。
fn take(s: ::windows::core::Result<PWSTR>) -> Option<String> {
    let s = s.ok()?;
    let text = unsafe { s.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(s.0 as *const _)) };
    text
}

/// `f` を STA の専用スレッドで実行し、終わるまで待つ。シェルの API は STA を前提とするものがあるため、呼び出し元スレッド
/// （通知のワーカーは MTA）の COM の初期化状態に依存しないようにする。スレッドが異常終了したら `None`。
fn sta<T: Send>(f: impl FnOnce() -> T + Send) -> Option<T> {
    std::thread::scope(|s| {
        s.spawn(|| {
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            f()
        })
        .join()
        .ok()
    })
}

/// シェル項目のアイコン（64px）を取得する。
fn shell_icon(item: &IShellItem2) -> Option<Icon> {
    let factory = item.cast::<IShellItemImageFactory>().ok()?;
    let bitmap = unsafe {
        factory.GetImage(
            SIZE { cx: 64, cy: 64 },
            SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK,
        )
    }
    .ok()?;
    let read = unsafe { bitmap_bgra(bitmap) };
    unsafe {
        let _ = DeleteObject(bitmap.into());
    }
    let (width, height, mut px) = read?;
    // シェルアイコンは事前乗算アルファのため、ストレートアルファに逆変換する
    for p in px.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
        let a = p[3] as u32;
        if a > 0 {
            for c in &mut p[..3] {
                *c = (u32::from(*c) * 255).checked_div(a).unwrap_or(255).min(255) as u8;
            }
        }
    }
    Some(Icon {
        width,
        height,
        rgba: px.into(),
    })
}

/// アプリ（AppUserModelId）のスタートメニューアイコンを取得する。シェル項目の取得に STA が必要なため、専用スレッドで実行する（[`sta`]）。
pub(super) fn app_icon(id: &str) -> Option<Icon> {
    sta(|| {
        let path = ::windows::core::HSTRING::from(format!("shell:AppsFolder\\{id}"));
        let item: IShellItem2 = unsafe { SHCreateItemFromParsingName(&path, None) }.ok()?;
        shell_icon(&item)
    })
    .flatten()
}

/// AppUserModelId を指定してアプリを起動する（ストアアプリ・デスクトップアプリとも `shell:AppsFolder` 経由で起動可能）。
/// 専用スレッド（[`sta`]）は起動を依頼したらすぐ終わるため、起動の処理が終わるまで待つ指定（`SEE_MASK_NOASYNC`）を付ける。
/// 失敗は呼び出し側が表示するので、OS のエラーダイアログ（VR からは見えない）は出さない（`SEE_MASK_FLAG_NO_UI`）。
pub(super) fn launch(id: &str) -> Result<(), Error> {
    sta(|| {
        let path = ::windows::core::HSTRING::from(format!("shell:AppsFolder\\{id}"));
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: ::windows::core::w!("open"),
            lpFile: PCWSTR(path.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        unsafe { ShellExecuteExW(&mut info) }.map_err(|e| Error(format!("cannot launch {id}: {e}")))
    })
    .unwrap_or_else(|| {
        Err(Error(format!(
            "cannot launch {id}: the launcher thread failed"
        )))
    })
}
