//! パスを変える項目（トリムを除く）。どれも、パスの座標のまま計算する（入れ子のグループの変形より先に掛かる。lottie-web と同じ）。

use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::single::SingleFloatOverlay;
use kurbo::{BezPath, CubicBez, ParamCurve, ParamCurveDeriv, PathEl, Point, Vec2};

use crate::model::{Join, Merge};

/// 円弧を 3 次ベジェで近似するときの、制御点の長さの割合。
pub(crate) const ROUND: f64 = 0.5519;

/// 頂点と、そこに入る制御点、出る制御点。
#[derive(Clone, Copy, Debug)]
pub(crate) struct Node {
    pub(crate) at: Point,
    pub(crate) enter: Point,
    pub(crate) leave: Point,
}

impl Node {
    pub(crate) fn corner(at: Point) -> Self {
        Node {
            at,
            enter: at,
            leave: at,
        }
    }
}

/// ひと続きの線。
#[derive(Clone, Debug, Default)]
pub(crate) struct Contour {
    pub(crate) nodes: Vec<Node>,
    pub(crate) closed: bool,
}

impl Contour {
    /// 頂点と頂点の間の曲線。
    fn curves(&self) -> impl DoubleEndedIterator<Item = CubicBez> + ExactSizeIterator {
        let n = self.nodes.len();
        let count = if self.closed { n } else { n.saturating_sub(1) };
        (0..count).map(move |k| {
            let (a, b) = (self.nodes[k], self.nodes[(k + 1) % n]);
            CubicBez::new(a.at, a.leave, b.enter, b.at)
        })
    }

    pub(crate) fn append_to(&self, path: &mut BezPath) {
        let Some(first) = self.nodes.first() else {
            return;
        };
        path.move_to(first.at);
        for c in self.curves() {
            path.curve_to(c.p1, c.p2, c.p3);
        }
        if self.closed {
            path.close_path();
        }
    }
}

/// パスを、ひと続きの線に分ける。
fn contours(path: &BezPath) -> Vec<Contour> {
    let mut out: Vec<Contour> = Vec::new();
    for el in path.elements() {
        let last = out.last_mut();
        let (enter, leave, at) = match *el {
            PathEl::MoveTo(p) => {
                out.push(Contour {
                    nodes: vec![Node::corner(p)],
                    closed: false,
                });
                continue;
            }
            PathEl::ClosePath => {
                let Some(open) = last else { continue };
                open.closed = true;
                // 始点に戻ってから閉じていれば、終点を始点にまとめる
                if let [first, .., end] = open.nodes[..]
                    && (end.at - first.at).hypot() < 1e-6
                {
                    open.nodes[0].enter = end.enter;
                    open.nodes.pop();
                }
                continue;
            }
            PathEl::LineTo(p) => (p, None, p),
            PathEl::QuadTo(a, p) => (p.lerp(a, 2. / 3.), Some((a, 2. / 3.)), p),
            PathEl::CurveTo(a, b, p) => (b, Some((a, 1.)), p),
        };
        let Some(open) = last else { continue };
        if let (Some((a, share)), Some(from)) = (leave, open.nodes.last_mut()) {
            from.leave = from.at.lerp(a, share);
        }
        open.nodes.push(Node {
            at,
            enter,
            leave: at,
        });
    }
    out
}

/// ひと続きの線ごとに `f` を掛ける。
pub(crate) fn each(path: &BezPath, f: impl Fn(&Contour) -> Contour) -> BezPath {
    let mut out = BezPath::new();
    contours(path)
        .iter()
        .filter(|c| !c.nodes.is_empty())
        .for_each(|c| f(c).append_to(&mut out));
    out
}

