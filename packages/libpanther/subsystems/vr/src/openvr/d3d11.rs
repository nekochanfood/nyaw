//! オーバーレイの画像を D3D11 のテクスチャーで SteamVR へ転送する（Windows）。
//!
//! Vulkan のイメージで渡すと、SteamVR 2.19 は縮小版付きの共有テクスチャーをこちらの Vulkan デバイスに取り込んで画像をコピーする。
//! Intel のドライバーでは、大きさによって（448x448 など）このコピーが壊れてデバイスが失われ、以後どのオーバーレイも
//! 更新できなくなる。D3D11 で渡せばインポートが起きない。

use std::collections::HashMap;
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::sync::{Arc, Weak};

use windows::Win32::Foundation::{HANDLE, HMODULE, S_OK};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_DRIVER_TYPE_WARP,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_SHADER_RESOURCE, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11CreateDevice, ID3D11Device, ID3D11Device1,
    ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter, IDXGIDevice, IDXGIFactory1, IDXGIKeyedMutex,
};
use windows::core::Interface;

use super::{check, f, sys};
use crate::{ExternalImage, ImportFormats, Memory, VrError};

struct Picture {
    size: (u32, u32),
    /// ピクセルを書き込んだテクスチャー。共有テクスチャーを渡した場合は `None`。
    texture: Option<ID3D11Texture2D>,
    /// 透明度の無い形式の画像を渡した（SteamVR は透明度を見ない）。
    opaque: bool,
}

/// このデバイスで開いた共有テクスチャー（[`Memory::D3d11`]）。
struct Shared {
    /// 書き込み元のハンドル。書き込み元が破棄したら、こちらも解放する。
    handle: Weak<OwnedHandle>,
    texture: ID3D11Texture2D,
    mutex: IDXGIKeyedMutex,
}

pub(super) struct Pictures {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    pictures: HashMap<u64, Picture>,
    /// 書き込み元が数枚を順に使うため、一度開いたものを再利用する。
    shared: Vec<Shared>,
}

impl Pictures {
    pub(super) fn new(system: &sys::VR_IVRSystem_FnTable) -> Result<Self, VrError> {
        let (device, context) =
            create_device(system).ok_or_else(|| VrError::Runtime("D3D11: no device".into()))?;
        Ok(Self {
            device,
            context,
            pictures: HashMap::new(),
            shared: Vec::new(),
        })
    }

    /// 最後に転送した画像の大きさ。
    pub(super) fn size(&self, id: u64) -> Option<(u32, u32)> {
        self.pictures.get(&id).map(|p| p.size)
    }

    /// 破棄したオーバーレイの画像を解放する。
    pub(super) fn remove(&mut self, id: u64) {
        self.pictures.remove(&id);
    }

    pub(super) fn clear(&mut self) {
        self.pictures.clear();
        self.shared.clear();
    }

    /// 書き込み元が破棄した共有テクスチャーを解放する。
    pub(super) fn collect(&mut self) {
        self.shared.retain(|s| s.handle.strong_count() > 0);
    }

    /// 同じ GPU の D3D11 共有テクスチャーだけを受け取れる。
    pub(super) fn import_formats(&self) -> Option<ImportFormats> {
        let device: IDXGIDevice = self.device.cast().ok()?;
        let luid = unsafe { device.GetAdapter().ok()?.GetDesc().ok()? }.AdapterLuid;
        let mut gpu = [0; 8];
        gpu[..4].copy_from_slice(&luid.LowPart.to_le_bytes());
        gpu[4..].copy_from_slice(&luid.HighPart.to_le_bytes());
        Some(ImportFormats {
            gpu: Some(gpu),
            ..Default::default()
        })
    }

    /// `rgba`（行間パディングなし）をオーバーレイの画像にする。SteamVR は `SetOverlayTexture` の中で、このデバイスの
    /// コンテキストにコピー命令をエンキューする。命令は順に実行されるため、同じテクスチャーを次の画像にも再利用できる。
    pub(super) fn submit(
        &mut self,
        overlay: &sys::VR_IVROverlay_FnTable,
        id: u64,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), VrError> {
        let size = (width, height);
        let texture = match self.pictures.get(&id) {
            Some(Picture {
                size: s,
                texture: Some(texture),
                ..
            }) if *s == size => texture.clone(),
            _ => self.create(size)?,
        };
        unsafe {
            self.context
                .UpdateSubresource(&texture, 0, None, rgba.as_ptr().cast(), width * 4, 0);
        }
        self.set_texture(overlay, id, &texture, false)?;
        // エンキューした命令を、次の画像を待たずに GPU へ送る（完了は待たない）。
        unsafe { self.context.Flush() };
        let picture = Picture {
            size,
            texture: Some(texture),
            opaque: false,
        };
        self.pictures.insert(id, picture);
        Ok(())
    }

