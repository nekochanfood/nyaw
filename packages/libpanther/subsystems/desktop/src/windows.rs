mod drop;
mod dxgi;
mod elevated;
mod paste;
mod share;
pub(crate) use paste::hold as hold_paste;
pub(super) mod text;

use super::{
    Button, Capabilities, Cursor, Error, Frame, Icon, MonitorCapture, Pixels, Popup, Session,
    Source, SourceKind, Touch, TouchPhase, Wake,
};

pub(super) const CAPABILITIES: Capabilities = Capabilities {
    monitor_capture: true,
    hover: true,
    minimize: true,
    // Windows のバックエンドは、ウィンドウを閉じる操作を持たない。デスクトップのアプリのウィンドウは、ユーザーが
    // デスクトップでも使っているので、閉じる操作をあえて実装していない（パネルの閉じるボタンの扱いはカーネルが決める）。
    close: false,
    resize: false,
    successor: true,
};
use ::windows::{
    Foundation::{TimeSpan, TypedEventHandler},
    Graphics::{
        Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession},
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        SizeInt32,
    },
    Win32::{
        Devices::Display::{
            DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
            DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
            DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME,
            DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS,
            QueryDisplayConfig,
        },
        Foundation::{CloseHandle, HMODULE, HWND, LPARAM, POINT, RECT, WPARAM},
        Graphics::{
            Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_DRIVER_TYPE_WARP},
            Direct3D11::*,
            Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            Dxgi::{IDXGIAdapter, IDXGIDevice},
            Gdi::*,
        },
        System::{
            Com::CoIncrementMTAUsage,
            Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
            Threading::{
                AttachThreadInput, GetCurrentThreadId, OpenProcess, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            },
            WinRT::{
                Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
                Graphics::Capture::IGraphicsCaptureItemInterop,
                RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize,
            },
        },
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
            Input::KeyboardAndMouse::*,
            Shell::ExtractIconExW,
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, Interface, PCWSTR, PWSTR, factory},
};
use std::{
    mem::size_of,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

impl From<::windows::core::Error> for Error {
    fn from(e: ::windows::core::Error) -> Self {
        Self(e.to_string())
    }
}

pub(super) fn sources() -> Result<Vec<Source>, Error> {
    let mut sources: Vec<Source> = Vec::new();
    unsafe extern "system" fn monitor(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let sources = unsafe { &mut *(data.0 as *mut Vec<Source>) };
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if unsafe { GetMonitorInfoW(monitor, &mut info.monitorInfo) }.as_bool() {
            let len = info
                .szDevice
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(info.szDevice.len());
            sources.push(Source {
                name: String::from_utf16_lossy(&info.szDevice[..len]),
                kind: SourceKind::Screen,
                icon: None,
                app: None,
                floating: false,
                target: monitor.0 as isize,
            });
        }
        true.into()
    }
    unsafe extern "system" fn window(hwnd: HWND, data: LPARAM) -> BOOL {
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() || unsafe { cloaked(hwnd) } {
            return true.into();
        }
        let mut title = [0u16; 1024];
        let len = unsafe { GetWindowTextW(hwnd, &mut title) };
        if len > 0 {
            unsafe { &mut *(data.0 as *mut Vec<Source>) }.push(Source {
                name: String::from_utf16_lossy(&title[..len as usize]),
                kind: SourceKind::Window,
                icon: unsafe { window_icon(hwnd) },
                app: unsafe { process_path(hwnd) }.and_then(|p| {
                    let p = String::from_utf16_lossy(&p);
                    p.rsplit('\\').next().map(str::to_owned)
                }),
                floating: false,
                target: hwnd.0 as isize,
            });
        }
        true.into()
    }
    unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(monitor),
            LPARAM(&mut sources as *mut _ as isize),
        )
        .ok()?;
        EnumWindows(Some(window), LPARAM(&mut sources as *mut _ as isize))?;
    }
    // 画面名は "\\.\DISPLAY2" 形式の装置名のため、モニター製品名（取得不可時は「Display 2」）に置換する
    let products = monitor_products();
    let screens: Vec<(String, Option<String>)> = sources
        .iter()
        .filter(|s| s.kind == SourceKind::Screen)
        .map(|s| (s.name.clone(), products.get(&s.name).cloned()))
        .collect();
    for source in sources.iter_mut().filter(|s| s.kind == SourceKind::Screen) {
        source.name = screen_label(&source.name, &screens);
    }
    Ok(sources)
}

/// DWM が隠しているウィンドウ（別の仮想デスクトップにあるものなど）か。
unsafe fn cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    let _ = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut _ as _,
            size_of::<u32>() as u32,
        )
    };
    cloaked != 0
}

/// 取得元のウィンドウより手前（Z オーダーで先）にある、同じプロセスのポップアップ（[`above`] が集める）。
struct Above {
    target: HWND,
    process: u32,
    windows: Vec<(HWND, RECT)>,
}

/// [`EnumWindows`] は手前から順に呼ぶので、取得元の番で止める。メニューやツールチップは枠もタイトルも無い
/// ポップアップなので、タイトルのあるもの（ダイアログや同じアプリの別のウィンドウ）と、押せないもの（影など）は除く。
unsafe extern "system" fn above(hwnd: HWND, data: LPARAM) -> BOOL {
    let above = unsafe { &mut *(data.0 as *mut Above) };
    if hwnd == above.target {
        return false.into();
    }
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process)) };
    if process != above.process
        || !unsafe { IsWindowVisible(hwnd) }.as_bool()
        || unsafe { cloaked(hwnd) }
    {
        return true.into();
    }
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
    let extended = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    if style & WS_POPUP.0 == 0
        || style & WS_CAPTION.0 == WS_CAPTION.0
        || style & WS_DISABLED.0 != 0
        || extended & WS_EX_TRANSPARENT.0 != 0
    {
        return true.into();
    }
    // 影を除いた見た目の範囲（取得元の範囲と同じ測り方）。
    let mut rect = RECT::default();
    let measured = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rect as *mut _ as _,
            size_of::<RECT>() as u32,
        )
    };
    if measured.is_ok() && rect.right > rect.left && rect.bottom > rect.top {
        above.windows.push((hwnd, rect));
    }
    true.into()
}

/// `windows` のうち、`bounds` に重なるものと、それに重なるもの（外へはみ出したサブメニュー）を、元の順のまま返す。
// ponytail: 重なりだけで決める。同じアプリの関係ない小窓が重なっていても拾う。外れる例が出たら所有者のウィンドウで絞る。
fn touching<T>(bounds: RECT, windows: Vec<(T, RECT)>) -> Vec<(T, RECT)> {
    let overlaps = |a: &RECT, b: &RECT| {
        a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
    };
    let mut kept = vec![false; windows.len()];
    let mut grew = true;
    while grew {
        grew = false;
        for i in 0..windows.len() {
            let rect = &windows[i].1;
            if !kept[i]
                && (overlaps(rect, &bounds)
                    || windows
                        .iter()
                        .zip(&kept)
                        .any(|((_, r), &k)| k && overlaps(rect, r)))
            {
                kept[i] = true;
                grew = true;
            }
        }
    }
    windows
        .into_iter()
        .zip(kept)
        .filter_map(|(w, k)| k.then_some(w))
        .collect()
}

/// GDI 装置名（`"\\.\DISPLAY2"`）から、接続先モニターの製品名（EDID 名。`"DELL U2720Q"` 等）への対応表を返す。
fn monitor_products() -> std::collections::HashMap<String, String> {
    let mut names = std::collections::HashMap::new();
    let (mut paths, mut modes) = (0u32, 0u32);
    if unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes) }
        .is_err()
    {
        return names;
    }
    let mut path_info = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
    let mut mode_info = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
    let queried = unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut paths,
            path_info.as_mut_ptr(),
            &mut modes,
            mode_info.as_mut_ptr(),
            None,
        )
    };
    if queried.is_err() {
        return names;
    }
    for path in &path_info[..paths as usize] {
        let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: path.sourceInfo.adapterId,
                id: path.sourceInfo.id,
            },
            ..Default::default()
        };
        let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                adapterId: path.targetInfo.adapterId,
                id: path.targetInfo.id,
            },
            ..Default::default()
        };
        if unsafe { DisplayConfigGetDeviceInfo(&mut source.header) } != 0
            || unsafe { DisplayConfigGetDeviceInfo(&mut target.header) } != 0
        {
            continue;
        }
        let text = |w: &[u16]| {
            String::from_utf16_lossy(&w[..w.iter().position(|c| *c == 0).unwrap_or(w.len())])
        };
        let product = text(&target.monitorFriendlyDeviceName);
        if !product.trim().is_empty() {
            names.insert(text(&source.viewGdiDeviceName), product.trim().to_owned());
        }
    }
    names
}

