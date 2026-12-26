//! 時間で変わる値（Lottie のプロパティ）。静止値か、キーフレームの列か、エクスプレッション。

use kurbo::{CubicBez, ParamCurve, ParamCurveArclen, Point};
use serde_json::Value;

use crate::Error;
use crate::doc::Cx;
use crate::expression::Expr;

/// 数値の組で表す値（位置なら [x, y]、角度なら [deg]）。
#[derive(Clone, Debug)]
pub(crate) enum Prop {
    Static(Vec<f64>),
    Keyed(Vec<Key>),
    /// 3 次元の向き（度）のキーフレーム。いちばん短い回り方で補間する。
    Turning(Vec<Key>),
    Expr(Box<Expr>),
}

#[derive(Clone, Debug)]
pub(crate) struct Key {
    pub(crate) t: f64,
    pub(crate) s: Vec<f64>,
    hold: bool,
    /// 次のキーフレームでの値。
    e: Vec<f64>,
    /// 次のキーフレームまでのイージング（3 次ベジェの制御点 (x1, y1, x2, y2)）。成分ごとに 1 本か、全成分で共通の 1 本。
    ease: Vec<[f64; 4]>,
    /// 位置が曲線に沿って動くときの、この点から出る向きと次の点に入る向き（それぞれの点からの相対）。
    path: Option<([f64; 3], [f64; 3])>,
}

/// 組の `n` 番目の成分。なければ `default`。
pub(crate) fn nth(v: &[f64], n: usize, default: f64) -> f64 {
    v.get(n).copied().unwrap_or(default)
}

impl Prop {
    pub(crate) fn fixed(v: impl Into<Vec<f64>>) -> Self {
        Prop::Static(v.into())
    }

    /// `{"a": 0|1, "k": ...}` を読む。`x` があれば、エクスプレッションとして評価する。
    pub(crate) fn parse(cx: Cx, v: &Value) -> Result<Self, Error> {
        let raw = Self::raw(v)?;
        match v.get("x").and_then(Value::as_str) {
            Some(source) => Ok(Prop::Expr(Box::new(Expr::number(cx, v, source, raw)?))),
            None => Ok(raw),
        }
    }

    /// エクスプレッションを見ずに読む。
    pub(crate) fn raw(v: &Value) -> Result<Self, Error> {
        // 値だけが書かれていることもある
        let k = match v {
            Value::Object(o) => o.get("k").ok_or(Error::Format("プロパティに k がない"))?,
            _ => v,
        };
        // `a` を書かない書き出し元があるので、キーフレームかどうかは中身で見分ける
        match k.as_array() {
            Some(list) if list.iter().any(Value::is_object) => Ok(Prop::Keyed(keys(list)?)),
            Some(list) if list.is_empty() && v.get("a").and_then(Value::as_i64) == Some(1) => {
                Err(Error::Format("キーフレームが空"))
            }
            _ => Ok(Prop::Static(numbers(k)?)),
        }
    }

    /// 3 次元の向きを読む。
    pub(crate) fn turning(cx: Cx, v: &Value) -> Result<Self, Error> {
        Ok(match Self::parse(cx, v)? {
            Prop::Keyed(keys) => Prop::Turning(keys),
            other => other,
        })
    }

    pub(crate) fn keys(&self) -> &[Key] {
        match self {
            Prop::Keyed(keys) | Prop::Turning(keys) => keys,
            Prop::Static(_) | Prop::Expr(_) => &[],
        }
    }

    /// 時間で変わる（変わりうる）。
    pub(crate) fn animated(&self) -> bool {
        !matches!(self, Prop::Static(_))
    }

    /// `frame` での値。
    pub(crate) fn at(&self, frame: f64) -> Vec<f64> {
        let keys = match self {
            Prop::Static(v) => return v.clone(),
            Prop::Expr(expr) => return expr.numbers(frame),
            Prop::Keyed(keys) | Prop::Turning(keys) => keys,
        };
        let next = keys.partition_point(|k| k.t <= frame);
        if next == 0 {
            return keys[0].s.clone();
        }
        let key = &keys[next - 1];
        let Some(to) = keys.get(next) else {
            return key.s.clone();
        };
        if key.hold {
            return key.s.clone();
        }
        let x = (frame - key.t) / (to.t - key.t);
        if matches!(self, Prop::Turning(_)) {
            return turn(&key.s, &key.e, x).to_vec();
        }
        let first = cubic_bezier(key.ease[0], x);
        if let Some((leave, enter)) = key.path {
            return along(&key.s, leave, enter, &key.e, first);
        }
        key.s
            .iter()
            .zip(&key.e)
            .enumerate()
            .map(|(n, (a, b))| {
                let u = match key.ease.get(n) {
                    Some(ease) if n > 0 => cubic_bezier(*ease, x),
                    _ => first,
                };
                a + (b - a) * u
            })
            .collect()
    }

