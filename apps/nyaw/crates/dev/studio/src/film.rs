//! 目から見た画像: 写し取ったパネル（姿勢、大きさ、不透明度、画像）を、目（原点）から見た1枚に描画する。パネルは平らな
//! 四角形として透視で貼る（ソフトウェアで描画する。フレーム数が少ないので速さは要らない）。

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use glam::Vec3;

use crate::roles::Roles;
use crate::script::{FlatCrop, Picture, Script, View};
use crate::{Image, Panel, Panels};

/// 代わりに写す画像の角の半径（m。パネルのピクセル数が分からないときだけ使う）と、影のぼかし（m）。
/// ウェブサイトのパネルとそろえる（apps/web/src/features/scene.ts）
const RADIUS: f32 = 0.024;
const SHADOW: f32 = 0.016;
/// 影の濃さ
const SHADOW_ALPHA: f32 = 0.25;

/// 目から見る範囲。正面（-Z）を向いたまま、`view.center` が画面の中央に来るように写す範囲をずらす
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    size: (u32, u32),
    /// 奥行き 1m あたりのピクセル数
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

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// 点を画面のピクセル位置にする
    pub fn project(&self, p: Vec3) -> (f32, f32) {
        let (x, y) = (p.x / -p.z, p.y / -p.z);
        (
            (x - self.center.0) * self.focal + self.size.0 as f32 / 2.0,
            self.size.1 as f32 / 2.0 - (y - self.center.1) * self.focal,
        )
    }

    /// ピクセルの中心を通る視線（奥行き 1m で正規化）
    fn ray(&self, px: u32, py: u32) -> Vec3 {
        let x = (px as f32 + 0.5 - self.size.0 as f32 / 2.0) / self.focal + self.center.0;
        let y = -(py as f32 + 0.5 - self.size.1 as f32 / 2.0) / self.focal + self.center.1;
        Vec3::new(x, y, -1.0)
    }
}

/// 1枚のパネルの描画方法
pub struct Layer<'a> {
    pub panel: &'a Panel,
    pub image: &'a Image,
    /// 角を丸めて影を付ける（代わりの画像を写すとき）
    pub framed: bool,
}

/// 1枚を描画する（RGBA）。パネルは `sort` の小さい順に重ねる。
pub fn draw(camera: &Camera, layers: &mut [Layer], background: [u8; 3]) -> Vec<u8> {
    let (w, h) = camera.size;
    let mut out: Vec<f32> = (0..w * h).flat_map(|_| background.map(f32::from)).collect();
    layers.sort_by_key(|l| l.panel.sort);
    for layer in layers.iter() {
        paint(camera, layer, &mut out);
    }
    out.chunks(3)
        .flat_map(|c| {
            [
                c[0].round() as u8,
                c[1].round() as u8,
                c[2].round() as u8,
                255,
            ]
        })
        .collect()
}