/// 画面の表示名を返す。モニター製品名が取得でき、同一名が複数あれば番号を付与する。取得不可時は「Display 番号」。
fn screen_label(device: &str, screens: &[(String, Option<String>)]) -> String {
    let number = device
        .trim_start_matches(|c: char| !c.is_ascii_digit())
        .to_owned();
    let product = screens
        .iter()
        .find(|(d, _)| d == device)
        .and_then(|(_, p)| p.clone());
    match product {
        Some(p)
            if screens
                .iter()
                .filter(|(_, q)| q.as_ref() == Some(&p))
                .count()
                > 1 =>
        {
            format!("{p} ({number})")
        }
        Some(p) => p,
        None if number.is_empty() => device.to_owned(),
        None => format!("Display {number}"),
    }
}

/// ウィンドウのアイコンを取得する。ウィンドウ固有のアイコン（WM_GETICON・クラス）が無い場合、プロセスの実行ファイルから取得する。
unsafe fn window_icon(hwnd: HWND) -> Option<Icon> {
    let mut icon = 0usize;
    // 応答停止中のウィンドウでソース一覧取得全体がブロックされないようタイムアウトを設定する
    let sent = unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_GETICON,
            WPARAM(ICON_BIG as usize),
            LPARAM(0),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            100,
            Some(&mut icon),
        )
    };
    if sent.0 == 0 || icon == 0 {
        icon = unsafe { GetClassLongPtrW(hwnd, GCLP_HICON) };
    }
    if icon != 0 {
        // 借用アイコンのため破棄不要
        return unsafe { icon_rgba(HICON(icon as _)) }.map(|(i, _)| i);
    }
    let mut path = unsafe { process_path(hwnd) }?;
    path.push(0);
    let mut large = HICON::default();
    unsafe { ExtractIconExW(PCWSTR(path.as_ptr()), 0, Some(&mut large), None, 1) };
    if large.is_invalid() {
        return None;
    }
    let rgba = unsafe { icon_rgba(large) };
    let _ = unsafe { DestroyIcon(large) };
    rgba.map(|(i, _)| i)
}

/// ウィンドウの所属プロセスの実行ファイルパスを UTF-16（終端ヌルなし）で返す。
unsafe fn process_path(hwnd: HWND) -> Option<Vec<u16>> {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut path = [0u16; 1024];
    let mut len = path.len() as u32;
    let named = unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut len,
        )
    };
    let _ = unsafe { CloseHandle(process) };
    named.ok()?;
    Some(path[..len as usize].to_vec())
}

/// アイコン・カーソルを RGBA として読み出し、ホットスポットとともに返す。アルファチャンネルを持たない旧形式はマスクから透明領域を生成する。
unsafe fn icon_rgba(icon: HICON) -> Option<(Icon, (u32, u32))> {
    let mut info = ICONINFO::default();
    unsafe { GetIconInfo(icon, &mut info) }.ok()?;
    let hotspot = (info.xHotspot, info.yHotspot);
    let read = |bitmap: HBITMAP| unsafe { bitmap_bgra(bitmap) };
    let color = (!info.hbmColor.is_invalid())
        .then(|| read(info.hbmColor))
        .flatten();
    let mask = match &color {
        Some((_, _, px)) if px.as_chunks::<4>().0.iter().any(|p| p[3] != 0) => None,
        _ => read(info.hbmMask),
    };
    unsafe {
        let _ = DeleteObject(info.hbmColor.into());
        let _ = DeleteObject(info.hbmMask.into());
    }
    let Some((width, height, mut px)) = color else {
        // 白黒カーソル：マスクの上半分が AND マスク、下半分が XOR マスク
        let (width, double, m) = mask?;
        let n = (width * (double / 2)) as usize;
        let rgba: Vec<u8> = (0..n)
            .flat_map(|i| match (m[i * 4] != 0, m[(n + i) * 4] != 0) {
                (true, false) => [0, 0, 0, 0],
                (false, true) => [255; 4],
                // ponytail: 反転ピクセル（AND・XOR ともに1）は背景色が不明なため黒で代替する。視認性が不足する場合は縁取りを追加する
                _ => [0, 0, 0, 255],
            })
            .collect();
        let image = Icon {
            width,
            height: double / 2,
            rgba: rgba.into(),
        };
        return Some((image, hotspot));
    };
    for (i, p) in px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        p.swap(0, 2);
        if let Some((_, _, m)) = &mask {
            // マスクの黒が不透明領域、白が透明領域
            p[3] = if m[i * 4] == 0 { 255 } else { 0 };
        }
    }
    Some((
        Icon {
            width,
            height,
            rgba: px.into(),
        },
        hotspot,
    ))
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

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

/// 取り込みに使う D3D の装置。取得元とメニューの取り込みで共用する。
struct Gpu {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
}

impl Gpu {
    fn new(adapter: Option<&IDXGIAdapter>) -> Result<Self, Error> {
        let (mut device, mut context) = (None, None);
        let create = |driver, device: &mut _, context: &mut _| unsafe {
            D3D11CreateDevice(
                adapter,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(device),
                None,
                Some(context),
            )
        };
        if adapter.is_some() {
            create(D3D_DRIVER_TYPE_UNKNOWN, &mut device, &mut context)?;
        } else {
            create(D3D_DRIVER_TYPE_HARDWARE, &mut device, &mut context)
                .or_else(|_| create(D3D_DRIVER_TYPE_WARP, &mut device, &mut context))?;
        }
        let device: ID3D11Device =
            device.ok_or_else(|| Error(super::failure::D3D_DEVICE.into()))?;
        let context = context.ok_or_else(|| Error(super::failure::D3D_CONTEXT.into()))?;
        Ok(Self { device, context })
    }

    /// `content` の範囲（なければ全体）の大きさ。画像からはみ出していれば `None`。
    fn extent(texture: &ID3D11Texture2D, content: Option<SizeInt32>) -> Option<(u32, u32)> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut desc) };
        let (width, height) = content.map_or((desc.Width, desc.Height), |size| {
            (size.Width as u32, size.Height as u32)
        });
        (width <= desc.Width && height <= desc.Height).then_some((width, height))
    }

    /// 画像を取り出す。`ring` があれば GPU の中で共有テクスチャーへコピーし、なければ（コピーできなければ、以後も）リードバックする。
    fn take(
        &self,
        texture: &ID3D11Texture2D,
        staging: &mut Option<ID3D11Texture2D>,
        content: Option<SizeInt32>,
        ring: &mut Option<share::Ring>,
    ) -> Result<Option<Frame>, Error> {
        if let Some(shared) = ring {
            let Some(size) = Self::extent(texture, content) else {
                return Ok(None);
            };
            // [`Self::read`] と同じく、DXGI の画像は不透明とみなす。
            let format = match content {
                Some(_) => pixels::PixelFormat::Bgra,
                None => pixels::PixelFormat::Bgrx,
            };
            match shared.share(self, texture, size, format) {
                Ok(frame) => return Ok(Some(frame)),
                Err(e) => {
                    logger::warn!("desktop images are read back from the GPU", error = e);
                    *ring = None;
                }
            }
        }
        self.read(texture, staging, content)
    }

    /// GPU の画像をリードバックする。WGC は表示領域と透明度を保ち、DXGI は出力全体を不透明にする。
    fn read(
        &self,
        texture: &ID3D11Texture2D,
        staging: &mut Option<ID3D11Texture2D>,
        content: Option<SizeInt32>,
    ) -> Result<Option<Frame>, Error> {
        let Some((width, height)) = Self::extent(texture, content) else {
            return Ok(None);
        };
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe {
            texture.GetDesc(&mut desc);
        }
        if let Some(current) = staging.as_ref() {
            let mut previous = D3D11_TEXTURE2D_DESC::default();
            unsafe {
                current.GetDesc(&mut previous);
            }
            if previous.Width != desc.Width || previous.Height != desc.Height {
                *staging = None;
            }
        }
        if staging.is_none() {
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            desc.MiscFlags = 0;
            unsafe {
                self.device.CreateTexture2D(&desc, None, Some(staging))?;
            }
        }
        let staging = staging
            .as_ref()
            .ok_or_else(|| Error(super::failure::D3D_STAGING.into()))?;
        unsafe {
            self.context.CopyResource(staging, texture);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let bytes = (mapped.RowPitch as usize).checked_mul(height as usize);
            let result = if mapped.pData.is_null()
                || bytes.is_none_or(|n| n > 256 * 1024 * 1024 || n > isize::MAX as usize)
            {
                Err(Error(super::failure::INVALID_TEXTURE.into()))
            } else {
                let data = std::slice::from_raw_parts(mapped.pData as *const u8, bytes.unwrap());
                let stride = mapped.RowPitch as usize;
                if content.is_some() {
                    Frame::from_bgra(width, height, stride, data)
                } else {
                    Frame::from_pixels(width, height, stride, data, pixels::PixelFormat::Bgrx)
                }
            };
            self.context.Unmap(staging, 0);
            result.map(Some)
        }
    }
}

