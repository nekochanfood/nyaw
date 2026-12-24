//! オーバーレイの絵を D3D11 のテクスチャで SteamVR へ渡す（Windows）。
//!
//! Vulkan のイメージで渡すと、SteamVR 2.19 は縮小版付きの共有テクスチャをこちらの Vulkan デバイスに取り込んで絵を写す。
//! Intel のドライバーでは、大きさによって（448x448 など）この写しが壊れてデバイスが失われ、以後どのオーバーレイも
//! 更新できなくなる。D3D11 で渡せば取り込みが起きない。

use std::collections::HashMap;

use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_DRIVER_TYPE_WARP,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_SHADER_RESOURCE, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory1};
use windows::core::Interface;

use super::{check, f, sys};
use crate::VrError;

struct Picture {
    size: (u32, u32),
    texture: ID3D11Texture2D,
}

pub(super) struct Pictures {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    pictures: HashMap<u64, Picture>,
}

impl Pictures {
    pub(super) fn new(system: &sys::VR_IVRSystem_FnTable) -> Result<Self, VrError> {
        let (device, context) =
            create_device(system).ok_or_else(|| VrError::Runtime("D3D11: no device".into()))?;
        Ok(Self {
            device,
            context,
            pictures: HashMap::new(),
        })
    }

    /// 最後に渡した絵の大きさ。
    pub(super) fn size(&self, id: u64) -> Option<(u32, u32)> {
        self.pictures.get(&id).map(|p| p.size)
    }

    /// 破棄したオーバーレイの絵を手放す。
    pub(super) fn remove(&mut self, id: u64) {
        self.pictures.remove(&id);
    }

    pub(super) fn clear(&mut self) {
        self.pictures.clear();
    }

    /// `rgba`（行間パディングなし）をオーバーレイの絵にする。SteamVR は `SetOverlayTexture` の中で、このデバイスの
    /// コンテキストに写す命令を積む。命令は順に実行されるので、同じテクスチャを次の絵にも使える。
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
            Some(p) if p.size == size => p.texture.clone(),
            _ => self.create(size)?,
        };
        unsafe {
            self.context
                .UpdateSubresource(&texture, 0, None, rgba.as_ptr().cast(), width * 4, 0);
        }
        let mut data = sys::Texture_t {
            handle: texture.as_raw(),
            eType: sys::ETextureType_TextureType_DirectX,
            eColorSpace: sys::EColorSpace_ColorSpace_Auto,
        };
        check("SetOverlayTexture", unsafe {
            f(overlay.SetOverlayTexture)(id, &mut data)
        })?;
        // 積んだ命令を、次の絵を待たずに GPU へ送る（完了は待たない）。
        unsafe { self.context.Flush() };
        self.pictures.insert(id, Picture { size, texture });
        Ok(())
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
