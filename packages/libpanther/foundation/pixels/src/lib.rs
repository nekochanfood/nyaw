//! 表示サーバーや UI の描画が GPU・共有メモリーに書き込んだ画像を、CPU で並べ替えずに GPU へ取り込むための型。
//! 画面をキャプチャーする側（`desktop`）・UI を描画する側（`rendering`）と、VR ランタイムへ転送する側（`vr`）が受け渡す。アイコンとマウスカーソルの画像の型も持つ。

use std::{
    fmt,
    sync::{Arc, Mutex},
};

/// アイコンの画像（RGBA、ストレートアルファ）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Icon {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
}

/// OS のマウスカーソル。映像には含めず、上位層がポインターの代わりに描画する。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    pub image: Icon,
    /// 指している点（画像の左上からのピクセル座標）。
    pub hotspot: (u32, u32),
}

/// 外部の画像のピクセル並び。名前はメモリー上のバイト順（DRM の fourcc とは逆順になる）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PixelFormat {
    /// B, G, R, A（`DRM_FORMAT_ARGB8888`）。
    Bgra,
    /// B, G, R, 未使用（`DRM_FORMAT_XRGB8888`）。不透明として扱う。
    Bgrx,
    /// R, G, B, A（`DRM_FORMAT_ABGR8888`）。
    Rgba,
    /// R, G, B, 未使用（`DRM_FORMAT_XBGR8888`）。不透明として扱う。
    Rgbx,
}

impl PixelFormat {
    pub const ALL: [PixelFormat; 4] = [Self::Bgra, Self::Bgrx, Self::Rgba, Self::Rgbx];

    /// DRM の fourcc（`drm_fourcc.h`）。
    pub const fn fourcc(self) -> u32 {
        const fn code(s: &[u8; 4]) -> u32 {
            u32::from_le_bytes(*s)
        }
        match self {
            Self::Bgra => code(b"AR24"),
            Self::Bgrx => code(b"XR24"),
            Self::Rgba => code(b"AB24"),
            Self::Rgbx => code(b"XB24"),
        }
    }

    pub fn from_fourcc(fourcc: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.fourcc() == fourcc)
    }

    /// 4バイト目を透明度として使わない。
    pub const fn opaque(self) -> bool {
        matches!(self, Self::Bgrx | Self::Rgbx)
    }

    /// B と R が入れ替わっている（RGBA へ並べ替えが要る）。
    pub const fn bgr(self) -> bool {
        matches!(self, Self::Bgra | Self::Bgrx)
    }
}

/// 外部画像の配置先。
pub enum Memory {
    /// DMA-BUF（単一プレーン）。`fd` はこの値が所有する。
    #[cfg(target_os = "linux")]
    DmaBuf {
        fd: std::os::fd::OwnedFd,
        /// DRM の修飾子（タイリングや圧縮の種類）。
        modifier: u64,
        offset: u32,
        stride: u32,
    },
    /// 別の Vulkan デバイスが描画したイメージのメモリー（`OPAQUE_FD`）。同じ GPU の同じドライバー（[`ImportFormats::gpu`]）だけが
    /// 開ける。作り方が同じイメージに結び付ける: 2D、縮小版なし、`OPTIMAL`、用途は `TRANSFER_DST | SAMPLED`、専用の割り当て。
    /// 受け渡しは `QUEUE_FAMILY_EXTERNAL` との所有権の移動で行い、レイアウトは常に `GENERAL` とする。
    /// 書く側は数枚を順に使い、同じイメージには同じ `fd` を渡す。
    #[cfg(target_os = "linux")]
    OpaqueFd {
        fd: Arc<std::os::fd::OwnedFd>,
        /// 書き込み側が割り当てたサイズと、メモリー種別の番号（読み取り側も同じ値で取り込む）。
        size: u64,
        memory_type: u32,
        /// 書き込み側の GPU 処理が完了した際にシグナルとなるフェンス（`SYNC_FD`）。なければ完了済み。
        ready: Option<std::os::fd::OwnedFd>,
    },
    /// CPU から読める共有メモリー（XSHM、`wl_shm`、PipeWire の `memfd`）。
    Host(HostMemory),
    /// D3D11 の共有テクスチャー（NT ハンドル、keyed mutex 付き）。書き込み側も読み取り側もキー0で取得し、キー0で解放する。
    /// 書き込み側は複数枚を順に再利用し、同じテクスチャーには同じハンドルを渡す。
    #[cfg(windows)]
    D3d11(Arc<std::os::windows::io::OwnedHandle>),
}

