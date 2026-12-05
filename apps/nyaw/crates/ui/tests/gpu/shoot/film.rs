//! 録画の絵: 写し取ったオーバーレイ（姿勢、大きさ、不透明度、絵）を、目（原点）から見た 1 コマに描き、ffmpeg で動画と
//! 画像にする。パネルは平らな四角形として透視で貼る（ソフトウェアで描く。コマ数が少ないので速さは要らない）。

use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

use kernel::vr::Vec3;

use super::Quad;
use super::script::View;

/// はめた画面に映す画像の角の半径と、影のぼかし（m）。ウェブサイトのパネルとそろえる（apps/web/src/features/scene.ts）
const SCREEN_RADIUS: f32 = 0.024;
const SCREEN_SHADOW: f32 = 0.016;
/// 影の濃さ
const SHADOW_ALPHA: f32 = 0.25;

/// 絵（RGBA。アルファは乗算しない）
#[derive(Clone)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// 目から見る範囲。正面（-Z）を向いたまま、`view.center` が画面の中央に来るように写す範囲をずらす
pub struct Camera {
    size: (u32, u32),
    /// 奥行き 1m あたりの画素数
    focal: f32,
    /// 画面の中央の向き（奥行き 1m での横と縦）
    center: (f32, f32),
}

impl Camera {
    pub fn new(view: &View, [width, height]: [u32; 2]) -> Self {
        let [x, y, z] = view.center;
        let depth = -z;
        Self {
            size: (width, height),
            focal: width as f32 / (view.width / depth),
            center: (x / depth, y / depth),
        }
    }

    fn project(&self, p: Vec3) -> (f32, f32) {
        let (x, y) = (p.x / -p.z, p.y / -p.z);
        (
            (x - self.center.0) * self.focal + self.size.0 as f32 / 2.0,
            self.size.1 as f32 / 2.0 - (y - self.center.1) * self.focal,
        )
    }

    /// 画素の中心を通る視線（奥行き 1m で正規化）
    fn ray(&self, px: u32, py: u32) -> Vec3 {
        let x = (px as f32 + 0.5 - self.size.0 as f32 / 2.0) / self.focal + self.center.0;
        let y = -(py as f32 + 0.5 - self.size.1 as f32 / 2.0) / self.focal + self.center.1;
        Vec3::new(x, y, -1.0)
    }
}

/// 1 枚のパネルの描き方
pub struct Layer<'a> {
    pub quad: &'a Quad,
    pub image: &'a Image,
    /// 角を丸めて影を付ける（はめた画面に、代わりの画像を映すとき）
    pub framed: bool,
}

/// 1 コマを描く。パネルは `sort` の小さい順に重ねる。
pub fn draw(camera: &Camera, layers: &mut [Layer], background: [u8; 3]) -> Vec<u8> {
    let (w, h) = camera.size;
    let mut out: Vec<f32> = (0..w * h).flat_map(|_| background.map(f32::from)).collect();
    layers.sort_by_key(|l| l.quad.sort);
    for layer in layers.iter() {
        paint(camera, layer, &mut out);
    }
    out.chunks(3)
        .flat_map(|c| [c[0] as u8, c[1] as u8, c[2] as u8, 255])
        .collect()
}

