//! 選択している部分の読み取り（UI Automation と画面の写し取り）と、プロセスのウィンドウへの文字の入力。

use std::{
    mem::size_of,
    thread,
    time::{Duration, Instant},
};

use ::windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT},
        Graphics::Gdi::*,
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                CoTaskMemFree,
            },
            Ole::SafeArrayDestroy,
        },
        UI::{
            Accessibility::*,
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
            Input::KeyboardAndMouse::*,
            WindowsAndMessaging::*,
        },
    },
    core::BOOL,
};

use crate::{Error, Icon, Selection, Source};

/// 前面化を待つ時間。
const FOREGROUND_WAIT: Duration = Duration::from_secs(1);
/// `Ctrl+V` のキーを押している時間。押してすぐ離すと、フレームごとにキーを読むゲームは、押されたことに
/// 気付かないことがある。Linux の貼り付けと同じ時間にする。
const KEY_HOLD: Duration = Duration::from_millis(60);
/// リンクで囲まれた要素から、リンクの要素をさかのぼる回数の上限。
const LINK_ANCESTORS: usize = 6;
/// ブラウザーが要素を作るのを、読み直して待つ回数の上限。
const WARM_TRIES: usize = 4;
/// フォーカスのある要素から、文字を扱える親をさかのぼる回数の上限。
const ANCESTORS: usize = 16;

/// アプリが問い合わせに応じて情報を作るのを待つ時間。
const WARM_UP: Duration = Duration::from_millis(150);
/// 写し取る範囲の大きさの上限（画素）。
const IMAGE_LIMIT: (i32, i32) = (640, 360);

/// 押した所の、選択している部分。ドラッグが始まるとアプリが応答しなくなることがあるので、押した直後に読む。文字は
/// 入力フォーカスのある要素（UI Automation の TextPattern）から読み、見た目は選択範囲を画面から
/// 写し取る。文字の選択が無ければ、押した所の項目（ファイル、画像、リンクなど）を写し取る。キーもクリップボードも
/// 使わないので、選択が無いときに端末へ Ctrl+C を送って処理を中断するようなことは起きない。
pub(crate) fn selected(source: &Source, press: [f32; 2], max_chars: usize) -> Selection {
    // SAFETY: このスレッドで DPI の扱いと COM（MTA）を初期化し、得たインターフェースはこのスレッドの中だけで使う。
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(uia) =
            CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
        else {
            return Selection::default();
        };
        let Ok(bounds) = super::bounds_of(source) else {
            return Selection::default();
        };
        let at = super::normalized_point(bounds, press[0], press[1]);
        // 押した所が選択範囲の中でなければ、ドラッグするのはその選択ではない（別の所の古い選択や、これから選び直す
        // 選択）。
        // Chromium などは、問い合わせられてから文字と矩形の情報を作るので、見つからなければ一度だけ読み直す。
        let found = text_selection(&uia, max_chars, at).or_else(|| {
            thread::sleep(WARM_UP);
            text_selection(&uia, max_chars, at)
        });
        let (text, area) = found.unwrap_or_default();
        // ブラウザーは、問い合わせの後で要素と値を作る（Firefox は数回かかる）ので、揃うまで読み直す。
        let (mut link, mut item) = (None, None);
        if text.is_none() {
            for _ in 0..=WARM_TRIES {
                link = link_at(&uia, at);
                item = item_at(&uia, at);
                let settled = match (&link, &item) {
                    (Some(link), _) => link.url.is_some(),
                    // ファイルや一覧の項目は、読み直しても変わらない。
                    (None, Some((_, kind))) => {
                        ![UIA_ImageControlTypeId, UIA_HyperlinkControlTypeId].contains(kind)
                    }
                    (None, None) => false,
                };
                if settled {
                    break;
                }
                thread::sleep(WARM_UP);
            }
        }
        // リンクは、URL を文字として運ぶ（リンクで囲んだ画像も同じ）。見た目はリンクの範囲。
        if let Some(Link {
            url: Some(url),
            area,
        }) = link
        {
            return Selection {
                text: Some(url.chars().take(max_chars).collect()),
                image: screen_image(area),
                item: false,
            };
        }
        let item = item.map(|(area, _)| area).or(link.map(|l| l.area));
        Selection {
            item: item.is_some(),
            image: area.or(item).and_then(screen_image),
            text,
        }
    }
}

