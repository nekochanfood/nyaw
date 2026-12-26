//! カーネル最下部の描画サブシステム。描画先・リードバック・ランタイムへの転送と能力差を処理する。
//! パネルの配置、入力、アニメーションの進行は overlay が決める。

#[cfg(feature = "gpui")]
pub mod gpui;

use std::sync::Arc;

use vr::{Device, ExternalImage, OverlayId, Pose, VrBackend, VrError};

/// 最後に届いた画像。
#[derive(Debug, Clone, PartialEq)]
enum Texture {
    Pixels(u32, u32, Vec<u8>),
    /// 外部の画像（[`Surface::store_external`]）。表示サーバーの画像は、書き込み元のバッファーを占有しないよう、送信後は
    /// 保持しない。
    External(u32, u32, Option<Arc<ExternalImage>>),
}

/// ランタイム上の描画先。最後の画像と送信済み状態、解放状態を保持する。
/// 複製しない。複製すると同じランタイム側のオーバーレイを複数の値が所有し、二重に破棄しうる。
#[derive(Debug, PartialEq)]
pub struct Surface {
    id: OverlayId,
    /// ランタイムのオーバーレイのキー（[`Self::restore`] で再生成するときに使う）。
    key: String,
    texture: Option<Texture>,
    released: bool,
    /// ランタイム側のオーバーレイのみを破棄済み（[`Self::park`]）。画像・描画順は保持したまま。
    parked: bool,
    /// 描画順（再作成時に再設定する）。
    sort: u32,
    sent: Option<(Option<Device>, Pose)>,
    shown: Option<(bool, f32)>,
    /// 最後の表示の切り替えと、最後の画像の送信を、ランタイムが受け付けたか。
    visible_ok: bool,
    sent_ok: bool,
    /// 最後に送信した暗さ。
    dim: f32,
}

impl Surface {
    pub fn new(vr: &mut dyn VrBackend, key: &str, width: f32, pose: Pose) -> Result<Self, VrError> {
        let id = vr.create_overlay(key, width)?;
        vr.set_overlay_pose(id, pose);
        Ok(Self {
            id,
            key: key.to_owned(),
            texture: None,
            released: false,
            parked: false,
            sort: 0,
            sent: None,
            shown: None,
            visible_ok: true,
            sent_ok: true,
            dim: 0.0,
        })
    }

    pub fn id(&self) -> OverlayId {
        self.id
    }
    pub fn released(&self) -> bool {
        self.released
    }
    pub fn has_texture(&self) -> bool {
        self.texture.is_some()
    }

    /// 最後に指定した描画順（[`Self::set_sort`]）。
    pub fn sort(&self) -> u32 {
        self.sort
    }

    /// 最後に受け取った画像のピクセル数。
    pub fn texture_size(&self) -> Option<(u32, u32)> {
        self.texture.as_ref().map(|texture| match texture {
            Texture::Pixels(w, h, _) | Texture::External(w, h, _) => (*w, *h),
        })
    }

    /// ランタイム側のオーバーレイを解放済み（[`Self::park`]）。
    pub fn parked(&self) -> bool {
        self.parked
    }

    /// ランタイムへ送信可能（解放も park もしていない）。
    fn live(&self) -> bool {
        !self.released && !self.parked
    }

    /// [`Self::show`] で非表示にしている（一度も呼ばれていなければ表示中）か、オーバーレイを park 済み。
    pub fn hidden(&self) -> bool {
        self.parked || self.shown.is_some_and(|(visible, _)| !visible)
    }

    /// 最後の表示の切り替えと画像の送信を、どちらもランタイムが受け付けた。
    pub fn accepted(&self) -> bool {
        self.live() && self.visible_ok && self.sent_ok
    }

    /// 持っている外部の画像を、ランタイムが取り込めなかった（[`Self::restore`] での送り直しを含む）。ピクセルの画像を送るまで、
    /// 画像は出ないか、前のまま。
    pub fn refused(&self) -> bool {
        self.live() && !self.sent_ok && matches!(self.texture, Some(Texture::External(..)))
    }

