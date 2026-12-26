//! 3 次元の変形。点は行ベクトルで、変形は左から順に掛ける（lottie-web と同じ）。z は手前が正。

use kurbo::{Affine, Point};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Matrix(pub(crate) [[f64; 4]; 4]);

impl Matrix {
    pub(crate) const IDENTITY: Self = Matrix([
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
    ]);

    /// 自分の後に `next` を掛ける。
    pub(crate) fn then(self, next: Self) -> Self {
        Matrix(std::array::from_fn(|r| {
            std::array::from_fn(|c| (0..4).map(|k| self.0[r][k] * next.0[k][c]).sum())
        }))
    }

    pub(crate) fn translate(self, [x, y, z]: [f64; 3]) -> Self {
        let mut m = Self::IDENTITY;
        m.0[3] = [x, y, z, 1.];
        self.then(m)
    }

    pub(crate) fn scale(self, by: [f64; 3]) -> Self {
        let mut m = Self::IDENTITY;
        (0..3).for_each(|k| m.0[k][k] = by[k]);
        self.then(m)
    }

    pub(crate) fn rotate_x(self, angle: f64) -> Self {
        let (s, c) = angle.sin_cos();
        let mut m = Self::IDENTITY;
        (m.0[1][1], m.0[1][2], m.0[2][1], m.0[2][2]) = (c, -s, s, c);
        self.then(m)
    }

    pub(crate) fn rotate_y(self, angle: f64) -> Self {
        let (s, c) = angle.sin_cos();
        let mut m = Self::IDENTITY;
        (m.0[0][0], m.0[0][2], m.0[2][0], m.0[2][2]) = (c, s, -s, c);
        self.then(m)
    }

    pub(crate) fn rotate_z(self, angle: f64) -> Self {
        let (s, c) = angle.sin_cos();
        let mut m = Self::IDENTITY;
        (m.0[0][0], m.0[0][1], m.0[1][0], m.0[1][1]) = (c, -s, s, c);
        self.then(m)
    }

    /// z を捨てた、平面の変形。
    pub(crate) fn flat(&self) -> Affine {
        let m = &self.0;
        Affine::new([m[0][0], m[0][1], m[1][0], m[1][1], m[3][0], m[3][1]])
    }

    pub(crate) fn apply(&self, [x, y, z]: [f64; 3]) -> [f64; 3] {
        let m = &self.0;
        std::array::from_fn(|c| x * m[0][c] + y * m[1][c] + z * m[2][c] + m[3][c])
    }

    /// 逆の変形。つぶれていて逆がなければ `None`。
    pub(crate) fn inverse(&self) -> Option<Self> {
        let (mut a, mut b) = (self.0, Self::IDENTITY.0);
        for k in 0..4 {
            let pivot = (k..4).max_by(|x, y| a[*x][k].abs().total_cmp(&a[*y][k].abs()))?;
            a.swap(k, pivot);
            b.swap(k, pivot);
            let d = a[k][k];
            if d.abs() < 1e-12 {
                return None;
            }
            (0..4).for_each(|c| (a[k][c], b[k][c]) = (a[k][c] / d, b[k][c] / d));
            for r in (0..4).filter(|r| *r != k) {
                let f = a[r][k];
                (0..4).for_each(|c| {
                    a[r][c] -= f * a[k][c];
                    b[r][c] -= f * b[k][c];
                });
            }
        }
        Some(Matrix(b))
    }
}

impl From<Affine> for Matrix {
    fn from(m: Affine) -> Self {
        let [a, b, c, d, e, f] = m.as_coeffs();
        Matrix([
            [a, b, 0., 0.],
            [c, d, 0., 0.],
            [0., 0., 1., 0.],
            [e, f, 0., 1.],
        ])
    }
}

/// 遠近の付いた、平面から平面への写像。
#[derive(Clone, Copy, Debug)]
pub(crate) struct Projection([[f64; 3]; 3]);

