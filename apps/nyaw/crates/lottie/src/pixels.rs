//! 画素の処理。エフェクトと層のスタイルが使う。

use kurbo::{Point, Vec2};
use tiny_skia::{Pixmap, PremultipliedColorU8};

/// 乗算済みの RGBA（0〜1）の並び。
pub(crate) struct Plane {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) data: Vec<[f32; 4]>,
}

/// sRGB の値を、光の量にする。
pub(crate) fn to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

pub(crate) fn to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1. / 2.4) - 0.055
    }
}

/// 乗算済みの色の、乗算を外した RGB に `f` を掛ける。
fn recolored(c: [f32; 4], f: impl Fn(f32) -> f32) -> [f32; 4] {
    let a = c[3];
    if a <= 0. {
        return [0.; 4];
    }
    let g = |v: f32| f((v / a).min(1.)) * a;
    [g(c[0]), g(c[1]), g(c[2]), a]
}

impl Plane {
    pub(crate) fn new(pixmap: &Pixmap) -> Self {
        Plane {
            width: pixmap.width() as usize,
            height: pixmap.height() as usize,
            data: (pixmap.data().as_chunks::<4>().0.iter())
                .map(|p| p.map(|c| f32::from(c) / 255.))
                .collect(),
        }
    }

    pub(crate) fn write(&self, pixmap: &mut Pixmap) {
        for (out, c) in pixmap.pixels_mut().iter_mut().zip(&self.data) {
            *out = pack(*c);
        }
    }

    pub(crate) fn map(&mut self, f: impl Fn(f32) -> f32) {
        for c in &mut self.data {
            *c = recolored(*c, &f);
        }
    }

    fn get(&self, x: isize, y: isize) -> [f32; 4] {
        if x < 0 || y < 0 || x >= self.width as isize || y >= self.height as isize {
            return [0.; 4];
        }
        self.data[y as usize * self.width + x as usize]
    }

    /// 点 `p`（画素の中心は 0.5 ずれる）の色を、周りの 4 つの画素から補う。
    pub(crate) fn sample(&self, p: Point) -> [f32; 4] {
        let (x, y) = (p.x - 0.5, p.y - 0.5);
        if !x.is_finite() || !y.is_finite() || x.abs() > 1e9 || y.abs() > 1e9 {
            return [0.; 4];
        }
        let (l, t) = (x.floor(), y.floor());
        let (u, v) = ((x - l) as f32, (y - t) as f32);
        let (l, t) = (l as isize, t as isize);
        let row = |y: isize| {
            let (a, b) = (self.get(l, y), self.get(l + 1, y));
            std::array::from_fn::<f32, 4, _>(|k| a[k] + (b[k] - a[k]) * u)
        };
        let (a, b) = (row(t), row(t + 1));
        std::array::from_fn(|k| a[k] + (b[k] - a[k]) * v)
    }

    /// 横（`across`）と縦（`down`）に 1 つ分の標準偏差だけ離れた向きへ、ガウス分布でぼかす。
    pub(crate) fn blur(&mut self, across: Vec2, down: Vec2) {
        // 画像より広くぼかしても、ほとんど何も残らない
        let most = self.width.max(self.height) as f64;
        let [across, down] = [across, down].map(|v| match v.hypot() {
            long if long > most => v / long * most,
            _ => v,
        });
        let round = (across.hypot() - down.hypot()).abs() < 1e-6 && across.dot(down).abs() < 1e-6;
        let level = across.y.abs() < 1e-6 && down.x.abs() < 1e-6;
        if round || level {
            self.blur_rows(across.hypot());
            self.transpose();
            self.blur_rows(down.hypot());
            self.transpose();
        } else {
            self.blur_along(across);
            self.blur_along(down);
        }
    }

    fn transpose(&mut self) {
        let (w, h) = (self.width, self.height);
        let mut out = vec![[0.; 4]; w * h];
        for (y, row) in self.data.chunks_exact(w).enumerate() {
            for (x, c) in row.iter().enumerate() {
                out[x * h + y] = *c;
            }
        }
        (self.data, self.width, self.height) = (out, h, w);
    }

    fn blur_rows(&mut self, sigma: f64) {
        if sigma < 0.05 {
            return;
        }
        let width = self.width;
        let mut line = vec![[0f32; 4]; width];
        if sigma < 2.5 {
            let weights = kernel(sigma);
            let reach = weights.len() / 2;
            for row in self.data.chunks_exact_mut(width) {
                line.copy_from_slice(row);
                for (x, out) in row.iter_mut().enumerate() {
                    *out = [0.; 4];
                    for (n, w) in weights.iter().enumerate() {
                        if let Some(c) = (x + n).checked_sub(reach).and_then(|x| line.get(x)) {
                            (0..4).for_each(|k| out[k] += c[k] * w);
                        }
                    }
                }
            }
            return;
        }
        // 太いぼかしは、幅の同じ平均を 3 回掛けて近似する（SVG の feGaussianBlur と同じ）
        let d = (sigma * 3. * (std::f64::consts::TAU).sqrt() / 4. + 0.5).floor() as isize;
        let half = d / 2;
        let passes = if d % 2 == 1 {
            [(-half, half); 3]
        } else {
            [(-half, half - 1), (1 - half, half), (-half, half)]
        };
        for row in self.data.chunks_exact_mut(width) {
            for (from, to) in passes {
                line.copy_from_slice(row);
                let at = |x: isize| match usize::try_from(x) {
                    Ok(x) => line.get(x).map_or([0.; 4], |c| c.map(f64::from)),
                    Err(_) => [0.; 4],
                };
                let mut sum = [0f64; 4];
                (from..=to).for_each(|x| (0..4).for_each(|k| sum[k] += at(x)[k]));
                let size = (to - from + 1) as f64;
                for (x, out) in row.iter_mut().enumerate() {
                    *out = sum.map(|s| (s / size) as f32);
                    let (gone, new) = (at(x as isize + from), at(x as isize + to + 1));
                    (0..4).for_each(|k| sum[k] += new[k] - gone[k]);
                }
            }
        }
    }

