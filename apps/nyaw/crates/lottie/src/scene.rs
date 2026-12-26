//! 指定フレームのシェイプを、描く順（奥から手前）の塗りと線の並びにする。
//!
//! Lottie の規則: 塗りや線は、同じグループの中でそれより前にある形（入れ子のグループの形を含む）に掛かる。
//! 形を変える項目（トリムなど）も、それより前にある形（入れ子のグループの中の形を含む）を変える。その形に先に掛かっていた
//! 塗りや線も、変わった後の形になる。項目は前にあるものほど手前に描く。

use kurbo::{Affine, BezPath, ParamCurve, ParamCurveArclen, PathEl, PathSeg, Point, Shape as _};

use crate::model::{Blend, Cap, Color, Item, Join, Repeat};
use crate::modify::{self, Contour, Node as Vertex, ROUND};
use crate::value::Prop;

/// 1 回の塗りか線。
#[derive(Clone, Debug)]
pub(crate) struct Op {
    /// [`Scene::paths`] での番号。
    pub(crate) paths: Vec<usize>,
    pub(crate) paint: Paint,
    pub(crate) brush: Brush,
    /// 項目の座標から、描く先の座標への変形。線の太さと、グラデーションの点に掛ける。
    pub(crate) transform: Affine,
    pub(crate) blend: Blend,
    /// JSON の `cl`。押した位置の判定に使う。
    pub(crate) class: Option<String>,
}

/// 描くもの。
#[derive(Clone, Debug)]
pub(crate) enum Node {
    Paint(Op),
    /// まとめて描いてから重ねるもの。並びは奥から手前。
    Group {
        nodes: Vec<Node>,
        opacity: f64,
        blend: Blend,
        /// 重ねる前にぼかす幅（描く先の座標での標準偏差）。
        blur: f64,
    },
}