    /// ランタイム側のオーバーレイのみを破棄する（ランタイムの枠を空ける）。画像・描画順は保持したままで、
    /// park 中に届いた画像も保持し、[`Self::restore`] で再作成して送信する。
    pub fn park(&mut self, vr: &mut dyn VrBackend) {
        if !self.live() {
            return;
        }
        vr.destroy_overlay(self.id);
        self.parked = true;
        self.sent = None;
    }

    /// [`Self::park`] で解放したオーバーレイを、同じキー・描画順で幅 `width`・姿勢 `pose` に再作成する。
    /// 画像は不透明度 `opacity` で再送信する（フェードインはここから開始する）。park 状態でなければ何もしない。
    pub fn restore(
        &mut self,
        vr: &mut dyn VrBackend,
        width: f32,
        pose: Pose,
        opacity: f32,
        dim: f32,
    ) -> Result<(), VrError> {
        if self.released || !self.parked {
            return Ok(());
        }
        self.id = vr.create_overlay(&self.key, width)?;
        vr.set_overlay_pose(self.id, pose);
        vr.set_overlay_sort(self.id, self.sort);
        // 非表示にしていた（[`Self::show`]）場合は非表示を維持する。
        if self.shown.is_some_and(|(visible, _)| !visible) {
            vr.set_overlay_visible(self.id, false);
        }
        self.shown = self.shown.map(|(visible, _)| (visible, width));
        (self.parked, self.sent, self.dim) = (false, Some((None, pose)), 0.0);
        self.present(vr, opacity, dim, true);
        Ok(())
    }

    /// `rgba` を複製して保持する。大きさが同じなら、前の画像のバッファーに上書きする（パネルの画像は数 MB あり、
    /// 送るたびに確保すると、ページフォールトで転送が遅くなる）。
    pub fn store(&mut self, width: u32, height: u32, rgba: &[u8]) {
        match &mut self.texture {
            Some(Texture::Pixels(w, h, buf))
                if (*w, *h, buf.len()) == (width, height, rgba.len()) =>
            {
                buf.copy_from_slice(rgba);
            }
            _ => self.store_owned(width, height, rgba.to_vec()),
        }
    }

    /// [`Self::store`] の、ピクセルを複製せずに受け取る版。大きな画像を毎フレーム送る呼び出し側が使う。
    pub fn store_owned(&mut self, width: u32, height: u32, rgba: Vec<u8>) {
        assert_eq!(
            rgba.len(),
            width as usize * height as usize * 4,
            "invalid RGBA buffer size"
        );
        // park 中も保持する（再作成時に送信する）。
        if !self.released {
            self.texture = Some(Texture::Pixels(width, height, rgba));
        }
    }

    /// 外部の画像を次の [`Self::present`] で GPU へ取り込ませる。CPU からは読めないため、不透明度・明るさをランタイムが
    /// 合成できない場合もピクセルは加工しない。UI の共有テクスチャーは保持し、[`Self::restore`] で送り直す。
    // ponytail: 取り込んだ画像は減衰・暗転の代替処理を受けない。OpenVR と color_scale_bias のある OpenXR は合成できる。
    pub fn store_external(&mut self, image: Arc<ExternalImage>) {
        if !self.released {
            let (width, height) = (image.width(), image.height());
            self.texture = Some(Texture::External(width, height, Some(image)));
        }
    }

    /// ネイティブの追従が無ければ、呼び出し側で計算した絶対姿勢へフォールバックする。
    /// 追従は毎回再要求する（同一であれば送信しないのはバックエンドの責務）。取り付け先のデバイスが消失・入れ替わった
    /// （ハンドトラッキングとコントローラーの持ち替え）フレームは拒否され、交差判定と同じ `pose` に配置される。
    pub fn place(&mut self, vr: &mut dyn VrBackend, pose: Pose, follow: Option<&(Device, Pose)>) {
        if !self.live() {
            return;
        }
        if let Some((device, offset)) = follow
            && vr.set_overlay_pose_relative(self.id, device, *offset)
        {
            self.sent = Some((Some(device.clone()), *offset));
            return;
        }
        let want = Some((None, pose));
        if self.sent != want {
            vr.set_overlay_pose(self.id, pose);
            self.sent = want;
        }
    }

    pub fn set_width(&self, vr: &mut dyn VrBackend, width: f32) {
        if self.live() {
            vr.set_overlay_width(self.id, width);
        }
    }

