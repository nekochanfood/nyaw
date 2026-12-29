//! この層より上のすべての層のテスト用、メモリー上のバックエンド。

use std::sync::Arc;

use crate::{
    ChromaKey, DeviceInfo, DeviceNames, ExternalImage, Frame, Hand, ImportFormats, MonadoControl,
    OverlayId, Pose, ReferenceSpace, Runtime, TrackingOrigin, VrBackend, VrError,
};

#[cfg(any(feature = "openvr", feature = "openxr"))]
pub use crate::gpu::sink::GpuSink;

/// モックが記録するオーバーレイ1枚分の状態。
#[derive(Debug)]
pub struct MockOverlay {
    pub key: String,
    /// 最後に設定された姿勢。
    pub pose: Pose,
    pub width_m: f32,
    /// 固定された高さ（m）。
    pub height_m: Option<f32>,
    pub visible: bool,
    pub alpha: f32,
    /// 色の明るさ（[`VrBackend::set_overlay_tint`]）。
    pub tint: f32,
    pub pixel_submissions: usize,
    /// 外部の画像（[`VrBackend::submit_overlay_external`]）を受け取った回数。
    pub external_submissions: usize,
    pub sort: u32,
    /// 最後に転送されたテクスチャー。
    pub texture: Option<MockTexture>,
    /// 破棄済み（[`VrBackend::destroy_overlay`]）。
    pub destroyed: bool,
}

/// モックが受け取ったテクスチャー（RGBA8）。
#[derive(Debug, Clone, PartialEq)]
pub struct MockTexture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl MockTexture {
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) * 4) as usize;
        self.rgba[i..i + 4].try_into().unwrap()
    }
}

#[derive(Debug, Default)]
pub struct MockBackend {
    /// 不透明度 API のないランタイムを再現する。
    pub unsupported_alpha: bool,
    /// 明るさの合成に未対応（ピクセルを暗くして送信させる）。
    pub unsupported_tint: bool,
    /// 表示とピクセルの送信を失敗させる。
    pub reject_overlays: bool,
    /// 毎回の `poll` で返す値。テストはフレーム間でこの値を書き換えて使用する。
    pub frame: Frame,
    /// 作成されたオーバーレイ。添字は `OverlayId.0`。
    pub overlays: Vec<MockOverlay>,
    /// シーンのアプリへの入力をブロック中の手（左, 右。[`VrBackend::block_app_input`]）。
    pub app_input_blocked: (bool, bool),
    /// 振動させた手と、その振動（[`VrBackend::vibrate`]。古い順）。
    pub vibrated: Vec<(Hand, crate::Haptic)>,
    /// 自動起動（[`VrBackend::auto_launch`]）。`None` は切り替え不可のランタイム。
    pub auto_launch: Option<bool>,
    /// 実行中のゲームのプロセス ID（[`VrBackend::scene_app`]）。
    pub scene_app: Option<u32>,
    /// 両目に映る範囲（[`VrBackend::fov`]）。
    pub fov: Option<crate::Fov>,
    /// 取り込める外部の画像（[`VrBackend::import_formats`]）。`None` なら RGBA だけを受け付ける。
    pub import: Option<ImportFormats>,
    /// 転送された画像を、ランタイムと同じくこの GPU にも書き込む（[`GpuSink::read`] で読める）。取り込める外部の画像も
    /// この GPU のものになる。
    #[cfg(any(feature = "openvr", feature = "openxr"))]
    pub gpu: Option<GpuSink>,
    /// 取り込める形式を報告したまま、外部の画像の受け取りを失敗させる。
    pub reject_external: bool,
    /// 最後に受け取った外部の画像（GPU の読み出しが終わるまで保持する実装を再現する）。
    pub held: Option<Arc<ExternalImage>>,
    /// 画面の表示周期（[`VrBackend::display_interval`]）。
    pub display_interval: Option<std::time::Duration>,
    /// `devices` が返すデバイスの一覧。
    pub devices: Vec<DeviceInfo>,
    /// `device_names` が返す HMD の名前。
    pub hmd_name: Option<String>,
    /// `device_names` が返すコントローラーの名前（手と名前のペア）。
    pub controller_names: Vec<(Hand, String)>,
    /// `recenter` を呼ばれた回数。
    pub recenter_calls: usize,
    /// 最後に設定された位置の基準の補正（基準, 補正）。
    pub reference_offset: Option<(ReferenceSpace, Pose)>,
    /// `tracking_origins` が返すトラッキング原点の一覧。
    pub tracking_origins: Vec<TrackingOrigin>,
    /// 最後に設定されたトラッキング原点の補正（番号, 補正）。
    pub tracking_offset: Option<(u32, Pose)>,
    /// 最後に主アプリにしたプロセス（[`VrBackend::set_primary_app`]）。
    pub primary_app: Option<u32>,
    /// 最後にフォーカスしたプロセス（[`VrBackend::set_focused_app`]）。
    pub focused_app: Option<u32>,
    /// 最後に設定されたクロマキー。
    pub chroma_key: Option<ChromaKey>,
    /// 目の見え方（[`VrBackend::eye_view`]）と、合成画像（[`VrBackend::mirror`]。`None` なら読めない）。
    pub eye_view: Option<crate::EyeView>,
    pub mirror: Option<crate::MirrorImage>,
}