    /// 1 つ目の成分の、いちばん大きい値。エクスプレッションの結果はわからないので、0 とする。
    pub(crate) fn most(&self) -> f64 {
        match self {
            Prop::Static(v) => nth(v, 0, 0.),
            _ => (self.keys().iter().flat_map(|k| [&k.s, &k.e]))
                .map(|v| nth(v, 0, 0.))
                .fold(0., f64::max),
        }
    }

    /// 1 つ目の成分の、`frame` での値。
    pub(crate) fn scalar(&self, frame: f64) -> f64 {
        match self {
            Prop::Static(v) => nth(v, 0, 0.),
            _ => nth(&self.at(frame), 0, 0.),
        }
    }

    /// 平面の点としての、`frame` での値。
    pub(crate) fn point(&self, frame: f64) -> Point {
        let v = self.at(frame);
        Point::new(nth(&v, 0, 0.), nth(&v, 1, 0.))
    }
}

/// キーフレームの列を読む。古い書き出し元は、次の値を `e` に書き、最後のキーフレームには時刻だけを書く。
fn keys(list: &[Value]) -> Result<Vec<Key>, Error> {
    let start = |n: usize| -> Result<Vec<f64>, Error> {
        let before = n.checked_sub(1).and_then(|p| list[p].get("e"));
        numbers(
            list[n]
                .get("s")
                .or(before)
                .ok_or(Error::Format("キーフレームに s がない"))?,
        )
    };
    (0..list.len())
        .map(|n| {
            let key = &list[n];
            let s = start(n)?;
            let e = match list.get(n + 1) {
                Some(next) if next.get("s").is_some() || key.get("e").is_some() => start(n + 1)?,
                _ => s.clone(),
            };
            let tangent = |name: &str| {
                let v = key.get(name)?.as_array()?;
                let get = |k: usize| v.get(k).and_then(Value::as_f64);
                Some([get(0)?, get(1)?, get(2).unwrap_or(0.)])
            };
            let path = tangent("to")
                .zip(tangent("ti"))
                .filter(|(to, ti)| s.len() >= 2 && e.len() >= 2 && !straight(&s, *to, *ti, &e));
            Ok(Key {
                t: time(key)?,
                hold: key.get("h").and_then(Value::as_i64) == Some(1),
                ease: eases(key, s.len()),
                path,
                s,
                e,
            })
        })
        .collect()
}

/// キーフレームの時刻。
pub(crate) fn time(key: &Value) -> Result<f64, Error> {
    key.get("t")
        .and_then(Value::as_f64)
        .ok_or(Error::Format("キーフレームに t がない"))
}

/// キーフレームのイージング。成分ごとに違えば `len` 本まで、共通なら 1 本。
pub(crate) fn eases(key: &Value, len: usize) -> Vec<[f64; 4]> {
    let axis = |name: &str, axis: &str| key.get(name).and_then(|e| e.get(axis));
    let nth = |name: &str, a: &str, n: usize, default: f64| {
        axis(name, a)
            .and_then(|a| match a.as_array() {
                Some(list) => list.get(n).or(list.first()),
                None => Some(a),
            })
            .and_then(Value::as_f64)
            .unwrap_or(default)
    };
    let curves = [("o", "x"), ("o", "y"), ("i", "x"), ("i", "y")]
        .iter()
        .filter_map(|(name, a)| axis(name, a)?.as_array().map(Vec::len))
        .max()
        .unwrap_or(1)
        .clamp(1, len.max(1));
    (0..curves)
        .map(|n| {
            [
                nth("o", "x", n, 0.),
                nth("o", "y", n, 0.),
                nth("i", "x", n, 1.),
                nth("i", "y", n, 1.),
            ]
        })
        .collect()
}

/// 曲線が、両端を結ぶ直線と重なる。
fn straight(from: &[f64], leave: [f64; 3], enter: [f64; 3], to: &[f64]) -> bool {
    let d: [f64; 3] = std::array::from_fn(|k| nth(to, k, 0.) - nth(from, k, 0.));
    let parallel = |v: [f64; 3]| {
        (0..3).all(|k| {
            let (a, b) = ((k + 1) % 3, (k + 2) % 3);
            (d[a] * v[b] - d[b] * v[a]).abs() < 1e-3
        })
    };
    let still = |v: [f64; 3]| v.iter().all(|v| *v == 0.);
    if still(d) {
        return still(leave) && still(enter);
    }
    parallel(leave) && parallel(enter)
}

