//! 両手のグリップの枠の中を写し取る（QR コードリーダーのため）。枠の四隅を左目に投影した範囲を、ランタイムが合成した
//! 絵から読む。合成の絵を読めるのは OpenVR（Windows）だけで、ほかのランタイムでは使えないことを返す。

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

/// 渡す絵の一辺の上限（画素。大きな枠は縮めて、QR コードを読む時間を抑える）。
const MAX_SIDE: u32 = 2048;

/// 目 `view`（頭の姿勢が `head`）から見た空間の点 `corners` を囲む範囲（絵の幅と高さに対する割合。左、上、右、下。
/// 絵の外は詰める）。どれかの点が目の後ろにあるか、範囲が絵の外なら `None`。
pub fn project(head: Pose, view: &EyeView, corners: &[Vec3]) -> Option<[f32; 4]> {
    let to_eye = (head * view.to_head).inverse();
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for &p in corners {
        let q = to_eye.transform_point(p);
        if q.z >= -1e-4 {
            return None;
        }
        // 正接に直してから、投影の端の正接で割合へ（右と上が正、絵は上の行から）。
        let (tx, ty) = (q.x / -q.z, q.y / -q.z);
        let u = (tx - view.left) / (view.right - view.left);
        let v = (view.up - ty) / (view.up - view.down);
        (x0, y0, x1, y1) = (x0.min(u), y0.min(v), x1.max(u), y1.max(v));
    }
    let r = [x0.max(0.0), y0.max(0.0), x1.min(1.0), y1.min(1.0)];
    (r[0] < r[2] && r[1] < r[3]).then_some(r)
}

/// 一辺が [`MAX_SIDE`] を超える絵を、縦横比を保って縮める（縮めた画素の中心に当たる画素を拾う）。
pub fn shrink(image: MirrorImage) -> MirrorImage {
    let longest = image.width.max(image.height);
    if longest <= MAX_SIDE {
        return image;
    }
    let scale = MAX_SIDE as f32 / longest as f32;
    let w = ((image.width as f32 * scale) as u32).max(1);
    let h = ((image.height as f32 * scale) as u32).max(1);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let sy = ((2 * y as u64 + 1) * image.height as u64 / (2 * h as u64)) as u32;
        for x in 0..w {
            let sx = ((2 * x as u64 + 1) * image.width as u64 / (2 * w as u64)) as u32;
            let i = ((sy * image.width + sx) * 4) as usize;
            rgba.extend_from_slice(&image.rgba[i..i + 4]);
        }
    }
    MirrorImage {
        width: w,
        height: h,
        rgba,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 正面の視野 90 度（正接 ±1）、頭と目が原点の目で、正面 1m の ±0.5m の四角は、絵の中央の半分の範囲になる。
    #[test]
    fn projects_the_frame() {
        let view = EyeView {
            to_head: Pose::IDENTITY,
            left: -1.0,
            right: 1.0,
            up: 1.0,
            down: -1.0,
        };
        let corners = [
            Vec3::new(-0.5, 0.5, -1.0),
            Vec3::new(0.5, 0.5, -1.0),
            Vec3::new(0.5, -0.5, -1.0),
            Vec3::new(-0.5, -0.5, -1.0),
        ];
        assert_eq!(
            project(Pose::IDENTITY, &view, &corners),
            Some([0.25, 0.25, 0.75, 0.75])
        );
        // 絵の外へはみ出す分は詰める。
        let wide = [Vec3::new(-2.0, 0.5, -1.0), Vec3::new(0.0, -0.5, -1.0)];
        assert_eq!(
            project(Pose::IDENTITY, &view, &wide),
            Some([0.0, 0.25, 0.5, 0.75])
        );
        // 目の後ろの点があれば読まない。
        assert!(project(Pose::IDENTITY, &view, &[Vec3::new(0.0, 0.0, 1.0)]).is_none());
    }

    /// 大きな絵は、右端と下端まで含めて縮める。
    #[test]
    fn shrinks_the_whole_image() {
        let (w, h) = (4096u32, 1024u32);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        // 右下の画素に印を付ける。
        let i = (((h - 1) * w + (w - 1)) * 4) as usize;
        rgba[i..i + 4].copy_from_slice(&[255, 0, 0, 255]);
        let out = shrink(MirrorImage {
            width: w,
            height: h,
            rgba,
        });
        assert_eq!((out.width, out.height), (2048, 512));
        let last = ((out.height * out.width - 1) * 4) as usize;
        assert_eq!(&out.rgba[last..last + 4], &[255, 0, 0, 255]);
    }
}