/// 共有メモリー上の画像の位置。先頭と長さは [`ImportFormats::host_alignment`] の倍数に整列していれば GPU へ取り込める。
pub struct HostMemory {
    ptr: *const u8,
    len: usize,
    offset: usize,
    stride: u32,
}

// SAFETY: 指す先は、この値を持つ画像が返却されるまで読み出しのみで、内容が変わらない（[`HostMemory::new`]）。
unsafe impl Send for HostMemory {}
unsafe impl Sync for HostMemory {}

impl HostMemory {
    /// `ptr` から `len` バイトの共有メモリー。画像は `ptr + offset` から始まり、1行は `stride` バイトである。
    ///
    /// # Safety
    ///
    /// `ptr` から `len` バイトは、この値を渡した [`ExternalImage`] が `release` を呼び終えるまで読み出し可能で、
    /// 内容が書き換えられないこと。
    pub unsafe fn new(ptr: *const u8, len: usize, offset: usize, stride: u32) -> Self {
        Self {
            ptr,
            len,
            offset,
            stride,
        }
    }

    pub fn ptr(&self) -> *const u8 {
        self.ptr
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn offset(&self) -> usize {
        self.offset
    }

    pub fn stride(&self) -> u32 {
        self.stride
    }

    /// `width`×`height` の画像が占める、先頭ピクセルからのバイト数。範囲に収まらなければ `None`。
    /// 最後の行は、行間の余りが無くてもよい。
    fn extent(&self, width: u32, height: u32) -> Option<usize> {
        let row = (width as usize).checked_mul(4)?;
        let stride = self.stride as usize;
        let extent = stride
            .checked_mul((height as usize).checked_sub(1)?)?
            .checked_add(row)?;
        let fits = row > 0 && stride >= row && self.offset.checked_add(extent)? <= self.len;
        fits.then_some(extent)
    }
}

/// 外部の画像。画像を読み終えるまで書き込み元へ返却しないため、ランタイムは GPU の読み出しが終わるまで
/// この値を保持する。破棄すると返却する（[`Self::new`] の `release`）。
pub struct ExternalImage {
    width: u32,
    height: u32,
    format: PixelFormat,
    memory: Memory,
    release: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl ExternalImage {
    /// 破棄時に `release` を呼ぶ（書き込み元へバッファーを返す）。画像が共有メモリーの範囲に収まらなければ、
    /// 直ちに `release` を呼んで `None` を返す。
    pub fn new(
        width: u32,
        height: u32,
        format: PixelFormat,
        memory: Memory,
        release: impl FnOnce() + Send + 'static,
    ) -> Option<Self> {
        let image = Self {
            width,
            height,
            format,
            memory,
            release: Mutex::new(Some(Box::new(release))),
        };
        let fits = match &image.memory {
            Memory::Host(host) => host.extent(width, height).is_some(),
            #[cfg(windows)]
            Memory::D3d11(_) => true,
            #[cfg(target_os = "linux")]
            Memory::DmaBuf { .. } | Memory::OpaqueFd { .. } => true,
        };
        fits.then_some(image)
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn format(&self) -> PixelFormat {
        self.format
    }

    pub fn memory(&self) -> &Memory {
        &self.memory
    }

    /// 読み終えた後も持ち続けてよい（書き込み元が、返ってくるのを待たない）。
    pub fn keepable(&self) -> bool {
        #[cfg(windows)]
        {
            matches!(self.memory, Memory::D3d11(_))
        }
        #[cfg(target_os = "linux")]
        {
            matches!(self.memory, Memory::OpaqueFd { .. })
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            false
        }
    }

    /// 共有メモリーであれば、先頭ピクセルから末尾ピクセルまでのバイト列（行間を含む）と、1行のバイト数。
    /// GPU 上にある画像（それ以外）は CPU から読まない。
    pub fn host_bytes(&self) -> Option<(&[u8], usize)> {
        match &self.memory {
            Memory::Host(host) => {
                let extent = host.extent(self.width, self.height)?;
                // SAFETY: 範囲は `extent` で確認済みであり、`release` まで読み出し可能である（`HostMemory::new`）。
                let bytes =
                    unsafe { std::slice::from_raw_parts(host.ptr.add(host.offset), extent) };
                Some((bytes, host.stride as usize))
            }
            #[cfg(target_os = "linux")]
            Memory::DmaBuf { .. } | Memory::OpaqueFd { .. } => None,
            #[cfg(windows)]
            Memory::D3d11(_) => None,
        }
    }
}

impl Drop for ExternalImage {
    fn drop(&mut self) {
        // 破棄時の解放は、ロックが poison されていても行う（返却されなければ、書き込み元のバッファーが枯渇する）。
        let release = self.release.get_mut().unwrap_or_else(|e| e.into_inner());
        if let Some(release) = release.take() {
            release();
        }
    }
}

impl fmt::Debug for ExternalImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self.memory {
            Memory::Host(_) => "host",
            #[cfg(windows)]
            Memory::D3d11(_) => "d3d11",
            #[cfg(target_os = "linux")]
            Memory::DmaBuf { .. } => "dmabuf",
            #[cfg(target_os = "linux")]
            Memory::OpaqueFd { .. } => "opaque_fd",
        };
        f.debug_struct("ExternalImage")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("format", &self.format)
            .field("memory", &kind)
            .finish()
    }
}

/// 同じ画像（同じバッファー）かどうかのみを比較する。
impl PartialEq for ExternalImage {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}
impl Eq for ExternalImage {}

/// GPU とドライバーの識別子。Windows はアダプターの LUID、ほかは Vulkan の `deviceUUID` と `driverUUID` をつなげたもの。
#[cfg(windows)]
pub type GpuId = [u8; 8];
#[cfg(not(windows))]
pub type GpuId = [u8; 32];

/// GPU が取り込める外部の画像（`vr::VrBackend::import_formats`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportFormats {
    /// 取り込める DMA-BUF のピクセル並びと、それぞれの修飾子。
    pub dmabuf: Vec<(PixelFormat, Vec<u64>)>,
    /// 共有メモリーを取り込める場合、その先頭と長さの境界（バイト）。
    pub host_alignment: Option<usize>,
    /// 別のデバイスが描画した画像（Windows は `Memory::D3d11`、Linux は `Memory::OpaqueFd`）を取り込める場合、その GPU。
    /// 別の GPU の画像は取り込めない。
    pub gpu: Option<GpuId>,
}