impl VrBackend for MockBackend {
    fn realtime(&self) -> bool {
        false
    }

    fn runtime(&self) -> Runtime {
        Runtime::OpenXr
    }

    fn scene_app(&mut self) -> Option<u32> {
        self.scene_app
    }

    fn poll(&mut self) -> Frame {
        self.frame.clone()
    }

    fn device_names(&mut self) -> DeviceNames {
        DeviceNames {
            hmd: self.hmd_name.clone(),
            controllers: self.controller_names.clone(),
        }
    }

    fn auto_launch(&self) -> Option<bool> {
        self.auto_launch
    }

    fn display_interval(&self) -> Option<std::time::Duration> {
        self.display_interval
    }

    fn fov(&self) -> Option<crate::Fov> {
        self.fov
    }

    fn eye_view(&self, _eye: crate::Eye) -> Option<crate::EyeView> {
        self.eye_view
    }

    fn can_mirror(&self) -> bool {
        self.mirror.is_some()
    }

    /// 保持している画像の範囲 `region` を切り出す。
    fn mirror(
        &mut self,
        _eye: crate::Eye,
        region: [f32; 4],
    ) -> Result<(crate::MirrorImage, [f32; 4]), String> {
        let image = self.mirror.as_ref().ok_or("no mirror image")?;
        let px = |t: f32, side: u32| ((t.clamp(0.0, 1.0) * side as f32) as u32).min(side);
        let (x0, x1) = (px(region[0], image.width), px(region[2], image.width));
        let (y0, y1) = (px(region[1], image.height), px(region[3], image.height));
        if x1 <= x0 || y1 <= y0 {
            return Err("the region is empty".into());
        }
        let mut rgba = Vec::new();
        for y in y0..y1 {
            let start = ((y * image.width + x0) * 4) as usize;
            rgba.extend_from_slice(&image.rgba[start..start + ((x1 - x0) * 4) as usize]);
        }
        let read = [
            x0 as f32 / image.width as f32,
            y0 as f32 / image.height as f32,
            x1 as f32 / image.width as f32,
            y1 as f32 / image.height as f32,
        ];
        Ok((
            crate::MirrorImage {
                width: x1 - x0,
                height: y1 - y0,
                rgba,
            },
            read,
        ))
    }

    fn set_auto_launch(&mut self, on: bool) {
        if self.auto_launch.is_some() {
            self.auto_launch = Some(on);
        }
    }

    fn block_app_input(&mut self, left: bool, right: bool) {
        self.app_input_blocked = (left, right);
    }

    fn vibrate(&mut self, hand: Hand, haptic: crate::Haptic) {
        self.vibrated.push((hand, haptic));
    }

    fn monado(&mut self) -> Option<&mut dyn MonadoControl> {
        Some(self)
    }

    fn create_overlay(&mut self, key: &str, width_m: f32) -> Result<OverlayId, VrError> {
        self.overlays.push(MockOverlay {
            key: key.to_owned(),
            pose: Pose::IDENTITY,
            width_m,
            height_m: None,
            visible: true,
            alpha: 1.0,
            tint: 1.0,
            pixel_submissions: 0,
            external_submissions: 0,
            sort: 0,
            texture: None,
            destroyed: false,
        });
        Ok(OverlayId(self.overlays.len() as u64 - 1))
    }

    fn set_overlay_pose(&mut self, id: OverlayId, pose: Pose) {
        self.overlays[id.0 as usize].pose = pose;
    }

    fn set_overlay_width(&mut self, id: OverlayId, width_m: f32) {
        self.overlays[id.0 as usize].width_m = width_m;
    }

    fn set_overlay_height(&mut self, id: OverlayId, height_m: f32) {
        self.overlays[id.0 as usize].height_m = Some(height_m);
    }

    fn set_overlay_visible(&mut self, id: OverlayId, visible: bool) -> bool {
        if self.reject_overlays {
            return false;
        }
        self.overlays[id.0 as usize].visible = visible;
        true
    }