/// 大きさが変わって画像を捨てた後、次の画像を待つ長さ。内容が変わらないウィンドウでは次が来ないことがあるので、過ぎたら
/// キャプチャーを再開始する（[`Grab::restart`]）。大きさを変えている間は次々に届くので、再開始しない。
const RESIZED_WAIT: Duration = Duration::from_millis(100);

/// 1つのキャプチャー対象（キャプチャー元か、その手前のメニュー）の WGC セッションと、届いた画像の読み出し。
struct Grab {
    direct: IDirect3DDevice,
    session: GraphicsCaptureSession,
    pool: Direct3D11CaptureFramePool,
    item: GraphicsCaptureItem,
    wake: Option<Wake>,
    size: SizeInt32,
    /// 大きさが変わって画像を捨てた時刻。新しい大きさの画像が届けば `None`（[`RESIZED_WAIT`]）。
    resized: Option<Instant>,
    staging: Option<ID3D11Texture2D>,
    /// 一時停止中に保持した最新フレーム（[`Session::skip`]）。プール内の1スロットを占有するが、残りの1スロットで次フレームを受信できる。
    held: Option<::windows::Graphics::Capture::Direct3D11CaptureFrame>,
    ready: Arc<AtomicBool>,
}

/// 出ているメニュー1つのキャプチャー。
struct Menu {
    hwnd: HWND,
    /// 取り込みを始められなかったメニューは `None`（出ている間は試し直さない）。
    grab: Option<Grab>,
    /// 最後に届いた画像。最初の画像が届くまでは `None`。
    image: Option<Icon>,
}

enum Backend {
    Wgc {
        grab: Grab,
        gpu: Gpu,
        /// ランタイムの GPU へ渡す共有テクスチャー。渡せなければ `None`（リードバックする）。
        ring: Option<share::Ring>,
        closed: Arc<AtomicBool>,
    },
    Dxgi(dxgi::Duplication),
}

impl Backend {
    fn wgc(source: &Source, wake: Wake, adapter: Option<pixels::GpuId>) -> Result<Self, Error> {
        if !GraphicsCaptureSession::IsSupported()? {
            return Err(Error(super::failure::UNSUPPORTED.into()));
        }
        let interop: IGraphicsCaptureItemInterop =
            factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        let item: GraphicsCaptureItem = unsafe {
            match source.kind {
                SourceKind::Window => interop.CreateForWindow(HWND(source.target as _))?,
                SourceKind::Screen => interop.CreateForMonitor(HMONITOR(source.target as _))?,
            }
        };
        let size = item.Size()?;
        if size.Width <= 0 || size.Height <= 0 {
            return Err(Error(super::failure::NO_PIXELS.into()));
        }
        let gpu = Gpu::new(None)?;
        let closed = Arc::new(AtomicBool::new(false));
        let signal = closed.clone();
        item.Closed(&TypedEventHandler::new(move |_, _| {
            signal.store(true, Ordering::Release);
            Ok(())
        }))?;
        let grab = Grab::open(&gpu, item, size, Some(wake))?;
        let ring = adapter.and_then(|adapter| share::Ring::new(&gpu, adapter));
        Ok(Self::Wgc {
            grab,
            gpu,
            ring,
            closed,
        })
    }
}

pub(super) struct Capture {
    backend: Backend,
    source: Source,
    mouse: MouseDevice,
    /// 押したまま別の取得元の上へ操作した（戻ったら、このウィンドウを前に出し直す）。
    away: bool,
    /// 最後に取得したカーソルのハンドルと画像（同一ハンドルであれば再取得を省略する）。
    cursor: Option<(isize, Option<Arc<Cursor>>)>,
    /// 取得元の手前に出ているメニュー（手前から順）。押した所がメニューなら、取得元でなくても入力を送る。
    menus: Vec<Menu>,
    _apartment: Apartment,
}

impl Capture {
    /// `adapter` があり、その GPU で取り込めれば、画像を読み戻さずに渡す（[`pixels::ImportFormats::gpu`]）。
    pub fn new(
        source: Source,
        wake: Wake,
        method: MonitorCapture,
        adapter: Option<pixels::GpuId>,
    ) -> Result<Self, Error> {
        // WinRT の静的キャッシュと MTA のライフタイムを一致させ、全セッション停止後の再開時にも参照を有効に保つ
        static MTA: OnceLock<Result<(), Error>> = OnceLock::new();
        MTA.get_or_init(|| {
            unsafe { CoIncrementMTAUsage() }
                .map(|_| ())
                .map_err(Into::into)
        })
        .clone()?;
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED)?;
        }
        let apartment = Apartment;
        // キャプチャーとポインター入力の双方をデバイスピクセルで処理し、異なる DPI のモニター間でも座標を統一する
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        if source.kind == SourceKind::Window
            && unsafe { IsIconic(HWND(source.target as _)) }.as_bool()
        {
            // 最小化されたウィンドウでは WGC がフレームを生成せず初回フレーム待ちで停止するため、復元する
            unsafe {
                let _ = ShowWindowAsync(HWND(source.target as _), SW_RESTORE);
            }
        }
        if source.kind == SourceKind::Window {
            let hwnd = HWND(source.target as _);
            if !unsafe { IsWindow(Some(hwnd)) }.as_bool()
                || !unsafe { IsWindowVisible(hwnd) }.as_bool()
            {
                return Err(Error(super::failure::WINDOW_HIDDEN.into()));
            }
        }
        let backend =
            match (source.kind, method) {
                (SourceKind::Screen, MonitorCapture::Dxgi) => Backend::Dxgi(
                    dxgi::Duplication::open(HMONITOR(source.target as _), &wake.stop, adapter)?,
                ),
                _ => Backend::wgc(&source, wake, adapter)?,
            };
        Ok(Self {
            backend,
            source,
            mouse: MouseDevice::default(),
            away: false,
            cursor: None,
            menus: Vec::new(),
            _apartment: apartment,
        })
    }

    /// DXGI の出力を開き直していて、映している画像が今の画面と違う可能性がある。
    fn stale(&self) -> bool {
        matches!(&self.backend, Backend::Dxgi(duplication) if duplication.lost())
    }

    fn bounds(&self) -> Result<RECT, Error> {
        bounds_of(&self.source)
    }

    /// 取得元ウィンドウを前面に出してフォーカスする（最小化時は復元する）。画面ソースの場合は何もしない。
    fn bring_to_front(&self) {
        if self.source.kind == SourceKind::Window {
            bring_to_front(HWND(self.source.target as _));
        }
    }

    fn activate_target(&mut self, touch: Touch) -> Result<Option<POINT>, Error> {
        let hwnd = HWND(self.source.target as _);
        self.bring_to_front();
        // 前面化は対象の UI スレッドで非同期に反映されるため、即座の判定では拒否しない
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(150);
        loop {
            if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
                return Ok(None);
            }
            if let Ok(bounds) = self.bounds() {
                let point = normalized_point(bounds, touch.x, touch.y);
                let root = unsafe { GetAncestor(WindowFromPoint(point), GA_ROOT) };
                if root == hwnd || self.menus.iter().any(|m| m.hwnd == root) {
                    return Ok(Some(point));
                }
            }
            if std::time::Instant::now() >= deadline {
                return Ok(None);
            }
            self.heartbeat()?;
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
    }
}