fn paint(camera: &Camera, layer: &Layer, out: &mut [f32]) {
    let (q, image) = (layer.panel, layer.image);
    let half = (
        q.width_m / 2.0,
        q.height_m
            .unwrap_or(q.width_m * image.height as f32 / image.width as f32)
            / 2.0,
    );
    let margin = if layer.framed { SHADOW } else { 0.0 };
    let (position, orientation) = (q.position, q.orientation);
    // 描く範囲: 四隅（影の分を足す）を写した外枠
    let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(sx, sy)| {
        let local = Vec3::new(sx * (half.0 + margin), sy * (half.1 + margin), 0.0);
        camera.project(position + orientation * local)
    });
    let (w, h) = camera.size;
    let span = |pick: fn(&(f32, f32)) -> f32, max: u32| {
        let lo = corners.iter().map(pick).fold(f32::MAX, f32::min).floor();
        let hi = corners.iter().map(pick).fold(f32::MIN, f32::max).ceil();
        let clamp = |v: f32| v.clamp(0.0, max as f32) as u32;
        clamp(lo)..clamp(hi)
    };
    let (xs, ys) = (span(|c| c.0, w), span(|c| c.1, h));
    let normal = orientation * Vec3::Z;
    let inverse = orientation.inverse();
    let plane = position.dot(normal);
    for py in ys {
        for px in xs.clone() {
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
                // 1ピクセルの長さ（m）で縁をぼかす
                let pixel = depth / camera.focal;
                let edge = rounded(local.x, local.y, half, radius(q).min(half.0.min(half.1)));
                coverage = (0.5 - edge / pixel).clamp(0.0, 1.0);
                let shade = 1.0 - (edge / SHADOW).clamp(0.0, 1.0);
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

/// 代わりに写す画像の角の半径（m）。アプリのパネルの角は、パネルのピクセル数で `design::radius::XL`（`px`）なので、
/// 密度（1m あたりのピクセル数）が違うパネル（ミラーリングした画面など）でも、角を囲む線と同心になるようにする。
/// 代わりの画像は元のパネルの高さのまま写すため、元の画像の高さとの比で密度が分かる。
fn radius(panel: &Panel) -> f32 {
    match (panel.height(), panel.texture.as_deref()) {
        (Some(height), Some(texture)) if height > 0.0 && texture.height > 0 => {
            design::radius::XL * height / texture.height as f32
        }
        _ => RADIUS,
    }
}

/// 角の丸い四角形（中心から半分の幅と高さ `half`）の縁までの距離。内側は負。
fn rounded(x: f32, y: f32, half: (f32, f32), radius: f32) -> f32 {
    let qx = x.abs() - (half.0 - radius);
    let qy = y.abs() - (half.1 - radius);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius
}

/// 双線形で1点を取る（色はアルファで重み付けして混ぜ、縁に透明な箇所の色を混ぜない）。
fn sample(image: &Image, u: f32, v: f32) -> [f32; 4] {
    let (w, h) = (i64::from(image.width), i64::from(image.height));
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
        let p = image.pixel(sx as u32, sy as u32);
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

/// シナリオの1枚の画像（`still`、`record`）の描画設定: 見る範囲、写す役割、代わりの画像、背景色。
pub struct Composer {
    size: (u32, u32),
    camera: Option<Camera>,
    flat: BTreeMap<String, FlatCrop>,
    roles: Roles,
    panels: Vec<String>,
    replaced: BTreeMap<String, Image>,
    background: [u8; 3],
}

impl Composer {
    /// `theme` の背景色で描画する。代わりの画像は `load` で読む（シナリオのディレクトリーから）。
    pub fn new(
        script: &Script,
        picture: &Picture,
        theme: &str,
        load: impl Fn(&Path) -> Result<Image, String>,
    ) -> Result<Self, String> {
        let background = picture
            .background
            .get(theme)
            .ok_or_else(|| format!("no background for {theme}"))?;
        let mut replaced = BTreeMap::new();
        for (role, path) in &picture.replace {
            replaced.insert(role.clone(), load(&script.dir.join(path))?);
        }
        Ok(Self {
            size: picture.size.into(),
            camera: picture
                .view
                .as_ref()
                .map(|v| Camera::new(&script.view(v), picture.size)),
            flat: picture.flat.clone(),
            roles: script.roles(),
            panels: picture.panels.clone(),
            replaced,
            background: crate::image::color(background)?,
        })
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// 見えているパネルのうち、写す役割のものを描く（RGBA）。
    /// 代わりの画像は、パネルの高さのまま、画像の縦横比の幅で写す（アプリが内容の縦横比に合わせてパネルの幅を変えても、
    /// 写す画像は跳ねない）。
    pub fn draw(&self, panels: &Panels) -> Vec<u8> {
        let Some(camera) = &self.camera else {
            return self.draw_flat(panels);
        };
        let shapes: Vec<(Panel, &Image, bool)> = panels
            .values()
            .filter(|p| p.shown())
            .filter_map(|panel| {
                let role = self.roles.of(panel)?;
                self.panels.iter().any(|p| p == role).then_some(())?;
                Some(match self.replaced.get(role) {
                    Some(image) => {
                        let height = panel.height()?;
                        let shaped = Panel {
                            width_m: height * image.width as f32 / image.height as f32,
                            height_m: Some(height),
                            ..panel.clone()
                        };
                        (shaped, image, true)
                    }
                    None => (panel.clone(), panel.texture.as_deref()?, false),
                })
            })
            .collect();
        let mut layers: Vec<Layer> = shapes
            .iter()
            .map(|(panel, image, framed)| Layer {
                panel,
                image,
                framed: *framed,
            })
            .collect();
        draw(camera, &mut layers, self.background)
    }

    fn draw_flat(&self, panels: &Panels) -> Vec<u8> {
        let [r, g, b] = self.background;
        let mut out = Image::filled(self.size.0, self.size.1, [r, g, b, 255]);
        let mut layers: Vec<_> = panels.values().filter(|p| p.shown()).collect();
        layers.sort_by_key(|p| p.sort);
        for panel in layers {
            let Some(role) = self.roles.of(panel) else {
                continue;
            };
            let Some(&crop) = self.flat.get(role) else {
                continue;
            };
            let (left, top, w, h, dx, dy, dw, dh) = crop.parts();
            let Some(image) = &panel.texture else {
                continue;
            };
            assert!(
                w <= image.width.saturating_sub(left) && h <= image.height.saturating_sub(top),
                "crop outside {role}"
            );
            let scaled = (dw != w || dh != h).then(|| {
                let mut part = Image::new(w, h);
                for y in 0..h {
                    for x in 0..w {
                        part.set_pixel(x, y, image.pixel(left + x, top + y));
                    }
                }
                part.shrink(dw, dh)
            });
            for y in 0..dh {
                for x in 0..dw {
                    let src = match &scaled {
                        Some(s) => s.pixel(x, y),
                        None => image.pixel(left + x, top + y),
                    };
                    let a = src[3] as f32 / 255.0 * panel.alpha;
                    let mut dst = out.pixel(dx + x, dy + y);
                    for i in 0..3 {
                        dst[i] = (dst[i] as f32 * (1.0 - a) + src[i] as f32 * a).round() as u8;
                    }
                    out.set_pixel(dx + x, dy + y, dst);
                }
            }
        }
        out.rgba
    }
}

/// 1枚のパネルの画像の遷移を、縦に並べた1枚にする。`frames` はアプリのフレームごとの、始まりからの秒と、その
/// ときのパネルの画像（見えていなければ `None`）。パネルが見えてからの、1秒あたり `fps` フレームの等間隔の時刻ごとに、その時刻
/// までに届いた最後の画像を並べ、始めと終わりの変わらないフレームは1つにする（画像が変わり始めた所から、変わり終えた所まで）。
pub fn strip(frames: &[(f64, Option<Arc<Image>>)], fps: u32) -> Result<Image, String> {
    let shown: Vec<(f64, &Image)> = frames
        .iter()
        .skip_while(|(_, image)| image.is_none())
        .filter_map(|(at, image)| Some((*at, image.as_deref()?)))
        .collect();
    let (Some((start, first)), Some((end, _))) = (shown.first(), shown.last()) else {
        return Err("the panel was not shown".into());
    };
    if let Some((_, other)) = shown
        .iter()
        .find(|(_, i)| (i.width, i.height) != (first.width, first.height))
    {
        return Err(format!(
            "the picture changed its size from {}x{} to {}x{}",
            first.width, first.height, other.width, other.height
        ));
    }
    let count = ((end - start) * f64::from(fps) + 1e-6).floor() as usize + 1;
    let mut picked: Vec<&Image> = (0..count)
        .map(|i| {
            let t = start + i as f64 / f64::from(fps);
            let at = shown.partition_point(|(at, _)| *at <= t + 1e-9);
            shown[at.max(1) - 1].1
        })
        .collect();
    let same = |a: &Image, b: &Image| a.rgba == b.rgba;
    while picked.len() > 1 && same(picked[picked.len() - 1], picked[picked.len() - 2]) {
        picked.pop();
    }
    let lead = picked.windows(2).take_while(|w| same(w[0], w[1])).count();
    picked.drain(..lead);
    Ok(Image {
        width: first.width,
        height: first.height * picked.len() as u32,
        rgba: picked.iter().flat_map(|i| i.rgba.iter().copied()).collect(),
    })
}

/// アプリのフレームごとに写し取ったパネル（始まりからの秒と、そのときの状態）を、1秒あたり `fps` フレームの等間隔に並べ直す。
/// フレーム時刻の前後のフレームから、位置、向き、大きさ、不透明度を補間する（アプリのフレーム間隔がばらついても、アニメーションが
/// 滑らかになる）。画像と表示状態は、近い方のフレームのものにする。
pub fn resample(samples: &[(f64, Panels)], fps: u32) -> Vec<Panels> {
    let (Some((start, _)), Some((end, _))) = (samples.first(), samples.last()) else {
        return Vec::new();
    };
    // 割り切れる長さが浮動小数点で少し短くなっても、最後のフレームを落とさない
    let count = ((end - start) * f64::from(fps) + 1e-6).floor() as usize + 1;
    (0..count)
        .map(|i| {
            let t = start + i as f64 / f64::from(fps);
            let after = samples
                .partition_point(|(at, _)| *at < t)
                .min(samples.len() - 1);
            let before = after.saturating_sub(1);
            let ((ta, a), (tb, b)) = (&samples[before], &samples[after]);
            let f = if tb > ta {
                ((t - ta) / (tb - ta)) as f32
            } else {
                1.0
            };
            let mut frame = if f < 0.5 { a.clone() } else { b.clone() };
            for (id, panel) in &mut frame {
                if let (Some(pa), Some(pb)) = (a.get(id), b.get(id))
                    && pa.shown()
                    && pb.shown()
                {
                    panel.position = pa.position.lerp(pb.position, f);
                    panel.orientation = pa.orientation.slerp(pb.orientation, f);
                    panel.width_m = pa.width_m + (pb.width_m - pa.width_m) * f;
                    panel.alpha = pa.alpha + (pb.alpha - pa.alpha) * f;
                    // 高さも補間する。決めていなければ画像の縦横比から出すため、縦横比が変わる間（ミラーリング画面が仮の画像から
                    // 映した画像に替わるときなど）に、幅と近い方の画像の縦横比から出すと高さが跳ねる
                    if let (Some(ha), Some(hb)) = (pa.height(), pb.height()) {
                        panel.height_m = Some(ha + (hb - ha) * f);
                    }
                }
            }
            frame
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use glam::Quat;

    use super::*;
    use crate::script::parse;

    const VIEW: View = View {
        center: [0.0, 0.0, -1.0],
        width: 1.0,
    };

    fn at(frame: &[u8], size: (u32, u32), x: u32, y: u32) -> [u8; 4] {
        let i = ((y * size.0 + x) * 4) as usize;
        frame[i..i + 4].try_into().unwrap()
    }

    fn panel(width_m: f32, z: f32, image: Image) -> Panel {
        Panel {
            width_m,
            position: Vec3::new(0.0, 0.0, z),
            texture: Some(Arc::new(image)),
            ..Panel::default()
        }
    }

    #[test]
    fn the_view_centre_lands_in_the_middle() {
        let camera = Camera::new(
            &View {
                center: [0.2, -0.1, -2.0],
                width: 1.0,
            },
            [100, 50],
        );
        let (x, y) = camera.project(Vec3::new(0.2, -0.1, -2.0));
        assert!((x - 50.0).abs() < 1e-4 && (y - 25.0).abs() < 1e-4);
        // その奥行きで幅 1m が画面の幅になる
        let (right, _) = camera.project(Vec3::new(0.7, -0.1, -2.0));
        assert!((right - 100.0).abs() < 1e-3);
        assert_eq!(camera.size(), (100, 50));
    }

    #[test]
    fn a_panel_covers_its_projection_and_layers_follow_sort() {
        let camera = Camera::new(&VIEW, [20, 20]);
        let red = panel(0.5, -1.0, Image::filled(4, 4, [255, 0, 0, 255]));
        let blue = Panel {
            sort: 1,
            width_m: 0.2,
            ..panel(0.2, -1.0, Image::filled(4, 4, [0, 0, 255, 255]))
        };
        let mut layers = [
            Layer {
                panel: &blue,
                image: blue.texture.as_ref().unwrap(),
                framed: false,
            },
            Layer {
                panel: &red,
                image: red.texture.as_ref().unwrap(),
                framed: false,
            },
        ];
        let frame = draw(&camera, &mut layers, [0, 255, 0]);
        assert_eq!(
            at(&frame, (20, 20), 10, 10),
            [0, 0, 255, 255],
            "blue is on top"
        );
        assert_eq!(at(&frame, (20, 20), 6, 10), [255, 0, 0, 255]);
        assert_eq!(at(&frame, (20, 20), 1, 1), [0, 255, 0, 255], "background");
    }

    #[test]
    fn transparency_and_alpha_blend_with_what_is_behind() {
        let camera = Camera::new(&VIEW, [10, 10]);
        let mut half = panel(1.0, -1.0, Image::filled(2, 2, [255, 255, 255, 255]));
        half.alpha = 0.5;
        let clear = panel(1.0, -1.0, Image::new(2, 2));
        let mut layers = [
            Layer {
                panel: &half,
                image: half.texture.as_ref().unwrap(),
                framed: false,
            },
            Layer {
                panel: &clear,
                image: clear.texture.as_ref().unwrap(),
                framed: false,
            },
        ];
        let frame = draw(&camera, &mut layers, [0, 0, 0]);
        let grey = at(&frame, (10, 10), 5, 5);
        assert!(grey[..3].iter().all(|c| c.abs_diff(128) <= 1), "{grey:?}");
    }

    #[test]
    fn panels_behind_the_eye_or_edge_on_are_not_drawn() {
        let camera = Camera::new(&VIEW, [10, 10]);
        let behind = panel(1.0, 1.0, Image::filled(2, 2, [255; 4]));
        let edge_on = Panel {
            orientation: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
            ..panel(1.0, -1.0, Image::filled(2, 2, [255; 4]))
        };
        for p in [&behind, &edge_on] {
            let mut layers = [Layer {
                panel: p,
                image: p.texture.as_ref().unwrap(),
                framed: false,
            }];
            let frame = draw(&camera, &mut layers, [0, 0, 0]);
            assert!(frame.chunks(4).all(|c| c == [0, 0, 0, 255]));
        }
    }

    #[test]
    fn framed_images_get_rounded_corners_and_a_shadow() {
        let camera = Camera::new(&VIEW, [200, 200]);
        // 1m あたり1000ピクセル（アプリのパネルと同じ密度）
        let screen = panel(0.5, -1.0, Image::filled(500, 500, [255, 255, 255, 255]));
        let mut layers = [Layer {
            panel: &screen,
            image: screen.texture.as_ref().unwrap(),
            framed: true,
        }];
        let frame = draw(&camera, &mut layers, [100, 100, 100]);
        let size = (200, 200);
        // 中央は画像、角は丸めて地が見え、外のすぐそばは影で暗い
        assert_eq!(at(&frame, size, 100, 100), [255, 255, 255, 255]);
        let corner = at(&frame, size, 50, 50)[0];
        assert!(corner <= 100, "{corner}");
        let shadow = at(&frame, size, 100, 152)[0];
        assert!(shadow < 100, "{shadow}");
        assert_eq!(at(&frame, size, 100, 199), [100, 100, 100, 255]);
    }

    #[test]
    fn the_corner_radius_follows_the_panel_density() {
        // 1m あたり1000ピクセルなら、`radius::XL`（`px`）がそのまま m になり、密度が倍なら半分になる
        let sparse = panel(1.0, -1.0, Image::new(1000, 1000));
        let dense = panel(1.0, -1.0, Image::new(2000, 2000));
        assert!((radius(&sparse) - 0.024).abs() < 1e-6);
        assert!((radius(&dense) - 0.012).abs() < 1e-6);
        let bare = Panel {
            texture: None,
            ..sparse
        };
        assert_eq!(radius(&bare), RADIUS);
    }

    #[test]
    fn rounded_rectangles_measure_the_distance_to_the_edge() {
        let half = (1.0, 0.5);
        assert!((rounded(0.0, 0.0, half, 0.1) + 0.5).abs() < 1e-6);
        assert!((rounded(1.5, 0.0, half, 0.1) - 0.5).abs() < 1e-6);
        // 角は丸い: 角の頂点は縁の外
        let corner = rounded(1.0, 0.5, half, 0.1);
        assert!((corner - (0.1 * 2f32.sqrt() - 0.1)).abs() < 1e-6);
    }

    #[test]
    fn sampling_ignores_the_colour_of_transparent_pixels() {
        let mut image = Image::new(2, 1);
        image.set_pixel(0, 0, [255, 0, 0, 255]);
        let [r, g, b, a] = sample(&image, 0.5, 0.5);
        assert_eq!([r, g, b], [255.0, 0.0, 0.0]);
        assert!((a - 0.5).abs() < 1e-6);
        assert_eq!(sample(&Image::new(1, 1), 0.5, 0.5), [0.0; 4]);
    }

    #[test]
    fn the_composer_draws_the_wanted_roles_and_replaces_images() {
        let dir = std::env::temp_dir().join(format!("studio-film-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("desk.png"), b"").unwrap();
        let script = parse(
            r##"
out_dir = "."
looks = [{ theme = "dark", lang = "en" }]
[views.front]
center = [0.0, 0.0, -1.0]
width = 1.0
[[shot]]
name = "a"
steps = [{ still = { out = "a.png", size = [10, 10], view = "front", panels = ["screen", "wrist"], replace = { screen = "desk.png" }, background = { dark = "#000000" } } }]
"##,
            &dir,
        )
        .unwrap();
        let crate::script::Step::Still(picture) = &script.shots[0].steps[0] else {
            panic!()
        };
        let green = |_: &Path| Ok(Image::filled(2, 2, [0, 255, 0, 255]));
        let composer = Composer::new(&script, picture, "dark", green).unwrap();
        assert_eq!(composer.size(), (10, 10));
        let mut panels = Panels::new();
        // 画面は代わりの画像（緑）で描く。ダッシュボードは写す役割ではないので描かない
        panels.insert(
            0,
            panel(1.0, -1.0, Image::filled(1000, 1000, [255, 0, 0, 255])),
        );
        panels.insert(
            1,
            Panel {
                sort: 1,
                ..panel(1.024, -0.9, Image::filled(1024, 118, [0, 0, 255, 255]))
            },
        );
        let frame = composer.draw(&panels);
        assert_eq!(at(&frame, (10, 10), 5, 5), [0, 255, 0, 255]);
        // 背景色の誤りと、読めない画像はエラーとして返す
        assert!(Composer::new(&script, picture, "light", green).is_err());
        let fail = |_: &Path| Err("cannot read".to_string());
        assert_eq!(
            Composer::new(&script, picture, "dark", fail).err().unwrap(),
            "cannot read"
        );
        // 代わりの画像のない役割は、パネルの画像のまま
        panels.insert(
            2,
            Panel {
                sort: 2,
                ..panel(0.1, -1.0, Image::filled(448, 448, [9, 9, 9, 255]))
            },
        );
        assert_eq!(at(&composer.draw(&panels), (10, 10), 5, 5), [9, 9, 9, 255]);
        // 代わりの画像（横長 2:1）は、パネルの高さ（正方形の画像で 0.3m）のまま、画像の縦横比の幅（0.6m）で写す
        let wide = |_: &Path| Ok(Image::filled(4, 2, [0, 255, 0, 255]));
        let composer = Composer::new(&script, picture, "dark", wide).unwrap();
        let square = Panels::from([(
            0,
            panel(0.3, -1.0, Image::filled(300, 300, [255, 0, 0, 255])),
        )]);
        let frame = composer.draw(&square);
        assert_eq!(at(&frame, (10, 10), 2, 5), [0, 255, 0, 255]);
        assert_eq!(at(&frame, (10, 10), 5, 2), [0, 0, 0, 255]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn flat_crop_keeps_pixels_fixed_when_the_panel_moves() {
        let script = parse(r##"
out_dir = "."
looks = [{ theme = "light", lang = "en" }]
[[shot]]
name = "flat"
steps = [{ still = { out = "a.webp", size = [4, 4], flat = { screen = [1, 2, 2, 1, 0, 3] }, background = { light = "#ffffff" } } }]
"##, Path::new(".")).unwrap();
        let crate::script::Step::Still(picture) = &script.shots[0].steps[0] else {
            panic!()
        };
        let composer = Composer::new(&script, picture, "light", |_| unreachable!()).unwrap();
        let mut image = Image::new(4, 4);
        image.set_pixel(1, 2, [255, 0, 0, 128]);
        let mut p = panel(1.0, -1.0, image);
        p.position.x = 10.0;
        p.orientation = Quat::from_rotation_y(1.0);
        let frame = composer.draw(&Panels::from([(0, p)]));
        assert_eq!(at(&frame, (4, 4), 0, 3), [255, 127, 127, 255]);
        assert_eq!(at(&frame, (4, 4), 1, 3), [255; 4]);

        let scaled = parse(r##"
out_dir = "."
looks = [{ theme = "light", lang = "en" }]
[[shot]]
name = "scaled"
steps = [{ still = { out = "a.webp", size = [4, 4], flat = { screen = [0, 0, 4, 4, 1, 1, 2, 2] }, background = { light = "#000000" } } }]
"##, Path::new(".")).unwrap();
        let crate::script::Step::Still(picture) = &scaled.shots[0].steps[0] else {
            panic!()
        };
        let composer = Composer::new(&scaled, picture, "light", |_| unreachable!()).unwrap();
        let frame = composer.draw(&Panels::from([(
            0,
            panel(1.0, -1.0, Image::filled(4, 4, [200, 100, 50, 255])),
        )]));
        assert_eq!(at(&frame, (4, 4), 1, 1), [200, 100, 50, 255]);
        assert_eq!(at(&frame, (4, 4), 0, 0), [0, 0, 0, 255]);
    }

    #[test]
    fn resampling_interpolates_between_app_frames() {
        let at = |x: f32, alpha: f32, texture: u8| {
            Panels::from([(
                1,
                Panel {
                    position: Vec3::new(x, 0.0, -1.0),
                    width_m: 1.0 + x,
                    height_m: Some(x),
                    alpha,
                    texture: Some(Arc::new(Image::filled(1, 1, [texture; 4]))),
                    ..Panel::default()
                },
            )])
        };
        // アプリのフレームの間隔はばらつく（0.1 秒と 0.3 秒）
        let samples = [
            (2.0, at(0.0, 0.0, 1)),
            (2.1, at(1.0, 1.0, 2)),
            (2.4, at(4.0, 1.0, 3)),
        ];
        let frames = resample(&samples, 10);
        assert_eq!(frames.len(), 5);
        let x = |i: usize| frames[i][&1].position.x;
        for (i, want) in [0.0, 1.0, 2.0, 3.0, 4.0].into_iter().enumerate() {
            assert!((x(i) - want).abs() < 1e-4, "{i}: {}", x(i));
        }
        assert!((frames[2][&1].width_m - 3.0).abs() < 1e-4);
        assert_eq!(
            frames[2][&1].height_m.map(|h| (h * 1e3).round()),
            Some(2000.0)
        );
        // 画像は近い方のフレームのもの
        assert_eq!(frames[2][&1].texture.as_ref().unwrap().pixel(0, 0)[0], 2);
        assert_eq!(frames[3][&1].texture.as_ref().unwrap().pixel(0, 0)[0], 3);
        // 見えていなかったパネルは補わない（現れたら、その位置から）
        let hidden = [(0.0, at(0.0, 0.0, 1)), (1.0, at(8.0, 1.0, 1))];
        let frames = resample(&hidden, 4);
        assert_eq!(frames[1][&1].position.x, 0.0);
        assert_eq!(frames[3][&1].position.x, 8.0);
        assert!(resample(&[], 30).is_empty());
        assert_eq!(resample(&samples[..1], 30).len(), 1);

        // 画像の縦横比が替わっても、高さは前後のフレームの間を滑らかに動く（4:3 で高さ 0.75 から、16:9 で 0.8 へ）
        let shaped = |width_m: f32, (w, h): (u32, u32)| {
            Panels::from([(
                1,
                Panel {
                    width_m,
                    alpha: 1.0,
                    visible: true,
                    texture: Some(Arc::new(Image::filled(w, h, [0; 4]))),
                    ..Panel::default()
                },
            )])
        };
        let swap = [
            (0.0, shaped(1.0, (4, 3))),
            (1.0, shaped(0.8 * 16.0 / 9.0, (16, 9))),
        ];
        let frames = resample(&swap, 4);
        for (i, frame) in frames.iter().enumerate() {
            let h = frame[&1].height().unwrap();
            let want = 0.75 + 0.05 * i as f32 / 4.0;
            assert!((h - want).abs() < 1e-4, "{i}: {h}");
        }
    }

    #[test]
    fn strips_keep_only_the_changing_frames() {
        let px = |v: u8| Some(Arc::new(Image::filled(2, 1, [v, 0, 0, 255])));
        // 見えるまでと、変わり始めるまでと、変わり終えてからは1フレームに縮める。アプリのフレームの間は前の画像のまま
        let frames = [
            (0.0, None),
            (0.5, px(1)),
            (0.6, px(1)),
            (0.7, px(2)),
            (0.9, px(3)),
            (1.0, px(3)),
            (1.2, px(3)),
        ];
        let sheet = strip(&frames, 10).unwrap();
        assert_eq!((sheet.width, sheet.height), (2, 4));
        let column: Vec<u8> = (0..4).map(|y| sheet.pixel(0, y)[0]).collect();
        assert_eq!(column, [1, 2, 2, 3]);
        // 1度も見えない、途中で大きさが変わる
        assert!(strip(&[(0.0, None)], 10).is_err());
        let resized = [(0.0, px(1)), (0.1, Some(Arc::new(Image::new(3, 1))))];
        assert!(strip(&resized, 10).unwrap_err().contains("2x1 to 3x1"));
    }
}