/// `from` から `to` への曲線の、長さの割合 `u` の点。
fn along(from: &[f64], leave: [f64; 3], enter: [f64; 3], to: &[f64], u: f64) -> Vec<f64> {
    let get = |v: &[f64], k: usize| nth(v, k, 0.);
    let curve = CubicBez::new(
        (get(from, 0), get(from, 1)),
        (get(from, 0) + leave[0], get(from, 1) + leave[1]),
        (get(to, 0) + enter[0], get(to, 1) + enter[1]),
        (get(to, 0), get(to, 1)),
    );
    if from.len() < 3 || (from[2] == get(to, 2) && leave[2] == 0. && enter[2] == 0.) {
        let length = curve.arclen(1e-2);
        let p = match length > 0. {
            true => curve.eval(curve.inv_arclen(length * u.clamp(0., 1.), 1e-2)),
            false => curve.p0,
        };
        let mut out = vec![p.x, p.y];
        out.extend(from.get(2));
        return out;
    }
    // 奥行きのある曲線は、折れ線にして長さを測る
    let depth = CubicBez::new(
        (from[2], 0.),
        (from[2] + leave[2], 0.),
        (get(to, 2) + enter[2], 0.),
        (get(to, 2), 0.),
    );
    const STEPS: usize = 150;
    let points: Vec<[f64; 3]> = (0..=STEPS)
        .map(|n| {
            let t = n as f64 / STEPS as f64;
            let p = curve.eval(t);
            [p.x, p.y, depth.eval(t).x]
        })
        .collect();
    let span = |a: &[f64; 3], b: &[f64; 3]| {
        let square: f64 = (0..3).map(|k| (a[k] - b[k]).powi(2)).sum();
        square.sqrt()
    };
    let total: f64 = points.windows(2).map(|w| span(&w[0], &w[1])).sum();
    let mut left = total * u.clamp(0., 1.);
    for w in points.windows(2) {
        let len = span(&w[0], &w[1]);
        if left <= len && len > 0. {
            return (0..3)
                .map(|k| w[0][k] + (w[1][k] - w[0][k]) * left / len)
                .collect();
        }
        left -= len;
    }
    points[STEPS].to_vec()
}

/// 向き `from` から `to` へ、割合 `u` だけ回した向き（度）。
fn turn(from: &[f64], to: &[f64], u: f64) -> [f64; 3] {
    let quaternion = |v: &[f64]| {
        let [(s1, c1), (s2, c2), (s3, c3)] =
            [0, 1, 2].map(|k| (nth(v, k, 0.).to_radians() / 2.).sin_cos());
        [
            s1 * s2 * c3 + c1 * c2 * s3,
            s1 * c2 * c3 + c1 * s2 * s3,
            c1 * s2 * c3 - s1 * c2 * s3,
            c1 * c2 * c3 - s1 * s2 * s3,
        ]
    };
    let (a, mut b) = (quaternion(from), quaternion(to));
    let mut cos: f64 = a.iter().zip(&b).map(|(a, b)| a * b).sum();
    if cos < 0. {
        cos = -cos;
        b = b.map(|v| -v);
    }
    let (p, q) = if 1. - cos > 1e-6 {
        let omega = cos.acos();
        let sin = omega.sin();
        (((1. - u) * omega).sin() / sin, (u * omega).sin() / sin)
    } else {
        (1. - u, u)
    };
    let [x, y, z, w]: [f64; 4] = std::array::from_fn(|k| p * a[k] + q * b[k]);
    [
        (2. * y * w - 2. * x * z).atan2(1. - 2. * y * y - 2. * z * z),
        (2. * x * y + 2. * z * w).clamp(-1., 1.).asin(),
        (2. * x * w - 2. * y * z).atan2(1. - 2. * x * x - 2. * z * z),
    ]
    .map(f64::to_degrees)
}

/// 数か数の配列を読む。
fn numbers(v: &Value) -> Result<Vec<f64>, Error> {
    match v {
        Value::Number(n) => Ok(vec![n.as_f64().unwrap_or(0.)]),
        Value::Bool(b) => Ok(vec![f64::from(*b)]),
        Value::Array(a) => a
            .iter()
            .map(|n| n.as_f64().ok_or(Error::Format("数でない値")))
            .collect(),
        _ => Err(Error::Format("数でない値")),
    }
}