/// 制御点のない角を、半径 `radius` で丸める。
pub(crate) fn round(c: &Contour, radius: f64) -> Contour {
    let n = c.nodes.len();
    let mut nodes = Vec::with_capacity(n * 2);
    for (k, node) in c.nodes.iter().enumerate() {
        let sharp = node.at == node.enter && node.at == node.leave;
        if !sharp || (!c.closed && (k == 0 || k == n - 1)) {
            nodes.push(*node);
            continue;
        }
        // 角から隣の頂点へ、半径（隣までの半分まで）だけ離れた点と、そこから角へ向かう制御点
        let cut = |to: Point| {
            let d = to.distance(node.at);
            let share = if d > 0. { (d / 2.).min(radius) / d } else { 0. };
            let p = node.at.lerp(to, share);
            (p, p.lerp(node.at, ROUND))
        };
        let (at, leave) = cut(c.nodes[(k + n - 1) % n].at);
        nodes.push(Node {
            at,
            enter: at,
            leave,
        });
        let (at, enter) = cut(c.nodes[(k + 1) % n].at);
        nodes.push(Node {
            at,
            enter,
            leave: at,
        });
    }
    Contour { nodes, ..*c }
}

/// 頂点を中心へ、制御点をその逆へ、割合 `amount` だけ動かす。
pub(crate) fn pucker(c: &Contour, amount: f64) -> Contour {
    let sum: Vec2 = c.nodes.iter().map(|n| n.at.to_vec2()).sum();
    let center = (sum / c.nodes.len() as f64).to_point();
    let nodes = (c.nodes.iter())
        .map(|n| Node {
            at: n.at.lerp(center, amount),
            enter: n.enter.lerp(center, -amount),
            leave: n.leave.lerp(center, -amount),
        })
        .collect();
    Contour { nodes, ..*c }
}

/// 重なった制御点を広げた曲線（向きを計算できるようにする）。
fn spread(mut c: CubicBez) -> CubicBez {
    if c.p1.distance(c.p0) < 1e-9 {
        c.p1 = c.p0.lerp(c.p3, 1. / 3.);
    }
    if c.p2.distance(c.p3) < 1e-9 {
        c.p2 = c.p0.lerp(c.p3, 2. / 3.);
    }
    c
}

/// 曲線の、`t` での向き（長さ 1）。
fn tangent(c: &CubicBez, t: f64) -> Vec2 {
    let d = c.deriv().eval(t).to_vec2();
    let d = if d.hypot() > 1e-12 { d } else { c.p3 - c.p0 };
    if d.hypot() > 1e-12 {
        d.normalize()
    } else {
        Vec2::ZERO
    }
}

/// 線を左右に振る。`ridges` は頂点と頂点の間の山の数、`smooth` なら山をなめらかにつなぐ。
pub(crate) fn zigzag(c: &Contour, amplitude: f64, ridges: usize, smooth: bool) -> Contour {
    let curves: Vec<CubicBez> = c.curves().map(spread).collect();
    let n = c.nodes.len();
    if curves.is_empty() {
        return c.clone();
    }
    let mut nodes = Vec::new();
    let part = |d: f64| match smooth {
        true => d / ((ridges + 1) * 2) as f64,
        false => 0.,
    };
    let mut side = -1.;
    // 進む向き `along` の横へずらした点に、前後 `before`、`after` の長さの制御点を付ける
    let mut push = |p: Point, along: Vec2, side: f64, before: f64, after: f64| {
        let at = p + Vec2::new(along.y, -along.x) * side * amplitude;
        nodes.push(Node {
            at,
            enter: at - along * before,
            leave: at + along * after,
        });
    };
    let corner = |k: usize| {
        let (before, at, after) = (
            c.nodes[(k + n - 1) % n].at,
            c.nodes[k % n].at,
            c.nodes[(k + 1) % n].at,
        );
        let along = after - before;
        let along = if along.hypot() > 1e-12 {
            along.normalize()
        } else {
            Vec2::ZERO
        };
        (
            at,
            along,
            part(before.distance(at)),
            part(after.distance(at)),
        )
    };
    let (p, along, before, after) = corner(0);
    push(p, along, side, before, after);
    for (k, curve) in curves.iter().enumerate() {
        side = -side;
        for r in 1..=ridges {
            let t = r as f64 / (ridges + 1) as f64;
            let reach = part(curve.p0.distance(curve.p3));
            push(curve.eval(t), tangent(curve, t), side, reach, reach);
            side = -side;
        }
        // 閉じた線でも、始点に戻ったときの側が逆なら、始点をもう一度通る
        if k + 1 < curves.len() || !c.closed || side > 0. {
            let (p, along, before, after) = corner(k + 1);
            push(p, along, side, before, after);
        }
    }
    Contour { nodes, ..*c }
}

