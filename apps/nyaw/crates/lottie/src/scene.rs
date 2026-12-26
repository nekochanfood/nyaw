//! 指定フレームのシェイプを、描く順（奥から手前）の塗りと線の並びにする。
//!
//! Lottie の規則: 塗りや線は、同じグループの中でそれより前にある形（入れ子のグループの形を含む）に掛かる。
//! トリムも、それより前にある形（入れ子のグループの中の形を含む）を切る。項目は前にあるものほど手前に描く。

use kurbo::{
    Affine, BezPath, ParamCurve, ParamCurveArclen, PathEl, PathSeg, Point, Rect, Shape as _,
};

use crate::model::{Cap, Color, Item, Join};

/// 1 回の塗りか線。形はすべて描く先の座標にしてある。
#[derive(Clone, Debug)]
pub(crate) struct Op {
    pub(crate) paths: Vec<BezPath>,
    pub(crate) paint: Paint,
    pub(crate) brush: Brush,
    /// JSON の `cl`。押した位置の判定に使う。
    pub(crate) class: Option<String>,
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
        /// 上の点の座標から、描く先の座標への変形。
        transform: Affine,
    },
}

impl Brush {
    fn new(color: &Color, opacity: f64, frame: f64, transform: Affine) -> Self {
        let opacity = (opacity / 100.).clamp(0., 1.);
        let point = |v: Vec<f64>| Point::new(v[0], v.get(1).copied().unwrap_or(0.));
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
                let (start, end) = (point(start.at(frame)), point(end.at(frame)));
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
                    transform,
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
fn gradient_stops(values: &[f64], count: usize, opacity: f64) -> Vec<(f64, [f64; 4])> {
    let (colors, alphas) = values.split_at((count * 4).min(values.len()));
    let colors = colors.as_chunks::<4>().0;
    let alphas = alphas.as_chunks::<2>().0;
    /// 位置の順に並んだ組を、`at` で補間する。
    fn sample<const N: usize>(list: &[[f64; N]], at: f64) -> Option<[f64; N]> {
        let next = list.partition_point(|s| s[0] <= at);
        let (a, b) = (list.get(next.saturating_sub(1))?, list.get(next));
        let Some(b) = b.filter(|b| next > 0 && b[0] > a[0]) else {
            return Some(*a);
        };
        let u = (at - a[0]) / (b[0] - a[0]);
        Some(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * u))
    }
    let mut at: Vec<f64> = (colors.iter().map(|c| c[0]))
        .chain(alphas.iter().map(|a| a[0]))
        .collect();
    at.sort_by(f64::total_cmp);
    at.dedup();
    at.into_iter()
        .filter_map(|at| {
            let [_, r, g, b] = sample(colors, at)?;
            let alpha = sample(alphas, at).map_or(1., |a| a[1]);
            Some((at, [r, g, b, alpha * opacity]))
        })
        .collect()
}

/// 曲線の近似の許容誤差（描く先の座標、ピクセル）。
const TOLERANCE: f64 = 0.05;

/// グループ（または層）の項目を、親の変形 `parent` のもとで組み立てる。
/// 戻り値は、奥から手前の順の描画と、このグループの形すべて（親の塗りや線が使う）。
/// `outer` は、このグループより後ろにある親のトリム（始まりと終わりの割合）。グループの中の線にも掛かる。
pub(crate) fn group(
    items: &[Item],
    frame: f64,
    parent: Affine,
    outer: &[(f64, f64)],
) -> (Vec<Op>, Vec<BezPath>) {
    let (own, opacity) = items
        .iter()
        .find_map(|i| match i {
            Item::Transform(t) => Some((t.matrix(frame), t.opacity(frame))),
            _ => None,
        })
        .unwrap_or((Affine::IDENTITY, 1.));
    let m = parent * own;
    let n = items.len();
    let own: Vec<(usize, (f64, f64))> = items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| {
            let Item::Trim { start, end, offset } = item else {
                return None;
            };
            let (s, e) = (start.scalar(frame) / 100., end.scalar(frame) / 100.);
            let o = offset.scalar(frame) / 360.;
            Some((i, (s.min(e) + o, s.max(e) + o)))
        })
        .collect();
    // `i` 番目の項目に掛かるトリムを、内側から順に並べる
    let trims = |i: usize| -> Vec<(f64, f64)> {
        let after = own
            .iter()
            .filter(|(at, _)| *at > i)
            .map(|(_, range)| *range);
        after.chain(outer.iter().copied()).collect()
    };
    let shape = |i: usize, path: BezPath| -> Vec<BezPath> {
        vec![
            trims(i)
                .iter()
                .fold(m * path, |path, (s, e)| trim(&path, *s, *e)),
        ]
    };
    let mut geometry: Vec<Vec<BezPath>> = vec![Vec::new(); n];
    let mut nested: Vec<Vec<Op>> = vec![Vec::new(); n];
    for (i, item) in items.iter().enumerate() {
        match item {
            Item::Path(path) => geometry[i] = shape(i, path.at(frame).to_bez()),
            Item::Ellipse { center, size } => {
                let (c, s) = (center.at(frame), size.at(frame));
                let ellipse =
                    kurbo::Ellipse::new(Point::new(c[0], c[1]), (s[0] / 2., s[1] / 2.), 0.);
                geometry[i] = shape(i, ellipse.to_path(TOLERANCE));
            }
            Item::Rect {
                center,
                size,
                radius,
            } => {
                let (c, s) = (center.at(frame), size.at(frame));
                let rect = Rect::from_center_size(Point::new(c[0], c[1]), (s[0], s[1]));
                let radius = radius.scalar(frame).clamp(0., s[0].min(s[1]).max(0.) / 2.);
                let path = if radius > 0. {
                    rect.to_rounded_rect(radius).to_path(TOLERANCE)
                } else {
                    rect.to_path(TOLERANCE)
                };
                geometry[i] = shape(i, path);
            }
            Item::Group { items } => {
                (nested[i], geometry[i]) = group(items, frame, m, &trims(i));
            }
            _ => {}
        }
    }
    let scale = m.determinant().abs().sqrt();
    let mut ops = Vec::new();
    for i in (0..n).rev() {
        let above = || geometry[..i].iter().flatten().cloned().collect::<Vec<_>>();
        match &items[i] {
            Item::Group { .. } => ops.append(&mut nested[i]),
            Item::Fill {
                color,
                opacity,
                even_odd,
                class,
            } => {
                ops.push(Op {
                    paths: above(),
                    paint: Paint::Fill {
                        even_odd: *even_odd,
                    },
                    brush: Brush::new(color, opacity.scalar(frame), frame, m),
                    class: class.clone(),
                });
            }
            Item::Stroke {
                color,
                opacity,
                width,
                cap,
                join,
                dash,
                class,
            } => ops.push(Op {
                paths: above(),
                paint: Paint::Stroke {
                    width: width.scalar(frame) * scale,
                    cap: *cap,
                    join: *join,
                    dash: dash.as_ref().map(|(lengths, offset)| {
                        let scaled = |p: &crate::value::Prop| p.scalar(frame) * scale;
                        (lengths.iter().map(scaled).collect(), scaled(offset))
                    }),
                },
                brush: Brush::new(color, opacity.scalar(frame), frame, m),
                class: class.clone(),
            }),
            _ => {}
        }
    }
    // ponytail: グループの不透明度を、中の塗りと線に 1 つずつ掛ける。半透明のグループの中で形が重なると、重なりが透けて
    // 見える。気になる素材が出たら、グループを別の画像に描いてから重ねる
    if opacity < 1. {
        ops.iter_mut().for_each(|op| op.brush.fade(opacity));
    }
    (ops, geometry.into_iter().flatten().collect())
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
    let mut started = false;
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
        if !started {
            out.move_to(part.start());
            started = true;
        }
        out.push(part.as_path_el());
    }
}

/// 点が描画の範囲に入るか（押した位置の判定）。
pub(crate) fn contains(op: &Op, point: Point) -> bool {
    match &op.paint {
        Paint::Fill { even_odd } => {
            let winding: i32 = op.paths.iter().map(|p| p.winding(point)).sum();
            if *even_odd {
                winding % 2 != 0
            } else {
                winding != 0
            }
        }
        // 破線の間も、線の上とみなす
        Paint::Stroke {
            width, cap, join, ..
        } => {
            let style = kurbo::Stroke::new(*width)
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
            op.paths.iter().any(|p| {
                let outline =
                    kurbo::stroke(p.iter(), &style, &kurbo::StrokeOpts::default(), TOLERANCE);
                outline.winding(point) != 0
            })
        }
    }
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
    use kurbo::Line;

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