/// 入力フォーカスのある要素（か、文字を扱える親）で、`at` を含んで選択されている文字と、その範囲。
unsafe fn text_selection(
    uia: &IUIAutomation,
    max_chars: usize,
    at: POINT,
) -> Option<(Option<String>, Option<RECT>)> {
    // SAFETY: 呼び出し側が COM を初期化している。
    unsafe {
        let walker = uia.RawViewWalker().ok()?;
        let mut element = uia.GetFocusedElement().ok()?;
        for _ in 0..ANCESTORS {
            if let Ok(pattern) =
                element.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
            {
                let ranges = pattern.GetSelection().ok()?;
                let mut text = String::new();
                let mut rects = Vec::new();
                for i in 0..ranges.Length().ok()? {
                    let range = ranges.GetElement(i).ok()?;
                    text.push_str(&range.GetText(max_chars as i32).ok()?.to_string());
                    rects.extend(range_rects(uia, &range));
                }
                let pressed = rects.iter().any(|r| {
                    (r.left..r.right).contains(&at.x) && (r.top..r.bottom).contains(&at.y)
                });
                if !pressed || text.is_empty() {
                    return None;
                }
                let area = rects.into_iter().reduce(|a, b| RECT {
                    left: a.left.min(b.left),
                    top: a.top.min(b.top),
                    right: a.right.max(b.right),
                    bottom: a.bottom.max(b.bottom),
                });
                return Some((Some(text), area));
            }
            element = walker.GetParentElement(&element).ok()?;
        }
        None
    }
}

/// 文字の範囲が画面に出ている矩形（行ごと）。
unsafe fn range_rects(uia: &IUIAutomation, range: &IUIAutomationTextRange) -> Vec<RECT> {
    // SAFETY: 返る配列は呼び出し側が解放する。変換した矩形の配列は CoTaskMemFree で解放する。
    unsafe {
        let Ok(values) = range.GetBoundingRectangles() else {
            return Vec::new();
        };
        let mut rects: *mut RECT = std::ptr::null_mut();
        let count = uia
            .SafeArrayToRectNativeArray(values, &mut rects)
            .unwrap_or(0);
        let found = if rects.is_null() {
            Vec::new()
        } else {
            std::slice::from_raw_parts(rects, count.max(0) as usize).to_vec()
        };
        CoTaskMemFree(Some(rects.cast()));
        let _ = SafeArrayDestroy(values);
        found
    }
}

/// `point` にあるリンク（かそれで囲まれた要素）。URL は、ブラウザーがリンクの要素の値に入れる。
struct Link {
    url: Option<String>,
    area: RECT,
}

unsafe fn link_at(uia: &IUIAutomation, point: POINT) -> Option<Link> {
    // SAFETY: 呼び出し側が COM を初期化している。
    unsafe {
        let walker = uia.ControlViewWalker().ok()?;
        let mut element = uia.ElementFromPoint(point).ok()?;
        for _ in 0..LINK_ANCESTORS {
            if element.CurrentControlType().ok()? == UIA_HyperlinkControlTypeId {
                let url = element
                    .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                    .and_then(|pattern| pattern.CurrentValue())
                    .map(|url| url.to_string())
                    .ok()
                    .filter(|url| !url.is_empty());
                return Some(Link {
                    url,
                    area: element.CurrentBoundingRectangle().ok()?,
                });
            }
            element = walker.GetParentElement(&element).ok()?;
        }
        None
    }
}

/// `point` にある、ドラッグして運ぶ項目（ファイルや一覧の項目、画像、リンク）の範囲。
unsafe fn item_at(uia: &IUIAutomation, point: POINT) -> Option<(RECT, UIA_CONTROLTYPE_ID)> {
    // SAFETY: 呼び出し側が COM を初期化している。
    unsafe {
        let walker = uia.ControlViewWalker().ok()?;
        let mut element = uia.ElementFromPoint(point).ok()?;
        // 一覧の項目は、中の絵や文字を指すので、親もたどる。
        for _ in 0..3 {
            let kind = element.CurrentControlType().ok()?;
            if [
                UIA_ListItemControlTypeId,
                UIA_TreeItemControlTypeId,
                UIA_DataItemControlTypeId,
                UIA_ImageControlTypeId,
                UIA_HyperlinkControlTypeId,
            ]
            .contains(&kind)
            {
                return Some((element.CurrentBoundingRectangle().ok()?, kind));
            }
            element = walker.GetParentElement(&element).ok()?;
        }
        None
    }
}

