//! Desktop Duplication API によるモニターの取り込み。
use super::{Error, Frame, Gpu, HMONITOR, ID3D11Texture2D, Interface, Pixels, share::Ring};
use ::windows::Win32::{
    Foundation::{E_ACCESSDENIED, E_INVALIDARG},
    Graphics::Dxgi::{
        Common::{
            DXGI_MODE_ROTATION, DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_ROTATE90,
            DXGI_MODE_ROTATION_ROTATE180, DXGI_MODE_ROTATION_ROTATE270,
            DXGI_MODE_ROTATION_UNSPECIFIED,
        },
        CreateDXGIFactory1, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_NOT_CURRENTLY_AVAILABLE,
        DXGI_ERROR_NOT_FOUND, DXGI_ERROR_SESSION_DISCONNECTED, DXGI_ERROR_WAIT_TIMEOUT,
        DXGI_OUTDUPL_FRAME_INFO, IDXGIFactory1, IDXGIOutput1, IDXGIOutputDuplication,
    },
};
use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// 出力が失効して、開き直した出力の画像をまだ返していないモニター。別のミラーリングからこのモニターへドラッグするときに確認する。
/// 切り離した前のワーカーと新しいミラーリングが同じモニターを同時に持つことがあるので、ミラーリングごとに1つずつ入れる。
static STALE: Mutex<Vec<usize>> = Mutex::new(Vec::new());

/// `monitor` を DXGI で映しているミラーリングが、失効した出力を開き直して最初の画像を返すまでの間にある。
pub(super) fn stale(monitor: HMONITOR) -> bool {
    let key = monitor.0 as usize;
    STALE.lock().is_ok_and(|stale| stale.contains(&key))
}

/// 出力を開けない間に、開き直しを試す間隔。
const RETRY: Duration = Duration::from_millis(100);
/// 開始時に、同じ出力を閉じている途中のミラーリング（モニターの入れ替えや FPS の変更で止めた前のミラーリング）の解放を待つ上限。
const RELEASE_TIMEOUT: Duration = Duration::from_secs(2);
/// 失効した出力を開き直せない状態（表示構成の切り替え途中など）を待つ上限。外されたモニターは待ち続けない。
const LOST_TIMEOUT: Duration = Duration::from_secs(10);

pub(super) struct Duplication {
    monitor: HMONITOR,
    /// 画像を読み戻さずに渡す GPU。
    adapter: Option<pixels::GpuId>,
    /// 失効した出力を開き直せていない間は `None`。
    output: Option<Output>,
    /// 出力が失効した時刻と、次に開き直しを試す時刻。
    lost: Option<(Instant, Instant)>,
    /// 出力が失効してから、開き直した出力の画像をまだ返していない。
    stale: bool,
}

struct Output {
    duplication: IDXGIOutputDuplication,
    gpu: Gpu,
    staging: Option<ID3D11Texture2D>,
    ring: Option<Ring>,
    /// 画像を1枚以上返した。
    delivered: bool,
}

enum OpenError {
    /// 同じモニターがデスクトップに接続されていない。
    Detached,
    Os(::windows::core::Error),
    Other(Error),
}

impl OpenError {
    /// ロック画面や UAC の確認画面（保護されたデスクトップ）、リモート接続の切り替えで開けない。デスクトップに戻れば開ける。
    fn protected(&self) -> bool {
        matches!(self, Self::Os(e) if e.code() == E_ACCESSDENIED || e.code() == DXGI_ERROR_SESSION_DISCONNECTED)
    }

    /// 同じ出力をまだ別のミラーリングが開いている（`E_INVALIDARG`）か、複製の数が上限に達している。
    fn busy(&self) -> bool {
        matches!(self, Self::Os(e) if e.code() == E_INVALIDARG || e.code() == DXGI_ERROR_NOT_CURRENTLY_AVAILABLE)
    }
}

impl From<::windows::core::Error> for OpenError {
    fn from(error: ::windows::core::Error) -> Self {
        Self::Os(error)
    }
}