fn paint(camera: &Camera, layer: &Layer, out: &mut [f32]) {
    let q = layer.quad;
    let image = layer.image;
    let half = (
        q.width_m / 2.0,
        q.height_m
            .unwrap_or(q.width_m * image.height as f32 / image.width as f32)
            / 2.0,
    );
    let margin = if layer.framed { SCREEN_SHADOW } else { 0.0 };
    let (position, orientation) = (q.pose.position, q.pose.orientation);
    // 描く範囲: 四隅（影の分を足す）を写した外枠
    let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(sx, sy)| {
        let local = Vec3::new(sx * (half.0 + margin), sy * (half.1 + margin), 0.0);
        camera.project(position + orientation * local)
    });
    let (w, h) = camera.size;
    let clamp = |v: f32, max: u32| v.clamp(0.0, max as f32) as u32;
    let x0 = clamp(
        corners.iter().map(|c| c.0).fold(f32::MAX, f32::min).floor(),
        w,
    );
    let x1 = clamp(
        corners.iter().map(|c| c.0).fold(f32::MIN, f32::max).ceil(),
        w,
    );
    let y0 = clamp(
        corners.iter().map(|c| c.1).fold(f32::MAX, f32::min).floor(),
        h,
    );
    let y1 = clamp(
        corners.iter().map(|c| c.1).fold(f32::MIN, f32::max).ceil(),
        h,
    );
    let normal = orientation * Vec3::Z;
    let inverse = orientation.inverse();
    let plane = position.dot(normal);
    for py in y0..y1 {
        for px in x0..x1 {
            let ray = camera.ray(px, py);
            let facing = ray.dot(normal);
            if facing.abs() < 1e-6 {
                continue;
            }
            let depth = plane / facing;
            if depth <= 0.0 {
                continue;
            }
            let local = inverse * (ray * depth - position);
            let dst = &mut out[((py * w + px) * 3) as usize..][..3];
            let mut coverage = 1.0;
            if layer.framed {
                // 1 画素の長さ（m）で縁をぼかす
                let pixel = depth / camera.focal;
                let edge = rounded(local.x, local.y, half, SCREEN_RADIUS);
                coverage = (0.5 - edge / pixel).clamp(0.0, 1.0);
                let shade = 1.0 - (edge / SCREEN_SHADOW).clamp(0.0, 1.0);
                let shadow = SHADOW_ALPHA * shade * shade * q.alpha * (1.0 - coverage);
                for c in dst.iter_mut() {
                    *c *= 1.0 - shadow;
                }
            }
            let (u, v) = (
                local.x / (2.0 * half.0) + 0.5,
                0.5 - local.y / (2.0 * half.1),
            );
            if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
                continue;
            }
            let [r, g, b, a] = sample(image, u, v);
            let a = a * coverage * q.alpha;
            for (c, s) in dst.iter_mut().zip([r, g, b]) {
                *c = *c * (1.0 - a) + s * a;
            }
        }
    }
}

/// 角の丸い四角形（中心から半分の幅と高さ `half`）の縁までの距離。内側は負。
fn rounded(x: f32, y: f32, half: (f32, f32), radius: f32) -> f32 {
    let qx = x.abs() - (half.0 - radius);
    let qy = y.abs() - (half.1 - radius);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius
}

/// 双線形で 1 点を取る（色はアルファで重み付けして混ぜ、縁に透明な所の色を混ぜない）。
fn sample(image: &Image, u: f32, v: f32) -> [f32; 4] {
    let (w, h) = (image.width as i64, image.height as i64);
    let x = u * w as f32 - 0.5;
    let y = v * h as f32 - 0.5;
    let (fx, fy) = (x - x.floor(), y - y.floor());
    let (x0, y0) = (x.floor() as i64, y.floor() as i64);
    let mut rgb = [0.0f32; 3];
    let mut alpha = 0.0;
    for (dx, dy, weight) in [
        (0, 0, (1.0 - fx) * (1.0 - fy)),
        (1, 0, fx * (1.0 - fy)),
        (0, 1, (1.0 - fx) * fy),
        (1, 1, fx * fy),
    ] {
        let (sx, sy) = ((x0 + dx).clamp(0, w - 1), (y0 + dy).clamp(0, h - 1));
        let p = &image.rgba[((sy * w + sx) * 4) as usize..][..4];
        let a = f32::from(p[3]) / 255.0 * weight;
        for (c, s) in rgb.iter_mut().zip(&p[..3]) {
            *c += f32::from(*s) * a;
        }
        alpha += a;
    }
    if alpha > 0.0 {
        rgb = rgb.map(|c| c / alpha);
    }
    [rgb[0], rgb[1], rgb[2], alpha]
}

