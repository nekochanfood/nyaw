//! 両手のグリップの枠の中を写し取る（QR コードリーダーのため）。枠の四隅を左目に投影した範囲を、ランタイムが合成した
//! 絵から読む。合成の絵を読めるのは OpenVR（Windows）だけで、ほかのランタイムでは使えないことを返す。

use subsystems::vr::{EyeView, MirrorImage, Pose, Vec2, Vec3};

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

/// キャンセル時は受信側だけを捨て、次の撮影に古い結果を渡さない。
pub(super) fn begin(
    backend: &mut dyn subsystems::vr::VrBackend,
    head: Pose,
    corners: &[Vec3],
) -> Result<std::sync::mpsc::Receiver<Capture>, Capture> {
    use subsystems::vr::Eye;
    if !backend.can_mirror() {
        return Err(Capture::Unavailable);
    }
    let view = backend
        .eye_view(Eye::Left)
        .ok_or_else(|| Capture::Failed("the eye view is unknown".into()))?;
    let p = project(head, &view, corners)
        .ok_or_else(|| Capture::Failed("the frame is outside the view".into()))?;
    let read = backend
        .begin_mirror(Eye::Left, p.region)
        .map_err(Capture::Failed)?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("mirror-read".into())
        .spawn(move || {
            let result = match read() {
                Ok((mut image, region)) => {
                    mask(&mut image, region, &p.corners);
                    Capture::Image(shrink(image))
                }
                Err(e) => Capture::Failed(e),
            };
            let _ = tx.send(result);
        })
        .map_err(|e| Capture::Failed(e.to_string()))?;
    Ok(rx)
}

/// 渡す絵の一辺の上限（画素。大きな枠は縮めて、QR コードを読む時間を抑える）。
const MAX_SIDE: u32 = 2048;

/// 目に投影した枠: 囲む範囲（絵の幅と高さに対する割合。左、上、右、下。絵の外は詰める）と、四隅の位置（同じ割合）。
#[derive(Debug, Clone, PartialEq)]
pub struct Projected {
    pub region: [f32; 4],
    pub corners: Vec<Vec2>,
}

/// 目 `view`（頭の姿勢が `head`）から見た空間の点 `corners`（枠の周りの順）を投影する。どれかの点が目の後ろに
/// あるか、範囲が絵の外なら `None`。
pub fn project(head: Pose, view: &EyeView, corners: &[Vec3]) -> Option<Projected> {
    let to_eye = (head * view.to_head).inverse();
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    let mut points = Vec::with_capacity(corners.len());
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
        points.push(Vec2::new(u, v));
    }
    let r = [x0.max(0.0), y0.max(0.0), x1.min(1.0), y1.min(1.0)];
    (r[0] < r[2] && r[1] < r[3]).then_some(Projected {
        region: r,
        corners: points,
    })
}

/// 範囲 `region`（画素の境に合わせて実際に読んだ範囲）の絵 `image` のうち、投影した枠 `corners`（凸の四角形）の外を白く塗る（範囲は四角形を囲む
/// 長方形なので、枠の線の外に見えていた QR コードを読まないため）。
pub fn mask(image: &mut MirrorImage, region: [f32; 4], corners: &[Vec2]) {
    let (w, h) = (image.width as f32, image.height as f32);
    let to_px = |p: Vec2| {
        Vec2::new(
            (p.x - region[0]) / (region[2] - region[0]) * w,
            (p.y - region[1]) / (region[3] - region[1]) * h,
        )
    };
    let quad: Vec<Vec2> = corners.iter().map(|&p| to_px(p)).collect();
    let n = quad.len();
    if n < 3 {
        return;
    }
    // 辺の向きにかかわらず、すべての辺の同じ側にあれば内側（凸の多角形）。
    let inside = |p: Vec2| {
        let sides = (0..n).map(|i| (quad[(i + 1) % n] - quad[i]).perp_dot(p - quad[i]));
        let (mut pos, mut neg) = (false, false);
        for s in sides {
            pos |= s > 0.0;
            neg |= s < 0.0;
        }
        !(pos && neg)
    };
    for y in 0..image.height {
        for x in 0..image.width {
            if !inside(Vec2::new(x as f32 + 0.5, y as f32 + 0.5)) {
                let i = ((y * image.width + x) * 4) as usize;
                image.rgba[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
    }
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
        let projected = project(Pose::IDENTITY, &view, &corners).unwrap();
        assert_eq!(projected.region, [0.25, 0.25, 0.75, 0.75]);
        assert_eq!(projected.corners[0], Vec2::new(0.25, 0.25));
        // 上下非対称な視野では正面が画像の中央からずれる。
        let asymmetric = EyeView {
            up: 0.75,
            down: -1.25,
            ..view
        };
        let projected = project(Pose::IDENTITY, &asymmetric, &corners).unwrap();
        assert_eq!(projected.region, [0.25, 0.125, 0.75, 0.625]);
        // 絵の外へはみ出す分は詰める。
        let wide = [Vec3::new(-2.0, 0.5, -1.0), Vec3::new(0.0, -0.5, -1.0)];
        let wide = project(Pose::IDENTITY, &view, &wide).unwrap();
        assert_eq!(wide.region, [0.0, 0.25, 0.5, 0.75]);
        // 目の後ろの点があれば読まない。
        assert!(project(Pose::IDENTITY, &view, &[Vec3::new(0.0, 0.0, 1.0)]).is_none());
    }

    #[test]
    fn cancelled_readback_cannot_replace_the_next_image() {
        let mut backend = subsystems::vr::mock::MockBackend {
            eye_view: Some(EyeView {
                to_head: Pose::IDENTITY,
                left: -1.0,
                right: 1.0,
                up: 1.0,
                down: -1.0,
            }),
            ..Default::default()
        };
        let corners = [
            Vec3::new(-0.5, 0.5, -1.0),
            Vec3::new(0.5, 0.5, -1.0),
            Vec3::new(0.5, -0.5, -1.0),
            Vec3::new(-0.5, -0.5, -1.0),
        ];
        let mut start = |value| {
            backend.mirror = Some(MirrorImage {
                width: 4,
                height: 4,
                rgba: vec![value; 64],
            });
            begin(&mut backend, Pose::IDENTITY, &corners).unwrap()
        };
        drop(start(1));
        let result = start(2)
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        assert_eq!(
            result,
            Capture::Image(MirrorImage {
                width: 2,
                height: 2,
                rgba: vec![2; 16],
            })
        );
    }

    /// 斜めの枠を囲む長方形のうち、枠の外の隅は白く塗り、内側は残す。
    #[test]
    fn masks_outside_the_frame() {
        let (w, h) = (10u32, 10u32);
        let mut image = MirrorImage {
            width: w,
            height: h,
            rgba: vec![0; (w * h * 4) as usize],
        };
        // 範囲いっぱいの菱形。
        let diamond = [
            Vec2::new(0.5, 0.0),
            Vec2::new(1.0, 0.5),
            Vec2::new(0.5, 1.0),
            Vec2::new(0.0, 0.5),
        ];
        mask(&mut image, [0.0, 0.0, 1.0, 1.0], &diamond);
        let px = |x: u32, y: u32| image.rgba[((y * w + x) * 4) as usize];
        assert_eq!(px(0, 0), 255);
        assert_eq!(px(9, 9), 255);
        assert_eq!(px(5, 5), 0);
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