/// ねじるときに、頂点と頂点の間を分ける数（直線もねじれるように分ける）。
pub(crate) const PARTS: usize = 8;

/// 中心から遠い点ほど小さく、中心で `angle`（度）になるように回す。
pub(crate) fn twist(c: &Contour, angle: f64, center: Point) -> Contour {
    let reach = (c.nodes.iter())
        .map(|n| n.at.distance(center))
        .fold(0., f64::max);
    if reach <= 0. {
        return c.clone();
    }
    let turn = |p: Point| {
        let share = 1. - (p.distance(center) / reach).min(1.);
        let d = p - center;
        let (s, k) = (angle.to_radians() * share).sin_cos();
        center + Vec2::new(d.x * k - d.y * s, d.x * s + d.y * k)
    };
    let mut path = BezPath::new();
    path.move_to(turn(c.nodes[0].at));
    for curve in c.curves().map(spread) {
        for k in 0..PARTS {
            let part = curve.subsegment(k as f64 / PARTS as f64..(k + 1) as f64 / PARTS as f64);
            path.curve_to(turn(part.p1), turn(part.p2), turn(part.p3));
        }
    }
    if c.closed {
        path.close_path();
    }
    contours(&path).swap_remove(0)
}

/// 線を、進む向きの左へ `amount` だけずらす。閉じていない線は、両側をひと回りする形にする。
pub(crate) fn offset(c: &Contour, amount: f64, join: Join, miter: f64) -> Contour {
    let mut curves: Vec<CubicBez> = c.curves().collect();
    if !c.closed {
        let back: Vec<_> = (curves.iter().rev())
            .map(|c| CubicBez::new(c.p3, c.p2, c.p1, c.p0))
            .collect();
        curves.extend(back);
    }
    curves.retain(|c| c.p0 != c.p3 || c.p0 != c.p1 || c.p2 != c.p3);
    let mut parts: Vec<Vec<CubicBez>> = curves
        .iter()
        .map(|c| shifted(&spread(*c), amount))
        .collect();
    let n = parts.len();
    if n == 0 {
        return c.clone();
    }
    for k in 1..n {
        let (a, b) = parts.split_at_mut(k);
        cut_crossing(&mut a[k - 1], &mut b[0]);
    }
    if n > 1 {
        let (a, b) = parts.split_at_mut(n - 1);
        cut_crossing(&mut b[0], &mut a[0]);
    }
    let mut path = BezPath::new();
    path.move_to(parts[0][0].p0);
    for k in 0..n {
        for c in &parts[k] {
            path.curve_to(c.p1, c.p2, c.p3);
        }
        let (Some(a), b) = (parts[k].last(), parts[(k + 1) % n][0]) else {
            continue;
        };
        link(&mut path, a, &b, join, miter);
    }
    path.close_path();
    contours(&path).swap_remove(0)
}

/// 2 つの曲線の間を、角の種類に合わせてつなぐ。
fn link(path: &mut BezPath, a: &CubicBez, b: &CubicBez, join: Join, miter: f64) {
    let (from, to) = (a.p3, b.p0);
    if from.distance(to) < 1e-6 {
        return;
    }
    let (out, into) = (tangent(a, 1.), tangent(b, 0.));
    match join {
        Join::Bevel => {}
        Join::Round => {
            // 円弧の中心は、両端の法線が交わる点。平行なら、両端の真ん中
            let center = crossing(from, out.turn_90(), to, into.turn_90());
            let radius = center.map_or(from.distance(to) / 2., |c| c.distance(from));
            let angle = out.dot(into).clamp(-1., 1.).acos();
            let reach = 4. / 3. * (angle / 4.).tan() * radius;
            path.curve_to(from + out * reach, to - into * reach, to);
            return;
        }
        Join::Miter => {
            if let Some(p) = crossing(from, out, to, into)
                && (p - from).dot(out) > 0.
                && p.distance(from) < miter
            {
                path.line_to(p);
            }
        }
    }
    path.line_to(to);
}

