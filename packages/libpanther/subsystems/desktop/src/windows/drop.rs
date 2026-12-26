//! `WM_DROPFILES` だけを受け取るウィンドウ（Resonite など）へのファイルの受け渡し。ブラウザーの画像は実ファイルの
//! 無い「仮想ファイル」で、そのウィンドウには落とせないので、自分のウィンドウで受け取ってファイルにしてから渡す。
//! クリップボードは使わない。

use crate::Error;
use ::windows::{
    Win32::{
        Foundation::{GlobalFree, HGLOBAL, HWND, LPARAM, POINT, POINTL, RECT, WPARAM},
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromPoint},
        System::{
            Com::{
                DVASPECT_CONTENT, FORMATETC, IDataObject, IStream, STGMEDIUM, TYMED_HGLOBAL,
                TYMED_ISTREAM,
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
    path::{Component, Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// 受け取り用のウィンドウの辺の長さと、押した位置から離す位置までのずれ（ドラッグが始まる距離より大きい）。
const SIZE: i32 = 128;
const OFFSET: i32 = 40;

fn offset_inside(at: i32, first: i32, last: i32) -> i32 {
    let wanted = if at.saturating_add(OFFSET) <= last {
        at.saturating_add(OFFSET)
    } else {
        at.saturating_sub(OFFSET)
    };
    wanted.clamp(first, last)
}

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
    pub(super) window: HWND,
    files: Receiver<Vec<PathBuf>>,
    entered: Arc<AtomicBool>,
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl Catcher {
    /// `around` を中心に開き、最前面に出るまで待つ。出せなければ `None`。
    pub(super) fn open(around: POINT) -> Option<Self> {
        // SAFETY: 押した点があるモニターの物理座標を読むだけ。
        let monitor = unsafe { MonitorFromPoint(around, MONITOR_DEFAULTTONULL) };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if monitor.is_invalid() || !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
            return None;
        }
        let bounds = info.rcMonitor;
        // 解放前にもう 1px 右へ動かすので、右端にはその余地を残す。
        let point = POINT {
            x: offset_inside(around.x, bounds.left, (bounds.right - 2).max(bounds.left)),
            y: offset_inside(around.y, bounds.top, bounds.bottom - 1),
        };
        let (files_to, files) = channel();
        let (ready_to, ready) = channel();
        let (started_to, started) = channel();
        let entered = Arc::new(AtomicBool::new(false));
        // 開く側が諦めたことをワーカーに伝える。起動が遅れたワーカーが、諦めたあとにウィンドウを作って残さないため。
        let cancelled = Arc::new(AtomicBool::new(false));
        let target = Target {
            files: files_to,
            entered: entered.clone(),
        };
        let serving_cancelled = cancelled.clone();
        let thread = std::thread::spawn(move || {
            if let Err(error) = serve(around, target, &started_to, &ready_to, &serving_cancelled) {
                logger::warn!("cannot open the drop catcher", error = error.to_string());
            }
        });
        // スレッド番号は最初に受け取る（開けずに終わるときも、終了を頼めるようにする）。
        let thread_id = started.recv_timeout(Duration::from_secs(2)).unwrap_or(0);
        let Ok((thread_id, window)) = ready.recv_timeout(Duration::from_secs(1)) else {
            // 開けなかった。透明な最前面のウィンドウとスレッドを残さない。
            cancelled.store(true, Ordering::Release);
            stop(thread_id, thread);
            return None;
        };
        let catcher = Self {
            point,
            window: HWND(window as _),
            files,
            entered,
            thread_id,
            thread: Some(thread),
        };
        let deadline = Instant::now() + Duration::from_secs(1);
        // SAFETY: 点の下のウィンドウを調べるだけ。
        while unsafe { WindowFromPoint(catcher.point) } != catcher.window {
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

/// 受け取り用スレッドを終わらせる。メッセージキューが出来るまで数回試し、終わらなければ切り離す。
fn stop(thread_id: u32, thread: std::thread::JoinHandle<()>) {
    if thread_id != 0 {
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && !thread.is_finished() {
            // SAFETY: 自分で起こしたスレッドのメッセージループを終える。
            let _ = unsafe { PostThreadMessageW(thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    if thread.is_finished() {
        let _ = thread.join();
    }
}

impl Drop for Catcher {
    fn drop(&mut self) {
        // SAFETY: 自分で起こしたスレッドのメッセージループを終える。
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        // OLE の呼び出しが止まっていてもミラーリングのワーカーは待たない。スレッドは戻り次第 `WM_QUIT` を処理する。
        let _ = self.thread.take();
    }
}

fn serve(
    around: POINT,
    target: Target,
    started: &Sender<u32>,
    ready: &Sender<(u32, usize)>,
    cancelled: &Arc<AtomicBool>,
) -> ::windows::core::Result<()> {
    // SAFETY: スレッド番号を読むだけである。
    let _ = started.send(unsafe { GetCurrentThreadId() });
    // 開く側が諦めたあとに動き出したときは、ウィンドウを作らずに終わる。
    if cancelled.load(Ordering::Acquire) {
        return Ok(());
    }
    // SAFETY: このスレッドで作ったウィンドウと OLE を、このスレッドでクリーンアップする。
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        OleInitialize(None)?;
        let window = match CreateWindowExW(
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
        ) {
            Ok(window) => window,
            Err(error) => {
                OleUninitialize();
                return Err(error);
            }
        };
        // ウィンドウを作成した後でキャンセルされた場合も、残さずにクリーンアップして終わる。
        if cancelled.load(Ordering::Acquire) {
            let _ = DestroyWindow(window);
            OleUninitialize();
            return Ok(());
        }
        let target: IDropTarget = target.into();
        let setup = (|| {
            SetLayeredWindowAttributes(window, Default::default(), 1, LWA_ALPHA)?;
            RegisterDragDrop(window, &target)?;
            // 作成時に WS_VISIBLE を付けると前面を奪うことがあり、ドラッグが取り消される。
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
            SetWindowPos(window, Some(HWND_TOPMOST), 0, 0, 0, 0, flags)?;
            Ok::<(), ::windows::core::Error>(())
        })();
        // 途中で失敗しても、作成したものをすべてクリーンアップする。
        if let Err(error) = setup {
            let _ = RevokeDragDrop(window);
            let _ = DestroyWindow(window);
            OleUninitialize();
            return Err(error);
        }
        // 準備通知を受け取る側がもういなければ、ループに入らずにクリーンアップして終わる。
        if ready
            .send((GetCurrentThreadId(), window.0 as usize))
            .is_err()
        {
            let _ = RevokeDragDrop(window);
            let _ = DestroyWindow(window);
            OleUninitialize();
            return Ok(());
        }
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
        // 入り直していないドラッグを「入ったまま」として扱わない（`files` の待ち時間を伸ばさない）。
        self.entered.store(false, Ordering::Release);
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> ::windows::core::Result<()> {
        let files = data.ok().map(files_of).unwrap_or_default();
        if files.is_empty() {
            // 保存できたファイルがなければ、コピー成功とは報告しない。
            // SAFETY: OLE が呼び出しの間有効な出力先を渡す。
            unsafe { *effect = DROPEFFECT_NONE };
        } else {
            answer(effect);
        }
        let _ = self.files.send(files);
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

/// 仮想ファイル1件の大きさの上限。超えるものは渡さない（メモリーとディスクを圧迫しない）。
const MAX_FILE: usize = 512 << 20;

/// 最後の名前を再取得しても、ドライブ指定などを含まない単一のファイル名か確認する。
fn virtual_file_name(name: &Path) -> Option<OsString> {
    let file = name.file_name()?;
    let mut components = Path::new(file).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Some(file.to_os_string()),
        _ => None,
    }
}

/// `used` に無い名前を予約して返す。同じ名前が重なったら番号を付け、番号付きの名前も重なることがあるため、
/// 未使用の名前が確保できるまで番号を変える。Windows のファイル名は大文字小文字を区別しない。
fn reserved_name(
    used: &mut std::collections::HashSet<String>,
    file_name: OsString,
    index: usize,
) -> Option<OsString> {
    let stem = Path::new(&file_name)
        .file_stem()?
        .to_string_lossy()
        .into_owned();
    let ext = Path::new(&file_name)
        .extension()
        .map(|e| e.to_string_lossy().into_owned());
    let mut candidate = file_name;
    let mut number = index;
    // 末尾のピリオドと空白は Windows で除いて扱われるため、比較の前に除く（`report.txt` と `report.txt.` を同じ名前とする）。
    while !used.insert(
        candidate
            .to_string_lossy()
            .trim_end_matches(['.', ' '])
            .to_lowercase(),
    ) {
        candidate = match &ext {
            Some(ext) => format!("{stem} ({number}).{ext}").into(),
            None => format!("{stem} ({number})").into(),
        };
        number += 1;
    }
    Some(candidate)
}

/// ドラッグされた内容のファイル。実ファイルがあればそのパス、仮想ファイルなら一時ディレクトリーへ書き出したパス。
fn files_of(data: &IDataObject) -> Vec<PathBuf> {
    if let Some(mut medium) = get(data, CF_HDROP.0, -1, TYMED_HGLOBAL.0) {
        // 申告された媒体の型をそのまま信じず、HGLOBAL のときだけ HDROP として読む。
        if medium.tymed == TYMED_HGLOBAL.0 as u32 {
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
        } else {
            // SAFETY: 自分で得た媒体である。
            unsafe { ReleaseStgMedium(&mut medium) };
        }
    }
    let Some(mut medium) = get(data, registered(CFSTR_FILEDESCRIPTORW), -1, TYMED_HGLOBAL.0) else {
        return Vec::new();
    };
    if medium.tymed != TYMED_HGLOBAL.0 as u32 {
        // SAFETY: 自分で得た媒体である。
        unsafe { ReleaseStgMedium(&mut medium) };
        return Vec::new();
    }
    // SAFETY: FILEGROUPDESCRIPTORW の HGLOBAL は、件数の後に件数分の記述が並ぶ。大きさを超えて読まない。
    // 件数を読む前に、件数が入る大きさか確認する。
    let descriptors: Vec<FILEDESCRIPTORW> = unsafe {
        let memory = medium.u.hGlobal;
        let size = GlobalSize(memory);
        let group = GlobalLock(memory) as *const FILEGROUPDESCRIPTORW;
        let descriptors = if group.is_null() || size < size_of::<u32>() {
            Vec::new()
        } else {
            let first = (&raw const (*group).fgd) as *const FILEDESCRIPTORW;
            let fits = size.saturating_sub(size_of::<u32>()) / size_of::<FILEDESCRIPTORW>();
            let count = ((&raw const (*group).cItems).read_unaligned() as usize).min(fits);
            (0..count).map(|i| first.add(i).read_unaligned()).collect()
        };
        let _ = GlobalUnlock(memory);
        ReleaseStgMedium(&mut medium);
        descriptors
    };
    let Some(folder) = crate::drop_folder() else {
        return Vec::new();
    };
    let mut used: std::collections::HashSet<String> = std::collections::HashSet::new();
    descriptors
        .iter()
        .enumerate()
        .filter_map(|(i, descriptor)| {
            let name = descriptor.cFileName;
            let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
            // 名前は取得元（Web ページなど）が決めるので、ディレクトリーの指定を落とす。
            let name = OsString::from_wide(&name[..len]);
            let file_name = virtual_file_name(Path::new(&name))?;
            let file_name = reserved_name(&mut used, file_name, i)?;
            let path = folder.join(&file_name);
            let size = (descriptor.dwFlags & FD_FILESIZE.0 as u32 != 0).then(|| {
                (u64::from(descriptor.nFileSizeHigh) << 32 | u64::from(descriptor.nFileSizeLow))
                    as usize
            });
            write_out(data, i as i32, size, &path)
        })
        .collect()
}

/// 仮想ファイルの内容を `path` へ書き出す。大きさの上限を超えたら、途中まで書いたファイルを消して諦める。
fn write_out(data: &IDataObject, index: i32, size: Option<usize>, path: &Path) -> Option<PathBuf> {
    let tymed = TYMED_ISTREAM.0 | TYMED_HGLOBAL.0;
    let mut medium = get(data, registered(CFSTR_FILECONTENTS), index, tymed)?;
    // SAFETY: `tymed` が示す側の共用体を、解放するまで読む。型が合わないものは読まない。
    unsafe {
        let written = if medium.tymed == TYMED_ISTREAM.0 as u32 {
            medium
                .u
                .pstm
                .as_ref()
                .and_then(|stream| write_stream(stream, path))
        } else if medium.tymed == TYMED_HGLOBAL.0 as u32 {
            write_hglobal(medium.u.hGlobal, path, size)
        } else {
            None
        };
        ReleaseStgMedium(&mut medium);
        written
    }
}

/// `path` を新規に作る。既にあるファイル（別名で指すものを含む）は上書きせず、失敗する。
fn create_new(path: &Path) -> Option<std::fs::File> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .ok()
}

/// ストリームの内容を `path` へ少しずつ書き出す。途中で失敗したら、書きかけを消す。
fn write_stream(stream: &IStream, path: &Path) -> Option<PathBuf> {
    use std::io::Write as _;
    let mut file = create_new(path)?;
    let mut buffer = vec![0u8; 64 * 1024];
    let mut total = 0usize;
    loop {
        let mut read = 0u32;
        // SAFETY: バッファーは呼び出しの間有効で、`read` には書かれたバイト数が入る。
        let result = unsafe {
            stream.Read(
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                Some(&mut read),
            )
        };
        if result.is_err() || read as usize > buffer.len() {
            drop(file);
            let _ = std::fs::remove_file(path);
            return None;
        }
        if read == 0 {
            return Some(path.to_path_buf());
        }
        total += read as usize;
        if total > MAX_FILE || file.write_all(&buffer[..read as usize]).is_err() {
            drop(file);
            let _ = std::fs::remove_file(path);
            return None;
        }
    }
}

/// `HGLOBAL` の内容を `path` へ書き出す。申告の大きさを超えては読まない。
fn write_hglobal(memory: HGLOBAL, path: &Path, size: Option<usize>) -> Option<PathBuf> {
    // SAFETY: 自分で得た `HGLOBAL` の大きさを読むだけである。
    let total = unsafe { GlobalSize(memory) };
    if total > MAX_FILE {
        return None;
    }
    let len = size.map_or(total, |n| n.min(total));
    // SAFETY: 得たメモリーを、大きさの範囲でロックする。
    let start = unsafe { GlobalLock(memory) } as *const u8;
    if start.is_null() {
        return None;
    }
    // SAFETY: ロックの間、`len` バイトが有効である。
    let bytes = unsafe { std::slice::from_raw_parts(start, len) }.to_vec();
    // SAFETY: ロックを解く。
    let _ = unsafe { GlobalUnlock(memory) };
    // 内容を確認してからファイルを作る。既にあるファイルは上書きしない。
    use std::io::Write as _;
    let mut file = create_new(path)?;
    if file.write_all(&bytes).is_err() {
        // 自分で作ったファイルだけを消す。
        drop(file);
        let _ = std::fs::remove_file(path);
        return None;
    }
    Some(path.to_path_buf())
}

/// `WM_DROPFILES` をウィンドウの中央へのドロップとして送る。メモリーは受け取った側が `DragFinish` で解放する。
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

    /// ブラウザーが画像のドラッグで渡す仮想ファイルを書き出す。名前のディレクトリー指定は落とす。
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
        // ドラッグ元のバッファーに余分なデータがあっても、申告された3バイトだけを渡す。
        set(&data, registered(CFSTR_FILECONTENTS), 0, b"pngpadding");

        let files = files_of(&data);

        let [file] = files.as_slice() else {
            panic!("{files:?}");
        };
        assert_eq!(file.file_name().unwrap(), "picture.png");
        let root = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap())
            .join(os::app().id)
            .join(crate::drop_root_name());
        assert!(file.starts_with(root));
        assert_eq!(std::fs::read(file).unwrap(), b"png");
    }

    #[test]
    fn virtual_file_names_cannot_join_outside_the_drop_folder() {
        let folder = Path::new(r"C:\app-drop-v2\drop");
        let name = virtual_file_name(Path::new(r"D:\images\picture.png")).unwrap();
        assert_eq!(folder.join(name).parent(), Some(folder));
        assert!(virtual_file_name(Path::new(r"images\D:picture.png")).is_none());
    }

    /// 同じ名前や番号付きの名前が重なっても、別名を予約する。大文字小文字の違いや末尾のピリオドも同じ名前として扱う。
    #[test]
    fn duplicate_names_are_reserved_under_a_numbered_name() {
        let offered = [
            "a (2).png",
            "a.png",
            "a.png",
            "A.PNG",
            "noext",
            "noext",
            "report.txt",
            "report.txt.",
            "report.txt ",
        ];
        let mut used = std::collections::HashSet::new();
        let names: Vec<String> = offered
            .iter()
            .enumerate()
            .map(|(i, name)| {
                reserved_name(&mut used, OsString::from(name), i)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(
            names,
            [
                "a (2).png",
                "a.png",
                "a (3).png",
                "A (4).PNG",
                "noext",
                "noext (5)",
                "report.txt",
                "report.txt (7).",
                "report (8).txt "
            ]
        );
    }
}