    pub fn set_sort(&mut self, vr: &mut dyn VrBackend, sort: u32) {
        self.sort = sort;
        if self.live() {
            vr.set_overlay_sort(self.id, sort);
        }
    }

    // ponytail: 高さは再生成で付け直さない（使うのはレーザーだけで、パークしない）。パークするものに使うなら保持しておく。
    pub fn set_height(&self, vr: &mut dyn VrBackend, height: f32) {
        if self.live() {
            vr.set_overlay_height(self.id, height);
        }
    }

    /// 非表示にする際は最後に表示した幅を維持する。
    pub fn show(
        &mut self,
        vr: &mut dyn VrBackend,
        visible: bool,
        width: Option<f32>,
        initial: f32,
    ) {
        if !self.live() {
            return;
        }
        let width = width.unwrap_or_else(|| self.shown.map_or(initial, |s| s.1));
        if self.shown.map(|s| s.0) != Some(visible) {
            self.visible_ok = vr.set_overlay_visible(self.id, visible);
        }
        if self.shown.map(|s| s.1) != Some(width) {
            vr.set_overlay_width(self.id, width);
        }
        self.shown = Some((visible, width));
    }

    /// 描画先を解放する。解放タイミングは呼び出し側が決定する。park 中のオーバーレイは破棄済み。
    pub fn release(&mut self, vr: &mut dyn VrBackend) {
        if self.released {
            return;
        }
        if !self.parked {
            vr.set_overlay_alpha(self.id, 0.0);
            vr.set_overlay_visible(self.id, false);
            vr.submit_overlay_pixels(self.id, 1, 1, &[0; 4]);
            vr.destroy_overlay(self.id);
        }
        self.released = true;
        self.texture = None;
    }

    /// 不透明度 API のないランタイムでは、加工前の画像からピクセルを減衰させる。
    /// `dim`（0 = そのまま 〜 1 = 真っ黒）は色のみを黒へ寄せ、透明度は変更しない。ランタイムが明るさを乗算可能であればピクセルには触れない
    /// （フェード中に毎フレームピクセルを再生成して送信すると詰まる）。乗算不可の場合のみ、変更時にピクセルを暗くして再送信する。
    /// 表示サーバーの画像を取り込めなかった場合はログに記録する。
    pub fn present(&mut self, vr: &mut dyn VrBackend, opacity: f32, dim: f32, upload: bool) {
        if let Err(error) = self.try_present(vr, opacity, dim, upload) {
            logger::warn!("cannot import a desktop image", error = error);
        }
    }

