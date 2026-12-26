//! 層のエフェクト。層の内容を描いた画像に、並びの順に掛ける。長さと向きは層の座標で書かれているので、
//! 描く先の座標への変形を掛けてから使う。

use kurbo::{Affine, BezPath, Point, Vec2};
use serde_json::Value;
use tiny_skia::Pixmap;

use crate::Error;
use crate::doc::Cx;
use crate::model::{Cap, Join, Mask, skewed};
use crate::pixels::{Plane, hsl, to_linear, to_srgb};
use crate::render;
use crate::scene;
use crate::value::Prop;

/// ぼかしの強さに掛けて、標準偏差にする係数（After Effects の見た目に合わせた、`lottie-web` の値）。
pub(crate) const BLUR: f64 = 0.3;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Tint,
    Fill,
    Stroke,
    Tritone,
    Levels,
    Shadow,
    RadialWipe,
    Displace,
    Matte,
    Blur,
    Twirl,
    Ripple,
    Spherize,
    Bulge,
    Wave,
    Transform,
}

#[derive(Clone, Debug)]
pub(crate) struct Effect {
    kind: Kind,
    params: Vec<Option<Prop>>,
    /// ピクセルを読む、ほかの層の並びでの番号。なければ、自分のピクセルを読む。
    pub(crate) source: Option<usize>,
}

/// 層の範囲の大きさから、置く変形を決める関数。
pub(crate) type Fit<'a> = &'a dyn Fn((f64, f64)) -> Affine;

/// エフェクトを掛ける所。
pub(crate) struct Place<'a> {
    pub(crate) frame: f64,
    /// 秒での時刻。
    pub(crate) time: f64,
    /// 層の座標から、画像の座標への変形。
    pub(crate) transform: Affine,
    /// 層の範囲の大きさ。
    pub(crate) size: (f64, f64),
    pub(crate) masks: &'a [Mask],
    /// ほかの層を、合成に置かれたとおりに描いた画像。
    pub(crate) placed: &'a dyn Fn(usize) -> Option<Pixmap>,
    /// ほかの層の内容を、渡した変形で描いた画像と、その範囲の大きさ。2つ目の引数は範囲の大きさから変形を決める。
    pub(crate) content: &'a dyn Fn(usize, Fit) -> Option<Pixmap>,
}

