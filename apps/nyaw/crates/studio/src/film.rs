//! 目から見た絵: 写し取ったパネル（姿勢、大きさ、不透明度、絵）を、目（原点）から見た 1 枚に描く。パネルは平らな
//! 四角形として透視で貼る（ソフトウェアで描く。コマ数が少ないので速さは要らない）。

use std::collections::BTreeMap;
use std::path::Path;

use glam::Vec3;

use crate::roles::Roles;
use crate::script::{Picture, Script, View};
use crate::{Image, Panel, Panels};

/// 代わりに写す画像の角の半径と、影のぼかし（m）。ウェブサイトのパネルとそろえる（apps/web/src/features/scene.ts）
const RADIUS: f32 = 0.024;
const SHADOW: f32 = 0.016;
/// 影の濃さ
const SHADOW_ALPHA: f32 = 0.25;

/// 目から見る範囲。正面（-Z）を向いたまま、`view.center` が画面の中央に来るように写す範囲をずらす
#[derive(Clone, Copy, Debug)]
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

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// 点を画面の画素の位置にする
    pub fn project(&self, p: Vec3) -> (f32, f32) {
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
    pub panel: &'a Panel,
    pub image: &'a Image,
    /// 角を丸めて影を付ける（代わりの画像を写すとき）
    pub framed: bool,
}

/// 1 枚を描く（RGBA）。パネルは `sort` の小さい順に重ねる。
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
                // 1 画素の長さ（m）で縁をぼかす
                let pixel = depth / camera.focal;
                let edge = rounded(local.x, local.y, half, RADIUS);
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

/// 角の丸い四角形（中心から半分の幅と高さ `half`）の縁までの距離。内側は負。
fn rounded(x: f32, y: f32, half: (f32, f32), radius: f32) -> f32 {
    let qx = x.abs() - (half.0 - radius);
    let qy = y.abs() - (half.1 - radius);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius
}

/// 双線形で 1 点を取る（色はアルファで重み付けして混ぜ、縁に透明な所の色を混ぜない）。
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

/// 台本の 1 枚の絵（`still`、`record`）の描き方: 見る範囲、写す役割、代わりの画像、地の色。
pub struct Composer {
    camera: Camera,
    roles: Roles,
    panels: Vec<String>,
    replaced: BTreeMap<String, Image>,
    background: [u8; 3],
}

impl Composer {
    /// `theme` の地の色で描く。代わりの画像は `load` で読む（台本のフォルダから）。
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
            camera: Camera::new(&script.view(&picture.view), picture.size),
            roles: script.roles(),
            panels: picture.panels.clone(),
            replaced,
            background: crate::image::color(background)?,
        })
    }

    pub fn size(&self) -> (u32, u32) {
        self.camera.size
    }

    /// 見えているパネルのうち、写す役割のものを描く（RGBA）。
    pub fn draw(&self, panels: &Panels) -> Vec<u8> {
        let mut layers: Vec<Layer> = panels
            .values()
            .filter(|p| p.shown())
            .filter_map(|panel| {
                let role = self.roles.of(panel)?;
                self.panels.iter().any(|p| p == role).then_some(())?;
                Some(match self.replaced.get(role) {
                    Some(image) => Layer {
                        panel,
                        image,
                        framed: true,
                    },
                    None => Layer {
                        panel,
                        image: panel.texture.as_ref()?,
                        framed: false,
                    },
                })
            })
            .collect();
        draw(&self.camera, &mut layers, self.background)
    }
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
        let screen = panel(0.5, -1.0, Image::filled(2, 2, [255, 255, 255, 255]));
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
        panels.insert(0, panel(1.0, -1.0, Image::filled(4, 4, [255, 0, 0, 255])));
        panels.insert(
            1,
            Panel {
                sort: 1,
                ..panel(1.024, -0.9, Image::filled(1024, 118, [0, 0, 255, 255]))
            },
        );
        let frame = composer.draw(&panels);
        assert_eq!(at(&frame, (10, 10), 5, 5), [0, 255, 0, 255]);
        // 地の色の誤りと、読めない画像は誤りとして返す
        assert!(Composer::new(&script, picture, "light", green).is_err());
        let fail = |_: &Path| Err("cannot read".to_string());
        assert_eq!(
            Composer::new(&script, picture, "dark", fail).err().unwrap(),
            "cannot read"
        );
        // 代わりの画像のない役割は、パネルの絵のまま
        panels.insert(
            2,
            Panel {
                sort: 2,
                ..panel(0.1, -1.0, Image::filled(448, 448, [9, 9, 9, 255]))
            },
        );
        assert_eq!(at(&composer.draw(&panels), (10, 10), 5, 5), [9, 9, 9, 255]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