/// `p` から向き `u` の直線と、`q` から向き `v` の直線の交点。
fn crossing(p: Point, u: Vec2, q: Point, v: Vec2) -> Option<Point> {
    let d = u.cross(v);
    (d.abs() > 1e-9).then(|| p + u * ((q - p).cross(v) / d))
}

/// 曲線を、進む向きの左へずらす。曲がり方が変わる所で分けてから、制御点の作る折れ線をずらす。
fn shifted(c: &CubicBez, amount: f64) -> Vec<CubicBez> {
    let mut at = vec![0.];
    at.extend(
        c.inflections()
            .iter()
            .copied()
            .filter(|t| *t > 0.01 && *t < 0.99),
    );
    at.push(1.);
    // 曲がりが大きいと折れ線のずらしでは合わないので、さらに半分に分ける
    let bent = tangent(c, 0.).dot(tangent(c, 1.)) < 0.7;
    let mut out = Vec::new();
    for w in at.windows(2) {
        let halves = if bent { 2 } else { 1 };
        for h in 0..halves {
            let t = |h: usize| w[0] + (w[1] - w[0]) * h as f64 / halves as f64;
            let c = spread(c.subsegment(t(h)..t(h + 1)));
            let side = |a: Point, b: Point| {
                let d = b - a;
                let n = if d.hypot() > 1e-12 {
                    Vec2::new(d.y, -d.x).normalize() * amount
                } else {
                    Vec2::ZERO
                };
                (a + n, b + n)
            };
            let (p0, p1a) = side(c.p0, c.p1);
            let (p1b, p2b) = side(c.p1, c.p2);
            let (p2a, p3) = side(c.p2, c.p3);
            let p1 = crossing(p0, p1a - p0, p1b, p2b - p1b).unwrap_or(p1a);
            let p2 = crossing(p3, p2a - p3, p1b, p2b - p1b).unwrap_or(p2a);
            out.push(CubicBez::new(p0, p1, p2, p3));
        }
    }
    out
}

/// 隣り合う線がずらした先で交わっていたら、交点で切りそろえる。
fn cut_crossing(a: &mut [CubicBez], b: &mut [CubicBez]) {
    let (Some(last), Some(first)) = (a.last_mut(), b.first_mut()) else {
        return;
    };
    if last.p3.distance(first.p0) < 1e-6 {
        return;
    }
    // ponytail: 交点は、折れ線にして探す（曲線どうしの交点を解かない）。1 本を 32 に分けた細かさまでしか合わない
    const PARTS: usize = 32;
    let step = |n: usize| n as f64 / PARTS as f64;
    let ends = |c: &CubicBez| (0..=PARTS).map(|n| c.eval(step(n))).collect::<Vec<_>>();
    let (p, q) = (ends(last), ends(first));
    for i in (0..PARTS).rev() {
        for j in 0..PARTS {
            let (u, v) = (p[i + 1] - p[i], q[j + 1] - q[j]);
            let d = u.cross(v);
            if d.abs() < 1e-12 {
                continue;
            }
            let (s, t) = ((q[j] - p[i]).cross(v) / d, (q[j] - p[i]).cross(u) / d);
            if (0. ..=1.).contains(&s) && (0. ..=1.).contains(&t) {
                *last = last.subsegment(0. ..step(i) + s / PARTS as f64);
                *first = first.subsegment(step(j) + t / PARTS as f64..1.);
                return;
            }
        }
    }
}