impl Node {
    /// 中の塗りと線を、奥から順に辿る。
    pub(crate) fn ops<'a>(nodes: &'a [Node], out: &mut Vec<&'a Op>) {
        for node in nodes {
            match node {
                Node::Paint(op) => out.push(op),
                Node::Group { nodes, .. } => Self::ops(nodes, out),
            }
        }
    }

    /// `f` を、中の塗りと線のすべてに掛ける。
    fn visit(nodes: &mut [Node], f: &mut impl FnMut(&mut Op)) {
        for node in nodes {
            match node {
                Node::Paint(op) => f(op),
                Node::Group { nodes, .. } => Self::visit(nodes, f),
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Paint {
    Fill {
        even_odd: bool,
    },
    Stroke {
        width: f64,
        cap: Cap,
        join: Join,
        /// 角の長さの限界（線の太さとの比）。
        miter: f64,
        /// 線と間の長さ（交互）と、始まりのずれ。
        dash: Option<(Vec<f64>, f64)>,
    },
}

/// 塗る色。RGBA は 0〜1 で、不透明度を掛けた後。
#[derive(Clone, Debug)]
pub(crate) enum Brush {
    Solid([f64; 4]),
    Gradient {
        /// 円形なら、明るい所。`start` が中心、`end` が円周の上の点になる。
        focus: Option<Point>,
        start: Point,
        end: Point,
        stops: Vec<(f64, [f64; 4])>,
    },
}

impl Brush {
    pub(crate) fn new(color: &Color, opacity: f64, frame: f64) -> Self {
        let opacity = (opacity / 100.).clamp(0., 1.);
        match color {
            Color::Solid(c) => {
                let c = c.at(frame);
                let get = |k: usize, d: f64| c.get(k).copied().unwrap_or(d);
                Brush::Solid([get(0, 0.), get(1, 0.), get(2, 0.), get(3, 1.) * opacity])
            }
            Color::Gradient {
                radial,
                start,
                end,
                count,
                stops,
                highlight,
                angle,
            } => {
                let (start, end) = (start.point(frame), end.point(frame));
                let focus = radial.then(|| {
                    // 円の外に出ると描けないので、縁の手前までにする
                    let shift = (highlight.scalar(frame) / 100.).clamp(-0.99, 0.99);
                    let turn = Affine::rotate_about(angle.scalar(frame).to_radians(), start);
                    turn * start.lerp(end, shift)
                });
                Brush::Gradient {
                    focus,
                    start,
                    end,
                    stops: gradient_stops(&stops.at(frame), *count, opacity),
                }
            }
        }
    }

    fn fade(&mut self, opacity: f64) {
        match self {
            Brush::Solid(c) => c[3] *= opacity,
            Brush::Gradient { stops, .. } => stops.iter_mut().for_each(|(_, c)| c[3] *= opacity),
        }
    }

    /// 何も見えない。
    pub(crate) fn invisible(&self) -> bool {
        match self {
            Brush::Solid(c) => c[3] <= 0.,
            Brush::Gradient { stops, .. } => stops.iter().all(|(_, c)| c[3] <= 0.),
        }
    }
}

/// グラデーションの色の並び。`values` は、位置と RGB の組が `count` 個と、位置と不透明度の組の並び。
pub(crate) fn gradient_stops(values: &[f64], count: usize, opacity: f64) -> Vec<(f64, [f64; 4])> {
    let (colors, alphas) = values.split_at(count.saturating_mul(4).min(values.len()));
    let colors = colors.as_chunks::<4>().0;
    let alphas = alphas.as_chunks::<2>().0;
    /// 位置の順に並んだ組を、`at` で補間する。同じ位置に 2 つあれば、`before` なら先のもの、違えば後のものになる。
    fn sample<const N: usize>(list: &[[f64; N]], at: f64, before: bool) -> Option<[f64; N]> {
        let next = list.partition_point(|s| if before { s[0] < at } else { s[0] <= at });
        let (from, to) = (next.checked_sub(1).map(|n| list[n]), list.get(next));
        let (a, b) = match (from, to) {
            (Some(a), Some(b)) if b[0] > at => (a, *b),
            (_, Some(b)) => return Some(*b),
            (a, None) => return a,
        };
        let u = (at - a[0]) / (b[0] - a[0]);
        Some(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * u))
    }
    let mut at: Vec<f64> = (colors.iter().map(|c| c[0]))
        .chain(alphas.iter().map(|a| a[0]))
        .collect();
    at.sort_by(f64::total_cmp);
    at.dedup();
    let mut out = Vec::with_capacity(at.len());
    for at in at {
        // 色が急に変わる所には、前後の色を 1 つずつ置く
        for before in [true, false] {
            let Some([_, r, g, b]) = sample(colors, at, before) else {
                continue;
            };
            let alpha = sample(alphas, at, before).map_or(1., |a| a[1]);
            let stop = (at, [r, g, b, alpha * opacity]);
            if out.last() != Some(&stop) {
                out.push(stop);
            }
        }
    }
    out
}

/// 曲線を折れ線にするときの許容誤差（描く先の座標、ピクセル）。
const TOLERANCE: f64 = 0.05;

/// 1 つの層で、形を増やす項目が作れる線分と描画の数の上限。描き終わらない数を書いた素材でも、止まるようにする。
const MOST: usize = 1_000_000;

/// 組み立てる途中の数の見積もり。
#[derive(Clone, Copy, Default)]
struct Size {
    lines: f64,
    shapes: f64,
    paints: f64,
}

/// 項目の並びが、上限を超えずに組み立てられるか。数を決めるエクスプレッションの結果はわからないので、組み立てるときにも調べる。
pub(crate) fn fits(items: &[Item]) -> bool {
    fn walk(items: &[Item], made: &mut f64) -> Size {
        let mut all = Size::default();
        for item in items {
            let lines = match item {
                Item::Group { items, .. } => {
                    let inner = walk(items, made);
                    all.lines += inner.lines;
                    all.shapes += inner.shapes;
                    all.paints += inner.paints;
                    continue;
                }
                Item::Fill { .. } | Item::Stroke { .. } => {
                    all.paints += 1. + all.shapes;
                    continue;
                }
                Item::Repeat(repeat) => {
                    // 形がなければ、写しても増えない
                    if all.shapes > 0. {
                        let count = repeat.copies.most().ceil().max(0.);
                        all.lines *= count;
                        all.shapes *= count;
                        all.paints *= count;
                        *made += all.lines + all.shapes + all.paints;
                    }
                    continue;
                }
                Item::ZigZag { ridges, .. } => {
                    all.lines *= ridges.most().clamp(0., MOST_RIDGES) + 2.;
                    *made += all.lines;
                    continue;
                }
                Item::Twist { .. } => {
                    all.lines *= modify::PARTS as f64;
                    *made += all.lines;
                    continue;
                }
                Item::Path { shape, .. } => shape.len() as f64 + 2.,
                Item::Ellipse { .. } | Item::Rect { .. } => 10.,
                Item::Star { points, .. } => 2. * points.most().clamp(0., MOST_POINTS) + 2.,
                _ => continue,
            };
            all.lines += lines;
            all.shapes += 1.;
        }
        all
    }
    let mut made = 0.;
    walk(items, &mut made);
    made <= MOST as f64
}

/// 頂点と頂点の間の、ジグザグの山の数の上限。
const MOST_RIDGES: f64 = 1_000.;
/// 星と多角形の頂点の数の上限。
const MOST_POINTS: f64 = 5_000.;

/// 組み立てた形と描画。
#[derive(Debug, Default)]
pub(crate) struct Scene {
    /// 描く先の座標にした形。
    pub(crate) paths: Vec<BezPath>,
    /// 奥から手前の順の描画。
    pub(crate) nodes: Vec<Node>,
    /// 項目の並びの外の塗りや線が使える形の番号。
    pub(crate) open: Vec<usize>,
}

/// 項目の並びを、変形 `parent` のもとで組み立てる。
pub(crate) fn build(items: &[Item], frame: f64, parent: Affine) -> Scene {
    let mut builder = Builder {
        frame,
        leaves: Vec::new(),
        left: MOST,
    };
    let (mut nodes, open) = builder.group(items, parent, Blend::NORMAL);
    back_to_front(&mut nodes);
    Scene {
        paths: (builder.leaves.into_iter())
            .map(|leaf| leaf.transform * leaf.path)
            .collect(),
        nodes,
        open,
    }
}

/// 手前から順の並びを、奥から順にする。
fn back_to_front(nodes: &mut [Node]) {
    nodes.reverse();
    for node in nodes {
        if let Node::Group { nodes, .. } = node {
            back_to_front(nodes);
        }
    }
}

/// 形 1 つ。パスは、それを置いたグループの座標のまま持つ。
#[derive(Clone)]
struct Leaf {
    path: BezPath,
    transform: Affine,
}

struct Builder {
    frame: f64,
    leaves: Vec<Leaf>,
    /// あと何個まで増やせるか。
    left: usize,
}

impl Builder {
    /// グループの中身を、手前から順に並べる。2 つ目は、このグループより後ろの項目が使う形の番号。
    fn group(&mut self, items: &[Item], parent: Affine, blend: Blend) -> (Vec<Node>, Vec<usize>) {
        let frame = self.frame;
        let (own, opacity) = items
            .iter()
            .find_map(|i| match i {
                Item::Transform(t) => Some((t.matrix(frame), t.opacity(frame))),
                _ => None,
            })
            .unwrap_or((Affine::IDENTITY, 1.));
        let m = parent * own;
        let first = self.leaves.len();
        let (mut nodes, mut open) = (Vec::new(), Vec::<usize>::new());
        let op = |paths: &[usize], paint, color, opacity: &Prop, blend, class: &Option<_>| {
            Node::Paint(Op {
                paths: paths.to_vec(),
                paint,
                brush: Brush::new(color, opacity.scalar(frame), frame),
                transform: m,
                blend,
                class: class.clone(),
            })
        };
        for item in items {
            match item {
                Item::Transform(_) => {}
                Item::Group { items, blend } => {
                    let (inner, shapes) = self.group(items, m, *blend);
                    nodes.extend(inner);
                    open.extend(shapes);
                }
                Item::Fill {
                    color,
                    opacity,
                    even_odd,
                    blend,
                    class,
                } => {
                    let paint = Paint::Fill {
                        even_odd: *even_odd,
                    };
                    nodes.push(op(&open, paint, color, opacity, *blend, class));
                }
                Item::Stroke {
                    color,
                    opacity,
                    width,
                    cap,
                    join,
                    miter,
                    dash,
                    blend,
                    class,
                } => {
                    let paint = Paint::Stroke {
                        width: width.scalar(frame),
                        cap: *cap,
                        join: *join,
                        miter: miter.scalar(frame),
                        dash: dash.as_ref().map(|(lengths, offset)| {
                            let lengths = lengths.iter().map(|l| l.scalar(frame)).collect();
                            (lengths, offset.scalar(frame))
                        }),
                    };
                    nodes.push(op(&open, paint, color, opacity, *blend, class));
                }
                Item::Trim {
                    start,
                    end,
                    offset,
                    chained,
                } => {
                    let share = |p: &Prop| (p.scalar(frame) / 100.).clamp(0., 1.);
                    let (s, e) = (share(start), share(end));
                    let o = offset.scalar(frame) / 360.;
                    let range = (s.min(e) + o, s.max(e) + o);
                    if *chained {
                        self.trim_chained(&open, range);
                    } else {
                        self.modify(&open, 1, |p| trim(p, range.0, range.1));
                    }
                }
                Item::Round(radius) => {
                    let radius = radius.scalar(frame);
                    if radius > 0. {
                        self.modify(&open, 2, |p| modify::each(p, |c| modify::round(c, radius)));
                    }
                }
                Item::Pucker(amount) => {
                    let amount = amount.scalar(frame) / 100.;
                    if amount != 0. {
                        self.modify(&open, 1, |p| modify::each(p, |c| modify::pucker(c, amount)));
                    }
                }
                Item::ZigZag {
                    amplitude,
                    ridges,
                    kind,
                } => {
                    let amplitude = amplitude.scalar(frame);
                    let ridges = ridges.scalar(frame).round().clamp(0., MOST_RIDGES) as usize;
                    let smooth = kind.scalar(frame) == 2.;
                    if amplitude != 0. {
                        self.modify(&open, ridges + 2, |p| {
                            modify::each(p, |c| modify::zigzag(c, amplitude, ridges, smooth))
                        });
                    }
                }
                Item::Offset {
                    amount,
                    join,
                    miter,
                } => {
                    let (amount, miter) = (amount.scalar(frame), miter.scalar(frame));
                    if amount != 0. {
                        // 曲がり方の変わる所で分け、角をつなぎ、閉じていない線は両側をたどる
                        self.modify(&open, 14, |p| {
                            modify::each(p, |c| modify::offset(c, amount, *join, miter))
                        });
                    }
                }
                Item::Twist { angle, center } => {
                    let (angle, center) = (angle.scalar(frame), center.point(frame));
                    if angle != 0. {
                        self.modify(&open, modify::PARTS, |p| {
                            modify::each(p, |c| modify::twist(c, angle, center))
                        });
                    }
                }
                Item::Merge(how) => {
                    // つぶれた変形の中の形は、見えない
                    if open.len() < 2 || m.determinant() == 0. {
                        continue;
                    }
                    let back = m.inverse();
                    let paths: Vec<BezPath> = (open.iter())
                        .map(|n| back * self.leaves[*n].transform * self.leaves[*n].path.clone())
                        .collect();
                    let tolerance = 3. * TOLERANCE / scale(m);
                    let path = modify::merge(&paths, *how, tolerance);
                    // 結合する前の形は、先に掛かっていた塗りと線だけが使う
                    open = vec![self.leaves.len()];
                    self.leaves.push(Leaf { path, transform: m });
                }
                Item::Repeat(repeat) => self.repeat(repeat, m, first, &mut nodes, &mut open),
                shape => {
                    open.push(self.leaves.len());
                    self.leaves.push(Leaf {
                        path: outline(shape, frame),
                        transform: m,
                    });
                }
            }
        }
        (wrap(nodes, opacity, blend), open)
    }

    /// `open` の形を変える。線分の数は、多くて `most` 倍になる。上限を超えるなら、変えない。
    fn modify(&mut self, open: &[usize], most: usize, f: impl Fn(&BezPath) -> BezPath) {
        let lines = |all: &Self| -> usize {
            let lines = |n: &usize| all.leaves[*n].path.elements().len();
            open.iter().map(lines).sum()
        };
        if most > 1 && lines(self).saturating_mul(most) > self.left {
            return;
        }
        for n in open {
            self.leaves[*n].path = f(&self.leaves[*n].path);
        }
        if most > 1 {
            self.left = self.left.saturating_sub(lines(self));
        }
    }

    /// `open` の形を、1 本につなげたものとして切る。
    fn trim_chained(&mut self, open: &[usize], (from, to): (f64, f64)) {
        let lengths: Vec<f64> = (open.iter())
            .map(|n| {
                self.leaves[*n]
                    .path
                    .segments()
                    .map(|s| s.arclen(1e-3))
                    .sum()
            })
            .collect();
        let total: f64 = lengths.iter().sum();
        if to - from >= 1. - 1e-9 || total <= 0. {
            return;
        }
        let (a, b) = (from.rem_euclid(1.), from.rem_euclid(1.) + (to - from));
        let mut at = 0.;
        for (n, len) in open.iter().zip(lengths) {
            let mut out = BezPath::new();
            for (lo, hi) in [(a, b.min(1.)), (0., b - 1.)] {
                let share = |v: f64| ((v * total - at) / len).clamp(0., 1.);
                if len > 0. && share(hi) > share(lo) {
                    out.extend(trim(&self.leaves[*n].path, share(lo), share(hi)));
                }
            }
            self.leaves[*n].path = out;
            at += len;
        }
    }

    /// ここまでの中身（形の `first` 番目から後ろと、`nodes`）を、写しに置き換える。
    fn repeat(
        &mut self,
        repeat: &Repeat,
        m: Affine,
        first: usize,
        nodes: &mut Vec<Node>,
        open: &mut Vec<usize>,
    ) {
        let count = repeat.copies.scalar(self.frame).ceil().max(0.) as usize;
        let (source, shapes) = (std::mem::take(nodes), std::mem::take(open));
        // 形がないか、つぶれた変形の中にあれば、写しても見えない
        if self.leaves.len() == first || m.determinant() == 0. {
            return;
        }
        let leaves = self.leaves[first..].to_vec();
        let mut ops = Vec::new();
        Node::ops(&source, &mut ops);
        let size = (leaves
            .iter()
            .map(|l| l.path.elements().len() + 1)
            .sum::<usize>())
            + ops.iter().map(|op| op.paths.len() + 1).sum::<usize>();
        let back = m.inverse();
        for n in 0..count {
            // 1 つ目は、元の形の置き換えなので、数は増えない
            if n > 0 {
                let Some(left) = self.left.checked_sub(size) else {
                    break;
                };
                self.left = left;
            }
            let (own, opacity) = repeat.copy(self.frame, n, count);
            let shift = m * own * back;
            let base = self.leaves.len();
            let moved = |id: usize| id - first + base;
            self.leaves.extend(leaves.iter().map(|leaf| Leaf {
                path: leaf.path.clone(),
                transform: shift * leaf.transform,
            }));
            open.extend(shapes.iter().map(|id| moved(*id)));
            let mut copy = source.clone();
            Node::visit(&mut copy, &mut |op| {
                op.transform = shift * op.transform;
                op.paths.iter_mut().for_each(|id| *id = moved(*id));
            });
            let copy = wrap(copy, opacity, Blend::NORMAL);
            if repeat.above {
                nodes.splice(0..0, copy);
            } else {
                nodes.extend(copy);
            }
        }
    }
}

/// 不透明度と重ね方を、まとめて掛ける。
fn wrap(mut nodes: Vec<Node>, opacity: f64, blend: Blend) -> Vec<Node> {
    if blend == Blend::NORMAL {
        if opacity >= 1. {
            return nodes;
        }
        // 1 つだけか、見えないなら、色に掛けるのと同じになる
        if opacity <= 0. || matches!(nodes[..], [] | [Node::Paint(_)]) {
            Node::visit(&mut nodes, &mut |op| op.brush.fade(opacity));
            return nodes;
        }
    }
    vec![Node::Group {
        nodes,
        opacity,
        blend,
        blur: 0.,
    }]
}

/// 面積の比の平方根で表した拡大率。
pub(crate) fn scale(m: Affine) -> f64 {
    m.determinant().abs().sqrt()
}

/// 形の項目の輪郭。lottie-web と同じ点から始め、時計回りにたどる（トリムの始まりが揃うように）。
fn outline(item: &Item, frame: f64) -> BezPath {
    let (path, reversed) = match item {
        Item::Path { shape, reversed } => (shape.at(frame).to_bez(), reversed),
        Item::Ellipse {
            center,
            size,
            reversed,
        } => {
            let (c, s) = (center.point(frame), size.point(frame));
            (ellipse(c, s.x / 2., s.y / 2.), reversed)
        }
        Item::Rect {
            center,
            size,
            radius,
            reversed,
        } => {
            let (c, s) = (center.point(frame), size.point(frame));
            (rect(c, s.x / 2., s.y / 2., radius.scalar(frame)), reversed)
        }
        Item::Star {
            center,
            points,
            rotation,
            outer,
            inner,
            reversed,
        } => {
            let pair = |(r, round): &(Prop, Prop)| (r.scalar(frame), round.scalar(frame) / 100.);
            let count = points.scalar(frame).floor().clamp(0., MOST_POINTS) as usize;
            let turn = rotation.scalar(frame).to_radians();
            // 逆にたどっても、始点の角は変わらない
            let turn = if *reversed { -turn } else { turn };
            let star = star(count, turn, pair(outer), inner.as_ref().map(pair));
            let flip = if *reversed { -1. } else { 1. };
            let place = Affine::translate(center.point(frame).to_vec2())
                * Affine::scale_non_uniform(flip, 1.);
            return place * star;
        }
        _ => return BezPath::new(),
    };
    if *reversed {
        modify::reverse(&path)
    } else {
        path
    }
}

fn ellipse(c: Point, rx: f64, ry: f64) -> BezPath {
    let at = |x: f64, y: f64| Point::new(c.x + x * rx, c.y + y * ry);
    let mut path = BezPath::new();
    path.move_to(at(0., -1.));
    path.curve_to(at(ROUND, -1.), at(1., -ROUND), at(1., 0.));
    path.curve_to(at(1., ROUND), at(ROUND, 1.), at(0., 1.));
    path.curve_to(at(-ROUND, 1.), at(-1., ROUND), at(-1., 0.));
    path.curve_to(at(-1., -ROUND), at(-ROUND, -1.), at(0., -1.));
    path.close_path();
    path
}

fn rect(c: Point, w: f64, h: f64, radius: f64) -> BezPath {
    let at = |x: f64, y: f64| Point::new(c.x + x, c.y + y);
    let mut path = BezPath::new();
    let r = radius.min(w).min(h);
    if r <= 0. {
        path.move_to(at(w, -h));
        [(w, h), (-w, h), (-w, -h)]
            .iter()
            .for_each(|(x, y)| path.line_to(at(*x, *y)));
        path.close_path();
        return path;
    }
    let k = r * (1. - ROUND);
    path.move_to(at(w, r - h));
    path.line_to(at(w, h - r));
    path.curve_to(at(w, h - k), at(w - k, h), at(w - r, h));
    path.line_to(at(r - w, h));
    path.curve_to(at(k - w, h), at(-w, h - k), at(-w, h - r));
    path.line_to(at(-w, r - h));
    path.curve_to(at(-w, k - h), at(k - w, -h), at(r - w, -h));
    path.line_to(at(w - r, -h));
    path.curve_to(at(w - k, -h), at(w, k - h), at(w, r - h));
    path.close_path();
    path
}

/// 原点を中心とする星か多角形。組は、半径と丸み（0〜1）。`inner` がなければ多角形。
fn star(points: usize, turn: f64, outer: (f64, f64), inner: Option<(f64, f64)>) -> BezPath {
    let count = if inner.is_some() { points * 2 } else { points };
    let nodes = (0..count)
        .map(|n| {
            let (radius, round) = match inner {
                Some(inner) if n % 2 == 1 => inner,
                _ => outer,
            };
            let share = if inner.is_some() { 2. } else { 4. } * count as f64;
            let reach = std::f64::consts::TAU * radius / share * round;
            let angle = turn + std::f64::consts::TAU * n as f64 / count as f64;
            let (sin, cos) = angle.sin_cos();
            let at = Point::new(radius * sin, -radius * cos);
            let along = kurbo::Vec2::new(cos, sin) * reach;
            Vertex {
                at,
                enter: at - along,
                leave: at + along,
            }
        })
        .collect();
    let mut path = BezPath::new();
    Contour {
        nodes,
        closed: true,
    }
    .append_to(&mut path);
    path
}

/// パスの長さのうち、割合 `from`〜`to`（0〜1、超えた分は先頭へ回り込む）の部分だけを残す。
pub(crate) fn trim(path: &BezPath, from: f64, to: f64) -> BezPath {
    if (to - from).abs() >= 1. - 1e-9 && from <= to {
        return path.clone();
    }
    if to <= from {
        return BezPath::new();
    }
    let segments: Vec<PathSeg> = path.segments().collect();
    let lengths: Vec<f64> = segments.iter().map(|s| s.arclen(1e-3)).collect();
    let total: f64 = lengths.iter().sum();
    if total <= 0. {
        return BezPath::new();
    }
    // 0〜1 を超えた範囲は、長さの上で 2 つに分けて先頭へ回り込ませる
    let (a, b) = (from.rem_euclid(1.), from.rem_euclid(1.) + (to - from));
    let mut out = BezPath::new();
    for (lo, hi) in [(a, b.min(1.)), (0., (b - 1.).max(0.))] {
        if hi > lo {
            append_range(&mut out, &segments, &lengths, lo * total, hi * total);
        }
    }
    out
}

/// 長さの上で `lo`〜`hi` の範囲の部分パスを `out` に足す。
fn append_range(out: &mut BezPath, segments: &[PathSeg], lengths: &[f64], lo: f64, hi: f64) {
    let mut at = 0.;
    // 前の範囲の終わりから続いていれば、つなげたままにする
    let mut end = out.segments().last().map(|s| s.end());
    for (seg, &len) in segments.iter().zip(lengths) {
        let (s0, s1) = (at, at + len);
        at = s1;
        if s1 <= lo || s0 >= hi || len <= 0. {
            continue;
        }
        let t0 = if lo > s0 {
            seg.inv_arclen(lo - s0, 1e-3)
        } else {
            0.
        };
        let t1 = if hi < s1 {
            seg.inv_arclen(hi - s0, 1e-3)
        } else {
            1.
        };
        let part = seg.subsegment(t0..t1);
        if end.is_none_or(|end| end.distance(part.start()) > 1e-6) {
            out.move_to(part.start());
        }
        out.push(part.as_path_el());
        end = Some(part.end());
    }
}

/// 点が描画の範囲に入るか（押した位置の判定）。
pub(crate) fn contains(scene: &Scene, op: &Op, point: Point) -> bool {
    let paths = || op.paths.iter().map(|n| &scene.paths[*n]);
    match &op.paint {
        Paint::Fill { even_odd } => {
            let winding: i32 = paths().map(|p| p.winding(point)).sum();
            if *even_odd {
                winding % 2 != 0
            } else {
                winding != 0
            }
        }
        // 破線の間も、線の上とみなす
        Paint::Stroke {
            width,
            cap,
            join,
            miter,
            ..
        } => {
            let width = width * scale(op.transform);
            paths().any(|p| widen(p, width, *cap, *join, *miter).winding(point) != 0)
        }
    }
}

/// 線を、太さのある形にする。
pub(crate) fn widen(path: &BezPath, width: f64, cap: Cap, join: Join, miter: f64) -> BezPath {
    let style = kurbo::Stroke::new(width)
        .with_miter_limit(miter)
        .with_caps(match cap {
            Cap::Butt => kurbo::Cap::Butt,
            Cap::Round => kurbo::Cap::Round,
            Cap::Square => kurbo::Cap::Square,
        })
        .with_join(match join {
            Join::Miter => kurbo::Join::Miter,
            Join::Round => kurbo::Join::Round,
            Join::Bevel => kurbo::Join::Bevel,
        });
    kurbo::stroke(
        path.iter(),
        &style,
        &kurbo::StrokeOpts::default(),
        TOLERANCE.max(modify::coarsest(std::slice::from_ref(path))),
    )
}

/// パスの要素を、tiny-skia のパスに足す。
pub(crate) fn push_skia(builder: &mut tiny_skia::PathBuilder, path: &BezPath) {
    let f = |p: Point| (p.x as f32, p.y as f32);
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                let (x, y) = f(p);
                builder.move_to(x, y);
            }
            PathEl::LineTo(p) => {
                let (x, y) = f(p);
                builder.line_to(x, y);
            }
            PathEl::QuadTo(a, p) => {
                let ((ax, ay), (x, y)) = (f(a), f(p));
                builder.quad_to(ax, ay, x, y);
            }
            PathEl::CurveTo(a, b, p) => {
                let ((ax, ay), (bx, by), (x, y)) = (f(a), f(b), f(p));
                builder.cubic_to(ax, ay, bx, by, x, y);
            }
            PathEl::ClosePath => builder.close(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::{Line, Rect, Vec2};

    fn line(len: f64) -> BezPath {
        Line::new((0., 0.), (len, 0.)).to_path(0.1)
    }

    fn length(p: &BezPath) -> f64 {
        p.segments().map(|s| s.arclen(1e-6)).sum()
    }

    #[test]
    fn trim_keeps_the_requested_share_of_length() {
        assert!((length(&trim(&line(100.), 0.2, 0.7)) - 50.).abs() < 1e-6);
        assert!(trim(&line(100.), 0.5, 0.5).elements().is_empty());
        assert!((length(&trim(&line(100.), 0., 1.)) - 100.).abs() < 1e-6);
    }

    /// 楕円と角丸の長方形は、どの角も同じ形で、面積が円弧のものと一致する。
    #[test]
    fn round_shapes_match_circular_arcs() {
        use std::f64::consts::PI;
        let at = Point::new(3., -7.);
        for (name, path, (w, h), area) in [
            ("楕円", ellipse(at, 30., 20.), (30., 20.), PI * 600.),
            ("長方形", rect(at, 30., 20., 0.), (30., 20.), 2400.),
            (
                "角丸",
                rect(at, 30., 20., 8.),
                (30., 20.),
                2400. - (4. - PI) * 64.,
            ),
            // 半径は、短い辺の半分までになる
            (
                "両端が半円",
                rect(at, 30., 20., 99.),
                (30., 20.),
                2400. - (4. - PI) * 400.,
            ),
        ] {
            let corner = |x: f64, y: f64| {
                let quarter = Rect::from_points(at, at + Vec2::new(x * w, y * h));
                // 四半分の中の点の数で、角の形を比べる
                (0..400)
                    .map(|n| (f64::from(n % 20) + 0.5, f64::from(n / 20) + 0.5))
                    .map(|(i, j)| at + Vec2::new(x * w * i / 20., y * h * j / 20.))
                    .filter(|p| quarter.contains(*p) && path.contains(*p))
                    .count()
            };
            let corners = [(1., 1.), (-1., 1.), (-1., -1.), (1., -1.)].map(|(x, y)| corner(x, y));
            assert!(
                corners.iter().all(|n| *n == corners[0]),
                "{name}: {corners:?}"
            );
            assert!(
                (path.area().abs() / area - 1.).abs() < 1e-3,
                "{name}: {}",
                path.area()
            );
            assert_eq!(
                path.bounding_box(),
                Rect::from_center_size(at, (2. * w, 2. * h)),
                "{name}"
            );
        }
    }

    /// 色と不透明度の位置が違うグラデーションは、両方の位置で値を補う。
    #[test]
    fn gradient_colors_and_alphas_are_merged() {
        let values = [0., 0., 0., 0., 1., 1., 1., 1., 0.5, 1., 1., 0.];
        assert_eq!(
            gradient_stops(&values, 2, 0.5),
            [
                (0., [0., 0., 0., 0.5]),
                (0.5, [0.5, 0.5, 0.5, 0.5]),
                (1., [1., 1., 1., 0.]),
            ]
        );
    }

    #[test]
    fn trim_past_the_end_wraps_to_the_start() {
        let p = trim(&line(100.), 0.8, 1.1);
        assert!((length(&p) - 30.).abs() < 1e-6);
    }
}