impl Grab {
    /// `hwnd`（メニュー）だけを取り込む。後ろのウィンドウは映らず、ウィンドウの透明な所は透明で届く。
    fn window(gpu: &Gpu, hwnd: HWND) -> Result<Self, Error> {
        let interop: IGraphicsCaptureItemInterop =
            factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(hwnd) }?;
        let size = item.Size()?;
        if size.Width <= 0 || size.Height <= 0 {
            return Err(Error(super::failure::NO_PIXELS.into()));
        }
        let grab = Self::open(gpu, item, size, None)?;
        // メニューの周りに取り込み中の黄色い枠を出さない。非対応の OS では枠が出る。
        let _ = grab.session.SetIsBorderRequired(false);
        Ok(grab)
    }

    /// `item` の取り込みを始める。画像の到着で `wake` があればワーカーを起こす。
    fn open(
        gpu: &Gpu,
        item: GraphicsCaptureItem,
        size: SizeInt32,
        wake: Option<Wake>,
    ) -> Result<Self, Error> {
        let dxgi: IDXGIDevice = gpu.device.cast()?;
        let direct: IDirect3DDevice =
            unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi)? }.cast()?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &direct,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            size,
        )?;
        let ready = Arc::new(AtomicBool::new(false));
        let signal = ready.clone();
        let arrived = wake.clone();
        pool.FrameArrived(&TypedEventHandler::new(move |_, _| {
            signal.store(true, Ordering::Release);
            if let Some(wake) = &arrived {
                wake.wake();
            }
            Ok(())
        }))?;
        let session = pool.CreateCaptureSession(&item)?;
        // 既定では OS がリフレッシュレートより粗くフレームを間引く。毎 VSync でフレームを生成させ、FPS 上限はワーカー側で制御する
        // （上限間隔を指定すると VSync の倍数に切り上げられ、143Hz モニターで 60fps を指定すると 48fps になる）。
        // Windows 11 24H2 より前にはこの API が存在しないため、失敗時は既定動作のまま続行する
        let _ = session.SetMinUpdateInterval(TimeSpan { Duration: 10_000 });
        // カーソルはキャプチャー映像に含めず、上位レイヤーがポインターとして描画する（Windows 10 2004より前ではこの設定は無効）
        let _ = session.SetIsCursorCaptureEnabled(false);
        session.StartCapture()?;
        Ok(Self {
            direct,
            session,
            pool,
            item,
            wake,
            size,
            resized: None,
            staging: None,
            held: None,
            ready,
        })
    }

    /// キャプチャーを今の大きさで開き直す。始めた直後には、内容が変わらないウィンドウの画像も届く。
    fn restart(&mut self, gpu: &Gpu) -> Result<(), Error> {
        let new = Self::open(gpu, self.item.clone(), self.size, self.wake.clone())?;
        // 枠の設定（[`Self::window`]）を引き継ぐ。
        if let Ok(border) = self.session.IsBorderRequired() {
            let _ = new.session.SetIsBorderRequired(border);
        }
        *self = new;
        Ok(())
    }

    fn next_frame(
        &self,
    ) -> Result<Option<::windows::Graphics::Capture::Direct3D11CaptureFrame>, Error> {
        // WinRT の正常な null 戻り値を「フレームなし」として処理する。非 nullable な Rust API は Error(0) に変換するため、直接 vtable を呼ぶ
        unsafe {
            let mut frame = std::ptr::null_mut();
            (Interface::vtable(&self.pool).TryGetNextFrame)(
                Interface::as_raw(&self.pool),
                &mut frame,
            )
            .ok()?;
            Ok((!frame.is_null())
                .then(|| ::windows::Graphics::Capture::Direct3D11CaptureFrame::from_raw(frame)))
        }
    }

    /// 利用可能なフレームのうち最新のもの（保持分を含む）を返す。古いフレームは Close してプールに返却する。
    fn latest(
        &mut self,
    ) -> Result<Option<::windows::Graphics::Capture::Direct3D11CaptureFrame>, Error> {
        let mut latest = self.held.take();
        if !self.ready.swap(false, Ordering::AcqRel) {
            return Ok(latest);
        }
        // プール容量は2フレームのため、低 FPS や一時停止で蓄積された古いフレームを破棄し最新のみ保持する
        while let Some(newer) = self.next_frame()? {
            if let Some(older) = latest.replace(newer) {
                older.Close()?;
            }
        }
        Ok(latest)
    }

    /// 新しい画像が届いていれば取り出す（[`Gpu::take`]）。ピクセルは事前乗算アルファで、透明な所はそのまま透明になる。
    fn read(&mut self, gpu: &Gpu, ring: &mut Option<share::Ring>) -> Result<Option<Frame>, Error> {
        let Some(frame) = self.latest()? else {
            if self.resized.is_some_and(|at| at.elapsed() >= RESIZED_WAIT) {
                self.restart(gpu)?;
            }
            return Ok(None);
        };
        let captured = frame.SystemRelativeTime().map(captured_at);
        let mut resized = false;
        let result = (|| {
            let size = frame.ContentSize()?;
            if size.Width <= 0 || size.Height <= 0 {
                return Ok(None);
            }
            if size != self.size {
                self.size = size;
                resized = true;
                return Ok(None);
            }
            let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
            let texture: ID3D11Texture2D = unsafe { access.GetInterface()? };
            let taken = gpu.take(&texture, &mut self.staging, Some(size), ring)?;
            resized = taken.is_none();
            Ok(taken)
        })();
        frame.Close()?;
        drop(frame);
        let result = result.map(|f| {
            f.map(|f| Frame {
                captured: captured.unwrap_or(f.captured),
                ..f
            })
        });
        // リサイズ中のフレームは破棄し、フレーム参照を解放してからプールを再生成する
        self.resized = resized.then(Instant::now);
        if resized {
            self.pool.Recreate(
                &self.direct,
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                2,
                self.size,
            )?;
        }
        result
    }
}

impl Drop for Grab {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

impl Capture {
    /// 押した位置が元のウィンドウに届くときだけ、そこへ戻して離す。
    fn release_at_press(&mut self, touch: Touch) -> Result<(), Error> {
        let Some((point, window)) = self
            .mouse
            .pressed_at
            .filter(|(_, window)| !window.is_invalid())
        else {
            return self.mouse.cancel_drag(touch.id);
        };
        if window_at(point) != window {
            raise(window);
        }
        if wait_for_drop_point(window, || Some(point)).is_some() {
            self.mouse
                .send(touch.id, TouchPhase::Up, point, Button::Left)
        } else {
            self.mouse.cancel_drag(touch.id)
        }
    }

    /// 押したままのマウスを `at` へ運んで離す。ドロップ先がドラッグの通知を受けてから離す。
    /// 移動できなかったり、行き先が隠れたりしたらドラッグを取り消す。
    fn release_at(&mut self, touch: Touch, at: POINT, target: HWND) -> Result<(), Error> {
        self.away = true;
        let offset = POINT {
            x: at.x + 1,
            y: at.y,
        };
        let offset = if window_at(offset) != target {
            at
        } else {
            offset
        };
        let mut result = Ok(());
        for point in [at, offset] {
            if let Err(error) = self
                .mouse
                .send(touch.id, TouchPhase::Move, point, Button::Left)
            {
                result = Err(error);
                break;
            }
            std::thread::sleep(DRAG_OVER_WAIT);
        }
        let up = if result.is_err() || window_at(at) != target {
            self.mouse.cancel_drag(touch.id)
        } else {
            self.mouse.send(touch.id, TouchPhase::Up, at, Button::Left)
        };
        result.and(up)
    }
}

impl Session for Capture {
    fn focus(&mut self) -> Result<(), Error> {
        self.bring_to_front();
        Ok(())
    }

    fn minimize(&mut self) -> Result<(), Error> {
        if self.source.kind == SourceKind::Window {
            unsafe {
                let _ = ShowWindowAsync(HWND(self.source.target as _), SW_MINIMIZE);
            }
        }
        Ok(())
    }

    fn minimized(&self) -> bool {
        self.source.kind == SourceKind::Window
            && unsafe { IsIconic(HWND(self.source.target as _)) }.as_bool()
    }

    fn closed(&self) -> bool {
        matches!(&self.backend, Backend::Wgc { closed, .. } if closed.load(Ordering::Acquire))
            || (self.source.kind == SourceKind::Window
                && (!unsafe { IsWindow(Some(HWND(self.source.target as _))) }.as_bool()
                    || !unsafe { IsWindowVisible(HWND(self.source.target as _)) }.as_bool()
                        && !self.minimized()))
    }

    fn cursor(&mut self) -> Option<Arc<Cursor>> {
        let mut info = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        unsafe { GetCursorInfo(&mut info) }.ok()?;
        if info.flags.0 & CURSOR_SHOWING.0 == 0 || info.hCursor.is_invalid() {
            return None;
        }
        let handle = info.hCursor.0 as isize;
        if let Some((h, cursor)) = &self.cursor
            && *h == handle
        {
            return cursor.clone();
        }
        // ponytail: アニメーションカーソル（待機スピナー等）は先頭フレームのみ取得。フレームアニメーションが必要になったら DrawIconEx で描画する
        let cursor = unsafe { icon_rgba(HICON(info.hCursor.0)) }
            .map(|(image, hotspot)| Arc::new(Cursor { image, hotspot }));
        self.cursor = Some((handle, cursor.clone()));
        cursor
    }

