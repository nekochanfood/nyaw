//! 層のスタイル（影、光彩、ベベル、塗り重ねなど）。エフェクトとマスクを掛けた後の層の形から作る。
//! `lottie-web` は描かないので、値の意味は After Effects の説明に合わせてある。

use kurbo::{Affine, Point, Rect, Vec2};
use serde_json::Value;
use tiny_skia::Pixmap;

use crate::Error;
use crate::blend::mix;
use crate::doc::Cx;
use crate::model::Blend;
use crate::pixels::{Plane, grow, pack};
use crate::scene::{gradient_stops, scale};
use crate::value::Prop;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Stroke,
    DropShadow,
    InnerShadow,
    OuterGlow,
    InnerGlow,
    Bevel,
    Satin,
    ColorOverlay,
    GradientOverlay,
}

#[derive(Clone, Debug)]
pub(crate) struct Style {
    kind: Kind,
    params: Vec<(String, Prop)>,
    /// グラデーションの色の数。
    stops: usize,
}

/// スタイルを掛ける所。
pub(crate) struct Place {
    pub(crate) frame: f64,
    /// 合成の座標から、画像の座標への変形。長さと向きは、層の変形に影響されない。
    pub(crate) transform: Affine,
    /// 画像の座標での、層の内容の範囲。画像に収まっているなら `None`。
    pub(crate) whole: Option<Rect>,
}

/// 層の奥に重ねる画像と重ね方。
pub(crate) type Below = (Pixmap, Blend);

impl Style {
    /// 使わないものは `None`。
    pub(crate) fn parse(cx: Cx, v: &Value) -> Result<Option<Self>, Error> {
        if v.get("en").and_then(Value::as_i64) == Some(0) {
            return Ok(None);
        }
        let kind = match v.get("ty").and_then(Value::as_i64) {
            Some(0) => Kind::Stroke,
            Some(1) => Kind::DropShadow,
            Some(2) => Kind::InnerShadow,
            Some(3) => Kind::OuterGlow,
            Some(4) => Kind::InnerGlow,
            Some(5) => Kind::Bevel,
            Some(6) => Kind::Satin,
            Some(7) => Kind::ColorOverlay,
            Some(8) => Kind::GradientOverlay,
            _ => return Err(Error::Unsupported(format!("層のスタイル {}", v["ty"]))),
        };
        let mut params = Vec::new();
        for (name, value) in v.as_object().into_iter().flatten() {
            let value = match name.as_str() {
                "gf" => value.get("k").unwrap_or(value),
                _ => value,
            };
            if value.get("k").is_some() {
                params.push((name.clone(), Prop::parse(cx, value)?));
            }
        }
        Ok(Some(Style {
            kind,
            params,
            stops: v["gf"]["p"].as_u64().unwrap_or(0) as usize,
        }))
    }

    /// 掛ける順。先のものほど奥になる（After Effects は、並びによらずこの順に重ねる）。
    pub(crate) fn rank(&self) -> usize {
        const ORDER: [Kind; 9] = [
            Kind::DropShadow,
            Kind::OuterGlow,
            Kind::GradientOverlay,
            Kind::ColorOverlay,
            Kind::Satin,
            Kind::InnerGlow,
            Kind::InnerShadow,
            Kind::Bevel,
            Kind::Stroke,
        ];
        ORDER.iter().position(|k| *k == self.kind).unwrap_or(0)
    }

    fn values(&self, name: &str, frame: f64) -> Option<Vec<f64>> {
        let (_, prop) = self.params.iter().find(|(n, _)| n == name)?;
        Some(prop.at(frame))
    }

    /// 層の外へ出る幅（合成の座標）。
    pub(crate) fn spread(&self, frame: f64) -> f64 {
        let number = |name: &str| {
            let v = self.values(name, frame).unwrap_or_default();
            v.first().copied().unwrap_or(0.).abs()
        };
        match self.kind {
            Kind::Stroke | Kind::OuterGlow | Kind::Bevel => number("s") * 1.5,
            // 層の内側へ入るものも、画像の外を層の外とみなすので、画面の端から離して描く
            Kind::InnerGlow => number("s") * 1.5,
            Kind::DropShadow | Kind::InnerShadow | Kind::Satin => number("s") * 1.5 + number("d"),
            Kind::ColorOverlay | Kind::GradientOverlay => 0.,
        }
    }

    /// 層の内容の範囲に合わせるので、[`Place::whole`] を使う。
    pub(crate) fn fits_layer(&self) -> bool {
        self.kind == Kind::GradientOverlay
    }