impl ImportFormats {
    pub fn modifiers(&self, format: PixelFormat) -> &[u64] {
        self.dmabuf
            .iter()
            .find(|(f, _)| *f == format)
            .map_or(&[], |(_, m)| m)
    }

    /// `ptr`・`len` の共有メモリーを取り込めるか。
    pub fn host(&self, ptr: *const u8, len: usize) -> bool {
        self.host_alignment
            .is_some_and(|a| a > 0 && (ptr as usize).is_multiple_of(a) && len.is_multiple_of(a))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    #[test]
    fn fourcc_round_trips_and_marks_padding_as_opaque() {
        assert_eq!(PixelFormat::Bgrx.fourcc(), 0x3432_5258);
        for f in PixelFormat::ALL {
            assert_eq!(PixelFormat::from_fourcc(f.fourcc()), Some(f));
        }
        assert!(PixelFormat::Bgrx.opaque() && !PixelFormat::Bgra.opaque());
        assert!(PixelFormat::Bgra.bgr() && !PixelFormat::Rgbx.bgr());
    }

    /// `data` の `offset` から始まる、1行 `stride` バイトの画像。返却時に `returned` を立てる。
    fn image(
        data: &'static [u8],
        size: (u32, u32),
        offset: usize,
        stride: u32,
        returned: &Arc<AtomicBool>,
    ) -> Option<ExternalImage> {
        // SAFETY: `data` は書き換えず、プロセスの終了まで有効である。
        let memory = unsafe { HostMemory::new(data.as_ptr(), data.len(), offset, stride) };
        let flag = returned.clone();
        ExternalImage::new(
            size.0,
            size.1,
            PixelFormat::Bgra,
            Memory::Host(memory),
            move || assert!(!flag.swap(true, Ordering::AcqRel)),
        )
    }

    const DATA: &[u8] = &[1, 2, 3, 4, 5, 6, 7, 8];

    /// ロックが poison されていても、破棄時にバッファーを返却する。
    #[test]
    fn dropping_releases_even_when_the_lock_is_poisoned() {
        let returned = Arc::new(AtomicBool::new(false));
        let image = image(DATA, (1, 2), 0, 4, &returned).unwrap();
        let guard = image.release.lock().unwrap();
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _held = guard;
            panic!("poison the release lock");
        }));
        drop(image);
        assert!(returned.load(Ordering::Acquire));
    }

    #[test]
    fn dropping_the_image_returns_the_buffer_once() {
        let returned = Arc::new(AtomicBool::new(false));
        let image = Arc::new(image(DATA, (1, 2), 0, 4, &returned).unwrap());
        assert_eq!(image.host_bytes().unwrap(), (DATA, 4));
        let held = image.clone();
        drop(image);
        assert!(!returned.load(Ordering::Acquire));
        drop(held);
        assert!(returned.load(Ordering::Acquire));
    }

    /// 画像は共有メモリーの範囲に収まること。最後の行は行間の余りが無くてもよく、収まらない画像は直ちに返却する。
    #[test]
    fn an_image_outside_its_shared_memory_is_returned_at_once() {
        let fits = Arc::new(AtomicBool::new(false));
        let short = image(DATA, (1, 2), 0, 4, &fits).unwrap();
        assert_eq!(short.host_bytes().unwrap().0.len(), 8);
        // 1行6バイトのうちピクセルは4バイトで、最後の行の余り2バイトは範囲外でよい。
        let padded = image(&[0; 10], (1, 2), 0, 6, &Arc::default()).unwrap();
        assert_eq!(padded.host_bytes().unwrap().0.len(), 10);
        for (size, offset, stride) in [
            ((1, 2), 1, 4),
            ((1, 3), 0, 4),
            ((2, 2), 0, 4),
            ((1, 0), 0, 4),
            ((0, 1), 0, 4),
            ((1, 2), usize::MAX, 4),
        ] {
            let returned = Arc::new(AtomicBool::new(false));
            assert!(image(DATA, size, offset, stride, &returned).is_none());
            assert!(
                returned.load(Ordering::Acquire),
                "{size:?} {offset} {stride}"
            );
        }
    }

    #[test]
    fn host_memory_must_be_aligned_to_import() {
        let formats = ImportFormats {
            host_alignment: Some(4096),
            ..Default::default()
        };
        assert!(formats.host(4096 as *const u8, 8192));
        assert!(!formats.host(4100 as *const u8, 8192));
        assert!(!formats.host(4096 as *const u8, 100));
        assert!(!ImportFormats::default().host(4096 as *const u8, 4096));
    }
}