impl Effect {
    /// 使わないもの（切ってあるものと、エクスプレッションが読む値だけのもの）は `None`。
    pub(crate) fn parse(
        cx: Cx,
        v: &Value,
        by_ind: impl Fn(&Value) -> Option<usize>,
    ) -> Result<Option<Self>, Error> {
        if v.get("en").and_then(Value::as_i64) == Some(0) {
            return Ok(None);
        }
        let text = |name: &str| v.get(name).and_then(Value::as_str).unwrap_or_default();
        let name = text("mn");
        // 種類の番号のないものは、After Effects の内部の名前で判別する
        let kind = match (v.get("ty").and_then(Value::as_i64), name) {
            (Some(20), _) => Kind::Tint,
            (Some(21), _) => Kind::Fill,
            (Some(22), _) => Kind::Stroke,
            (Some(23), _) => Kind::Tritone,
            (Some(24), _) => Kind::Levels,
            (Some(25), _) => Kind::Shadow,
            (Some(26), _) | (_, "ADBE Radial Wipe") => Kind::RadialWipe,
            (Some(27), _) | (_, "ADBE Displacement Map") => Kind::Displace,
            (Some(28), _) => Kind::Matte,
            (Some(29), _) => Kind::Blur,
            (Some(30), _) | (_, "ADBE Twirl") => Kind::Twirl,
            (Some(32), _) | (_, "ADBE Ripple") => Kind::Ripple,
            (Some(33), _) | (_, "ADBE Spherize") => Kind::Spherize,
            (Some(35), _) => Kind::Transform,
            (_, "ADBE Bulge") => Kind::Bulge,
            (_, "ADBE Wave Warp") => Kind::Wave,
            (Some(5), _) if name.starts_with("Pseudo/") || name.ends_with(" Control") => {
                return Ok(None);
            }
            _ => {
                return Err(Error::Unsupported(format!(
                    "エフェクト {} {name}",
                    text("nm")
                )));
            }
        };
        let list = v.get("ef").and_then(Value::as_array);
        let params = list
            .into_iter()
            .flatten()
            .map(|p| match p.get("v").filter(|v| v.get("k").is_some()) {
                Some(value) => Prop::parse(cx, value).map(Some),
                None => Ok(None),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let source = match kind {
            Kind::Displace | Kind::Matte => {
                let ind = &v["ef"][0]["v"]["k"];
                match by_ind(ind) {
                    // 層に「なし」を選ぶと、何もしない
                    None if ind.is_null() || ind.as_f64() == Some(0.) => return Ok(None),
                    None => return Err(Error::Format("ほかの層を指す番号が正しくない")),
                    found => found,
                }
            }
            _ => None,
        };
        // 自分を参照するものは、自分のピクセルを使う
        let source = source.filter(|s| *s != cx.scope.layer);
        Ok(Some(Effect {
            kind,
            params,
            source,
        }))
    }

    fn values(&self, n: usize, frame: f64) -> Vec<f64> {
        let param = self.params.get(n).and_then(Option::as_ref);
        param.map_or_else(Vec::new, |p| p.at(frame))
    }

    fn number(&self, n: usize, frame: f64, default: f64) -> f64 {
        self.values(n, frame).first().copied().unwrap_or(default)
    }

    fn point(&self, n: usize, frame: f64, default: Point) -> Point {
        match self.values(n, frame)[..] {
            [x, y, ..] => Point::new(x, y),
            _ => default,
        }
    }

    fn color(&self, n: usize, frame: f64) -> [f32; 3] {
        let v = self.values(n, frame);
        std::array::from_fn(|k| v.get(k).copied().unwrap_or(0.) as f32)
    }

    /// アルファをそのまま使う「マットを設定」か。
    pub(crate) fn plain_matte(&self) -> bool {
        let fixed = |n: usize, want: f64| match self.params.get(n) {
            Some(Some(Prop::Static(v))) => v.first() == Some(&want),
            _ => false,
        };
        self.kind == Kind::Matte && fixed(1, 4.) && fixed(2, 0.)
    }

    /// 層の変形に掛ける変形と不透明度（0〜1）。
    pub(crate) fn transform(&self, frame: f64) -> Option<(Affine, f64)> {
        if self.kind != Kind::Transform {
            return None;
        }
        let height = self.number(3, frame, 100.);
        let width = match self.number(2, frame, 0.) == 1. {
            true => height,
            false => self.number(4, frame, 100.),
        };
        let m = Affine::translate(self.point(1, frame, Point::ZERO).to_vec2())
            * skewed(self.number(5, frame, 0.), self.number(6, frame, 0.) + 90.)
            * Affine::rotate(self.number(7, frame, 0.).to_radians())
            * Affine::scale_non_uniform(width / 100., height / 100.)
            * Affine::translate(-self.point(0, frame, Point::ZERO).to_vec2());
        Some((m, (self.number(8, frame, 100.) / 100.).clamp(0., 1.)))
    }

    /// 層のマスクで切り抜かなくなる（「線」のエフェクトで、線をマスクの代わりに描くとき）。
    pub(crate) fn drops_masks(&self, frame: f64) -> bool {
        self.kind == Kind::Stroke && self.number(10, frame, 1.) != 3.
    }

    /// マスクの線を描く。
    pub(crate) fn draws_masks(&self) -> bool {
        self.kind == Kind::Stroke
    }

    /// 内容の外へにじむか、動く幅（層の座標）。`size` は層の範囲の大きさ。
    pub(crate) fn spread(&self, frame: f64, size: (f64, f64)) -> f64 {
        let number = |n: usize| self.number(n, frame, 0.).abs();
        match self.kind {
            Kind::Blur => number(0) * BLUR * 3.,
            Kind::Shadow => number(3) + number(4) / 4. * 3.,
            Kind::Displace => number(2).max(number(4)) * 2.,
            Kind::Wave => number(1),
            Kind::Ripple => number(5),
            Kind::Twirl => number(1) / 100. * size.0.max(size.1),
            Kind::Spherize => number(0),
            Kind::Bulge => number(0).max(number(1)),
            _ => 0.,
        }
    }

    pub(crate) fn apply(&self, pixmap: &mut Pixmap, place: &Place) {
        let frame = place.frame;
        let number = |n: usize, d: f64| self.number(n, frame, d);
        let mut plane = Plane::new(pixmap);
        let linear = |v: Vec2| {
            let [a, b, c, d, ..] = place.transform.as_coeffs();
            Vec2::new(a * v.x + c * v.y, b * v.x + d * v.y)
        };
        let center = Point::new(place.size.0 / 2., place.size.1 / 2.);
        match self.kind {
            // 変形は、描く前に層の変形へ掛けてある
            Kind::Transform => return,
            Kind::Tint => {
                let (black, white) = (self.color(0, frame), self.color(1, frame));
                let share = (number(2, 100.) / 100.) as f32;
                for c in &mut plane.data {
                    let grey = grey(*c);
                    let tinted = [0, 1, 2].map(|k| black[k] + grey * (white[k] - black[k]));
                    // 元のピクセルに、灰色にしたものと色を付けたものを重ねる（`lottie-web` と同じ）
                    for top in [[grey; 3], tinted] {
                        let a = c[3].min(1.) * share;
                        let below = 1. - a;
                        (0..3).for_each(|k| c[k] = top[k] * a + c[k] * below);
                        c[3] = a + c[3] * below;
                    }
                }
            }
            Kind::Fill => {
                let (color, share) = (self.color(2, frame), number(6, 1.) as f32);
                for c in &mut plane.data {
                    let a = c[3] * share;
                    *c = [color[0] * a, color[1] * a, color[2] * a, a];
                }
            }
            Kind::Stroke => return self.stroke(pixmap, place),
            Kind::Tritone => {
                let [bright, mid, dark] = [0, 1, 2].map(|n| self.color(n, frame));
                for c in &mut plane.data {
                    let grey = grey(*c) * 2.;
                    let (from, to, u) = match grey < 1. {
                        true => (dark, mid, grey),
                        false => (mid, bright, grey - 1.),
                    };
                    (0..3).for_each(|k| c[k] = (from[k] + (to[k] - from[k]) * u) * c[3]);
                }
            }
            Kind::Levels => {
                let table = |n: usize| {
                    Levels::new(
                        [n, n + 1, n + 2, n + 3, n + 4].map(|n| self.number(n, frame, f64::NAN)),
                    )
                };
                let (all, own) = (table(3), [10, 17, 24, 31].map(table));
                for c in &mut plane.data {
                    let a = c[3];
                    let straight = [0, 1, 2].map(|k| if a > 0. { c[k] / a } else { 0. });
                    let a = own[3].apply(a);
                    (0..3).for_each(|k| c[k] = all.apply(own[k].apply(straight[k])) * a);
                    c[3] = a;
                }
            }
            Kind::Shadow => {
                let color = self.color(0, frame);
                let share = (number(1, 255.) / 255.) as f32;
                let angle = (number(2, 0.) - 90.).to_radians();
                let shift = linear(Vec2::from_angle(angle) * number(3, 0.));
                let sigma = number(4, 0.) / 4.;
                let mut shadow = Plane {
                    data: plane.data.iter().map(|c| [0., 0., 0., c[3]]).collect(),
                    ..plane
                };
                shadow.blur(linear(Vec2::new(sigma, 0.)), linear(Vec2::new(0., sigma)));
                shadow.warp(|s, p| s.sample(p - shift));
                for (c, s) in plane.data.iter_mut().zip(&shadow.data) {
                    let a = s[3] * share * (1. - c[3]);
                    (0..3).for_each(|k| c[k] += color[k] * a);
                    c[3] += a;
                }
            }
            Kind::RadialWipe => {
                let share = (number(0, 0.) / 100.).clamp(0., 1.);
                let start = number(1, 0.).to_radians();
                let at = self.point(2, frame, center);
                let (way, feather) = (number(3, 1.), number(4, 0.).max(0.));
                let back = place.transform.inverse();
                plane.warp(|s, p| {
                    let d = back * p - at;
                    let turn = |a: f64| a.rem_euclid(std::f64::consts::TAU);
                    // 上から時計回りに測った角度と、消える範囲の両端までの角度
                    let angle = turn(d.x.atan2(-d.y) - start);
                    let gone = share * std::f64::consts::TAU;
                    let (from, to) = match way as i64 {
                        2 => (std::f64::consts::TAU - gone, std::f64::consts::TAU),
                        3 => (-gone / 2., gone / 2.),
                        _ => (0., gone),
                    };
                    let inside = |a: f64| (a - from).min(to - a);
                    let depth = inside(angle).max(inside(angle - std::f64::consts::TAU));
                    // 縁からの距離にして、1ピクセル（とぼかしの幅）でなだらかにする
                    let soft = feather.max(1. / scene::scale(place.transform).max(1e-6));
                    let edge = depth * d.hypot() / soft + 0.5;
                    let keep = match share {
                        0. => 1.,
                        1. => 0.,
                        _ => 1. - edge.clamp(0., 1.),
                    };
                    s.sample(p).map(|c| c * keep as f32)
                });
            }
            Kind::Displace => {
                let (w, h) = place.size;
                let stretch = number(5, 1.) == 2.;
                let map = self.source.and_then(|n| {
                    (place.content)(n, &|(mw, mh)| {
                        place.transform
                            * match stretch {
                                true => Affine::scale_non_uniform(w / mw, h / mh),
                                false => Affine::translate(((w - mw) / 2., (h - mh) / 2.)),
                            }
                    })
                });
                let map = map.map_or_else(|| Plane::new(pixmap), |m| Plane::new(&m));
                let (by_x, by_y) = (number(1, 1.) as i64, number(3, 2.) as i64);
                let (far_x, far_y) = (number(2, 0.), number(4, 0.));
                let wrap = number(6, 0.) == 1.;
                let back = place.transform.inverse();
                plane.warp(|s, p| {
                    let c = map.sample(p);
                    let shift = |channel: i64, far: f64| match channel {
                        // 半分と切は、ずらさない
                        10 | 11 => 0.,
                        _ => (f64::from(channel_of(c, channel)) * 2. - 1.) * far,
                    };
                    let mut at = back * p - Vec2::new(shift(by_x, far_x), shift(by_y, far_y));
                    if wrap && w > 0. && h > 0. {
                        at = Point::new(at.x.rem_euclid(w), at.y.rem_euclid(h));
                    }
                    s.sample(place.transform * at)
                });
            }
            Kind::Matte => {
                let map = self.source.and_then(|n| (place.placed)(n));
                let map = Plane::new(map.as_ref().unwrap_or(pixmap));
                let (channel, invert) = (number(1, 4.) as i64, number(2, 0.) == 1.);
                for (c, m) in plane.data.iter_mut().zip(&map.data) {
                    let share = channel_of(*m, if channel == 10 { 11 } else { channel });
                    let share = if invert { 1. - share } else { share };
                    *c = c.map(|v| v * share);
                }
            }
            Kind::Blur => {
                let sigma = number(0, 0.).max(0.) * BLUR;
                let (x, y) = match number(1, 1.) as i64 {
                    2 => (sigma, 0.),
                    3 => (0., sigma),
                    _ => (sigma, sigma),
                };
                let (w, h) = place.size;
                let edges = number(2, 0.) == 1. && w > 0. && h > 0.;
                let back = place.transform.inverse();
                if edges {
                    // 端のピクセルを外へ延ばしてからぼかし、範囲の外は後で捨てる
                    let inset = 0.5 / scene::scale(place.transform).max(1e-6);
                    plane.warp(|s, p| {
                        let at = back * p;
                        s.sample(
                            place.transform
                                * Point::new(
                                    at.x.clamp(inset, (w - inset).max(inset)),
                                    at.y.clamp(inset, (h - inset).max(inset)),
                                ),
                        )
                    });
                }
                // 光の量で混ぜる（SVG のフィルターと同じ）
                plane.map(to_linear);
                plane.blur(linear(Vec2::new(x, 0.)), linear(Vec2::new(0., y)));
                plane.map(to_srgb);
                if edges {
                    plane.warp(|s, p| {
                        let at = back * p;
                        match (0. ..=w).contains(&at.x) && (0. ..=h).contains(&at.y) {
                            true => s.sample(p),
                            false => [0.; 4],
                        }
                    });
                }
            }
            Kind::Twirl | Kind::Ripple | Kind::Spherize | Kind::Bulge | Kind::Wave => {
                let bend = self.bend(place, center);
                let back = place.transform.inverse();
                plane.warp(|s, p| s.sample(place.transform * bend(back * p)));
            }
        }
        plane.write(pixmap);
    }

    /// ピクセルを動かすエフェクトの、置いた後の点（層の座標）から、元の点を求める式。
    fn bend(&self, place: &Place, center: Point) -> Box<dyn Fn(Point) -> Point> {
        let frame = place.frame;
        let number = |n: usize, d: f64| self.number(n, frame, d);
        let widest = place.size.0.max(place.size.1);
        let tau = std::f64::consts::TAU;
        match self.kind {
            Kind::Twirl => {
                let angle = number(0, 0.).to_radians();
                let radius = number(1, 30.) / 100. * widest;
                let at = self.point(2, frame, center);
                Box::new(move |p| {
                    let share = 1. - ((p - at).hypot() / radius.max(1e-6)).min(1.);
                    Affine::rotate_about(-angle * share * share, at) * p
                })
            }
            Kind::Ripple => {
                let radius = number(0, 50.) / 100. * widest;
                let at = self.point(1, frame, center);
                let symmetric = number(2, 1.) == 2.;
                let phase = number(6, 0.).to_radians() - place.time * number(3, 1.) * tau;
                let (width, height) = (number(4, 20.).abs().max(1e-3), number(5, 20.));
                Box::new(move |p| {
                    let d = p - at;
                    let far = d.hypot();
                    if far >= radius || far == 0. {
                        return p;
                    }
                    let wave = (far / width * tau + phase).sin() * height * (1. - far / radius);
                    // 対称でない波は、進む向きにも横にも揺れる
                    let side = if symmetric { 0. } else { wave / 2. };
                    p - d / far * wave - d.turn_90() / far * side
                })
            }
            Kind::Spherize => {
                let radius = number(0, 0.);
                let at = self.point(1, frame, center);
                Box::new(move |p| bulged(p, at, radius, radius, 1.))
            }
            Kind::Bulge => {
                let (rx, ry) = (number(0, 50.), number(1, 50.));
                let at = self.point(2, frame, center);
                let height = number(3, 1.);
                Box::new(move |p| bulged(p, at, rx, ry, height))
            }
            _ => {
                let kind = number(0, 1.) as i64;
                let (height, width) = (number(1, 10.), number(2, 40.).abs().max(1e-3));
                let way = number(3, 90.).to_radians();
                // `way` は揺れる向き（右から時計回り）で、波はその横へ進む。山から谷までが `width`
                let along = Vec2::new(way.sin(), -way.cos());
                let across = along.turn_90();
                let phase = number(6, 0.).to_radians() - place.time * number(4, 1.) * tau;
                let pinned = Pinned::new(number(5, 1.) as i64);
                let size = place.size;
                Box::new(move |p| {
                    let x = p.to_vec2().dot(along) / width * std::f64::consts::PI + phase;
                    p - across * wave(kind, x) * height * pinned.share(p, size, height.abs())
                })
            }
        }
    }

    /// マスクの線をなぞる「線」のエフェクト。
    fn stroke(&self, pixmap: &mut Pixmap, place: &Place) {
        let frame = place.frame;
        let number = |n: usize, d: f64| self.number(n, frame, d);
        let chosen = match number(1, 0.) == 1. {
            true => place.masks,
            false => {
                let n = (number(0, 1.) as usize).saturating_sub(1);
                place.masks.get(n..=n).unwrap_or(&[])
            }
        };
        let [r, g, b] = self.color(3, frame).map(f64::from);
        let size = number(4, 0.);
        let share = |n: usize, d: f64| (number(n, d) / 100.).clamp(0., 1.);
        let (from, to) = (share(7, 0.), share(8, 100.));
        // 筆の跡の間隔。0なら1本の線になる
        let gap = size * 2. * share(9, 15.);
        let paths: Vec<BezPath> = (chosen.iter())
            .map(|m| scene::trim(&m.path.at(frame).to_bez(), from.min(to), from.max(to)))
            .map(|p| place.transform * p)
            .collect();
        let op = scene::Op {
            paths: (0..paths.len()).collect(),
            paint: scene::Paint::Stroke {
                width: size * 2.,
                cap: Cap::Round,
                join: Join::Round,
                miter: 4.,
                dash: (gap > 0.).then(|| (vec![1., gap], 0.)),
            },
            brush: scene::Brush::Solid([r, g, b, number(6, 1.).clamp(0., 1.)]),
            transform: place.transform,
            blend: crate::model::Blend::NORMAL,
            class: None,
        };
        match number(10, 1.) as i64 {
            // 元の画像に重ねる
            1 => render::paint(&op, &paths, pixmap, None),
            // 透明な所に描く
            2 => {
                pixmap.fill(tiny_skia::Color::TRANSPARENT);
                render::paint(&op, &paths, pixmap, None);
            }
            // 元の画像を、線の範囲だけ見せる
            _ => {
                let Some(mut line) = Pixmap::new(pixmap.width(), pixmap.height()) else {
                    return;
                };
                render::paint(&op, &paths, &mut line, None);
                let (mut plane, line) = (Plane::new(pixmap), Plane::new(&line));
                for (c, l) in plane.data.iter_mut().zip(&line.data) {
                    *c = c.map(|v| v * l[3]);
                }
                plane.write(pixmap);
            }
        }
    }
}

/// 光の量で平均した灰色の、sRGB の値。
fn grey(c: [f32; 4]) -> f32 {
    if c[3] <= 0. {
        return 0.;
    }
    let sum: f32 = c[..3].iter().map(|v| to_linear((v / c[3]).min(1.))).sum();
    to_srgb(sum / 3.)
}

/// 乗算済みの色の、番号 `channel` の成分（0〜1）。
fn channel_of(c: [f32; 4], channel: i64) -> f32 {
    let [r, g, b, a] = c;
    match channel {
        1 => r,
        2 => g,
        3 => b,
        5 => (r * r * 0.299 + g * g * 0.587 + b * b * 0.114).sqrt(),
        6 => hsl([r, g, b])[0],
        7 => hsl([r, g, b])[2],
        8 => hsl([r, g, b])[1],
        9 => 1.,
        11 => 0.,
        _ => a,
    }
}

/// 「レベル補正」の1つの成分。
struct Levels([f64; 5]);

impl Levels {
    /// 入力の黒と白、ガンマ、出力の黒と白。ない値は、何も変えない値にする。
    fn new(v: [f64; 5]) -> Self {
        const PLAIN: [f64; 5] = [0., 1., 1., 0., 1.];
        Levels(std::array::from_fn(|k| {
            if v[k].is_nan() { PLAIN[k] } else { v[k] }
        }))
    }

    fn apply(&self, v: f32) -> f32 {
        let [from, to, gamma, low, high] = self.0;
        let v = f64::from(v);
        let out = if v <= from.min(to) {
            if to < from { high } else { low }
        } else if v >= from.max(to) {
            if to < from { low } else { high }
        } else {
            low + (high - low) * ((v - from) / (to - from)).powf(1. / gamma)
        };
        out.clamp(0., 1.) as f32
    }
}

/// 「膨張」で、`p` に見える元の点。式は、After Effects の見た目に合わせた `lottie-docs` の近似。
fn bulged(p: Point, center: Point, rx: f64, ry: f64, height: f64) -> Point {
    if rx <= 0. || ry <= 0. || height == 0. {
        return p;
    }
    let uv = Vec2::new((p.x - center.x) / rx, (p.y - center.y) / ry);
    let square = uv.hypot2();
    if square >= 1. || square == 0. {
        return p;
    }
    let size = height.abs();
    let size = (2. / (1. + (-3. * size).exp()) - 1.) * (0.23 * size + 0.14);
    let power = uv * square.powf(size) - uv;
    let radius = (1. + size) / (2. * size.sqrt());
    let arc = (uv.hypot() / radius).asin() / (1. / radius).asin();
    let sphere = uv.normalize() * arc - uv;
    let uv = uv + (power + sphere) * size * height.signum();
    Point::new(center.x + uv.x * rx, center.y + uv.y * ry)
}

/// 「波形ワープ」の波の形（-1〜1）。`x` は角度。
fn wave(kind: i64, x: f64) -> f64 {
    use std::f64::consts::{PI, TAU};
    let turn = |x: f64| x.rem_euclid(TAU);
    let arch = |x: f64| (1. - (turn(x) / PI - 1.).powi(2)).max(0.).sqrt();
    let side = |x: f64| if turn(x) < PI { -1. } else { 1. };
    let noise =
        |x: f64| ((x * 12.9898).rem_euclid(PI).sin() * 43_758.545_3).rem_euclid(1.) * 2. - 1.;
    match kind {
        2 => -side(x),
        3 => 1. - (turn(x) - PI).abs() / PI * 2.,
        4 => 1. - turn(x) / PI,
        5 => side(x) * arch(2. * x),
        6 => 2. * arch(x) - 1.,
        7 => side(-x) * (arch(2. * x) - 1.),
        8 => noise((x / PI).floor()),
        9 => {
            let x = x / PI * 2.;
            let (a, b) = (noise(x.floor()), noise(x.floor() + 1.));
            a + (b - a) * (x - x.floor())
        }
        _ => x.sin(),
    }
}

/// 「波形ワープ」で動かさない縁。
#[derive(Clone, Copy)]
struct Pinned {
    /// 左、上、右、下。
    edges: [bool; 4],
    center: bool,
}

impl Pinned {
    fn new(kind: i64) -> Self {
        let edges = match kind {
            2 => [true; 4],
            4 => [true, false, false, false],
            5 => [false, true, false, false],
            6 => [false, false, true, false],
            7 => [false, false, false, true],
            8 => [false, true, false, true],
            9 => [true, false, true, false],
            _ => [false; 4],
        };
        Pinned {
            edges,
            center: kind == 3,
        }
    }

    /// 点 `p` の揺れに掛ける割合。縁から `reach` までの間でなだらかに0にする。
    fn share(&self, p: Point, (w, h): (f64, f64), reach: f64) -> f64 {
        let reach = reach.max(1.);
        if self.center {
            let d = p.distance(Point::new(w / 2., h / 2.));
            return (d / reach).clamp(0., 1.);
        }
        ([p.x, p.y, w - p.x, h - p.y].iter().zip(self.edges))
            .filter(|(_, pinned)| *pinned)
            .map(|(d, _)| (d / reach).clamp(0., 1.))
            .fold(1., f64::min)
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::PI;

    use super::*;

    /// 波の形は、どれも-1から1に収まり、決まった所で山と谷になる。
    #[test]
    fn waves_have_their_shapes() {
        for kind in 1..=9 {
            for n in -200..200 {
                let v = wave(kind, f64::from(n) * 0.07);
                assert!((-1. ..=1.).contains(&v), "{kind} {n}: {v}");
            }
        }
        for (kind, x, want) in [
            (1, PI / 2., 1.),
            // 矩形、三角、のこぎり
            (2, 1., 1.),
            (2, PI + 1., -1.),
            (3, 0., -1.),
            (3, PI, 1.),
            (4, 0., 1.),
            (4, PI, 0.),
            // 円、半円、内向きの円
            (5, PI / 2., -1.),
            (5, PI * 1.5, 1.),
            (6, 0., -1.),
            (6, PI, 1.),
            (7, PI / 2., 0.),
            (7, 1e-9, -1.),
        ] {
            assert!(
                (wave(kind, x) - want).abs() < 1e-3,
                "{kind} {x}: {}",
                wave(kind, x)
            );
        }
        // ノイズは半周期ごとに変わり、滑らかなノイズはつながっている
        assert_eq!(wave(8, 0.1), wave(8, 3.));
        assert_ne!(wave(8, 0.1), wave(8, 3.2));
        let smooth: Vec<f64> = (0..300).map(|n| wave(9, f64::from(n) * 0.02)).collect();
        assert!(
            smooth.windows(2).all(|w| (w[0] - w[1]).abs() < 0.05),
            "{smooth:?}"
        );
        assert!(
            smooth.windows(100).any(|w| (w[0] - w[99]).abs() > 0.1),
            "{smooth:?}"
        );
    }

    /// 固定する縁では揺れず、離れるほど揺れる。
    #[test]
    fn pinned_edges_hold_still() {
        let size = (100., 60.);
        let [left, top, right, bottom] =
            [(0., 30.), (50., 0.), (100., 30.), (50., 60.)].map(|(x, y)| Point::new(x, y));
        let middle = Point::new(50., 30.);
        for (kind, held) in [
            (1, &[][..]),
            (2, &[left, top, right, bottom]),
            (3, &[middle]),
            (4, &[left]),
            (5, &[top]),
            (6, &[right]),
            (7, &[bottom]),
            (8, &[top, bottom]),
            (9, &[left, right]),
        ] {
            for p in [left, top, right, bottom, middle] {
                let want = if held.contains(&p) { 0. } else { 1. };
                assert_eq!(Pinned::new(kind).share(p, size, 10.), want, "{kind} {p:?}");
            }
        }
        assert_eq!(Pinned::new(4).share(Point::new(5., 30.), size, 10.), 0.5);
    }

    #[test]
    fn channels_are_read_by_number() {
        let c = [1., 0.5, 0., 0.8];
        for (channel, want) in [
            (1, 1.),
            (2, 0.5),
            (3, 0.),
            (4, 0.8),
            (5, (0.299f32 + 0.25 * 0.587).sqrt()),
            (6, 1. / 12.),
            (7, 0.5),
            (8, 1.),
            (9, 1.),
            (10, 0.8),
            (11, 0.),
        ] {
            assert!((channel_of(c, channel) - want).abs() < 1e-5, "{channel}");
        }
    }

    #[test]
    fn levels_map_the_input_range() {
        let apply = |v: [f64; 5], x: f32| Levels::new(v).apply(x);
        let none = f64::NAN;
        assert_eq!(apply([none; 5], 0.3), 0.3);
        assert_eq!(apply([0.2, 0.6, 1., 0., 1.], 0.4), 0.5);
        assert_eq!(
            (
                apply([0.2, 0.6, 1., 0.1, 0.9], 0.1),
                apply([0.2, 0.6, 1., 0.1, 0.9], 0.7)
            ),
            (0.1, 0.9)
        );
        // 黒と白が逆なら、反転する
        assert_eq!(
            (
                apply([1., 0., 1., 0., 1.], 0.),
                apply([1., 0., 1., 0., 1.], 1.)
            ),
            (1., 0.)
        );
        assert!((apply([0., 1., 2., 0., 1.], 0.25) - 0.5).abs() < 1e-6);
    }

    /// 「膨張」は、中心と縁の外を動かさない。高さの符号で、膨らみとへこみが逆になる。
    #[test]
    fn bulges_move_only_the_inside() {
        let center = Point::new(50., 50.);
        for still in [center, Point::new(90., 50.)] {
            assert_eq!(bulged(still, center, 40., 40., 1.), still);
        }
        let p = Point::new(60., 50.);
        assert_eq!(bulged(p, center, 0., 40., 1.), p);
        assert_eq!(bulged(p, center, 40., 40., 0.), p);
        let (out, back) = (
            bulged(p, center, 40., 40., 1.).x,
            bulged(p, center, 40., 40., -1.).x,
        );
        assert!(out < p.x && back > p.x, "{out} {back}");
    }
}
