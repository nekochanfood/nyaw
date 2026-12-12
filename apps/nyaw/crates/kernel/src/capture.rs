//! 両手のグリップの枠の中を写し取る（QR コードリーダーのため）。ランタイムが合成した左目の絵から、枠の四隅を目に
//! 投影した範囲を切り出す。合成の絵を読めるのは OpenVR（Windows）だけで、ほかのランタイムでは使えないことを返す。

use subsystems::vr::{EyeView, MirrorImage, Pose, Vec3};

/// 枠の中を写し取った結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Capture {
    /// 枠の中の絵（RGBA8）。
    Image(MirrorImage),
    /// このランタイムでは写し取れない（OpenXR など）。
    Unavailable,
    /// 写し取れなかった（理由）。
    Failed(String),
}

/// 切り出す絵の一辺の上限（画素。大きすぎる枠を読むのに時間をかけないため）。
const MAX_SIDE: u32 = 2048;

/// 合成の絵 `image`（目 `view` で、頭の姿勢が `head` のときのもの）から、空間の点 `corners` を囲む範囲を切り出す。
/// どれかの点が目の後ろにあるか、範囲が絵の外なら `None`。
pub fn crop(
    image: &MirrorImage,
    head: Pose,
    view: &EyeView,
    corners: &[Vec3],
) -> Option<MirrorImage> {
    let eye = head * view.to_head;
    let to_eye = eye.inverse();
    let (w, h) = (image.width as f32, image.height as f32);
    let mut points = Vec::with_capacity(corners.len());
    for &p in corners {
        let q = to_eye.transform_point(p);
        if q.z >= -1e-4 {
            return None;
        }
        // 正接に直してから、投影の端の正接で画素へ（右と上が正、絵は上の行から）。
        let (tx, ty) = (q.x / -q.z, q.y / -q.z);
        let u = (tx - view.left) / (view.right - view.left) * w;
        let v = (view.up - ty) / (view.up - view.down) * h;
        points.push((u, v));
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (u, v) in points {
        (x0, y0, x1, y1) = (x0.min(u), y0.min(v), x1.max(u), y1.max(v));
    }
    let x0 = x0.floor().max(0.0) as u32;
    let y0 = y0.floor().max(0.0) as u32;
    let x1 = (x1.ceil().min(w) as u32).min(image.width);
    let y1 = (y1.ceil().min(h) as u32).min(image.height);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let (cw, ch) = ((x1 - x0).min(MAX_SIDE), (y1 - y0).min(MAX_SIDE));
    let mut rgba = Vec::with_capacity((cw * ch * 4) as usize);
    for y in y0..y0 + ch {
        let start = ((y * image.width + x0) * 4) as usize;
        rgba.extend_from_slice(&image.rgba[start..start + (cw * 4) as usize]);
    }
    Some(MirrorImage {
        width: cw,
        height: ch,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 正面の視野 90 度（正接 ±1）、頭と目が原点の目で、正面 1m の ±0.25m の四角は、絵の中央の半分の範囲になる。
    #[test]
    fn crops_the_projected_frame() {
        let view = EyeView {
            to_head: Pose::IDENTITY,
            left: -1.0,
            right: 1.0,
            up: 1.0,
            down: -1.0,
        };
        let (w, h) = (100u32, 100u32);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        // 左上の画素（行 25、列 25）に印を付ける。
        let i = ((25 * w + 25) * 4) as usize;
        rgba[i..i + 4].copy_from_slice(&[255, 0, 0, 255]);
        let image = MirrorImage {
            width: w,
            height: h,
            rgba,
        };
        let corners = [
            Vec3::new(-0.5, 0.5, -1.0),
            Vec3::new(0.5, 0.5, -1.0),
            Vec3::new(0.5, -0.5, -1.0),
            Vec3::new(-0.5, -0.5, -1.0),
        ];
        let out = crop(&image, Pose::IDENTITY, &view, &corners).unwrap();
        assert_eq!((out.width, out.height), (50, 50));
        assert_eq!(&out.rgba[0..4], &[255, 0, 0, 255]);
        // 目の後ろの点があれば切り出さない。
        let behind = [Vec3::new(0.0, 0.0, 1.0)];
        assert!(crop(&image, Pose::IDENTITY, &view, &behind).is_none());
    }
}