/// パスを重ねて、1 つの形にする。`tolerance` は、曲線を折れ線にするときの誤差。
pub(crate) fn merge(paths: &[BezPath], how: Merge, tolerance: f64) -> BezPath {
    let tolerance = tolerance.max(coarsest(paths));
    // 1 つだけなら、重ねる相手がない
    if how == Merge::Join || paths.len() < 2 {
        return paths.iter().flat_map(BezPath::iter).collect();
    }
    // ponytail: 曲線を折れ線にしてから結合する。結合した後の形に曲線は残らないので、後から角を丸めると折れ線の角が丸まる
    let polygon = |path: &BezPath| -> Vec<Vec<[f64; 2]>> {
        let mut out: Vec<Vec<[f64; 2]>> = Vec::new();
        kurbo::flatten(path.iter(), tolerance, |el| match el {
            PathEl::MoveTo(p) => out.push(vec![[p.x, p.y]]),
            PathEl::LineTo(p) => out
                .iter_mut()
                .last()
                .into_iter()
                .for_each(|c| c.push([p.x, p.y])),
            _ => {}
        });
        out.retain(|c| c.len() > 2);
        out
    };
    let rule = match how {
        Merge::Join | Merge::Add => OverlayRule::Union,
        Merge::Subtract => OverlayRule::Difference,
        Merge::Intersect => OverlayRule::Intersect,
        Merge::Exclude => OverlayRule::Xor,
    };
    let mut whole: Option<Vec<Vec<[f64; 2]>>> = None;
    for path in paths {
        let next = polygon(path);
        whole = Some(match whole {
            None => next,
            Some(whole) => whole
                .overlay(&next, rule, FillRule::NonZero)
                .into_iter()
                .flatten()
                .collect(),
        });
    }
    let mut out = BezPath::new();
    for contour in whole.unwrap_or_default() {
        for (k, [x, y]) in contour.into_iter().enumerate() {
            match k {
                0 => out.move_to((x, y)),
                _ => out.line_to((x, y)),
            }
        }
        out.close_path();
    }
    out
}

/// 大きすぎる形を、細かく分けすぎない誤差。
pub(crate) fn coarsest(paths: &[BezPath]) -> f64 {
    let size = |p: &BezPath| {
        let size = p.control_box().size();
        size.width.max(size.height)
    };
    paths.iter().map(size).fold(0., f64::max) * 1e-5
}

/// パスを逆にたどる。
pub(crate) fn reverse(path: &BezPath) -> BezPath {
    each(path, |c| {
        let mut nodes: Vec<Node> = (c.nodes.iter().rev())
            .map(|n| Node {
                at: n.at,
                enter: n.leave,
                leave: n.enter,
            })
            .collect();
        // 始点は変えない
        if c.closed {
            nodes.rotate_right(1);
        }
        Contour { nodes, ..*c }
    })
}

#[cfg(test)]
mod tests {
    use kurbo::{Rect, Shape as _};

    use super::*;

    /// 直線だけの形をずらすと、へこんだ角も含めて、どの辺も同じ距離だけ動く。
    #[test]
    fn offsets_move_every_edge_by_the_same_distance() {
        // 60×60 から、右上の 30×30 を除いた L 字
        // 同じ点を続けて書いた、長さのない辺は、結果に影響しない
        let corners = [
            (0., 0.),
            (30., 0.),
            (30., 30.),
            (60., 30.),
            (60., 30.),
            (60., 60.),
            (0., 60.),
        ];
        let mut path = BezPath::new();
        path.move_to(corners[0]);
        corners[1..].iter().for_each(|p| path.line_to(*p));
        path.close_path();
        for by in [-10., -4., 4., 10.] {
            let moved = each(&path, |c| offset(c, by, Join::Miter, 1e3));
            let edge = Rect::new(-by, -by, 60. + by, 60. + by);
            let area = edge.area() - 30. * 30.;
            assert!(
                (moved.area().abs() - area).abs() < 1e-6,
                "{by}: {} ≠ {area}",
                moved.area()
            );
            let bounds = moved.bounding_box();
            assert!(
                (bounds.origin() - edge.origin()).hypot() < 1e-6,
                "{by}: {bounds:?}"
            );
            assert!(
                (bounds.area() - edge.area()).abs() < 1e-6,
                "{by}: {bounds:?}"
            );
        }
    }
}