/// CSS の cubic-bezier と同じイージング。進み具合 `x`（0〜1）に対する値を返す。
/// 式は animato のものを使う（イージングの式を手で書かない。animation クレートの境界のテストを参照）。
/// 直線（どちらの制御点も対角線の上にある）は、そのまま返す。傾きを差分で求めるときに、近似の誤差が大きく出るため。
pub(crate) fn cubic_bezier([x1, y1, x2, y2]: [f64; 4], x: f64) -> f64 {
    if x1 == y1 && x2 == y2 {
        return x.clamp(0., 1.);
    }
    animato::easing::cubic_bezier(x as f32, x1 as f32, y1 as f32, x2 as f32, y2 as f32) as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn linear_keys_interpolate() {
        let p = Prop::raw(&json!({"a": 1, "k": [
            {"t": 0, "s": [0, 10], "o": {"x": [0], "y": [0]}, "i": {"x": [1], "y": [1]}},
            {"t": 10, "s": [10, 20]}
        ]}))
        .unwrap();
        assert_eq!(p.at(-5.), vec![0., 10.]);
        let mid = p.at(5.);
        assert!((mid[0] - 5.).abs() < 1e-6 && (mid[1] - 15.).abs() < 1e-6);
        assert_eq!(p.at(99.), vec![10., 20.]);
    }

    /// 成分ごとのイージングでは、成分が別々に進む。
    #[test]
    fn components_can_ease_separately() {
        let p = Prop::raw(&json!({"a": 1, "k": [
            {"t": 0, "s": [0, 0], "o": {"x": [0, 1], "y": [0, 0]}, "i": {"x": [1, 1], "y": [1, 0]}},
            {"t": 10, "s": [10, 10]}
        ]}))
        .unwrap();
        let mid = p.at(5.);
        assert!((mid[0] - 5.).abs() < 1e-3 && mid[1] < 2., "{mid:?}");
    }

    /// 向きのある位置のキーフレームは、曲線の上を長さの割合で進む。
    #[test]
    fn positions_follow_their_curve() {
        let p = Prop::raw(&json!({"a": 1, "k": [
            {"t": 0, "s": [0, 0, 0], "to": [0, 10, 0], "ti": [0, 10, 0],
             "o": {"x": 0, "y": 0}, "i": {"x": 1, "y": 1}},
            {"t": 10, "s": [10, 0, 0]}
        ]}))
        .unwrap();
        let mid = p.at(5.);
        assert!(
            (mid[0] - 5.).abs() < 0.05 && (mid[1] - 7.5).abs() < 0.05,
            "{mid:?}"
        );
        assert_eq!(p.at(10.)[..2], [10., 0.]);
    }

    #[test]
    fn hold_keys_jump() {
        let p = Prop::raw(&json!({"a": 1, "k": [{"t": 0, "s": [0], "h": 1}, {"t": 10, "s": [1]}]}))
            .unwrap();
        assert_eq!(p.scalar(9.9), 0.);
        assert_eq!(p.scalar(10.), 1.);
    }

    /// 向きの補間は、端で書かれた角度に戻り、1 つの軸だけなら角度に比例する。
    #[test]
    fn orientations_turn_the_short_way() {
        let near = |got: [f64; 3], want: [f64; 3]| {
            let far = |(a, b): (f64, f64)| ((a - b + 180.).rem_euclid(360.) - 180.).abs() > 1e-6;
            assert!(!got.into_iter().zip(want).any(far), "{got:?} ≠ {want:?}");
        };
        let all = [
            [10., 20., 30.],
            [-70., 45., 160.],
            [120., -60., -35.],
            [0., 80., -100.],
        ];
        for (from, to) in all.iter().flat_map(|a| all.iter().map(move |b| (*a, *b))) {
            near(turn(&from, &to, 0.), from);
            near(turn(&from, &to, 1.), to);
        }
        for k in 0..3 {
            let only = |v: f64| std::array::from_fn(|n| if n == k { v } else { 0. });
            near(turn(&only(10.), &only(70.), 0.25), only(25.));
        }
        // 350 度から 10 度へは、0 度を通る
        near(turn(&[350., 0., 0.], &[10., 0., 0.], 0.5), [0.; 3]);
    }

    #[test]
    fn easing_hits_ends_and_is_monotonic() {
        let ease = [0.33, 0., 0.67, 1.];
        assert!(cubic_bezier(ease, 0.).abs() < 1e-6);
        assert!((cubic_bezier(ease, 1.) - 1.).abs() < 1e-6);
        let mut last = 0.;
        for i in 1..=20 {
            let v = cubic_bezier(ease, i as f64 / 20.);
            assert!(v >= last);
            last = v;
        }
    }
    /// 奥行きのある曲線も、長さの割合で進む。
    #[test]
    fn curves_with_depth_move_at_a_constant_speed() {
        let p = Prop::raw(&json!({"a": 1, "k": [
            {"t": 0, "s": [0, 0, 0], "to": [0, 10, 5], "ti": [0, 10, -5]},
            {"t": 10, "s": [30, 0, 30]}
        ]}))
        .unwrap();
        let all: Vec<Vec<f64>> = (0..=10).map(|n| p.at(f64::from(n))).collect();
        let far = |a: &[f64], b: &[f64]| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt();
        let steps: Vec<f64> = all.windows(2).map(|w| far(&w[0], &w[1])).collect();
        let (low, high) = steps
            .iter()
            .fold((f64::MAX, 0f64), |(l, h), s| (l.min(*s), h.max(*s)));
        assert!(high / low < 1.05, "{steps:?}");
        assert!(far(&all[10], &[30., 0., 30.]) < 1e-6 && all[5][2] > 10.);
    }

    /// 行って戻る曲線では、両端が同じ位置でも動く。
    #[test]
    fn a_loop_moves_between_equal_ends() {
        let keys = |to: Value| {
            let k = json!([{"t": 0, "s": [0, 0], "to": to, "ti": [10, 0]}, {"t": 10, "s": [0, 0]}]);
            Prop::raw(&json!({"a": 1, "k": k})).unwrap().at(5.)
        };
        assert!(keys(json!([10, 10]))[0] > 5.);
        let still =
            json!([{"t": 0, "s": [3, 4], "to": [0, 0], "ti": [0, 0]}, {"t": 10, "s": [3, 4]}]);
        assert_eq!(Prop::raw(&json!({"k": still})).unwrap().at(5.), [3., 4.]);
    }

    /// 3 次元の向きは、いちばん短い回り方で進む。
    #[test]
    fn orientations_take_the_short_way() {
        let keys = |s: [f64; 3], e: [f64; 3]| {
            let v = json!({"k": [{"t": 0, "s": s}, {"t": 10, "s": e}]});
            let Prop::Keyed(keys) = Prop::raw(&v).unwrap() else {
                panic!()
            };
            Prop::Turning(keys).at(5.)
        };
        for (from, to, want) in [
            ([0., 0., 0.], [0., 0., 90.], [0., 0., 45.]),
            ([0., 0., 350.], [0., 0., 10.], [0., 0., 0.]),
            ([20., 0., 0.], [20., 0., 0.], [20., 0., 0.]),
        ] {
            let got = keys(from, to);
            assert!(
                got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6),
                "{from:?} {to:?}: {got:?}"
            );
        }
    }

    /// 傾きは、直線の区間では正確に求まる。
    #[test]
    fn linear_easing_is_exact() {
        for ease in [[0., 0., 1., 1.], [0.167, 0.167, 0.833, 0.833]] {
            assert_eq!(cubic_bezier(ease, 0.9999), 0.9999);
            assert_eq!((cubic_bezier(ease, -1.), cubic_bezier(ease, 2.)), (0., 1.));
        }
    }

    #[test]
    fn plain_and_broken_values_are_told_apart() {
        let read = |v: Value| Prop::raw(&v).map(|p| p.at(0.));
        assert_eq!(read(json!(5)).unwrap(), [5.]);
        assert_eq!(read(json!({"k": true})).unwrap(), [1.]);
        assert_eq!(read(json!({"a": 0, "k": []})).unwrap(), Vec::<f64>::new());
        for broken in [
            json!({"a": 1, "k": []}),
            json!({"a": 1}),
            json!({"k": "x"}),
            json!({"k": [1, "x"]}),
            json!({"k": [{"t": 0}]}),
            json!({"k": [{"s": [1]}]}),
        ] {
            assert!(
                matches!(read(broken.clone()), Err(Error::Format(_))),
                "{broken}"
            );
        }
    }

    #[test]
    fn the_largest_value_covers_every_key() {
        let most = |v: Value| Prop::raw(&v).unwrap().most();
        assert_eq!(most(json!({"k": 7})), 7.);
        assert_eq!(
            most(json!({"k": [{"t": 0, "s": [2], "e": [9]}, {"t": 5}]})),
            9.
        );
        assert_eq!(
            most(json!({"k": [{"t": 0, "s": [-2]}, {"t": 5, "s": [-3]}]})),
            0.
        );
    }
}