    /// `layer` に掛ける。層の奥に重ねるものは、画像にして返す。
    pub(crate) fn apply(&self, layer: &mut Pixmap, place: &Place) -> Option<Below> {
        let frame = place.frame;
        let number = |name: &str, d: f64| {
            let v = self.values(name, frame).unwrap_or_default();
            v.first().copied().unwrap_or(d)
        };
        let color = |name: &str, d: [f32; 3]| {
            let v = self.values(name, frame).unwrap_or_default();
            std::array::from_fn::<f32, 3, _>(|k| v.get(k).map_or(d[k], |v| *v as f32))
        };
        let blend = |name: &str| Blend::from_code(number(name, 0.) as i64).unwrap_or(Blend::NORMAL);
        let share = |name: &str| (number(name, 100.) / 100.).clamp(0., 1.) as f32;
        let mut plane = Plane::new(layer);
        let width = plane.width;
        let grown = scale(place.transform);
        // 光源の向き（右から反時計回りの角度）に対して、影の落ちる向き
        let fall = |angle: f64, far: f64| {
            let (s, c) = angle.to_radians().sin_cos();
            let [a, b, k, d, ..] = place.transform.as_coeffs();
            let v = Vec2::new(-c, s) * far;
            Vec2::new(a * v.x + k * v.y, b * v.x + d * v.y)
        };
        let mask = plane.alpha();
        let shape = |mask: Vec<f32>| Plane {
            width,
            height: mask.len() / width,
            data: mask.into_iter().map(|a| [0., 0., 0., a]).collect(),
        };
        // `size` のうち `choke`（%）を広げるのに、残りをぼかすのに使った形
        let soften = |mask: &[f32], size: f64, choke: f64| {
            let (size, choke) = (size * grown, (choke / 100.).clamp(0., 1.));
            let mut soft = shape(grow(mask, width, size * choke));
            let sigma = size * (1. - choke) / 2.;
            soft.blur(Vec2::new(sigma, 0.), Vec2::new(0., sigma));
            soft
        };
        let moved = |s: &mut Plane, by: Vec2| s.warp(|s, p| s.sample(p - by));
        // ノイズは、ピクセルごとに濃さをばらつかせる
        let noise = (number("no", 0.) / 100.).clamp(0., 1.) as f32;
        let grain = |n: usize, a: f32| {
            let r =
                ((n as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40) as f32 / (1u32 << 24) as f32;
            (a * (1. - noise + 2. * noise * r)).clamp(0., 1.)
        };
        let inside = |plane: &mut Plane, alpha: &[f32], color: [f32; 3], blend: Blend| {
            for (c, a) in plane.data.iter_mut().zip(alpha) {
                *c = over(*c, color, *a, blend);
            }
        };
        let below = |alpha: Vec<f32>, color: [f32; 3], blend: Blend| {
            let mut pixmap = Pixmap::new(width as u32, (alpha.len() / width) as u32)?;
            for (p, a) in pixmap.pixels_mut().iter_mut().zip(alpha) {
                *p = pack([color[0] * a, color[1] * a, color[2] * a, a]);
            }
            Some((pixmap, blend))
        };
        const WHITE: [f32; 3] = [1.; 3];
        const BLACK: [f32; 3] = [0.; 3];
        match self.kind {
            Kind::Stroke => {
                let alpha = share("o");
                // 層の塗りが半透明でも、形のとおりに縁取り、内側には透けて見えないようにする
                let most = mask.iter().copied().fold(1e-3, f32::max);
                let solid: Vec<f32> = mask.iter().map(|m| m / most).collect();
                let grown = grow(&solid, width, number("s", 3.) * grown);
                let ring = (grown.iter().zip(&solid))
                    .map(|(a, m)| if *m > 0.999 { 0. } else { a * alpha })
                    .collect();
                return below(ring, color("c", BLACK), blend("bm"));
            }
            Kind::DropShadow => {
                let mut soft = soften(&mask, number("s", 5.), number("ch", 0.));
                moved(&mut soft, fall(number("a", 120.), number("d", 5.)));
                let alpha = share("o");
                // 層の下は、影を抜く（層が透けていても影は見えない）
                let hidden = number("lc", 1.) != 0.;
                let shadow = (soft.data.iter().zip(&mask).enumerate())
                    .map(|(n, (s, m))| {
                        let kept = if hidden { 1. - m } else { 1. };
                        grain(n, s[3]) * alpha * kept
                    })
                    .collect();
                return below(shadow, color("c", BLACK), blend("bm"));
            }
            Kind::OuterGlow => {
                let soft = soften(&mask, number("s", 5.), number("ch", 0.));
                let (alpha, range) = (share("o"), (number("r", 50.) / 50.).max(0.01) as f32);
                let glow = (soft.data.iter().zip(&mask).enumerate())
                    .map(|(n, (s, m))| grain(n, (s[3] / range).min(1.)) * alpha * (1. - m))
                    .collect();
                return below(glow, color("c", WHITE), blend("bm"));
            }
            Kind::InnerShadow | Kind::InnerGlow => {
                let outside: Vec<f32> = mask.iter().map(|m| 1. - m).collect();
                let mut soft = soften(&outside, number("s", 5.), number("ch", 0.));
                let (mut range, mut center) = (1., false);
                let default = if self.kind == Kind::InnerShadow {
                    moved(&mut soft, fall(number("a", 120.), number("d", 5.)));
                    BLACK
                } else {
                    range = (number("r", 50.) / 50.).max(0.01) as f32;
                    // 光の元は、縁（1）か中心（2）
                    center = number("sr", 1.) == 2.;
                    WHITE
                };
                // 画像の外は層の外なので、ぼかしと移動で足りなくなった分を補う
                let mut full = soften(&vec![1.; mask.len()], number("s", 5.), number("ch", 0.));
                if self.kind == Kind::InnerShadow {
                    moved(&mut full, fall(number("a", 120.), number("d", 5.)));
                }
                let alpha = share("o");
                let soft: Vec<f32> = (soft.data.iter().zip(&full.data).enumerate())
                    .map(|(n, (s, f))| {
                        let v = s[3] + 1. - f[3];
                        let v = if center { 1. - v } else { v };
                        grain(n, (v / range).min(1.)) * alpha
                    })
                    .collect();
                inside(&mut plane, &soft, color("c", default), blend("bm"));
            }
            Kind::Satin => {
                let shift = fall(number("a", 19.), number("d", 11.));
                let soft = soften(&mask, number("s", 14.), 0.);
                let invert = number("in", 1.) != 0.;
                let alpha = share("o");
                let sheen: Vec<f32> = (0..mask.len())
                    .map(|n| {
                        let p = Point::new((n % width) as f64 + 0.5, (n / width) as f64 + 0.5);
                        let v = (soft.sample(p + shift)[3] - soft.sample(p - shift)[3]).abs();
                        (if invert { 1. - v } else { v }) * alpha
                    })
                    .collect();
                inside(&mut plane, &sheen, color("c", BLACK), blend("bm"));
            }
            Kind::ColorOverlay => {
                // 不透明度は、書き出し元によって `so` か `o` に書かれている
                let alpha = share("so") * share("o");
                let flat = vec![alpha; mask.len()];
                inside(&mut plane, &flat, color("c", BLACK), blend("bm"));
            }
            Kind::GradientOverlay => self.gradient(&mut plane, place, share("o"), blend("bm")),
            Kind::Bevel => {
                let size = number("s", 5.) * grown;
                let height = soften(&mask, number("s", 5.), 0.);
                // 高さの向きに光を当てる
                let angle = number("a", 120.).to_radians();
                let rise = number("ll", 30.).to_radians();
                let light = [
                    (angle.cos() * rise.cos()) as f32,
                    (-angle.sin() * rise.cos()) as f32,
                    rise.sin() as f32,
                ];
                let depth = (size * number("sr", 100.) / 100.) as f32;
                let mut shade = shape(vec![0.; mask.len()]);
                for (n, out) in shade.data.iter_mut().enumerate() {
                    let p = Point::new((n % width) as f64 + 0.5, (n / width) as f64 + 0.5);
                    let at = |x: f64, y: f64| height.sample(p + Vec2::new(x, y))[3];
                    let (dx, dy) = (at(1., 0.) - at(-1., 0.), at(0., 1.) - at(0., -1.));
                    // 斜面の法線と光の向きの内積から、平らな所の明るさを引く
                    let normal = [-dx * depth, -dy * depth, 1.];
                    let long = normal.iter().map(|v| v * v).sum::<f32>().sqrt();
                    let lit: f32 = normal.iter().zip(light).map(|(a, b)| a / long * b).sum();
                    *out = [0., 0., 0., lit - light[2]];
                }
                let soft = number("sf", 0.) * grown / 2.;
                shade.blur(Vec2::new(soft, 0.), Vec2::new(0., soft));
                let part = |sign: f32, alpha: f32, keep: &dyn Fn(f32) -> f32| -> Vec<f32> {
                    (shade.data.iter().zip(&mask))
                        .map(|(s, m)| (s[3] * sign * 2.).clamp(0., 1.) * alpha * keep(*m))
                        .collect()
                };
                // 1は外側、2は内側、3は両側、4は外側が内側と逆の向き
                let kind = number("bs", 2.) as i64;
                let sides = [
                    (1., color("hc", WHITE), share("ho"), blend("hm")),
                    (-1., color("sc", BLACK), share("so"), blend("sm")),
                ];
                if kind != 1 {
                    for (sign, color, alpha, blend) in sides {
                        inside(&mut plane, &part(sign, alpha, &|_| 1.), color, blend);
                    }
                }
                plane.write(layer);
                if kind == 2 {
                    return None;
                }
                let flip = if kind == 4 { -1. } else { 1. };
                let mut under = vec![[0f32; 4]; mask.len()];
                for (sign, color, alpha, _) in sides {
                    let alpha = part(sign * flip, alpha, &|m| 1. - m);
                    for (c, a) in under.iter_mut().zip(alpha) {
                        (0..3).for_each(|k| c[k] = color[k] * a + c[k] * (1. - a));
                        c[3] = a + c[3] * (1. - a);
                    }
                }
                let mut pixmap = Pixmap::new(layer.width(), layer.height())?;
                for (p, c) in pixmap.pixels_mut().iter_mut().zip(under) {
                    *p = pack(c);
                }
                return Some((pixmap, Blend::NORMAL));
            }
        }
        plane.write(layer);
        None
    }

    /// 層の範囲に合わせたグラデーションを重ねる。
    fn gradient(&self, plane: &mut Plane, place: &Place, alpha: f32, blend: Blend) {
        let frame = place.frame;
        let number = |name: &str, d: f64| {
            let v = self.values(name, frame).unwrap_or_default();
            v.first().copied().unwrap_or(d)
        };
        let values = self.values("gf", frame).unwrap_or_default();
        let stops = gradient_stops(&values, self.stops, 1.);
        let (Some(first), Some(last)) = (stops.first(), stops.last()) else {
            return;
        };
        // 合成の座標での、描かれている範囲
        let back = place.transform.inverse();
        let Some(bounds) = place.whole.or_else(|| plane.drawn()) else {
            return;
        };
        let bounds = back.transform_rect_bbox(bounds);
        let offset = self.values("of", frame).unwrap_or_default();
        let shift = |k: usize, size: f64| offset.get(k).copied().unwrap_or(0.) / 100. * size;
        let center =
            bounds.center() + Vec2::new(shift(0, bounds.width()), shift(1, bounds.height()));
        let (s, c) = number("a", 90.).to_radians().sin_cos();
        let along = Vec2::new(c, -s);
        // 向きに沿った、範囲の幅の半分
        let half = (bounds.width() * c.abs() + bounds.height() * s.abs()) / 2.;
        let half = (half * number("s", 100.) / 100.).max(1e-6);
        let (kind, reverse) = (number("gt", 1.) as i64, number("re", 0.) != 0.);
        let width = plane.width;
        for (n, out) in plane.data.iter_mut().enumerate() {
            let p = back * Point::new((n % width) as f64 + 0.5, (n / width) as f64 + 0.5) - center;
            let (x, y) = (p.dot(along) / half, p.cross(along) / half);
            let at = match kind {
                2 => x.hypot(y),
                // 角度、反射、ひし形
                3 => (y.atan2(x) / std::f64::consts::TAU).rem_euclid(1.),
                4 => x.abs(),
                5 => x.abs() + y.abs(),
                _ => (x + 1.) / 2.,
            }
            .clamp(0., 1.);
            let at = if reverse { 1. - at } else { at };
            let next = stops.partition_point(|(t, _)| *t <= at);
            let color = match (next.checked_sub(1).map(|k| &stops[k]), stops.get(next)) {
                (Some((t0, a)), Some((t1, b))) => {
                    let u = (at - t0) / (t1 - t0);
                    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * u)
                }
                (None, _) => first.1,
                (_, None) => last.1,
            };
            let [r, g, b, a] = color.map(|v| v as f32);
            *out = over(*out, [r, g, b], a * alpha, blend);
        }
    }
}

/// 乗算済みのピクセル `c` に、その濃さの範囲で、色 `color` を割合 `alpha` で重ねる（ピクセルの濃さは変えない）。
fn over(c: [f32; 4], color: [f32; 3], alpha: f32, blend: Blend) -> [f32; 4] {
    let a = c[3];
    if a <= 0. || alpha <= 0. {
        return c;
    }
    let below = [0, 1, 2].map(|k| c[k] / a);
    let top = mix(blend, below, color);
    let [r, g, b] = [0, 1, 2].map(|k| (below[k] + (top[k] - below[k]) * alpha) * a);
    [r, g, b, a]
}