impl Projection {
    /// 層の座標を、`view`（カメラから見た座標への変形）と、視点までの距離 `depth`、画面の中心 `center` で画面に写す。
    pub(crate) fn new(view: &Matrix, depth: f64, center: Point) -> Self {
        let m = &view.0;
        Projection([0, 1, 3].map(|r| {
            let far = m[r][2] / depth;
            let w = if r == 3 { 1. } else { 0. } - far;
            [m[r][0] - center.x * far, m[r][1] - center.y * far, w]
        }))
    }

    pub(crate) fn then(self, after: Affine) -> Self {
        let [a, b, c, d, e, f] = after.as_coeffs();
        Projection(
            self.0
                .map(|[x, y, w]| [a * x + c * y + e * w, b * x + d * y + f * w, w]),
        )
    }

    /// 写した点。視点の後ろにあれば `None`。
    pub(crate) fn apply(&self, x: f64, y: f64) -> Option<Point> {
        let [a, b, c] = &self.0;
        let at = |k: usize| x * a[k] + y * b[k] + c[k];
        let w = at(2);
        (w > 1e-3).then(|| Point::new(at(0) / w, at(1) / w))
    }

    pub(crate) fn inverse(&self) -> Option<Self> {
        let m = &self.0;
        let minor = |r: usize, c: usize| {
            let (r1, r2, c1, c2) = ((r + 1) % 3, (r + 2) % 3, (c + 1) % 3, (c + 2) % 3);
            m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1]
        };
        let det: f64 = (0..3).map(|c| m[0][c] * minor(0, c)).sum();
        (det.abs() > 1e-12).then(|| {
            Projection(std::array::from_fn(|r| {
                std::array::from_fn(|c| minor(c, r) / det)
            }))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turned() -> Matrix {
        let m = Matrix::IDENTITY
            .scale([2., 3., 4.])
            .rotate_x(0.3)
            .rotate_y(-0.5)
            .rotate_z(1.1);
        m.translate([5., -6., 7.])
    }

    #[test]
    fn inverses_undo_transforms() {
        let (m, p) = (turned(), [1., 2., 3.]);
        let back = m.inverse().unwrap().apply(m.apply(p));
        assert!(
            back.iter().zip(p).all(|(a, b)| (a - b).abs() < 1e-9),
            "{back:?}"
        );
        assert!(Matrix::IDENTITY.scale([1., 0., 1.]).inverse().is_none());
    }

    #[test]
    fn plane_transforms_survive_the_round_trip() {
        let plane = Affine::new([1., 2., 3., 4., 5., 6.]);
        assert_eq!(Matrix::from(plane).flat(), plane);
    }

    /// 写像は、奥行きが画面と同じなら大きさを変えず、遠いほど中心に寄せる。
    #[test]
    fn projections_shrink_with_distance() {
        let center = Point::new(50., 50.);
        let at = |z: f64| Projection::new(&Matrix::IDENTITY.translate([0., 0., z]), 100., center);
        assert_eq!(at(0.).apply(10., 20.), Some(Point::new(10., 20.)));
        // 視点から 2 倍の距離にあるものは、半分の大きさになる
        assert_eq!(at(-100.).apply(10., 20.), Some(Point::new(30., 35.)));
        assert_eq!(at(100.).apply(10., 20.), None);
        let slanted = Projection::new(&turned(), 100., center).then(Affine::scale(2.));
        let p = slanted.apply(3., 4.).unwrap();
        let back = slanted.inverse().unwrap().apply(p.x, p.y).unwrap();
        assert!(back.distance(Point::new(3., 4.)) < 1e-9, "{back:?}");
        // 真横から見た面は、写し戻せない
        let edge = Matrix::IDENTITY.rotate_y(std::f64::consts::FRAC_PI_2);
        assert!(
            Projection::new(&edge, 100., Point::ZERO)
                .inverse()
                .is_none()
        );
    }
}