    fn set_overlay_alpha(&mut self, id: OverlayId, alpha: f32) -> bool {
        if self.unsupported_alpha {
            return false;
        }
        self.overlays[id.0 as usize].alpha = alpha.clamp(0.0, 1.0);
        true
    }

    fn set_overlay_tint(&mut self, id: OverlayId, brightness: f32) -> bool {
        if self.unsupported_tint {
            return false;
        }
        self.overlays[id.0 as usize].tint = brightness.clamp(0.0, 1.0);
        true
    }

    fn set_overlay_sort(&mut self, id: OverlayId, order: u32) {
        self.overlays[id.0 as usize].sort = order;
    }

    fn destroy_overlay(&mut self, id: OverlayId) {
        self.overlays[id.0 as usize].destroyed = true;
    }

    fn submit_overlay_pixels(
        &mut self,
        id: OverlayId,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> bool {
        if self.reject_overlays {
            return false;
        }
        self.overlays[id.0 as usize].pixel_submissions += 1;
        assert_eq!(
            rgba.len(),
            (width * height * 4) as usize,
            "invalid RGBA buffer size"
        );
        #[cfg(any(feature = "openvr", feature = "openxr"))]
        if let Some(gpu) = &mut self.gpu {
            gpu.upload(width, height, rgba).expect("upload to the GPU");
        }
        self.overlays[id.0 as usize].texture = Some(MockTexture {
            width,
            height,
            rgba: rgba.to_vec(),
        });
        true
    }

    fn import_formats(&self) -> Option<ImportFormats> {
        #[cfg(any(feature = "openvr", feature = "openxr"))]
        if let Some(gpu) = &self.gpu {
            return gpu.formats();
        }
        self.import.clone()
    }

    /// 共有メモリーの画像は CPU で RGBA に並べ替えて記録する（GPU の取り込みと同じ結果）。ほかは大きさだけを記録する。
    fn submit_overlay_external(
        &mut self,
        id: OverlayId,
        image: &Arc<ExternalImage>,
    ) -> Result<(), VrError> {
        if self.import_formats().is_none() {
            return Err(VrError::NotImplemented(self.runtime()));
        }
        if self.reject_external {
            return Err(VrError::Runtime("cannot import the image".into()));
        }
        #[cfg(any(feature = "openvr", feature = "openxr"))]
        if let Some(gpu) = &mut self.gpu {
            gpu.import(image)?;
        }
        let rgba = match image.host_bytes() {
            Some((bytes, stride)) => (0..image.height() as usize)
                .flat_map(|y| {
                    bytes[y * stride..y * stride + image.width() as usize * 4]
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|p| {
                            let [r, g, b] = if image.format().bgr() {
                                [p[2], p[1], p[0]]
                            } else {
                                [p[0], p[1], p[2]]
                            };
                            [r, g, b, if image.format().opaque() { 255 } else { p[3] }]
                        })
                        .collect::<Vec<_>>()
                })
                .flatten()
                .collect(),
            None => Vec::new(),
        };
        let o = &mut self.overlays[id.0 as usize];
        o.external_submissions += 1;
        o.texture = Some(MockTexture {
            width: image.width(),
            height: image.height(),
            rgba,
        });
        self.held = Some(image.clone());
        Ok(())
    }
}

impl MonadoControl for MockBackend {
    fn devices(&mut self) -> Vec<DeviceInfo> {
        self.devices.clone()
    }

    fn recenter(&mut self) -> bool {
        self.recenter_calls += 1;
        true
    }

    fn reference_space_offset(&mut self, _space: ReferenceSpace) -> Option<Pose> {
        self.reference_offset.map(|(_, offset)| offset)
    }

    fn set_reference_space_offset(&mut self, space: ReferenceSpace, offset: Pose) -> bool {
        self.reference_offset = Some((space, offset));
        true
    }

    fn tracking_origins(&mut self) -> Vec<TrackingOrigin> {
        self.tracking_origins.clone()
    }

    fn set_tracking_origin_offset(&mut self, index: u32, offset: Pose) -> bool {
        self.tracking_offset = Some((index, offset));
        true
    }

    fn set_primary_app(&mut self, pid: u32) -> bool {
        self.primary_app = Some(pid);
        true
    }

    fn set_focused_app(&mut self, pid: u32) -> bool {
        self.focused_app = Some(pid);
        true
    }

    fn set_chroma_key(&mut self, key: ChromaKey) -> bool {
        self.chroma_key = Some(key);
        true
    }
}