    fn popups(&mut self) -> Vec<Popup> {
        let target = HWND(self.source.target as _);
        let Some(bounds) = (self.source.kind == SourceKind::Window)
            .then(|| self.bounds().ok())
            .flatten()
        else {
            self.menus.clear();
            return Vec::new();
        };
        let Backend::Wgc { gpu, .. } = &self.backend else {
            return Vec::new();
        };
        let mut above = Above {
            target,
            process: 0,
            windows: Vec::new(),
        };
        unsafe { GetWindowThreadProcessId(target, Some(&mut above.process)) };
        if above.process != 0 {
            // 取得元の番で列挙を止めると失敗が返るが、それまでに集めたものを使う。
            let _ =
                unsafe { EnumWindows(Some(self::above), LPARAM(&mut above as *mut _ as isize)) };
        }
        let (width, height) = (
            (bounds.right - bounds.left) as f32,
            (bounds.bottom - bounds.top) as f32,
        );
        let mut old = std::mem::take(&mut self.menus);
        let mut popups = Vec::new();
        for (hwnd, r) in touching(bounds, above.windows) {
            let mut menu = match old.iter().position(|m| m.hwnd == hwnd) {
                Some(i) => old.swap_remove(i),
                None => Menu {
                    hwnd,
                    grab: Grab::window(gpu, hwnd).ok(),
                    image: None,
                },
            };
            // 読み出せなかったメニューは最後の画像のままにし、キャプチャー元のミラーリングは止めない（閉じる途中のメニューは失敗しうる）。
            if let Some(Ok(Some(frame))) = menu.grab.as_mut().map(|g| g.read(gpu, &mut None))
                && let Pixels::Rgba(rgba) = frame.pixels
            {
                menu.image = Some(Icon {
                    width: frame.width,
                    height: frame.height,
                    rgba: rgba.into(),
                });
            }
            if let Some(image) = &menu.image {
                popups.push(Popup {
                    id: hwnd.0 as usize as u64,
                    area: [
                        (r.left - bounds.left) as f32 / width,
                        (r.top - bounds.top) as f32 / height,
                        (r.right - r.left) as f32 / width,
                        (r.bottom - r.top) as f32 / height,
                    ],
                    image: image.clone(),
                });
            }
            self.menus.push(menu);
        }
        popups
    }

    fn skip(&mut self) -> Result<(), Error> {
        if let Backend::Wgc { grab, .. } = &mut self.backend {
            grab.held = grab.latest()?;
        }
        Ok(())
    }

    fn frame(&mut self) -> Result<Option<Frame>, Error> {
        match &mut self.backend {
            Backend::Wgc {
                grab, gpu, ring, ..
            } => grab.read(gpu, ring),
            Backend::Dxgi(duplication) => duplication.read(),
        }
    }

    fn stop_lending(&mut self) -> Result<bool, Error> {
        // 内容が変わらないキャプチャー元でも次の画像が届くよう、キャプチャーを再開始する。
        match &mut self.backend {
            Backend::Wgc {
                grab, gpu, ring, ..
            } => {
                *ring = None;
                grab.restart(gpu)?;
            }
            Backend::Dxgi(duplication) => duplication.stop_sharing(),
        }
        Ok(true)
    }

    fn touch(&mut self, touch: Touch) -> Result<(), Error> {
        self.button(touch, Button::Left)
    }

    fn button(&mut self, touch: Touch, button: Button) -> Result<(), Error> {
        if self.minimized() {
            return Ok(());
        }
        // 出力を開き直して新しい画像が届くまでは、古い画像の上の位置が今の画面のどこに当たるか分からない。
        // 新しい押下と移動は送らず、押している途中なら離した場所に落とさないよう、移動せずにドラッグを取り消して離す。
        if self.stale() {
            return match touch.phase {
                TouchPhase::Up | TouchPhase::Cancel => self.mouse.cancel_drag(touch.id),
                _ => Ok(()),
            };
        }
        if std::mem::take(&mut self.away) && self.source.kind == SourceKind::Window {
            raise(HWND(self.source.target as _));
        }
        let point = if touch.phase == TouchPhase::Down
            && self.mouse.pressed_by.is_none()
            && self.source.kind == SourceKind::Window
        {
            let Some(point) = self.activate_target(touch)? else {
                // 権限の高いウィンドウに覆われて前面化できないときも、押下でタスクビューへ抜け出せるようにする。
                if elevated::held_back() {
                    elevated::request();
                }
                // 他ウィンドウへの誤入力を防止する。前面化できないクリックのみ破棄し、フレームのミラーリングは継続する
                return Ok(());
            };
            point
        } else {
            normalized_point(self.bounds()?, touch.x, touch.y)
        };
        self.mouse.send(touch.id, touch.phase, point, button)
    }

    // マウスは1台なので、移動先の座標へ動かせば、ドラッグ＆ドロップは OS とアプリがそのまま行う。
    fn touch_over(&mut self, touch: Touch, onto: &Source) -> Result<(), Error> {
        if touch.phase == TouchPhase::Up && self.mouse.pressed_by != Some(touch.id) {
            return Ok(());
        }
        // 行き先のモニターを DXGI で開き直していて新しい画像が届いていなければ、映っている位置が今の画面のどこに当たるか
        // 分からない。移動は送らず、離したら移動せずにドラッグを取り消す。
        if onto.kind == SourceKind::Screen && dxgi::stale(HMONITOR(onto.target as _)) {
            return match touch.phase {
                TouchPhase::Up | TouchPhase::Cancel => self.mouse.cancel_drag(touch.id),
                _ => Ok(()),
            };
        }
        let Ok(bounds) = bounds_of(onto) else {
            return if touch.phase == TouchPhase::Up {
                self.release_at_press(touch)
            } else {
                Ok(())
            };
        };
        let mut point = normalized_point(bounds, touch.x, touch.y);
        if onto.kind == SourceKind::Window {
            let target = HWND(onto.target as _);
            // 別のウィンドウに隠れていればフォーカスを移さずに前に出す。
            if window_at(point) != target {
                raise(target);
            }
            if touch.phase == TouchPhase::Up {
                let Some(reached) = wait_for_drop_point(target, || {
                    let bounds = bounds_of(onto).ok()?;
                    Some(normalized_point(bounds, touch.x, touch.y))
                }) else {
                    return self.mouse.cancel_drag(touch.id);
                };
                point = reached;
            }
        }
        self.away = true;
        self.mouse.send(touch.id, touch.phase, point, Button::Left)
    }

    /// `WM_DROPFILES` で受け取るウィンドウには、受け取り用のウィンドウで離してから、ファイルのパスを送る。
    /// ほかのウィンドウでは、フォーカスを移さずに前へ出し、確認できた中央へ運んで離す。
    fn drop_into(&mut self, touch: Touch, pid: u32) -> Result<(), Error> {
        if self.mouse.pressed_by != Some(touch.id) {
            return Ok(());
        }
        let target = main_window(pid);
        if let Some(window) = target.filter(|&w| drop::accepts_files(w)) {
            let Some(catcher) = self
                .mouse
                .pressed_at
                .and_then(|(point, _)| drop::Catcher::open(point))
            else {
                return self.mouse.cancel_drag(touch.id);
            };
            self.release_at(touch, catcher.point, catcher.window)?;
            let files = catcher.files();
            if files.is_empty() {
                logger::warn!("the dragged item has no file to hand over", pid = pid);
                return Ok(());
            }
            // 渡せなくてもミラーリングは続ける。
            if let Err(error) = drop::post(window, &files) {
                logger::warn!("cannot drop onto the game window", pid = pid, error = error);
            }
            return Ok(());
        }
        if let Some(window) = target {
            // SAFETY: 最小化していれば、フォーカスを移さずに戻す。
            if unsafe { IsIconic(window) }.as_bool() {
                let _ = unsafe { ShowWindowAsync(window, SW_SHOWNOACTIVATE) };
            }
            raise(window);
            if let Some(point) = wait_for_drop_point(window, || {
                let mut rect = RECT::default();
                // SAFETY: 出力先は呼び出しの間有効。
                unsafe { GetWindowRect(window, &mut rect) }.ok()?;
                Some(normalized_point(rect, 0.5, 0.5))
            }) {
                return self.release_at(touch, point, window);
            }
        }
        logger::warn!("cannot drop onto the game window", pid = pid);
        self.mouse.cancel_drag(touch.id)
    }

