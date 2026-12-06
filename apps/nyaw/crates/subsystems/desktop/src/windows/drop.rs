//! `WM_DROPFILES` だけを受け取るウィンドウ（Resonite など）へのファイルの受け渡し。ブラウザーの画像は実ファイルの
//! 無い「仮想ファイル」で、そのウィンドウには落とせないので、自分のウィンドウで受け取ってファイルにしてから渡す。
//! クリップボードは使わない。

use crate::Error;
use ::windows::{
    Win32::{
        Foundation::{GlobalFree, HGLOBAL, HWND, LPARAM, POINT, POINTL, RECT, WPARAM},
        System::{
            Com::{
                DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, TYMED_HGLOBAL, TYMED_ISTREAM,
            },
            DataExchange::RegisterClipboardFormatW,
            Memory::{
                GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
            },
            Ole::{
                CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_NONE,
                IDropTarget, IDropTarget_Impl, OleInitialize, OleUninitialize, RegisterDragDrop,
                ReleaseStgMedium, RevokeDragDrop,
            },
            SystemServices::MODIFIERKEYS_FLAGS,
            Threading::GetCurrentThreadId,
        },
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
            Shell::{
                CFSTR_FILECONTENTS, CFSTR_FILEDESCRIPTORW, DROPFILES, DragQueryFileW, FD_FILESIZE,
                FILEDESCRIPTORW, FILEGROUPDESCRIPTORW, HDROP,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, Ref, w},
};
use std::{
    ffi::OsString,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    sync::{
        Arc, Once,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// 受け取り用のウィンドウの辺の長さと、押した位置から離す位置までのずれ（ドラッグが始まる距離より大きい）。
const SIZE: i32 = 128;
const OFFSET: i32 = 40;

/// ウィンドウが `WM_DROPFILES` で受け取るか（`DragAcceptFiles` が付けるスタイル）。
pub(super) fn accepts_files(window: HWND) -> bool {
    // SAFETY: ウィンドウのスタイルを読むだけ。
    let style = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) };
    style as u32 & WS_EX_ACCEPTFILES.0 != 0
}

/// ドラッグを受け取る、ほぼ透明なウィンドウ。自分のスレッドでメッセージを処理する。
pub(super) struct Catcher {
    /// ここで離すと受け取る。
    pub(super) point: POINT,
    files: Receiver<Vec<PathBuf>>,
    entered: Arc<AtomicBool>,
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl Catcher {
    /// `around` を中心に開き、最前面に出るまで待つ。出せなければ `None`。
    pub(super) fn open(around: POINT) -> Option<Self> {
        let (files_to, files) = channel();
        let (ready_to, ready) = channel();
        let entered = Arc::new(AtomicBool::new(false));
        let target = Target {
            files: files_to,
            entered: entered.clone(),
        };
        let thread = std::thread::spawn(move || {
            if let Err(error) = serve(around, target, &ready_to) {
                logger::warn!("cannot open the drop catcher", error = error.to_string());
            }
        });
        let (thread_id, window) = ready.recv_timeout(Duration::from_secs(1)).ok()?;
        let catcher = Self {
            point: POINT {
                x: around.x + OFFSET,
                y: around.y + OFFSET,
            },
            files,
            entered,
            thread_id,
            thread: Some(thread),
        };
        let deadline = Instant::now() + Duration::from_secs(1);
        // SAFETY: 点の下のウィンドウを調べるだけ。
        while unsafe { WindowFromPoint(catcher.point) }.0 as usize != window {
            if Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Some(catcher)
    }

    /// 離した後に受け取ったファイル。受け取れなければ空。ドラッグが来ていなければ、入力の処理を長く止めない。
    pub(super) fn files(&self) -> Vec<PathBuf> {
        let wait = if self.entered.load(Ordering::Acquire) {
            Duration::from_secs(10)
        } else {
            Duration::from_millis(500)
        };
        self.files.recv_timeout(wait).unwrap_or_default()
    }
}

impl Drop for Catcher {
    fn drop(&mut self) {
        // SAFETY: 自分で起こしたスレッドのメッセージループを終える。
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn serve(
    around: POINT,
    target: Target,
    ready: &Sender<(u32, usize)>,
) -> ::windows::core::Result<()> {
    // SAFETY: このスレッドで作ったウィンドウと OLE を、このスレッドで片付ける。
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        OleInitialize(None)?;
        let window = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
            w!("STATIC"),
            PCWSTR::null(),
            // SS_NOTIFY が無いと、STATIC はマウスの当たり判定を素通しする。
            WS_POPUP | WINDOW_STYLE(0x100),
            around.x - SIZE / 2,
            around.y - SIZE / 2,
            SIZE,
            SIZE,
            None,
            None,
            None,
            None,
        )?;
        SetLayeredWindowAttributes(window, Default::default(), 1, LWA_ALPHA)?;
        let target: IDropTarget = target.into();
        RegisterDragDrop(window, &target)?;
        // 作成時に WS_VISIBLE を付けると前面を奪うことがあり、ドラッグが取り消される。
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
        SetWindowPos(window, Some(HWND_TOPMOST), 0, 0, 0, 0, flags)?;
        let _ = ready.send((GetCurrentThreadId(), window.0 as usize));
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
        let _ = RevokeDragDrop(window);
        let _ = DestroyWindow(window);
        OleUninitialize();
    }
    Ok(())
}

#[::windows::core::implement(IDropTarget)]
struct Target {
    files: Sender<Vec<PathBuf>>,
    entered: Arc<AtomicBool>,
}

/// 移動にはしない（元のファイルを消させない）。
fn answer(effect: *mut DROPEFFECT) {
    // SAFETY: OLE が呼び出しの間有効な出力先を渡す。
    unsafe {
        *effect = [DROPEFFECT_COPY, DROPEFFECT_LINK]
            .into_iter()
            .find(|&e| (*effect).0 & e.0 != 0)
            .unwrap_or(DROPEFFECT_NONE);
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        _: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> ::windows::core::Result<()> {
        self.entered.store(true, Ordering::Release);
        answer(effect);
        Ok(())
    }

    fn DragOver(
        &self,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> ::windows::core::Result<()> {
        answer(effect);
        Ok(())
    }

    fn DragLeave(&self) -> ::windows::core::Result<()> {
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> ::windows::core::Result<()> {
        answer(effect);
        let _ = self.files.send(data.ok().map(files_of).unwrap_or_default());
        Ok(())
    }
}

fn get(data: &IDataObject, format: u16, index: i32, tymed: i32) -> Option<STGMEDIUM> {
    let format = FORMATETC {
        cfFormat: format,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: index,
        tymed: tymed as u32,
    };
    // SAFETY: 形式の指定は呼び出しの間有効。
    unsafe { data.GetData(&format) }.ok()
}

fn registered(name: PCWSTR) -> u16 {
    // SAFETY: 形式の名前を番号にするだけで、クリップボードの内容には関わらない。
    unsafe { RegisterClipboardFormatW(name) as u16 }
}

/// ドラッグされた内容のファイル。実ファイルがあればそのパス、仮想ファイルなら一時フォルダへ書き出したパス。
fn files_of(data: &IDataObject) -> Vec<PathBuf> {
    if let Some(mut medium) = get(data, CF_HDROP.0, -1, TYMED_HGLOBAL.0) {
        // SAFETY: CF_HDROP の HGLOBAL は HDROP で、解放するまで有効。
        let files: Vec<PathBuf> = unsafe {
            let drop = HDROP(medium.u.hGlobal.0);
            let files = (0..DragQueryFileW(drop, u32::MAX, None))
                .map(|i| {
                    let mut name = vec![0; DragQueryFileW(drop, i, None) as usize + 1];
                    let len = DragQueryFileW(drop, i, Some(&mut name)) as usize;
                    PathBuf::from(OsString::from_wide(&name[..len]))
                })
                .collect();
            ReleaseStgMedium(&mut medium);
            files
        };
        if !files.is_empty() {
            return files;
        }
    }
    let Some(mut medium) = get(data, registered(CFSTR_FILEDESCRIPTORW), -1, TYMED_HGLOBAL.0) else {
        return Vec::new();
    };
    // SAFETY: FILEGROUPDESCRIPTORW の HGLOBAL は、件数の後に件数分の記述が並ぶ。大きさを超えて読まない。
    let descriptors: Vec<FILEDESCRIPTORW> = unsafe {
        let memory = medium.u.hGlobal;
        let group = GlobalLock(memory) as *const FILEGROUPDESCRIPTORW;
        let descriptors = if group.is_null() {
            Vec::new()
        } else {
            let first = (&raw const (*group).fgd) as *const FILEDESCRIPTORW;
            let fits =
                GlobalSize(memory).saturating_sub(size_of::<u32>()) / size_of::<FILEDESCRIPTORW>();
            let count = ((&raw const (*group).cItems).read_unaligned() as usize).min(fits);
            (0..count).map(|i| first.add(i).read_unaligned()).collect()
        };
        let _ = GlobalUnlock(memory);
        ReleaseStgMedium(&mut medium);
        descriptors
    };
    let Some(folder) = new_folder() else {
        return Vec::new();
    };
    descriptors
        .iter()
        .enumerate()
        .filter_map(|(i, descriptor)| {
            let name = descriptor.cFileName;
            let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
            // 名前は取得元（Web ページなど）が決めるので、フォルダの指定を落とす。
            let name = OsString::from_wide(&name[..len]);
            let path = folder.join(Path::new(&name).file_name()?);
            let size = (descriptor.dwFlags & FD_FILESIZE.0 as u32 != 0).then(|| {
                (u64::from(descriptor.nFileSizeHigh) << 32 | u64::from(descriptor.nFileSizeLow))
                    as usize
            });
            let bytes = contents(data, i as i32, size)?;
            std::fs::write(&path, bytes).ok()?;
            Some(path)
        })
        .collect()
}

/// 仮想ファイルの中身。
// ponytail: 中身を丸ごとメモリに読む。大きなファイルを扱うなら少しずつ書き出す。
fn contents(data: &IDataObject, index: i32, size: Option<usize>) -> Option<Vec<u8>> {
    let tymed = TYMED_ISTREAM.0 | TYMED_HGLOBAL.0;
    let mut medium = get(data, registered(CFSTR_FILECONTENTS), index, tymed)?;
    // SAFETY: `tymed` が示す側の共用体を、解放するまで読む。
    unsafe {
        let bytes = if medium.tymed == TYMED_ISTREAM.0 as u32 {
            medium.u.pstm.as_ref().and_then(|stream| {
                let mut bytes = Vec::new();
                let mut buffer = vec![0u8; 64 * 1024];
                loop {
                    let mut read = 0;
                    stream
                        .Read(
                            buffer.as_mut_ptr().cast(),
                            buffer.len() as u32,
                            Some(&mut read),
                        )
                        .ok()
                        .ok()?;
                    if read == 0 {
                        return Some(bytes);
                    }
                    bytes.extend_from_slice(&buffer[..read as usize]);
                }
            })
        } else {
            let memory = medium.u.hGlobal;
            let start = GlobalLock(memory) as *const u8;
            let bytes = (!start.is_null()).then(|| {
                let len = size.unwrap_or(usize::MAX).min(GlobalSize(memory));
                std::slice::from_raw_parts(start, len).to_vec()
            });
            let _ = GlobalUnlock(memory);
            bytes
        };
        ReleaseStgMedium(&mut medium);
        bytes
    }
}

/// 仮想ファイルを書き出すフォルダ。受け取った側が後で読むので消さず、次に起動して最初に使うときにまとめて消す。
fn new_folder() -> Option<PathBuf> {
    static CLEAR: Once = Once::new();
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let root = std::env::temp_dir().join("nyaw-drop");
    CLEAR.call_once(|| {
        let _ = std::fs::remove_dir_all(&root);
    });
    let folder = root.join(NEXT.fetch_add(1, Ordering::Relaxed).to_string());
    std::fs::create_dir_all(&folder).ok()?;
    Some(folder)
}

/// `WM_DROPFILES` をウィンドウの中央へのドロップとして送る。メモリは受け取った側が `DragFinish` で解放する。
pub(super) fn post(window: HWND, files: &[PathBuf]) -> Result<(), Error> {
    let mut list: Vec<u16> = files
        .iter()
        .flat_map(|f| f.as_os_str().encode_wide().chain([0]))
        .collect();
    list.push(0);
    let header = size_of::<DROPFILES>();
    // SAFETY: 確保した大きさの中に、見出しとパスの並びを書く。送れなければ自分で解放する。
    unsafe {
        let mut client = RECT::default();
        GetClientRect(window, &mut client)?;
        let memory: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, header + list.len() * 2)?;
        let start = GlobalLock(memory) as *mut u8;
        if start.is_null() {
            let _ = GlobalFree(Some(memory));
            return Err(Error("cannot lock the dropped file list".into()));
        }
        (start as *mut DROPFILES).write_unaligned(DROPFILES {
            pFiles: header as u32,
            pt: POINT {
                x: client.right / 2,
                y: client.bottom / 2,
            },
            fNC: false.into(),
            fWide: true.into(),
        });
        std::ptr::copy_nonoverlapping(
            list.as_ptr().cast::<u8>(),
            start.add(header),
            list.len() * 2,
        );
        let _ = GlobalUnlock(memory);
        if let Err(error) = PostMessageW(
            Some(window),
            WM_DROPFILES,
            WPARAM(memory.0 as usize),
            LPARAM(0),
        ) {
            let _ = GlobalFree(Some(memory));
            return Err(error.into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::windows::Win32::{System::Com::STGMEDIUM_0, UI::Shell::SHCreateDataObject};

    fn set(data: &IDataObject, format: u16, index: i32, bytes: &[u8]) {
        let format = FORMATETC {
            cfFormat: format,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: index,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        // SAFETY: 確保した大きさだけ書き、所有をデータオブジェクトへ渡す。
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).unwrap();
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), GlobalLock(memory).cast(), bytes.len());
            let _ = GlobalUnlock(memory);
            let medium = STGMEDIUM {
                tymed: TYMED_HGLOBAL.0 as u32,
                u: STGMEDIUM_0 { hGlobal: memory },
                ..Default::default()
            };
            data.SetData(&format, &medium, true).unwrap();
        }
    }

    /// ブラウザーが画像のドラッグで渡す仮想ファイルを書き出す。名前のフォルダの指定は落とす。
    #[test]
    fn a_virtual_file_is_written_out_under_its_bare_name() {
        // SAFETY: 空のデータオブジェクトを作るだけ。
        let data: IDataObject = unsafe {
            let _ = OleInitialize(None);
            SHCreateDataObject(None, None, None).unwrap()
        };
        let mut descriptor = FILEDESCRIPTORW {
            dwFlags: FD_FILESIZE.0 as u32,
            nFileSizeLow: 3,
            ..Default::default()
        };
        let mut name = [0; 260];
        for (to, from) in name.iter_mut().zip(r"..\..\picture.png".encode_utf16()) {
            *to = from;
        }
        descriptor.cFileName = name;
        let group = FILEGROUPDESCRIPTORW {
            cItems: 1,
            fgd: [descriptor],
        };
        // SAFETY: パディングの無い構造体をバイト列として読む。
        let group = unsafe {
            std::slice::from_raw_parts((&raw const group).cast::<u8>(), size_of_val(&group))
        };
        set(&data, registered(CFSTR_FILEDESCRIPTORW), -1, group);
        set(&data, registered(CFSTR_FILECONTENTS), 0, b"png");

        let files = files_of(&data);

        let [file] = files.as_slice() else {
            panic!("{files:?}");
        };
        assert_eq!(file.file_name().unwrap(), "picture.png");
        assert!(file.starts_with(std::env::temp_dir().join("nyaw-drop")));
        assert_eq!(std::fs::read(file).unwrap(), b"png");
    }
}
