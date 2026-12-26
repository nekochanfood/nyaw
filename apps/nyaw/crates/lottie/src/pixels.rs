//! ピクセルの処理。エフェクトと層のスタイルが使う。

use kurbo::{Point, Rect, Vec2};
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

    /// 点 `p`（ピクセルの中心は0.5ずれる）の色を、周りの4つのピクセルから補う。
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

    /// 横（`across`）と縦（`down`）に1つ分の標準偏差だけ離れた向きへ、ガウス分布でぼかす。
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
        // 太いぼかしは、幅の同じ平均を3回掛けて近似する（SVG の feGaussianBlur と同じ）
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
        // 広くぼかすときは、間を空けて読む（細かく読んでも、結果はほとんど変わらない）
        let every = (sigma / 8.).max(1.);
        let weights = kernel(sigma / every);
        let reach = (weights.len() / 2) as f64;
        let along = step / sigma * every;
        self.warp(|plane, p| {
            let mut out = [0.; 4];
            for (n, w) in weights.iter().enumerate() {
                let c = plane.sample(p + along * (n as f64 - reach));
                (0..4).for_each(|k| out[k] += c[k] * w);
            }
            out
        });
    }

    /// ピクセルの中心ごとに、`f` の返す色に置き換える。
    pub(crate) fn warp(&mut self, f: impl Fn(&Self, Point) -> [f32; 4]) {
        let mut out = Vec::with_capacity(self.data.len());
        for y in 0..self.height {
            for x in 0..self.width {
                out.push(f(self, Point::new(x as f64 + 0.5, y as f64 + 0.5)));
            }
        }
        self.data = out;
    }

    /// 何か描かれている範囲。端のピクセルの濃さから、ピクセルより細かく求める。
    pub(crate) fn drawn(&self) -> Option<Rect> {
        let (mut columns, mut rows) = (vec![0f32; self.width], vec![0f32; self.height]);
        for (y, row) in self.data.chunks_exact(self.width).enumerate() {
            for (x, c) in row.iter().enumerate() {
                columns[x] = columns[x].max(c[3]);
                rows[y] = rows[y].max(c[3]);
            }
        }
        let most = rows.iter().copied().fold(0., f32::max);
        let span = |all: &[f32]| {
            let first = all.iter().position(|a| *a > 0.)?;
            let last = all.iter().rposition(|a| *a > 0.)?;
            let bare = |n: usize| f64::from(1. - all[n] / most);
            Some((first as f64 + bare(first), (last + 1) as f64 - bare(last)))
        };
        let ((x0, x1), (y0, y1)) = (span(&columns)?, span(&rows)?);
        Some(Rect::new(x0, y0, x1, y1))
    }

    pub(crate) fn alpha(&self) -> Vec<f32> {
        self.data.iter().map(|c| c[3]).collect()
    }
}

fn kernel(sigma: f64) -> Vec<f32> {
    let reach = (sigma * 3.).ceil() as i32;
    let weights: Vec<f64> = (-reach..=reach)
        .map(|n| (-f64::from(n).powi(2) / (2. * sigma * sigma)).exp())
        .collect();
    let sum: f64 = weights.iter().sum();
    weights.iter().map(|w| (w / sum) as f32).collect()
}

/// 乗算済みの色をピクセルにする。
pub(crate) fn pack(c: [f32; 4]) -> PremultipliedColorU8 {
    let a = (c[3].clamp(0., 1.) * 255. + 0.5) as u8;
    let g = |v: f32| ((v.clamp(0., 1.) * 255. + 0.5) as u8).min(a);
    PremultipliedColorU8::from_rgba(g(c[0]), g(c[1]), g(c[2]), a)
        .unwrap_or(PremultipliedColorU8::TRANSPARENT)
}