/// 面積の比で縮める（色はアルファで重み付けする）。
pub fn shrink(image: &Image, width: u32, height: u32) -> Image {
    let (sx, sy) = (
        image.width as f32 / width as f32,
        image.height as f32 / height as f32,
    );
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    let span = |from: f32, to: f32, i: u32| (to.min(i as f32 + 1.0) - from.max(i as f32)).max(0.0);
    for oy in 0..height {
        let (y0, y1) = (oy as f32 * sy, (oy + 1) as f32 * sy);
        for ox in 0..width {
            let (x0, x1) = (ox as f32 * sx, (ox + 1) as f32 * sx);
            let mut rgb = [0.0f32; 3];
            let (mut alpha, mut area) = (0.0, 0.0);
            for iy in y0 as u32..(y1.ceil() as u32).min(image.height) {
                for ix in x0 as u32..(x1.ceil() as u32).min(image.width) {
                    let weight = span(x0, x1, ix) * span(y0, y1, iy);
                    let p = &image.rgba[((iy * image.width + ix) * 4) as usize..][..4];
                    let a = f32::from(p[3]) * weight;
                    for (c, s) in rgb.iter_mut().zip(&p[..3]) {
                        *c += f32::from(*s) * a;
                    }
                    alpha += a;
                    area += weight;
                }
            }
            let color = if alpha > 0.0 {
                rgb.map(|c| (c / alpha).round() as u8)
            } else {
                [0; 3]
            };
            rgba.extend(color);
            rgba.push((alpha / area).round() as u8);
        }
    }
    Image {
        width,
        height,
        rgba,
    }
}

/// `#rrggbb` を色にする。
pub fn color(hex: &str) -> [u8; 3] {
    let hex = hex.trim_start_matches('#');
    let channel = |i: usize| {
        u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or_else(|_| panic!("not a color: #{hex}"))
    };
    [channel(0), channel(2), channel(4)]
}

/// 同じ大きさのコマ（RGBA）を、ffmpeg で `out` に書き出す。`args` は書き出し方（コーデックなど）。
fn ffmpeg(
    size: (u32, u32),
    fps: u32,
    frames: impl Iterator<Item = Vec<u8>>,
    args: &[&str],
    out: &Path,
) {
    std::fs::create_dir_all(out.parent().unwrap()).unwrap();
    let mut child = Command::new("ffmpeg")
        .args([
            "-y",
            "-loglevel",
            "error",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
        ])
        .args([
            "-s",
            &format!("{}x{}", size.0, size.1),
            "-r",
            &fps.to_string(),
        ])
        .args(["-i", "-"])
        .args(args)
        .arg(out)
        .stdin(Stdio::piped())
        .spawn()
        .expect("ffmpeg is needed to write videos (put it on PATH)");
    let mut stdin = child.stdin.take().unwrap();
    for frame in frames {
        stdin.write_all(&frame).expect("ffmpeg stopped reading");
    }
    drop(stdin);
    let status = child.wait().unwrap();
    assert!(status.success(), "ffmpeg failed to write {}", out.display());
}

/// コマを H.264 の MP4 にする（どのブラウザでも再生でき、ページを読み込みながら再生を始められる形）。
pub fn mp4(size: (u32, u32), fps: u32, frames: impl Iterator<Item = Vec<u8>>, out: &Path) {
    #[rustfmt::skip]
    let args = [
        "-c:v", "libx264", "-preset", "slow", "-crf", "20", "-pix_fmt", "yuv420p",
        "-vf", "scale=out_color_matrix=bt709:out_range=tv",
        "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
        "-movflags", "+faststart",
    ];
    ffmpeg(size, fps, frames, &args, out);
}

/// 1 コマを WebP にする。
pub fn webp(size: (u32, u32), frame: Vec<u8>, out: &Path) {
    let args = ["-frames:v", "1", "-c:v", "libwebp", "-quality", "90"];
    ffmpeg(size, 1, std::iter::once(frame), &args, out);
}

/// 画像（ffmpeg が読める形式なら何でも）を読む。
pub fn decode(path: &Path) -> Image {
    let output = Command::new("ffmpeg")
        .args(["-loglevel", "error", "-i"])
        .arg(path)
        .args(["-f", "image2pipe", "-c:v", "png", "-pix_fmt", "rgba", "-"])
        .output()
        .expect("ffmpeg is needed to read images (put it on PATH)");
    assert!(
        output.status.success(),
        "ffmpeg cannot read {}",
        path.display()
    );
    let mut reader = png::Decoder::new(std::io::Cursor::new(output.stdout))
        .read_info()
        .unwrap();
    let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut rgba).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgba);
    rgba.truncate(info.buffer_size());
    Image {
        width: info.width,
        height: info.height,
        rgba,
    }
}

/// PNG で書き出す。
pub fn png(image: &Image, path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let out = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    let mut png = png::Encoder::new(out, image.width, image.height);
    png.set_color(png::ColorType::Rgba);
    png.set_compression(png::Compression::High);
    png.write_header()
        .unwrap()
        .write_image_data(&image.rgba)
        .unwrap();
}