    /// [`Self::present`] と同じ処理を行い、表示サーバーの画像を取り込めなかった場合はエラーを返す。
    pub fn try_present(
        &mut self,
        vr: &mut dyn VrBackend,
        opacity: f32,
        dim: f32,
        upload: bool,
    ) -> Result<(), VrError> {
        if !self.live() {
            return Ok(());
        }
        let native = vr.set_overlay_alpha(self.id, opacity);
        let tinted = vr.set_overlay_tint(self.id, 1.0 - dim);
        let upload = upload || !tinted && dim != self.dim;
        let dim = if tinted { 0.0 } else { dim };
        self.dim = dim;
        if native && !upload {
            return Ok(());
        }
        if let Some(Texture::External(_, _, held)) = &mut self.texture {
            let Some(image) = held.take() else {
                return Ok(());
            };
            let sent = vr.submit_overlay_external(self.id, &image);
            self.sent_ok = sent.is_ok();
            *held = Some(image).filter(|image| image.keepable());
            return sent;
        }
        if let Some(Texture::Pixels(width, height, rgba)) = &self.texture {
            let fade = if native { 1.0 } else { opacity };
            if fade == 1.0 && dim == 0.0 {
                self.sent_ok = vr.submit_overlay_pixels(self.id, *width, *height, rgba);
            } else {
                // 両 VR バックエンドの事前乗算アルファに合わせ、RGB も同じ割合で減らす。
                let alpha = (fade * 65536.0).round() as u32;
                let color = (fade * (1.0 - dim) * 65536.0).round() as u32;
                let faded: Vec<u8> = rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|px| {
                        let f = |v: u8, k: u32| ((v as u32 * k + 32768) >> 16) as u8;
                        [
                            f(px[0], color),
                            f(px[1], color),
                            f(px[2], color),
                            f(px[3], alpha),
                        ]
                    })
                    .collect();
                self.sent_ok = vr.submit_overlay_pixels(self.id, *width, *height, &faded);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vr::{Vec3, mock::MockBackend};

    /// UI の共有テクスチャーは送った後も保持し、再生成したオーバーレイへ送り直す（再描画を待たずに見える）。
    #[cfg(windows)]
    #[test]
    fn a_shared_texture_is_sent_again_to_a_restored_overlay() {
        let mut vr = MockBackend {
            import: Some(Default::default()),
            ..Default::default()
        };
        let mut surface = Surface::new(&mut vr, "shared", 1.0, Pose::IDENTITY).unwrap();
        let handle = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
        let memory = vr::Memory::D3d11(Arc::new(handle.into()));
        let image = ExternalImage::new(4, 2, vr::PixelFormat::Bgra, memory, || {});
        surface.store_external(Arc::new(image.unwrap()));
        surface.present(&mut vr, 1.0, 0.0, true);
        surface.present(&mut vr, 0.5, 0.0, false);
        assert_eq!(vr.overlays[0].external_submissions, 1, "sent once");
        surface.park(&mut vr);
        surface
            .restore(&mut vr, 1.0, Pose::IDENTITY, 1.0, 0.0)
            .unwrap();
        assert_eq!(vr.overlays[1].external_submissions, 1, "sent again");
        assert!(!surface.refused());

        // 再生成したオーバーレイが取り込めなければ、ピクセルの画像が届くまで断られたままにする。
        surface.park(&mut vr);
        vr.reject_external = true;
        surface
            .restore(&mut vr, 1.0, Pose::IDENTITY, 1.0, 0.0)
            .unwrap();
        assert!(surface.refused());
        surface.store(4, 2, &[0; 32]);
        surface.present(&mut vr, 1.0, 0.0, true);
        assert!(!surface.refused());
    }

    /// 保持しているピクセルと、その大きさ。
    fn pixels(surface: &Surface) -> (u32, u32, &Vec<u8>) {
        match surface.texture.as_ref() {
            Some(Texture::Pixels(width, height, rgba)) => (*width, *height, rgba),
            other => panic!("no pixels: {other:?}"),
        }
    }

    #[test]
    fn owned_pixels_are_kept_without_copying() {
        let mut vr = MockBackend::default();
        let mut surface = Surface::new(&mut vr, "owned", 1.0, Pose::IDENTITY).unwrap();
        let rgba = vec![7; 4];
        let original = rgba.as_ptr();
        surface.store_owned(1, 1, rgba);
        assert_eq!(pixels(&surface).2.as_ptr(), original);
    }

    #[test]
    fn same_size_pixels_overwrite_the_previous_buffer() {
        let mut vr = MockBackend::default();
        let mut surface = Surface::new(&mut vr, "reuse", 1.0, Pose::IDENTITY).unwrap();
        surface.store(2, 1, &[1; 8]);
        let first = pixels(&surface).2.as_ptr();
        surface.store(2, 1, &[2; 8]);
        let (_, _, rgba) = pixels(&surface);
        assert_eq!((rgba.as_ptr(), rgba.as_slice()), (first, &[2; 8][..]));
        // 大きさが変われば確保し直し、前の大きいバッファーは抱えない。
        surface.store(1, 1, &[3; 4]);
        let (width, height, rgba) = pixels(&surface);
        assert_eq!((width, height, rgba.as_slice()), (1, 1, &[3; 4][..]));
        assert_eq!(rgba.capacity(), 4);
    }

    #[test]
    fn native_alpha_keeps_pixels_and_skips_reupload() {
        let mut vr = MockBackend::default();
        let mut surface = Surface::new(&mut vr, "native", 1.0, Pose::IDENTITY).unwrap();
        surface.store(1, 1, &[200, 100, 50, 255]);
        surface.present(&mut vr, 0.0, 0.0, true);
        surface.present(&mut vr, 0.5, 0.0, false);
        assert_eq!(vr.overlays[0].alpha, 0.5);
        assert_eq!(vr.overlays[0].pixel_submissions, 1);
        assert_eq!(
            vr.overlays[0].texture.as_ref().unwrap().rgba,
            [200, 100, 50, 255]
        );
    }

    #[test]
    fn fallback_fades_from_original_pixels_and_can_restore_them() {
        let mut vr = MockBackend {
            unsupported_alpha: true,
            ..Default::default()
        };
        let mut surface = Surface::new(&mut vr, "fallback", 1.0, Pose::IDENTITY).unwrap();
        surface.store(1, 1, &[200, 100, 50, 255]);
        for (opacity, expected) in [
            (0.5, [100, 50, 25, 128]),
            (0.25, [50, 25, 13, 64]),
            (1.0, [200, 100, 50, 255]),
        ] {
            surface.present(&mut vr, opacity, 0.0, false);
            assert_eq!(vr.overlays[0].texture.as_ref().unwrap().rgba, expected);
        }
    }

    #[test]
    fn dim_is_native_when_the_runtime_can_tint() {
        let mut vr = MockBackend::default();
        let mut surface = Surface::new(&mut vr, "tint", 1.0, Pose::IDENTITY).unwrap();
        surface.store(1, 1, &[200, 100, 50, 128]);
        surface.present(&mut vr, 1.0, 0.0, true);
        let sent = vr.overlays[0].pixel_submissions;
        for dim in [0.2, 0.45, 0.0] {
            surface.present(&mut vr, 1.0, dim, false);
            assert_eq!(vr.overlays[0].tint, 1.0 - dim);
        }
        assert_eq!(vr.overlays[0].pixel_submissions, sent, "no pixel work");
        assert_eq!(
            vr.overlays[0].texture.as_ref().unwrap().rgba,
            [200, 100, 50, 128]
        );
    }

    #[test]
    fn dim_darkens_color_only_and_resends_when_it_changes() {
        for unsupported_alpha in [false, true] {
            let mut vr = MockBackend {
                unsupported_alpha,
                unsupported_tint: true,
                ..Default::default()
            };
            let mut surface = Surface::new(&mut vr, "dim", 1.0, Pose::IDENTITY).unwrap();
            surface.store(1, 1, &[200, 100, 50, 128]);
            surface.present(&mut vr, 1.0, 0.5, false);
            assert_eq!(
                vr.overlays[0].texture.as_ref().unwrap().rgba,
                [100, 50, 25, 128]
            );
            let sent = vr.overlays[0].pixel_submissions;
            surface.present(&mut vr, 1.0, 0.0, false);
            assert_eq!(vr.overlays[0].pixel_submissions, sent + 1);
            assert_eq!(
                vr.overlays[0].texture.as_ref().unwrap().rgba,
                [200, 100, 50, 128]
            );
        }
    }

    /// 取り込めなかった画像はエラーとして返し、保持しない（書き込み元へ返す）。
    #[test]
    fn a_rejected_external_image_is_reported_once_and_released() {
        let mut vr = MockBackend {
            import: Some(Default::default()),
            reject_external: true,
            ..Default::default()
        };
        let mut surface = Surface::new(&mut vr, "external", 1.0, Pose::IDENTITY).unwrap();
        static PIXEL: [u8; 4] = [0; 4];
        // SAFETY: `PIXEL` は書き換えず、プロセスの終了まで有効である。
        let memory = unsafe { vr::HostMemory::new(PIXEL.as_ptr(), PIXEL.len(), 0, 4) };
        let image =
            ExternalImage::new(1, 1, vr::PixelFormat::Bgra, vr::Memory::Host(memory), || {});
        let image = Arc::new(image.unwrap());
        surface.store_external(image.clone());
        assert!(surface.try_present(&mut vr, 1.0, 0.0, true).is_err());
        assert_eq!(Arc::strong_count(&image), 1);
        assert!(surface.try_present(&mut vr, 1.0, 0.0, true).is_ok());
    }

    #[test]
    fn absolute_pose_fallback_and_visibility_keep_the_last_width() {
        let mut vr = MockBackend::default();
        let mut surface = Surface::new(&mut vr, "pose", 1.0, Pose::IDENTITY).unwrap();
        let pose = Pose {
            position: Vec3::new(1.0, 2.0, -3.0),
            ..Pose::IDENTITY
        };
        surface.place(&mut vr, pose, Some(&(Device::Hmd, Pose::IDENTITY)));
        assert_eq!(vr.overlays[0].pose, pose);
        surface.show(&mut vr, true, Some(2.0), 1.0);
        surface.show(&mut vr, false, None, 1.0);
        assert!(!vr.overlays[0].visible);
        assert_eq!(vr.overlays[0].width_m, 2.0);
    }

    #[test]
    fn released_surface_discards_pixels_and_ignores_later_updates() {
        let mut vr = MockBackend::default();
        let mut surface = Surface::new(&mut vr, "close", 1.0, Pose::IDENTITY).unwrap();
        surface.store(1, 1, &[255; 4]);
        surface.present(&mut vr, 0.0, 0.0, true);
        assert!(!surface.released() && surface.has_texture());
        surface.release(&mut vr);
        assert!(surface.released());
        assert!(!surface.has_texture());
        let submissions = vr.overlays[0].pixel_submissions;
        surface.store(1, 1, &[255; 4]);
        surface.present(&mut vr, 1.0, 0.0, true);
        surface.release(&mut vr);
        surface.show(&mut vr, true, Some(5.0), 1.0);
        surface.set_width(&mut vr, 5.0);
        surface.set_height(&mut vr, 5.0);
        surface.set_sort(&mut vr, 5);
        surface.place(
            &mut vr,
            Pose {
                position: Vec3::X,
                ..Pose::IDENTITY
            },
            None,
        );
        assert!(!surface.has_texture());
        assert_eq!(vr.overlays[0].pixel_submissions, submissions);
        assert_eq!(vr.overlays[0].texture.as_ref().unwrap().rgba, [0; 4]);
        assert!(!vr.overlays[0].visible);
        assert_eq!(vr.overlays[0].pose, Pose::IDENTITY);
        assert_eq!(vr.overlays[0].width_m, 1.0);
        assert_eq!(vr.overlays[0].height_m, None);
        assert_eq!(vr.overlays[0].sort, 0);
    }

    #[test]
    fn parked_surface_keeps_its_image_and_comes_back_as_a_new_overlay() {
        let mut vr = MockBackend::default();
        let mut surface = Surface::new(&mut vr, "bar", 1.0, Pose::IDENTITY).unwrap();
        surface.set_sort(&mut vr, 5);
        surface.store(1, 1, &[255; 4]);
        surface.present(&mut vr, 1.0, 0.0, true);
        surface.park(&mut vr);
        assert!(surface.parked() && surface.hidden() && !surface.released());
        assert!(vr.overlays[0].destroyed);
        // パークしている間はランタイムに何も送らないが、届いた画像は保持しておく。
        surface.store(1, 1, &[9; 4]);
        surface.present(&mut vr, 1.0, 0.0, true);
        surface.set_width(&mut vr, 3.0);
        assert_eq!(vr.overlays[0].pixel_submissions, 1);
        assert_eq!(vr.overlays.len(), 1);
        let pose = Pose {
            position: Vec3::Y,
            ..Pose::IDENTITY
        };
        surface.restore(&mut vr, 2.0, pose, 0.5, 0.0).unwrap();
        assert!(!surface.parked() && !surface.hidden());
        assert_eq!(surface.id(), OverlayId(1));
        let o = &vr.overlays[1];
        assert_eq!((o.key.as_str(), o.width_m, o.sort), ("bar", 2.0, 5));
        assert_eq!((o.pose, o.alpha), (pose, 0.5));
        assert_eq!(o.texture.as_ref().unwrap().rgba, [9; 4]);
        // パークしたまま解放しても、破棄したオーバーレイには触らない。
        surface.park(&mut vr);
        surface.release(&mut vr);
        assert!(surface.released() && vr.overlays[1].destroyed);
        assert_eq!(vr.overlays[1].pixel_submissions, 1);
    }

    #[test]
    #[should_panic(expected = "invalid RGBA buffer size")]
    fn rejects_invalid_pixels() {
        let mut vr = MockBackend::default();
        Surface::new(&mut vr, "invalid", 1.0, Pose::IDENTITY)
            .unwrap()
            .store(2, 1, &[0; 4]);
    }
}