    /// UI や画面キャプチャーの共有テクスチャーを、コピーせずにそのままオーバーレイの画像にする。書いた側の GPU の処理完了は、keyed mutex で
    /// GPU 上で待つ。SteamVR のコピー命令は `SetOverlayTexture` の中でエンキューされるため、戻ったら解放してよい。
    pub(super) fn submit_external(
        &mut self,
        overlay: &sys::VR_IVROverlay_FnTable,
        id: u64,
        image: &ExternalImage,
    ) -> Result<(), VrError> {
        /// 書いた側が解放するのを待つ上限。
        const TIMEOUT_MS: u32 = 1000;
        let Memory::D3d11(handle) = image.memory() else {
            return Err(VrError::Runtime(format!("cannot import {image:?}")));
        };
        let known =
            (self.shared.iter()).position(|s| std::ptr::eq(s.handle.as_ptr(), Arc::as_ptr(handle)));
        let index = match known {
            Some(index) => index,
            None => {
                self.shared.push(self.open(handle)?);
                self.shared.len() - 1
            }
        };
        let Shared { texture, mutex, .. } = &self.shared[index];
        // 時間切れと、相手のデバイスの喪失は、失敗ではない値で返る（`IDXGIKeyedMutex::AcquireSync` は成功とみなす）ので、
        // 値を直接見る。
        let acquired = unsafe { (mutex.vtable().AcquireSync)(mutex.as_raw(), 0, TIMEOUT_MS) };
        if acquired != S_OK {
            return Err(VrError::Runtime(format!("AcquireSync: {acquired:?}")));
        }
        let opaque = image.format().opaque();
        let sent = self.set_texture(overlay, id, texture, opaque);
        let released = unsafe { mutex.ReleaseSync(0) };
        // 書き込み元は、画像が返ったらすぐにこのテクスチャーを取得する。
        unsafe { self.context.Flush() };
        sent?;
        released.map_err(|e| VrError::Runtime(format!("ReleaseSync: {e}")))?;
        let picture = Picture {
            size: (image.width(), image.height()),
            texture: None,
            opaque,
        };
        self.pictures.insert(id, picture);
        Ok(())
    }

    fn set_texture(
        &self,
        overlay: &sys::VR_IVROverlay_FnTable,
        id: u64,
        texture: &ID3D11Texture2D,
        opaque: bool,
    ) -> Result<(), VrError> {
        if self.pictures.get(&id).is_some_and(|p| p.opaque) != opaque {
            let flag = sys::VROverlayFlags_IgnoreTextureAlpha;
            check("SetOverlayFlag", unsafe {
                f(overlay.SetOverlayFlag)(id, flag, opaque)
            })?;
        }
        let mut data = sys::Texture_t {
            handle: texture.as_raw(),
            eType: sys::ETextureType_TextureType_DirectX,
            eColorSpace: sys::EColorSpace_ColorSpace_Auto,
        };
        check("SetOverlayTexture", unsafe {
            f(overlay.SetOverlayTexture)(id, &mut data)
        })
    }

    fn open(&self, handle: &Arc<OwnedHandle>) -> Result<Shared, VrError> {
        let open = || -> windows::core::Result<_> {
            let device: ID3D11Device1 = self.device.cast()?;
            let texture: ID3D11Texture2D =
                unsafe { device.OpenSharedResource1(HANDLE(handle.as_raw_handle()))? };
            Ok(Shared {
                handle: Arc::downgrade(handle),
                mutex: texture.cast()?,
                texture,
            })
        };
        open().map_err(|e| VrError::Runtime(format!("OpenSharedResource1: {e}")))
    }

    fn create(&self, (width, height): (u32, u32)) -> Result<ID3D11Texture2D, VrError> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..Default::default()
        };
        let mut texture = None;
        unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut texture)) }
            .map_err(|e| VrError::Runtime(format!("CreateTexture2D: {e}")))?;
        texture.ok_or_else(|| VrError::Runtime("CreateTexture2D: no texture".into()))
    }
}

/// SteamVR が使う GPU（`GetDXGIOutputInfo`）にデバイスを作る。分からなければ既定の GPU、それも無ければ WARP。
pub(super) fn create_device(
    system: &sys::VR_IVRSystem_FnTable,
) -> Option<(ID3D11Device, ID3D11DeviceContext)> {
    let mut index = -1i32;
    unsafe { f(system.GetDXGIOutputInfo)(&mut index) };
    let adapter: Option<IDXGIAdapter> = u32::try_from(index).ok().and_then(|i| {
        let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
        unsafe { factory.EnumAdapters1(i) }.ok()?.cast().ok()
    });
    let create = |adapter: Option<&IDXGIAdapter>, driver: D3D_DRIVER_TYPE| {
        let (mut device, mut context) = (None, None);
        unsafe {
            D3D11CreateDevice(
                adapter,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        }
        .ok()?;
        Some((device?, context?))
    };
    // アダプターを渡すときは、種類を UNKNOWN にする（HARDWARE と組むと失敗する）。
    (adapter.as_ref())
        .and_then(|a| create(Some(a), D3D_DRIVER_TYPE_UNKNOWN))
        .or_else(|| create(None, D3D_DRIVER_TYPE_HARDWARE))
        .or_else(|| create(None, D3D_DRIVER_TYPE_WARP))
}