impl From<OpenError> for Error {
    fn from(error: OpenError) -> Self {
        match error {
            OpenError::Detached => Error("DXGI monitor is no longer attached".into()),
            OpenError::Os(error) => error.into(),
            OpenError::Other(error) => error,
        }
    }
}

impl Duplication {
    /// 保護されたデスクトップの間と、前のミラーリングが同じ出力を解放するまで（[`RELEASE_TIMEOUT`] まで）は、`stop` を確認しながら
    /// 開き直す。
    pub(super) fn open(
        monitor: HMONITOR,
        stop: &AtomicBool,
        adapter: Option<pixels::GpuId>,
    ) -> Result<Self, Error> {
        let started = Instant::now();
        loop {
            match Output::open(monitor, adapter) {
                Ok(output) => {
                    return Ok(Self {
                        monitor,
                        adapter,
                        output: Some(output),
                        lost: None,
                        stale: false,
                    });
                }
                Err(e)
                    if (e.protected() || e.busy() && started.elapsed() < RELEASE_TIMEOUT)
                        && !stop.load(Ordering::Acquire) =>
                {
                    std::thread::sleep(RETRY);
                }
                Err(e) => return Err(e.into()),
            }
        }
    }

    pub(super) fn read(&mut self) -> Result<Option<Frame>, Error> {
        let Some(current) = &mut self.output else {
            return self.reopen();
        };
        let Output {
            duplication: output,
            gpu,
            staging,
            ring,
            delivered,
        } = current;
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource = None;
        // 入力や停止を待たせない。更新がない間もワーカーが定期的に呼ぶ。
        match unsafe { output.AcquireNextFrame(0, &mut info, &mut resource) } {
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
            Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST => return self.lose(),
            result => result?,
        }
        // リードバックに失敗した場合も、取得に成功したフレームは必ず返す。
        let result = (|| {
            if info.LastPresentTime == 0 && *delivered {
                return Ok(None); // カーソルだけの更新
            }
            let resource =
                resource.ok_or_else(|| Error(super::super::failure::INVALID_TEXTURE.into()))?;
            let texture = resource.cast()?;
            gpu.take(&texture, staging, None, ring)
        })();
        match unsafe { output.ReleaseFrame() } {
            Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST => return self.lose(),
            result => result?,
        }
        let mut frame = result?;
        if let Some(frame) = &mut frame {
            *delivered = true;
            rotate(frame, unsafe { output.GetDesc() }.Rotation);
            self.set_stale(false);
        }
        Ok(frame)
    }

    /// 以後はリードバックする。内容が変わらない画面でも次の画像が届くよう、出力を開き直す（次の [`Self::read`]）。
    pub(super) fn stop_sharing(&mut self) {
        self.adapter = None;
        self.output = None;
    }

    /// 出力が失効してから、開き直した出力の画像をまだ返していない（最後に届いた画像が今の画面と違う可能性がある）。
    pub(super) fn lost(&self) -> bool {
        self.stale
    }

    fn set_stale(&mut self, stale: bool) {
        if self.stale == stale {
            return;
        }
        self.stale = stale;
        let key = self.monitor.0 as usize;
        let Ok(mut list) = STALE.lock() else {
            return;
        };
        if stale {
            list.push(key);
        } else if let Some(i) = list.iter().position(|&k| k == key) {
            list.swap_remove(i);
        }
    }

    /// 表示モードの変更や保護されたデスクトップへの切り替えで失効した出力を解放し、同じモニターを探し直す。
    fn lose(&mut self) -> Result<Option<Frame>, Error> {
        self.output = None;
        self.set_stale(true);
        let now = Instant::now();
        self.lost = Some((now, now));
        self.reopen()
    }

    /// 開き直せない間は画像を返さずに戻り、ワーカーが停止要求を確認できるようにする。
    fn reopen(&mut self) -> Result<Option<Frame>, Error> {
        let now = Instant::now();
        let (since, next) = self.lost.get_or_insert((now, now));
        if now < *next {
            return Ok(None);
        }
        match Output::open(self.monitor, self.adapter) {
            Ok(output) => {
                self.output = Some(output);
                self.lost = None;
            }
            Err(e) if e.protected() => *next = now + RETRY,
            Err(_) if now.duration_since(*since) < LOST_TIMEOUT => *next = now + RETRY,
            Err(e) => return Err(e.into()),
        }
        Ok(None)
    }
}

