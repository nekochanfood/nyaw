//! Desktop Duplication API によるモニターの取り込み。
use super::{Error, Frame, Gpu, HMONITOR, ID3D11Texture2D, Interface, Pixels};
use ::windows::Win32::Graphics::Dxgi::{
    Common::{
        DXGI_MODE_ROTATION, DXGI_MODE_ROTATION_ROTATE90, DXGI_MODE_ROTATION_ROTATE180,
        DXGI_MODE_ROTATION_ROTATE270,
    },
    CreateDXGIFactory1, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_NOT_FOUND, DXGI_ERROR_WAIT_TIMEOUT,
    DXGI_OUTDUPL_FRAME_INFO, IDXGIFactory1, IDXGIOutput1, IDXGIOutputDuplication,
};

pub(super) struct Duplication {
    monitor: HMONITOR,
    output: Option<IDXGIOutputDuplication>,
    gpu: Gpu,
    staging: Option<ID3D11Texture2D>,
}

impl Duplication {
    pub(super) fn open(monitor: HMONITOR) -> Result<Self, Error> {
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
                let gpu = Gpu::new(Some(&adapter))?;
                let output: IDXGIOutput1 = output.cast()?;
                let output = unsafe { output.DuplicateOutput(&gpu.device)? };
                return Ok(Self {
                    monitor,
                    output: Some(output),
                    gpu,
                    staging: None,
                });
            }
        }
        Err(Error("DXGI monitor is no longer attached".into()))
    }

    pub(super) fn read(&mut self) -> Result<Option<Frame>, Error> {
        let output = self.output.as_ref().unwrap();
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource = None;
        // 入力や停止を待たせない。更新がない間もワーカーが定期的に呼ぶ。
        match unsafe { output.AcquireNextFrame(0, &mut info, &mut resource) } {
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
            Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST => return self.reopen(),
            result => result?,
        }
        // 読み戻しに失敗した場合も、取得に成功したフレームは必ず返す。
        let result = (|| {
            if info.LastPresentTime == 0 && self.staging.is_some() {
                return Ok(None); // カーソルだけの更新
            }
            let resource =
                resource.ok_or_else(|| Error(super::super::failure::INVALID_TEXTURE.into()))?;
            let texture = resource.cast()?;
            self.gpu.read(&texture, &mut self.staging, None)
        })();
        match unsafe { output.ReleaseFrame() } {
            Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST => return self.reopen(),
            result => result?,
        }
        let mut frame = result?;
        if let Some(frame) = &mut frame {
            rotate(frame, unsafe { output.GetDesc() }.Rotation);
        }
        Ok(frame)
    }

    fn reopen(&mut self) -> Result<Option<Frame>, Error> {
        // 表示モード変更などで失効した出力を解放してから、同じモニターを探し直す。
        self.output = None;
        *self = Self::open(self.monitor)?;
        Ok(None)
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
    use ::windows::Win32::Graphics::Dxgi::Common::DXGI_MODE_ROTATION_IDENTITY;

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