    /// 斜めの向きのぼかし。
    fn blur_along(&mut self, step: Vec2) {
        let sigma = step.hypot();
        if sigma < 0.05 {
            return;
        }
        let weights = kernel(sigma);
        let reach = (weights.len() / 2) as f64;
        let along = step / sigma;
        self.warp(|plane, p| {
            let mut out = [0.; 4];
            for (n, w) in weights.iter().enumerate() {
                let c = plane.sample(p + along * (n as f64 - reach));
                (0..4).for_each(|k| out[k] += c[k] * w);
            }
            out
        });
    }

    /// 画素の中心ごとに、`f` の返す色に置き換える。
    pub(crate) fn warp(&mut self, f: impl Fn(&Self, Point) -> [f32; 4]) {
        let mut out = Vec::with_capacity(self.data.len());
        for y in 0..self.height {
            for x in 0..self.width {
                out.push(f(self, Point::new(x as f64 + 0.5, y as f64 + 0.5)));
            }
        }
        self.data = out;
    }

    pub(crate) fn alpha(&self) -> Vec<f32> {
        self.data.iter().map(|c| c[3]).collect()
    }
}

fn kernel(sigma: f64) -> Vec<f32> {
    let reach = (sigma * 3.).ceil() as i32;
    let weights: Vec<f64> = (-reach..=reach)
        .map(|n| (-f64::from(n * n) / (2. * sigma * sigma)).exp())
        .collect();
    let sum: f64 = weights.iter().sum();
    weights.iter().map(|w| (w / sum) as f32).collect()
}

/// 乗算済みの色を画素にする。
pub(crate) fn pack(c: [f32; 4]) -> PremultipliedColorU8 {
    let a = (c[3].clamp(0., 1.) * 255. + 0.5) as u8;
    let g = |v: f32| ((v.clamp(0., 1.) * 255. + 0.5) as u8).min(a);
    PremultipliedColorU8::from_rgba(g(c[0]), g(c[1]), g(c[2]), a)
        .unwrap_or(PremultipliedColorU8::TRANSPARENT)
}

/// `mask` が半分以上ある所までの距離（画素の数）。縁は、`mask` の濃さで 1 画素より細かく測る。
/// どこにもなければ、すべて無限大。
pub(crate) fn distance(mask: &[f32], width: usize) -> Vec<f32> {
    /// 1 列の、2 乗した距離の下側の包絡線（Felzenszwalb と Huttenlocher の方法）。
    fn pass(f: &mut [f64]) {
        let n = f.len();
        let g = f.to_vec();
        let Some(first) = g.iter().position(|v| v.is_finite()) else {
            return;
        };
        let (mut at, mut from) = (vec![first], vec![f64::NEG_INFINITY]);
        for q in first + 1..n {
            if !g[q].is_finite() {
                continue;
            }
            let meet = |p: usize| {
                let (p2, q2) = ((p * p) as f64, (q * q) as f64);
                (g[q] + q2 - g[p] - p2) / (2. * (q - p) as f64)
            };
            while let (Some(p), Some(start)) = (at.last(), from.last())
                && meet(*p) <= *start
            {
                at.pop();
                from.pop();
            }
            from.push(at.last().map_or(f64::NEG_INFINITY, |p| meet(*p)));
            at.push(q);
        }
        let mut k = 0;
        for (q, out) in f.iter_mut().enumerate() {
            while from.get(k + 1).is_some_and(|start| *start < q as f64) {
                k += 1;
            }
            *out = (q as f64 - at[k] as f64).powi(2) + g[at[k]];
        }
    }
    let height = mask.len() / width;
    let mut d: Vec<f64> = (mask.iter())
        .map(|m| if *m >= 0.5 { 0. } else { f64::INFINITY })
        .collect();
    d.chunks_exact_mut(width).for_each(pass);
    let mut column = vec![0.; height];
    for x in 0..width {
        (0..height).for_each(|y| column[y] = d[y * width + x]);
        pass(&mut column);
        (0..height).for_each(|y| d[y * width + x] = column[y]);
    }
    (d.iter().zip(mask))
        .map(|(d, m)| match *m > 0. && *m < 1. {
            true => 0.5 - m,
            false if *m >= 1. => 0.,
            false => d.sqrt() as f32,
        })
        .collect()
}

/// `mask` を `by`（画素の数）だけ広げる。
pub(crate) fn grow(mask: &[f32], width: usize, by: f64) -> Vec<f32> {
    if by <= 0. {
        return mask.to_vec();
    }
    (distance(mask, width).iter().zip(mask))
        .map(|(d, m)| (by as f32 + 0.5 - d).clamp(0., 1.).max(*m))
        .collect()
}

/// 色相、彩度、明るさ（HSL）。
pub(crate) fn hsl([r, g, b]: [f32; 3]) -> [f32; 3] {
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (d, l) = (max - min, (max + min) / 2.);
    if d <= 0. {
        return [0., 0., l];
    }
    let s = if l > 0.5 {
        d / (2. - max - min)
    } else {
        d / (max + min)
    };
    let h = match () {
        _ if max == r => (g - b) / d + if g < b { 6. } else { 0. },
        _ if max == g => (b - r) / d + 2.,
        _ => (r - g) / d + 4.,
    };
    [h / 6., s, l]
}