impl Drop for Duplication {
    fn drop(&mut self) {
        self.set_stale(false);
    }
}

impl Output {
    fn open(monitor: HMONITOR, adapter_id: Option<pixels::GpuId>) -> Result<Self, OpenError> {
        // 出力を持つアダプター上で装置を作る。既定の GPU に接続されていないモニターも対象にする。
        let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1()? };
        for i in 0.. {
            let adapter = match unsafe { factory.EnumAdapters1(i) } {
                Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                result => result?,
            };
            for j in 0.. {
                let output = match unsafe { adapter.EnumOutputs(j) } {
                    Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                    result => result?,
                };
                let desc = unsafe { output.GetDesc()? };
                if !desc.AttachedToDesktop.as_bool() || desc.Monitor != monitor {
                    continue;
                }
                let gpu = Gpu::new(Some(&adapter)).map_err(OpenError::Other)?;
                let output: IDXGIOutput1 = output.cast()?;
                let duplication = unsafe { output.DuplicateOutput(&gpu.device)? };
                // 回転した画面はリードバックして向きを合わせる（[`rotate`]）。回転が変わると出力が失効し、開き直す。
                let upright = matches!(
                    unsafe { duplication.GetDesc() }.Rotation,
                    DXGI_MODE_ROTATION_UNSPECIFIED | DXGI_MODE_ROTATION_IDENTITY
                );
                let ring = (adapter_id.filter(|_| upright)).and_then(|id| Ring::new(&gpu, id));
                return Ok(Self {
                    duplication,
                    gpu,
                    staging: None,
                    ring,
                    delivered: false,
                });
            }
        }
        Err(OpenError::Detached)
    }
}

/// Desktop Duplication の画像は回転前の寸法で届く。デスクトップ上の座標に合わせる。
fn rotate(frame: &mut Frame, rotation: DXGI_MODE_ROTATION) {
    let Pixels::Rgba(data) = &mut frame.pixels else {
        return;
    };
    let pixels = data.as_chunks_mut::<4>().0;
    match rotation {
        DXGI_MODE_ROTATION_ROTATE180 => pixels.reverse(),
        DXGI_MODE_ROTATION_ROTATE90 | DXGI_MODE_ROTATION_ROTATE270 => {
            let (w, h) = (frame.width as usize, frame.height as usize);
            let mut rotated = vec![0; pixels.len() * 4];
            let dest = rotated.as_chunks_mut::<4>().0;
            for (y, row) in pixels.chunks_exact(w).enumerate() {
                for (x, pixel) in row.iter().enumerate() {
                    let i = if rotation == DXGI_MODE_ROTATION_ROTATE90 {
                        x * h + (h - 1 - y)
                    } else {
                        (w - 1 - x) * h + y
                    };
                    dest[i] = *pixel;
                }
            }
            std::mem::swap(&mut frame.width, &mut frame.height);
            *data = rotated;
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotates_pixels_and_dimensions_to_desktop_coordinates() {
        for (angle, size, expected) in [
            (DXGI_MODE_ROTATION_IDENTITY, (3, 2), [1, 2, 3, 4, 5, 6]),
            (DXGI_MODE_ROTATION_ROTATE90, (2, 3), [4, 1, 5, 2, 6, 3]),
            (DXGI_MODE_ROTATION_ROTATE180, (3, 2), [6, 5, 4, 3, 2, 1]),
            (DXGI_MODE_ROTATION_ROTATE270, (2, 3), [3, 6, 2, 5, 1, 4]),
        ] {
            let mut frame =
                Frame::new(3, 2, (1..=6).flat_map(|n| [n, 0, 0, 255]).collect()).unwrap();
            rotate(&mut frame, angle);
            assert_eq!((frame.width, frame.height), size);
            assert_eq!(
                frame.rgba().unwrap(),
                expected.map(|n| [n, 0, 0, 255]).as_flattened()
            );
        }
    }
}