    fn scroll(&mut self, x: f32, y: f32, dx: f32, dy: f32) -> Result<(), Error> {
        if self.stale() {
            return Ok(());
        }
        let point = if self.source.kind == SourceKind::Window {
            let Some(point) = self.activate_target(Touch {
                id: 0,
                phase: TouchPhase::Move,
                x,
                y,
            })?
            else {
                // 押下と同じく、権限の高いウィンドウに覆われて前面化できないときもタスクビューへ抜け出す。
                if elevated::held_back() {
                    elevated::request();
                }
                return Ok(());
            };
            point
        } else {
            normalized_point(self.bounds()?, x, y)
        };
        self.mouse.scroll(point, dx, dy)
    }
}

/// WGC のフレーム時刻（QPC を 100ns 単位に変換した値）を `Instant` に変換する。
fn captured_at(time: TimeSpan) -> Instant {
    let (mut now, mut frequency) = (0i64, 0i64);
    unsafe {
        let _ = QueryPerformanceCounter(&mut now);
        let _ = QueryPerformanceFrequency(&mut frequency);
    }
    let now = (now as i128 * 10_000_000 / frequency.max(1) as i128) as i64;
    let age = Duration::from_nanos(now.saturating_sub(time.Duration).max(0) as u64 * 100);
    Instant::now().checked_sub(age).unwrap_or_else(Instant::now)
}

/// 仮想デスクトップ上のピクセル座標を `MOUSEEVENTF_ABSOLUTE` の 0..=65535 範囲にマッピングする。
fn virtual_desk_point(point: POINT, left: i32, top: i32, width: i32, height: i32) -> (i32, i32) {
    let scale = |v: i32, origin: i32, size: i32| {
        // 四捨五入する（切り捨てでは Windows がピクセルに逆変換した際に 1px 手前にずれる）
        let span = (size - 1).max(1) as i64;
        (((v - origin) as i64 * 65535 + span / 2) / span).clamp(0, 65535) as i32
    };
    (scale(point.x, left, width), scale(point.y, top, height))
}

fn normalized_point(bounds: RECT, x: f32, y: f32) -> POINT {
    POINT {
        x: bounds.left + ((bounds.right - bounds.left - 1) as f32 * x).round() as i32,
        y: bounds.top + ((bounds.bottom - bounds.top - 1) as f32 * y).round() as i32,
    }
}

/// プロセス `pid` の、画面に出ている持ち主の無いウィンドウのうち、最も大きいもの。
/// 文字の入力（`text::type_text`）と、ゲームへのドロップ先の決定と、`window_presence` が共用する。
pub(super) fn main_window(pid: u32) -> Option<HWND> {
    main_windows(&[pid])?.remove(&pid).map(|(_, window)| window)
}

pub(super) fn unique_window_pid(candidates: &[u32]) -> Option<u32> {
    let windows = main_windows(candidates)?;
    if windows.len() == 1 {
        windows.into_keys().next()
    } else {
        None
    }
}

fn main_windows(candidates: &[u32]) -> Option<std::collections::HashMap<u32, (i64, HWND)>> {
    struct Search<'a> {
        candidates: &'a [u32],
        best: std::collections::HashMap<u32, (i64, HWND)>,
    }
    unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` は `main_windows` が EnumWindows の間だけ貸す `Search`。
        unsafe {
            let search = &mut *(data.0 as *mut Search<'_>);
            let mut pid = 0;
            GetWindowThreadProcessId(window, Some(&mut pid));
            if search.candidates.contains(&pid)
                && IsWindowVisible(window).as_bool()
                && !cloaked(window)
                && !GetWindow(window, GW_OWNER).is_ok_and(|owner| !owner.is_invalid())
            {
                let mut rect = RECT::default();
                let _ = GetWindowRect(window, &mut rect);
                let area = i64::from(rect.right - rect.left) * i64::from(rect.bottom - rect.top);
                if search.best.get(&pid).is_none_or(|(best, _)| area > *best) {
                    search.best.insert(pid, (area, window));
                }
            }
        }
        true.into()
    }
    let mut search = Search {
        candidates,
        best: Default::default(),
    };
    // SAFETY: コールバックは `search` を呼び出しの間だけ参照する。
    unsafe { EnumWindows(Some(visit), LPARAM(&raw mut search as isize)) }.ok()?;
    Some(search.best)
}

#[derive(Default)]
struct MouseDevice {
    // ponytail: Windows デスクトップはマウス1台として操作する。マルチタッチジェスチャーが必要になったらタッチ注入を併用する
    pressed_by: Option<u32>,
    /// 受理した押下の位置と、その点にあった最上位ウィンドウ。
    pressed_at: Option<(POINT, HWND)>,
    button: Option<Button>,
    /// 受理した押下の番号（[`elevated::pressed`]）。預けた解放が、後の押下を離さないよう識別する。
    press: u64,
    /// 1ノッチ未満のホイール量の蓄積値（縦, 横）。
    wheel: [f32; 2],
}

/// スティック入力量を蓄積し、送信可能なノッチ数（`WHEEL_DELTA` の倍数）を返す。
/// 120未満の量を整数除算で切り捨てるアプリが存在する（コンソールターミナル、Win32 スライダー等）。
fn wheel_notches(acc: &mut f32, delta: f32) -> i32 {
    const WHEEL_DELTA: f32 = 120.0;
    let amount = delta * 40.0;
    // 方向が反転した場合、逆方向の蓄積値を即座に破棄する
    if *acc * amount < 0.0 {
        *acc = 0.0;
    }
    *acc += amount;
    let notches = (*acc / WHEEL_DELTA).trunc();
    *acc -= notches * WHEEL_DELTA;
    (notches * WHEEL_DELTA) as i32
}
impl MouseDevice {
    fn input(mi: MOUSEINPUT) -> Result<(), Error> {
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 { mi },
        };
        if unsafe { SendInput(&[input], size_of::<INPUT>() as i32) } != 1 {
            return Err(Error("desktop mouse input was rejected by Windows".into()));
        }
        Ok(())
    }

    fn button(flag: MOUSE_EVENT_FLAGS) -> Result<(), Error> {
        Self::input(MOUSEINPUT {
            dwFlags: flag,
            ..Default::default()
        })
    }

    /// カーソル移動も入力イベントとして注入する。`SetCursorPos` のみではボタン押下中の移動を受け取らないアプリが存在する（ターミナルの範囲選択等）。
    fn move_to(point: POINT) -> Result<(), Error> {
        let (left, top, width, height) = unsafe {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
            )
        };
        let (dx, dy) = virtual_desk_point(point, left, top, width, height);
        Self::input(MOUSEINPUT {
            dx,
            dy,
            dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
            ..Default::default()
        })
    }

    fn flags(button: Button) -> (MOUSE_EVENT_FLAGS, MOUSE_EVENT_FLAGS) {
        match button {
            Button::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
            Button::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
            Button::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        }
    }

    fn send(
        &mut self,
        id: u32,
        phase: TouchPhase,
        point: POINT,
        button: Button,
    ) -> Result<(), Error> {
        match phase {
            TouchPhase::Move if self.pressed_by.is_none() || self.pressed_by == Some(id) => {
                Self::move_to(point)?;
            }
            TouchPhase::Down if self.pressed_by.is_none() => {
                // 預けた解放の送信と直列にし、押下を送ってから番号を記録するまでに古い解放が送られないようにする。
                let _sending = elevated::sending();
                if elevated::held_back() {
                    elevated::request();
                    return Ok(());
                }
                let window = window_at(point);
                Self::move_to(point)?;
                let down = Self::flags(button).0;
                Self::button(down)?;
                self.press = elevated::pressed(down);
                self.pressed_by = Some(id);
                self.pressed_at = Some((point, window));
                self.button = Some(button);
            }
            TouchPhase::Up | TouchPhase::Cancel if self.pressed_by == Some(id) => {
                if elevated::blocked() {
                    self.hold_release();
                    return Ok(());
                }
                if phase == TouchPhase::Up
                    && let Err(error) = Self::move_to(point)
                {
                    // 別の場所で落とさないよう、移動せずにドラッグを取り消す。
                    let _ = self.cancel_drag(id);
                    return Err(error);
                }
                Self::button(Self::flags(self.button.unwrap_or(Button::Left)).1)?;
                self.pressed_by = None;
                self.pressed_at = None;
                self.button = None;
            }
            _ => {}
        }
        Ok(())
    }

    /// 遮断されている間に離す。移動も解放も届かないので、解放を預けてタスクビューを開かせ、開けたら Esc でドラッグを
    /// 取り消して離させる。このミラーリングの次の押下は待たずに受け付ける。
    fn hold_release(&mut self) {
        elevated::hold(
            Self::flags(self.button.unwrap_or(Button::Left)).1,
            self.press,
        );
        elevated::request();
        self.pressed_by = None;
        self.pressed_at = None;
        self.button = None;
    }

    /// Esc を先に送り、OS のドラッグを取り消してからボタンを離す。
    fn cancel_drag(&mut self, id: u32) -> Result<(), Error> {
        if self.pressed_by != Some(id) {
            return Ok(());
        }
        if elevated::blocked() {
            // 今送る Esc は捨てられる。解放を預け、タスクビューを開けたら Esc と解放をまとめて送る。この後に遮断が
            // 解けても、Esc を送らない通常の解放には切り替えない。
            self.hold_release();
            return Ok(());
        }
        let key = escape_key;
        let size = size_of::<INPUT>() as i32;
        let up = key(KEYEVENTF_KEYUP);
        // SAFETY: 有効な INPUT 配列と構造体の大きさを渡す。
        let sent = unsafe { SendInput(&[key(KEYBD_EVENT_FLAGS(0)), up], size) };
        let escaped = match sent {
            2 => true,
            // SAFETY: 挿入された Esc の押下に対応する解放を再送する。
            1 => unsafe { SendInput(&[up], size) == 1 },
            _ => false,
        };
        let release = self.send(id, TouchPhase::Cancel, POINT::default(), Button::Left);
        if !escaped {
            let mut message = "desktop drag cancellation was rejected by Windows".to_owned();
            if let Err(error) = release {
                message.push_str(&format!("; cannot release the mouse button: {error}"));
            }
            return Err(Error(message));
        }
        release
    }

    fn scroll(&mut self, point: POINT, dx: f32, dy: f32) -> Result<(), Error> {
        if elevated::held_back() {
            elevated::request();
            return Ok(());
        }
        Self::move_to(point)?;
        for (i, flag, delta) in [(0, MOUSEEVENTF_WHEEL, dy), (1, MOUSEEVENTF_HWHEEL, dx)] {
            let amount = wheel_notches(&mut self.wheel[i], delta);
            if amount == 0 {
                continue;
            }
            let input = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        mouseData: amount as u32,
                        dwFlags: flag,
                        ..Default::default()
                    },
                },
            };
            if unsafe { SendInput(&[input], size_of::<INPUT>() as i32) } != 1 {
                return Err(Error(
                    "desktop mouse wheel input was rejected by Windows".into(),
                ));
            }
        }
        Ok(())
    }
}
impl Drop for MouseDevice {
    fn drop(&mut self) {
        if let Some(button) = self.button {
            let up = Self::flags(button).1;
            if elevated::blocked() {
                // 終わったミラーリングのクリーンアップなので、タスクビューは開かない。開くと、ユーザーが操作を移した次のミラーリングの
                // フォーカスを奪い、すべてのウィンドウを最小化することもある。今送っても捨てられるので、解放を預けて
                // 次にタスクビューを開いたときに送らせる。
                elevated::hold(up, self.press);
                return;
            }
            for attempt in 0..3 {
                match Self::button(up) {
                    Ok(()) => break,
                    Err(error) => {
                        logger::warn!("cannot release the desktop mouse button", error = error)
                    }
                }
                if attempt < 2 {
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
    }
}

/// Esc キーの押下（`flags` が0）または解放（`KEYEVENTF_KEYUP`）。
fn escape_key(flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VK_ESCAPE,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

/// ドロップ先のウィンドウが前に出るのを待つ時間と、ドラッグの通知が届くのを待つ時間。
const DROP_WAIT: Duration = Duration::from_secs(1);
const DRAG_OVER_WAIT: Duration = Duration::from_millis(100);

fn window_at(point: POINT) -> HWND {
    // SAFETY: 点の下のウィンドウを調べるだけ。
    unsafe { GetAncestor(WindowFromPoint(point), GA_ROOT) }
}

fn wait_for_drop_point(target: HWND, mut point: impl FnMut() -> Option<POINT>) -> Option<POINT> {
    let deadline = Instant::now() + DROP_WAIT;
    loop {
        if let Some(point) = point().filter(|&point| window_at(point) == target) {
            return Some(point);
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// 取得元の、仮想デスクトップ上の範囲。
fn bounds_of(source: &Source) -> Result<RECT, Error> {
    let mut rect = RECT::default();
    unsafe {
        match source.kind {
            SourceKind::Window => {
                let hwnd = HWND(source.target as _);
                if IsIconic(hwnd).as_bool() || !IsWindow(Some(hwnd)).as_bool() {
                    return Err(Error(super::failure::WINDOW_MINIMIZED.into()));
                }
                DwmGetWindowAttribute(
                    hwnd,
                    DWMWA_EXTENDED_FRAME_BOUNDS,
                    &mut rect as *mut _ as _,
                    size_of::<RECT>() as u32,
                )?;
            }
            SourceKind::Screen => {
                let mut info = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                GetMonitorInfoW(HMONITOR(source.target as _), &mut info).ok()?;
                rect = info.rcMonitor;
            }
        }
    }
    if rect.right <= rect.left || rect.bottom <= rect.top {
        return Err(Error(super::failure::INVALID_BOUNDS.into()));
    }
    Ok(rect)
}

/// ウィンドウを前面に出してフォーカスする（最小化時は復元する）。
fn bring_to_front(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindowAsync(hwnd, SW_RESTORE);
        }
        let _ = BringWindowToTop(hwnd);
        if !SetForegroundWindow(hwnd).as_bool() || GetForegroundWindow() != hwnd {
            // VR 入力のみでは前面化の権限が付与されない場合がある。切り替え時に一時的に入力キューを共有する
            let current = GetCurrentThreadId();
            let foreground = GetWindowThreadProcessId(GetForegroundWindow(), None);
            let target = GetWindowThreadProcessId(hwnd, None);
            let mut message = MSG::default();
            let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
            let joined_foreground = foreground != 0
                && foreground != current
                && AttachThreadInput(current, foreground, true).as_bool();
            let joined_target = target != 0
                && target != current
                && target != foreground
                && AttachThreadInput(current, target, true).as_bool();
            let _ = BringWindowToTop(hwnd);
            let _ = SetActiveWindow(hwnd);
            let _ = SetForegroundWindow(hwnd);
            if joined_target {
                let _ = AttachThreadInput(current, target, false);
            }
            if joined_foreground {
                let _ = AttachThreadInput(current, foreground, false);
            }
        }
        if GetForegroundWindow() != hwnd {
            // フォーカス権限が拒否された場合でも、Z オーダー上の重なりは前面に移動する
            raise(hwnd);
        }
    }
}

/// フォーカスを移さずに、ウィンドウを重なりの最前面にする。
fn raise(hwnd: HWND) {
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    // SAFETY: 位置も大きさも変えず、重なりの順だけを変える。
    unsafe {
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
        let _ = SetWindowPos(hwnd, Some(HWND_NOTOPMOST), 0, 0, 0, 0, flags);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::windows::Win32::Foundation::COLORREF;
    use std::os::windows::io::AsRawHandle;

    /// 存在しないアプリの起動は、OS のダイアログを出さずにエラーを返す。
    #[test]
    fn launching_an_unknown_app_fails_quietly() {
        assert!(crate::launch("test.no-such-app").is_err());
    }

    /// 内容が変わらないウィンドウを開き、`run` を呼んで閉じる。`run` の2つ目の引数は、ウィンドウのメッセージを処理して少し待つ。
    fn with_still_window(run: impl FnOnce(HWND, &dyn Fn())) {
        // SAFETY: このスレッドで開いたウィンドウを、このスレッドで動かして閉じる。
        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
            let hwnd = CreateWindowExW(
                // 普通のウィンドウにする（CI の Windows は、枠もタスクバーのボタンも無いウィンドウの取り込みを断った）。
                WS_EX_NOACTIVATE | WS_EX_APPWINDOW,
                ::windows::core::w!("STATIC"),
                ::windows::core::w!("test still window"),
                WS_OVERLAPPEDWINDOW,
                40,
                40,
                300,
                160,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let pump = || {
                let mut message = MSG::default();
                while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&message);
                }
                std::thread::sleep(Duration::from_millis(5));
            };
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            // 開いたときの描画が終わり、内容が変わらなくなるまで待つ（描画が残っていると、その画像が届いてしまう）。
            let shown = Instant::now();
            while shown.elapsed() < Duration::from_millis(500) {
                pump();
            }
            run(hwnd, &pump);
            DestroyWindow(hwnd).unwrap();
        }
    }

    fn window_item(hwnd: HWND) -> GraphicsCaptureItem {
        let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().unwrap();
        // SAFETY: `hwnd` は、呼び出し側が開いているウィンドウ。
        unsafe { interop.CreateForWindow(hwnd) }.unwrap()
    }

    /// 次に届く画像。
    fn next(grab: &mut Grab, gpu: &Gpu, ring: &mut Option<share::Ring>, pump: &dyn Fn()) -> Frame {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            pump();
            if let Some(frame) = grab.read(gpu, ring).unwrap() {
                return frame;
            }
            assert!(Instant::now() < deadline, "no frame arrived");
        }
    }

    /// キャプチャーを始めた後に大きさが変わっても、内容の変わらないウィンドウの画像が届く（捨てた画像の次が来なければ開き直す）。
    #[test]
    #[ignore = "opens a real window"]
    fn a_still_window_is_captured_after_its_size_changed() {
        with_still_window(|hwnd, pump| {
            let gpu = Gpu::new(None).unwrap();
            let item = window_item(hwnd);
            let size = item.Size().unwrap();
            let before = SizeInt32 {
                Width: size.Width + 7,
                ..size
            };
            let mut grab = Grab::open(&gpu, item, before, None).unwrap();
            let frame = next(&mut grab, &gpu, &mut None, pump);
            assert_eq!(
                (frame.width, frame.height),
                (size.Width as u32, size.Height as u32)
            );
        });
    }

    /// 共有テクスチャーで渡した画像が、別のデバイスから見てリードバックした画像と一致する。渡した先が返した後は同じテクスチャーを
    /// 再利用し、返すまでは書き換えない。
    #[test]
    #[ignore = "opens a real window"]
    fn a_shared_image_is_the_one_read_back() {
        with_still_window(|hwnd, pump| {
            // SAFETY: このスレッドで開いたウィンドウに描く。
            unsafe {
                let dc = GetDC(Some(hwnd));
                for i in 0..40 {
                    let brush = CreateSolidBrush(COLORREF(0x0006_0301 * (i as u32 + 1)));
                    let stripe = RECT {
                        left: i * 5,
                        right: i * 5 + 5,
                        bottom: 100,
                        ..Default::default()
                    };
                    FillRect(dc, &stripe, brush);
                    let _ = DeleteObject(brush.into());
                }
                ReleaseDC(Some(hwnd), dc);
                let _ = GdiFlush();
            }
            for _ in 0..40 {
                pump();
            }
            let gpu = Gpu::new(None).unwrap();
            let adapter = share::luid(&gpu).unwrap();
            assert!(share::Ring::new(&gpu, [0xff; 8]).is_none(), "another GPU");
            let mut ring = share::Ring::new(&gpu, adapter);
            let item = window_item(hwnd);
            let size = item.Size().unwrap();
            let mut grab = Grab::open(&gpu, item, size, None).unwrap();

            let handle = |frame: &Frame| match &frame.pixels {
                Pixels::External(image) => match image.memory() {
                    pixels::Memory::D3d11(handle) => handle.clone(),
                    pixels::Memory::Host(_) => panic!("not in the GPU"),
                },
                Pixels::Rgba(_) => panic!("read back"),
            };
            let shared = next(&mut grab, &gpu, &mut ring, pump);
            grab.restart(&gpu).unwrap();
            let second = next(&mut grab, &gpu, &mut ring, pump);
            let (first_handle, second_handle) = (handle(&shared), handle(&second));
            assert!(!Arc::ptr_eq(&first_handle, &second_handle), "still in use");
            drop(second);
            grab.restart(&gpu).unwrap();
            let third = next(&mut grab, &gpu, &mut ring, pump);
            assert!(Arc::ptr_eq(&second_handle, &handle(&third)), "reused");

            // 受け取る側のデバイスで開いて読む。
            let reader = Gpu::new(None).unwrap();
            let device: ID3D11Device1 = reader.device.cast().unwrap();
            let raw = ::windows::Win32::Foundation::HANDLE(first_handle.as_raw_handle());
            // SAFETY: ハンドルは `first_handle` が開いている。
            let seen = unsafe {
                let texture: ID3D11Texture2D = device.OpenSharedResource1(raw).unwrap();
                let mutex: ::windows::Win32::Graphics::Dxgi::IDXGIKeyedMutex =
                    texture.cast().unwrap();
                mutex.AcquireSync(0, 1000).unwrap();
                let seen = reader
                    .read(&texture, &mut None, Some(size))
                    .unwrap()
                    .unwrap();
                mutex.ReleaseSync(0).unwrap();
                seen
            };
            grab.restart(&gpu).unwrap();
            let read = next(&mut grab, &gpu, &mut None, pump);
            assert_eq!((seen.width, seen.height), (read.width, read.height));
            assert!(
                seen.rgba().is_some() && seen.rgba() == read.rgba(),
                "same picture"
            );
            let colors: std::collections::HashSet<_> =
                read.rgba().unwrap().as_chunks::<4>().0.iter().collect();
            assert!(colors.len() > 20, "the stripes are captured");
        });
    }

    /// 共有テクスチャーの画像を断られたら、内容が変わらないキャプチャー元でも、同じ大きさの画像を RGBA で渡し直す。
    fn a_rejected_image_is_read_back(source: Source, method: MonitorCapture, pump: &dyn Fn()) {
        let import = pixels::ImportFormats {
            gpu: share::luid(&Gpu::new(None).unwrap()),
            ..Default::default()
        };
        let stream = crate::Stream::start_with_capture(source, 60, Some(import), method).unwrap();
        let next = |shared: bool| {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                pump();
                if let Some(frame) = stream.poll().and_then(|update| {
                    let failed = matches!(update.status, crate::Status::Failed(_));
                    assert!(!failed, "{:?}", update.status);
                    update.frame
                }) && frame.rgba().is_none() == shared
                {
                    return (frame.width, frame.height);
                }
                assert!(
                    Instant::now() < deadline,
                    "no image arrived (shared: {shared})"
                );
            }
        };
        let size = next(true);
        assert!(stream.reject_external());
        assert_eq!(next(false), size);
    }

    #[test]
    #[ignore = "opens a real window"]
    fn a_rejected_window_image_is_read_back() {
        with_still_window(|hwnd, pump| {
            let source = (sources().unwrap().into_iter())
                .find(|s| s.kind == SourceKind::Window && s.target as usize == hwnd.0 as usize)
                .expect("the window is listed");
            a_rejected_image_is_read_back(source, MonitorCapture::Wgc, pump);
        });
    }

    #[test]
    #[ignore = "captures the real screen"]
    fn a_rejected_screen_image_is_read_back() {
        let source = (sources().unwrap().into_iter())
            .find(|s| s.kind == SourceKind::Screen)
            .expect("a screen");
        let pause = || std::thread::sleep(Duration::from_millis(5));
        a_rejected_image_is_read_back(source, MonitorCapture::Dxgi, &pause);
    }

    /// 実機検証: 電卓を ID で引き、MTA のスレッド（通知のワーカーと同じ）から起動する。起動した電卓は手で閉じる。
    /// `cargo test -p desktop -- --ignored launches_an_app_from_an_mta_thread`
    #[test]
    #[ignore]
    fn launches_an_app_from_an_mta_thread() {
        let id = "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App";
        assert!(
            crate::installed_app(id).is_some(),
            "the calculator is installed"
        );
        std::thread::spawn(move || {
            let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
            crate::launch(id)
        })
        .join()
        .unwrap()
        .unwrap();
    }

    /// 取得元に重なるメニューと、その外へはみ出したサブメニューを拾い、離れた小窓と縁に接するだけのもの（影など）は拾わない。
    #[test]
    fn popups_are_the_ones_touching_the_window_or_another_popup() {
        let rect = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        let window = rect(0, 0, 100, 100);
        let found = touching(
            window,
            vec![
                ("submenu", rect(150, 60, 220, 120)),
                ("far", rect(300, 300, 320, 320)),
                ("menu", rect(80, 50, 160, 150)),
                ("edge", rect(-10, 0, 0, 100)),
            ],
        );
        let names: Vec<_> = found.iter().map(|(n, _)| *n).collect();
        assert_eq!(names, ["submenu", "menu"]);
    }

    #[test]
    fn wheel_sends_whole_notches_only() {
        let mut acc = 0.0;
        let sent: Vec<_> = (0..6).map(|_| wheel_notches(&mut acc, 1.0)).collect();
        assert_eq!(sent, [0, 0, 120, 0, 0, 120]);
        // 小さな入力でも蓄積すればノッチに到達する
        let mut acc = 0.0;
        assert_eq!(
            (0..12).map(|_| wheel_notches(&mut acc, 0.25)).sum::<i32>(),
            120
        );
        // 逆方向に入力した場合、以前の蓄積値は保持しない
        let mut acc = 0.0;
        wheel_notches(&mut acc, 1.0);
        wheel_notches(&mut acc, 1.0);
        assert_eq!(wheel_notches(&mut acc, -1.0), 0);
        assert_eq!(acc, -40.0);
    }

    #[test]
    fn maps_negative_monitor_origin_and_clamps_to_last_pixel() {
        let bounds = RECT {
            left: -1920,
            top: -100,
            right: 0,
            bottom: 980,
        };
        assert_eq!(
            normalized_point(bounds, 0.0, 0.0),
            POINT { x: -1920, y: -100 }
        );
        assert_eq!(normalized_point(bounds, 1.0, 1.0), POINT { x: -1, y: 979 });
    }

    #[test]
    fn maps_pixels_onto_absolute_virtual_desk() {
        let at = |x, y| virtual_desk_point(POINT { x, y }, -1920, -100, 3840, 1180);
        assert_eq!(at(-1920, -100), (0, 0));
        assert_eq!(at(1919, 1079), (65535, 65535));
        assert_eq!(at(-1, 0).0, 32759);
    }

    #[test]
    fn screens_are_named_after_their_monitors() {
        let screens = vec![
            (r"\\.\DISPLAY1".to_owned(), Some("DELL U2720Q".to_owned())),
            (r"\\.\DISPLAY2".to_owned(), Some("DELL U2720Q".to_owned())),
            (r"\\.\DISPLAY3".to_owned(), Some("LG HDR 4K".to_owned())),
            (r"\\.\DISPLAY4".to_owned(), None),
        ];
        let label = |d: &str| screen_label(d, &screens);
        assert_eq!(label(r"\\.\DISPLAY1"), "DELL U2720Q (1)");
        assert_eq!(label(r"\\.\DISPLAY3"), "LG HDR 4K");
        assert_eq!(label(r"\\.\DISPLAY4"), "Display 4");
    }
}