/// 画面の `area` を写し取る。
fn screen_image(area: RECT) -> Option<Icon> {
    let width = (area.right - area.left).min(IMAGE_LIMIT.0);
    let height = (area.bottom - area.top).min(IMAGE_LIMIT.1);
    if width <= 0 || height <= 0 {
        return None;
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // 負の高さは、上の行から並べる指定。
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: 作った DC とビットマップはこの中で解放する。`bits` はビットマップが持つ width × height × 4 バイトの領域で、
    // 解放する前に写す。
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0);
        let image = bitmap.ok().and_then(|bitmap| {
            let old = SelectObject(dc, bitmap.into());
            let copied = BitBlt(
                dc,
                0,
                0,
                width,
                height,
                Some(screen),
                area.left,
                area.top,
                SRCCOPY | CAPTUREBLT,
            );
            let image = copied.ok().map(|()| {
                let len = (width * height * 4) as usize;
                let mut rgba = std::slice::from_raw_parts(bits.cast::<u8>(), len).to_vec();
                for pixel in rgba.as_chunks_mut::<4>().0 {
                    pixel.swap(0, 2);
                    pixel[3] = 255;
                }
                Icon {
                    width: width as u32,
                    height: height as u32,
                    rgba: rgba.into(),
                }
            });
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            image
        });
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        image
    }
}

/// プロセス `pid` のウィンドウを前に出して、`text` を貼り付けで入力する。クリップボードを一時的に借りて
/// 文字を入れ、`Ctrl+V` を送り、元の中身へ戻す（[`super::paste`]）。前に出せないか、貼り付けの直前に
/// ほかのウィンドウが前に出ていたら、ほかのアプリに入力しないようにやめる。
pub(crate) fn type_text(pid: u32, text: &str) -> Result<(), Error> {
    let window = main_window(pid).ok_or_else(|| Error("the game has no window".into()))?;
    super::bring_to_front(window);
    let since = Instant::now();
    // SAFETY: 状態を調べるだけ。
    while unsafe { GetForegroundWindow() } != window {
        if since.elapsed() > FOREGROUND_WAIT {
            return Err(Error("the game window did not come to the front".into()));
        }
        thread::sleep(Duration::from_millis(10));
    }
    super::paste::paste(text, || {
        // SAFETY: 状態を調べるだけ。
        if unsafe { GetForegroundWindow() } != window {
            return Err(Error("the game window lost the focus".into()));
        }
        ctrl_v()
    })
}

/// `Ctrl+V` を押して `KEY_HOLD` のあいだ押したままにし、離す。
fn ctrl_v() -> Result<(), Error> {
    let key = |virtual_key: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: virtual_key,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                ..Default::default()
            },
        },
    };
    let send = |inputs: &[INPUT]| -> Result<(), Error> {
        // SAFETY: INPUT の配列と、その正しい構造体の大きさを渡す。
        if unsafe { SendInput(inputs, size_of::<INPUT>() as i32) } as usize != inputs.len() {
            return Err(Error(
                "SendInput failed (the game may have a higher integrity level)".into(),
            ));
        }
        Ok(())
    };
    send(&[key(VK_CONTROL, false), key(VK_V, false)])?;
    thread::sleep(KEY_HOLD);
    send(&[key(VK_V, true), key(VK_CONTROL, true)])
}

/// プロセス `pid` の、画面に出ている持ち主の無いウィンドウのうち、最も大きいもの。
pub(crate) fn main_window(pid: u32) -> Option<HWND> {
    struct Search {
        pid: u32,
        best: Option<(i64, HWND)>,
    }
    unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` は `main_window` が EnumWindows の間だけ貸す `Search`。
        unsafe {
            let search = &mut *(data.0 as *mut Search);
            let mut pid = 0;
            GetWindowThreadProcessId(window, Some(&mut pid));
            if pid == search.pid
                && IsWindowVisible(window).as_bool()
                && !GetWindow(window, GW_OWNER).is_ok_and(|owner| !owner.is_invalid())
            {
                let mut rect = RECT::default();
                let _ = GetWindowRect(window, &mut rect);
                let area = i64::from(rect.right - rect.left) * i64::from(rect.bottom - rect.top);
                if search.best.is_none_or(|(best, _)| area > best) {
                    search.best = Some((area, window));
                }
            }
        }
        true.into()
    }
    let mut search = Search { pid, best: None };
    // SAFETY: コールバックは `search` を呼び出しの間だけ参照する。
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&raw mut search as isize)) };
    search.best.map(|(_, window)| window)
}
