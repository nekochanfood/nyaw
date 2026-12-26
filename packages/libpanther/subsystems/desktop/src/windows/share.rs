//! キャプチャーした画像を CPU へリードバックせずにランタイムの GPU へ渡す共有テクスチャー（[`Memory::D3d11`]）。
use super::{Error, Frame, Gpu};
use ::windows::{
    Win32::{
        Foundation::S_OK,
        Graphics::{
            Direct3D11::*,
            Dxgi::{
                Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC},
                DXGI_SHARED_RESOURCE_READ, DXGI_SHARED_RESOURCE_WRITE, IDXGIDevice,
                IDXGIKeyedMutex, IDXGIResource1,
            },
        },
    },
    core::{Interface, PCWSTR},
};
use pixels::{ExternalImage, Memory, PixelFormat};
use std::{
    os::windows::io::{FromRawHandle, OwnedHandle},
    sync::Arc,
};

/// 順に使う共有テクスチャー。どれも同じ大きさ。
// ponytail: 枚数に上限はない。受け取った側が返すまで増えるが、表示中・受け渡し中・書き込み中の3〜4枚で止まる。
pub(super) struct Ring {
    size: (u32, u32),
    targets: Vec<Target>,
}

struct Target {
    texture: ID3D11Texture2D,
    mutex: IDXGIKeyedMutex,
    handle: Arc<OwnedHandle>,
    /// 複製を渡した画像が持つ。複製が残る間は書き換えない。
    lease: Arc<()>,
}

impl Ring {
    /// `gpu` がランタイムの GPU（`adapter`。[`pixels::ImportFormats::gpu`]）でなければ `None`。
    // ponytail: GPU が2つある PC で、キャプチャー元 GPU とランタイム GPU が違えばリードバックする。ランタイム GPU でキャプチャーすれば渡せる。
    pub(super) fn new(gpu: &Gpu, adapter: pixels::GpuId) -> Option<Self> {
        (luid(gpu)? == adapter).then_some(Self {
            size: (0, 0),
            targets: Vec::new(),
        })
    }

    /// `source` の左上から `size` の範囲を空いている共有テクスチャーへコピーする。GPU の完了は待たない（読む側の keyed mutex の
    /// 取得が GPU の上で待つ）。
    pub(super) fn share(
        &mut self,
        gpu: &Gpu,
        source: &ID3D11Texture2D,
        size: (u32, u32),
        format: PixelFormat,
    ) -> Result<Frame, Error> {
        if self.size != size {
            self.size = size;
            self.targets.clear();
        }
        let free = (self.targets.iter()).position(|t| Arc::strong_count(&t.lease) == 1);
        let index = match free {
            Some(index) => index,
            None => {
                self.targets.push(Target::new(&gpu.device, size)?);
                self.targets.len() - 1
            }
        };
        let target = &self.targets[index];
        let (width, height) = size;
        let area = D3D11_BOX {
            right: width,
            bottom: height,
            back: 1,
            ..Default::default()
        };
        unsafe {
            // 読む側は返す前に解放しているため、待たずに取得できる。時間切れと相手のデバイス喪失は失敗ではない値で
            // 返る（`IDXGIKeyedMutex::AcquireSync` は成功とみなす）ので、値を直接見る。
            let acquired = (target.mutex.vtable().AcquireSync)(target.mutex.as_raw(), 0, 0);
            if acquired != S_OK {
                return Err(Error(format!(
                    "the shared texture is still in use: {acquired:?}"
                )));
            }
            gpu.context
                .CopySubresourceRegion(&target.texture, 0, 0, 0, 0, source, 0, Some(&area));
            target.mutex.ReleaseSync(0)?;
            gpu.context.Flush();
        }
        let lease = target.lease.clone();
        let memory = Memory::D3d11(target.handle.clone());
        ExternalImage::new(width, height, format, memory, move || drop(lease))
            .map(Frame::external)
            .ok_or_else(|| Error("the captured image is empty".into()))
    }
}

/// `gpu` のアダプターの LUID。
pub(super) fn luid(gpu: &Gpu) -> Option<pixels::GpuId> {
    let device: IDXGIDevice = gpu.device.cast().ok()?;
    let luid = unsafe { device.GetAdapter().ok()?.GetDesc().ok()? }.AdapterLuid;
    let mut id = [0; 8];
    id[..4].copy_from_slice(&luid.LowPart.to_le_bytes());
    id[4..].copy_from_slice(&luid.HighPart.to_le_bytes());
    Some(id)
}

impl Target {
    fn new(device: &ID3D11Device, (width, height): (u32, u32)) -> Result<Self, Error> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: (D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX | D3D11_RESOURCE_MISC_SHARED_NTHANDLE)
                .0 as u32,
        };
        let mut texture = None;
        unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture))? };
        let texture = texture.ok_or_else(|| Error("no shared texture was created".into()))?;
        let access = DXGI_SHARED_RESOURCE_READ.0 | DXGI_SHARED_RESOURCE_WRITE.0;
        let handle = unsafe {
            (texture.cast::<IDXGIResource1>()?).CreateSharedHandle(None, access, PCWSTR::null())?
        };
        Ok(Self {
            mutex: texture.cast()?,
            texture,
            // SAFETY: 作ったばかりのハンドルで、ほかに持つものはない。
            handle: Arc::new(unsafe { OwnedHandle::from_raw_handle(handle.0) }),
            lease: Arc::new(()),
        })
    }
}
