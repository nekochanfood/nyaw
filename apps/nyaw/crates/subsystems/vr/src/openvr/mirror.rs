//! SteamVR が合成した片目の絵を読む（Windows。`IVRCompositor::GetMirrorTextureD3D11`）。自分の D3D11 のデバイスに
//! 共有の絵を受け取り、読み出し用のテクスチャへ写して CPU で読む。

use std::ffi::c_void;

use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Resource, ID3D11ShaderResourceView,
    ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM_SRGB, DXGI_FORMAT_R8G8B8A8_UNORM,
    DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
};
use windows::core::Interface;

use super::{f, sys};
use crate::MirrorImage;

/// 読む絵の大きさの上限（画素。壊れた大きさで大きな領域を取らないため）。
const MAX_SIDE: u32 = 8192;

pub(super) struct Mirror {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
}

impl Mirror {
    pub(super) fn new() -> Result<Self, String> {
        let (mut device, mut context) = (None, None);
        let create = |driver, device: &mut _, context: &mut _| unsafe {
            D3D11CreateDevice(
                None,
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
        create(D3D_DRIVER_TYPE_HARDWARE, &mut device, &mut context)
            .or_else(|_| create(D3D_DRIVER_TYPE_WARP, &mut device, &mut context))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            device: device.ok_or("D3D11 device missing")?,
            context: context.ok_or("D3D11 context missing")?,
        })
    }

    /// 目 `eye` の合成の絵を読む。
    pub(super) fn read(
        &mut self,
        compositor: &sys::VR_IVRCompositor_FnTable,
        eye: sys::EVREye,
    ) -> Result<MirrorImage, String> {
        let mut view: *mut c_void = std::ptr::null_mut();
        let err =
            unsafe { f(compositor.GetMirrorTextureD3D11)(eye, self.device.as_raw(), &mut view) };
        if err != sys::EVRCompositorError_VRCompositorError_None || view.is_null() {
            return Err(format!("GetMirrorTextureD3D11 failed ({err})"));
        }
        // 受け取った絵は、読み終えたら（失敗しても）必ず返す。
        let result = unsafe { self.copy(view, eye) };
        unsafe { f(compositor.ReleaseMirrorTextureD3D11)(view) };
        result
    }

    /// 共有の絵 `view`（ID3D11ShaderResourceView）のうち、目 `eye` の分を CPU へ読む。
    unsafe fn copy(&self, view: *mut c_void, eye: sys::EVREye) -> Result<MirrorImage, String> {
        let view = unsafe { ID3D11ShaderResourceView::from_raw_borrowed(&view) }
            .ok_or("no shader resource view")?;
        let resource: ID3D11Resource = unsafe { view.GetResource() }.map_err(|e| e.to_string())?;
        let texture: ID3D11Texture2D = resource.cast().map_err(|e| e.to_string())?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut desc) };
        if desc.Width == 0 || desc.Height == 0 || desc.Width > MAX_SIDE || desc.Height > MAX_SIDE {
            return Err(format!(
                "unexpected mirror size {}x{}",
                desc.Width, desc.Height
            ));
        }
        let bgra = match desc.Format {
            DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB => true,
            DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => false,
            other => return Err(format!("unsupported mirror format {}", other.0)),
        };
        // ponytail: 横に 1.5 倍より長ければ、両目を左右に並べた 1 枚とみなして片側を切り出す（目の絵はほぼ正方形か
        // 縦長）。実機で両目が別の絵で来ると分かれば、この判定は消してよい。
        let both = desc.Width * 2 > desc.Height * 3;
        let (width, height) = (if both { desc.Width / 2 } else { desc.Width }, desc.Height);
        let left = if both && eye == sys::EVREye_Eye_Right {
            width
        } else {
            0
        };
        desc.Width = width;
        desc.Usage = D3D11_USAGE_STAGING;
        desc.BindFlags = 0;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        desc.MiscFlags = 0;
        desc.MipLevels = 1;
        desc.ArraySize = 1;
        let mut staging = None;
        unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut staging)) }
            .map_err(|e| e.to_string())?;
        let staging = staging.ok_or("D3D11 staging texture missing")?;
        unsafe {
            let region = D3D11_BOX {
                left,
                top: 0,
                front: 0,
                right: left + width,
                bottom: height,
                back: 1,
            };
            self.context
                .CopySubresourceRegion(&staging, 0, 0, 0, 0, &texture, 0, Some(&region));
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .map_err(|e| e.to_string())?;
            let pitch = mapped.RowPitch as usize;
            let result = if mapped.pData.is_null() || pitch < width as usize * 4 {
                Err("invalid mirror texture".to_string())
            } else {
                let src =
                    std::slice::from_raw_parts(mapped.pData as *const u8, pitch * height as usize);
                let mut rgba = Vec::with_capacity((width * height * 4) as usize);
                for row in src.chunks_exact(pitch).take(height as usize) {
                    for px in row[..width as usize * 4].as_chunks::<4>().0 {
                        if bgra {
                            rgba.extend_from_slice(&[px[2], px[1], px[0], 255]);
                        } else {
                            rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
                        }
                    }
                }
                Ok(MirrorImage {
                    width,
                    height,
                    rgba,
                })
            };
            self.context.Unmap(&staging, 0);
            result
        }
    }
}