/// `mask` が半分以上ある所までの距離（ピクセルの数）。縁は、`mask` の濃さで1ピクセルより細かく測る。
/// どこにもなければ、すべて無限大。
pub(crate) fn distance(mask: &[f32], width: usize) -> Vec<f32> {
    /// 1列の、2乗した距離の下側の包絡線（Felzenszwalb と Huttenlocher の方法）。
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

/// `mask` を `by`（ピクセルの数）だけ広げる。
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

#[cfg(test)]
mod tests {
    use super::*;

    /// 内容を式で決めた、アルファだけの画像。
    fn plane(width: usize, height: usize, alpha: impl Fn(usize, usize) -> f32) -> Plane {
        let at = |n: usize| [0., 0., 0., alpha(n % width, n / width)];
        Plane {
            width,
            height,
            data: (0..width * height).map(at).collect(),
        }
    }

    fn sum(p: &Plane) -> f32 {
        p.alpha().iter().sum()
    }

    #[test]
    fn color_conversions_round_trip() {
        for n in 0..=255 {
            let v = n as f32 / 255.;
            assert!((to_srgb(to_linear(v)) - v).abs() < 1e-4, "{v}");
        }
        for (rgb, want) in [
            ([1., 0., 0.], [0., 1., 0.5]),
            ([0., 1., 0.], [1. / 3., 1., 0.5]),
            ([0., 0., 1.], [2. / 3., 1., 0.5]),
            ([1., 0., 1.], [5. / 6., 1., 0.5]),
            ([0.5, 0.5, 0.5], [0., 0., 0.5]),
            ([0.9, 0.8, 0.8], [0., 1. / 3., 0.85]),
        ] {
            let got = hsl(rgb);
            assert!(
                got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-5),
                "{rgb:?}: {got:?}"
            );
        }
        // 乗算済みの色は、乗算を外してから変える
        let mut p = Plane {
            width: 2,
            height: 1,
            data: vec![[0.25, 0.5, 0., 0.5], [0.; 4]],
        };
        p.map(|v| 1. - v);
        assert_eq!(p.data, [[0.25, 0., 0.5, 0.5], [0.; 4]]);
    }

    /// 距離は、総当たりで求めたものと一致する。
    #[test]
    fn distances_match_brute_force() {
        let (w, h) = (23, 17);
        let solid = |x: usize, y: usize| f32::from((x * 7 + y * 13).is_multiple_of(31));
        let mask = plane(w, h, solid).alpha();
        for (n, got) in distance(&mask, w).into_iter().enumerate() {
            let far = (0..w * h).filter(|k| mask[*k] > 0.).map(|k| {
                let (dx, dy) = ((k % w).abs_diff(n % w), (k / w).abs_diff(n / w));
                ((dx * dx + dy * dy) as f32).sqrt()
            });
            let want = far.fold(f32::INFINITY, f32::min);
            assert!((got - want).abs() < 1e-4, "{n}: {got} ≠ {want}");
        }
        assert!(distance(&[0.; 12], 4).iter().all(|d| d.is_infinite()));
    }

    #[test]
    fn masks_grow_by_the_requested_width() {
        let row = plane(20, 1, |x, _| f32::from(x < 5)).alpha();
        let grown: f32 = grow(&row, 20, 3.5).iter().sum();
        assert!((grown - 8.5).abs() < 0.51, "{grown}");
        assert_eq!(grow(&row, 20, 0.), row);
        assert_eq!(grow(&[0.; 9], 3, 5.), [0.; 9]);
    }

    /// ぼかしは、濃さの合計を保ち、標準偏差のとおりに広がる。どの近似でも、向きが斜めでも同じになる。
    #[test]
    fn blurs_spread_by_their_deviation() {
        let slanted = |s: f64| {
            [
                Vec2::new(s, s) / 2f64.sqrt(),
                Vec2::new(-s, s) / 2f64.sqrt(),
            ]
        };
        let skewed = |s: f64| [Vec2::new(s, 0.), Vec2::new(s, s) / 2f64.sqrt()];
        for sigma in [0.8, 2., 3., 6., 7.3, 12.] {
            let level = [Vec2::new(sigma, 0.), Vec2::new(0., sigma)];
            for (name, [across, down]) in [
                ("水平", level),
                ("斜め", slanted(sigma)),
                ("歪み", skewed(sigma)),
            ] {
                let mut p = plane(101, 101, |x, y| {
                    f32::from(x.abs_diff(50) < 2 && y.abs_diff(50) < 2)
                });
                p.blur(across, down);
                assert!((sum(&p) - 9.).abs() < 0.3, "{name} {sigma}: {}", sum(&p));
                // 縦の分散は、元の正方形の分（2/3）に、ぼかしの向きごとの縦の成分の2乗を足したもの
                let spread: f64 = (p.alpha().iter().enumerate())
                    .map(|(n, a)| f64::from(*a) * ((n / 101) as f64 - 50.).powi(2))
                    .sum::<f64>()
                    / f64::from(sum(&p));
                let want = 2. / 3. + across.y.powi(2) + down.y.powi(2);
                // 平均を重ねる近似は、幅を整数にするので、標準偏差が1割近くずれることがある
                let ratio = (spread / want).sqrt();
                assert!(
                    (ratio - 1.).abs() < 0.1,
                    "{name} {sigma}: {spread} ≠ {want}"
                );
            }
        }
        // 小さすぎるぼかしは、何も変えない
        for by in [level_of(0.01), slanted(0.01)] {
            let mut p = plane(5, 5, |x, _| f32::from(x == 2));
            p.blur(by[0], by[1]);
            assert_eq!(p.alpha(), plane(5, 5, |x, _| f32::from(x == 2)).alpha());
        }
    }

    fn level_of(s: f64) -> [Vec2; 2] {
        [Vec2::new(s, 0.), Vec2::new(0., s)]
    }

    /// 横長の画像では、高さより広いぼかしも、書かれた幅のまま横へ広がる。
    #[test]
    fn wide_images_blur_past_their_height() {
        let mut p = plane(241, 8, |x, _| f32::from(x == 120));
        p.blur(Vec2::new(30., 0.), Vec2::ZERO);
        let spread: f64 = (p.alpha().iter().enumerate())
            .map(|(n, a)| f64::from(*a) * ((n % 241) as f64 - 120.).powi(2))
            .sum::<f64>()
            / f64::from(sum(&p));
        assert!((spread.sqrt() / 30. - 1.).abs() < 0.1, "{}", spread.sqrt());
    }

    /// 画像よりずっと広いぼかしも、重みの数を抑えて計算する。
    #[test]
    fn huge_blurs_stay_finite() {
        for (across, down) in [
            (Vec2::new(1e9, 0.), Vec2::new(0., 1e9)),
            (Vec2::new(1e9, 1e9), Vec2::new(0., 1e9)),
            (Vec2::new(1e300, 1.), Vec2::new(1., 5.)),
        ] {
            let mut p = plane(40, 40, |_, _| 1.);
            p.blur(across, down);
            assert!(p.alpha().iter().all(|a| (0. ..=1.001).contains(a)));
        }
        let total: f32 = kernel(1e5).iter().sum();
        assert!((total - 1.).abs() < 1e-2, "{total}");
    }

    #[test]
    fn samples_blend_neighbors_and_are_clear_outside() {
        let p = plane(2, 1, |x, _| x as f32);
        assert_eq!(p.sample(Point::new(1., 0.5))[3], 0.5);
        assert_eq!(p.sample(Point::new(1.5, 0.5))[3], 1.);
        for far in [-5., 1e12, f64::NAN, f64::INFINITY] {
            assert_eq!(p.sample(Point::new(far, 0.5)), [0.; 4]);
        }
    }

    /// 描かれている範囲は、端のピクセルの濃さの分だけ細かく求める。
    #[test]
    fn drawn_areas_are_measured_below_a_pixel() {
        let p = plane(10, 10, |x, y| match (x, y) {
            (2..=5, 3..=4) => 1.,
            (6, 3..=4) => 0.25,
            _ => 0.,
        });
        assert_eq!(p.drawn(), Some(Rect::new(2., 3., 6.25, 5.)));
        assert_eq!(plane(3, 3, |_, _| 0.).drawn(), None);
    }

    #[test]
    fn packed_colors_stay_premultiplied() {
        let c = pack([2., 0.5, -1., 0.5]);
        assert_eq!(
            (c.red(), c.green(), c.blue(), c.alpha()),
            (128, 128, 0, 128)
        );
    }
}
