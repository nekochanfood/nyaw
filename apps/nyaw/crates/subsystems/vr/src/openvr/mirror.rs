//! SteamVR が合成した片目の絵を読む（Windows。`IVRCompositor::GetMirrorTextureD3D11`）。SteamVR と同じ GPU に自分の
//! D3D11 のデバイスを作って共有の絵を受け取り、頼まれた範囲だけを読み出し用のテクスチャへ写して CPU で読む。

use std::ffi::c_void;
use std::sync::Arc;

use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_DRIVER_TYPE_WARP,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Resource, ID3D11ShaderResourceView,
    ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_TYPELESS, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
    DXGI_FORMAT_R8G8B8A8_TYPELESS, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory1};
use windows::core::Interface;

use super::{f, sys};
use crate::MirrorImage;

/// 読む絵の大きさの上限（画素。壊れた大きさで大きな領域を取らないため）。
const MAX_SIDE: u32 = 8192;

pub(super) struct Mirror {
    device: ID3D11Device,
    context: Arc<ID3D11DeviceContext>,
    left: *mut c_void,
}

impl Mirror {
    /// SteamVR が使う GPU（`GetDXGIOutputInfo`）にデバイスを作る。分からなければ既定の GPU、それも無ければ WARP。
    pub(super) fn new(system: &sys::VR_IVRSystem_FnTable) -> Result<Self, String> {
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
        let (device, context) = (adapter.as_ref())
            .and_then(|a| create(Some(a), D3D_DRIVER_TYPE_UNKNOWN))
            .or_else(|| create(None, D3D_DRIVER_TYPE_HARDWARE))
            .or_else(|| create(None, D3D_DRIVER_TYPE_WARP))
            .ok_or("cannot create a D3D11 device")?;
        Ok(Self {
            device,
            context: Arc::new(context),
            left: std::ptr::null_mut(),
        })
    }

    pub(super) fn prepare(&mut self, compositor: &sys::VR_IVRCompositor_FnTable, active: bool) {
        if active && self.left.is_null() {
            let mut view = std::ptr::null_mut();
            let err = unsafe {
                f(compositor.GetMirrorTextureD3D11)(
                    sys::EVREye_Eye_Left,
                    self.device.as_raw(),
                    &mut view,
                )
            };
            if err == sys::EVRCompositorError_VRCompositorError_None {
                self.left = view;
            }
        } else if !active && !self.left.is_null() {
            unsafe { f(compositor.ReleaseMirrorTextureD3D11)(self.left) };
            self.left = std::ptr::null_mut();
        }
    }

    /// 目 `eye` の合成の絵のうち、範囲 `region`（絵の幅と高さに対する割合。左、上、右、下）を読む。
    pub(super) fn read(
        &mut self,
        compositor: &sys::VR_IVRCompositor_FnTable,
        eye: sys::EVREye,
        region: [f32; 4],
    ) -> Result<crate::MirrorRead, String> {
        if eye == sys::EVREye_Eye_Left && !self.left.is_null() {
            return unsafe { self.copy(self.left, eye, region) };
        }
        let mut view: *mut c_void = std::ptr::null_mut();
        let err =
            unsafe { f(compositor.GetMirrorTextureD3D11)(eye, self.device.as_raw(), &mut view) };
        if err != sys::EVRCompositorError_VRCompositorError_None || view.is_null() {
            return Err(format!("GetMirrorTextureD3D11 failed ({err})"));
        }
        // 受け取った絵は、コピーを発行したら（失敗しても）必ず返す。
        let result = unsafe { self.copy(view, eye, region) };
        unsafe { f(compositor.ReleaseMirrorTextureD3D11)(view) };
        result
    }

    /// 共有の絵 `view`（ID3D11ShaderResourceView）のうち、目 `eye` の範囲 `region` を CPU へ読む。画素の境に合わせて
    /// 実際に読んだ範囲（割合）も返す。
    unsafe fn copy(
        &mut self,
        view: *mut c_void,
        eye: sys::EVREye,
        region: [f32; 4],
    ) -> Result<crate::MirrorRead, String> {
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
        // SteamVR の絵は型なし（TYPELESS）で来ることがある（実機で R8G8B8A8_TYPELESS を確かめた）。並びだけを見る。
        let bgra = match desc.Format {
            DXGI_FORMAT_B8G8R8A8_UNORM
            | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB
            | DXGI_FORMAT_B8G8R8A8_TYPELESS => true,
            DXGI_FORMAT_R8G8B8A8_UNORM
            | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB
            | DXGI_FORMAT_R8G8B8A8_TYPELESS => false,
            other => return Err(format!("unsupported mirror format {}", other.0)),
        };
        // ponytail: 横に 1.5 倍より長ければ、両目を左右に並べた 1 枚とみなして片側を使う（目の絵はほぼ正方形か
        // 縦長）。実機で両目が別の絵で来ると分かれば、この判定は消してよい。
        let both = desc.Width * 2 > desc.Height * 3;
        let eye_w = if both { desc.Width / 2 } else { desc.Width };
        let offset = if both && eye == sys::EVREye_Eye_Right {
            eye_w
        } else {
            0
        };
        let px = |t: f32, side: u32| ((t.clamp(0.0, 1.0) * side as f32) as u32).min(side);
        let (x0, x1) = (px(region[0], eye_w), px(region[2], eye_w));
        let (y0, y1) = (px(region[1], desc.Height), px(region[3], desc.Height));
        if x1 <= x0 || y1 <= y0 {
            return Err("the region is empty".into());
        }
        let (width, height) = (x1 - x0, y1 - y0);
        let read = [
            x0 as f32 / eye_w as f32,
            y0 as f32 / desc.Height as f32,
            x1 as f32 / eye_w as f32,
            y1 as f32 / desc.Height as f32,
        ];
        desc.Width = width;
        desc.Height = height;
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
        let source = D3D11_BOX {
            left: offset + x0,
            top: y0,
            front: 0,
            right: offset + x1,
            bottom: y1,
            back: 1,
        };
        // 即時コンテキストは同時に使えない。キャンセル直後でも前の Map を待たない。
        let context = Arc::get_mut(&mut self.context).ok_or("mirror readback busy")?;
        unsafe {
            context.CopySubresourceRegion(&staging, 0, 0, 0, 0, &texture, 0, Some(&source));
            context.Flush();
        }
        let context = self.context.clone();
        Ok(Box::new(move || unsafe {
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            context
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
                Ok((
                    MirrorImage {
                        width,
                        height,
                        rgba,
                    },
                    read,
                ))
            };
            context.Unmap(&staging, 0);
            result
        }))
    }
}
