//! 時間で変わる値（Lottie のプロパティ）。静止値か、キーフレームの列。

use kurbo::{CubicBez, ParamCurve, ParamCurveArclen, Point};
use serde_json::Value;

use crate::Error;

/// 数値の組で表す値（位置なら [x, y]、角度なら [deg]）。
#[derive(Clone, Debug)]
pub(crate) enum Prop {
    Static(Vec<f64>),
    Keyed(Vec<Key>),
}

#[derive(Clone, Debug)]
pub(crate) struct Key {
    t: f64,
    s: Vec<f64>,
    hold: bool,
    /// 次のキーフレームまでのイージング（3 次ベジェの制御点 (x1, y1, x2, y2)）。成分ごとに 1 本か、全成分で共通の 1 本。
    ease: Vec<[f64; 4]>,
    /// 位置が曲線に沿って動くときの、この点から出る向きと次の点に入る向き（それぞれの点からの相対）。
    path: Option<([f64; 2], [f64; 2])>,
}

impl Prop {
    /// `{"a": 0|1, "k": ...}` を読む。
    pub(crate) fn parse(v: &Value) -> Result<Self, Error> {
        let k = v.get("k").ok_or(Error::Format("プロパティに k がない"))?;
        if v.get("a").and_then(Value::as_i64) == Some(1) {
            let keys = k
                .as_array()
                .ok_or(Error::Format("キーフレームが配列でない"))?;
            let keys = keys
                .iter()
                .map(|key| {
                    let t = key
                        .get("t")
                        .and_then(Value::as_f64)
                        .ok_or(Error::Format("キーフレームに t がない"))?;
                    let s = numbers(
                        key.get("s")
                            .ok_or(Error::Format("キーフレームに s がない"))?,
                    )?;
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
                        .clamp(1, s.len().max(1));
                    let tangent = |name: &str| {
                        let v = key.get(name)?.as_array()?;
                        Some([v.first()?.as_f64()?, v.get(1)?.as_f64()?])
                    };
                    let path = tangent("to")
                        .zip(tangent("ti"))
                        .filter(|(to, ti)| to.iter().chain(ti).any(|v| *v != 0.));
                    Ok(Key {
                        t,
                        s,
                        hold: key.get("h").and_then(Value::as_i64) == Some(1),
                        ease: (0..curves)
                            .map(|n| {
                                [
                                    nth("o", "x", n, 0.),
                                    nth("o", "y", n, 0.),
                                    nth("i", "x", n, 1.),
                                    nth("i", "y", n, 1.),
                                ]
                            })
                            .collect(),
                        path,
                    })
                })
                .collect::<Result<Vec<_>, Error>>()?;
            if keys.is_empty() {
                return Err(Error::Format("キーフレームが空"));
            }
            Ok(Prop::Keyed(keys))
        } else {
            Ok(Prop::Static(numbers(k)?))
        }
    }

    /// `frame` での値。
    pub(crate) fn at(&self, frame: f64) -> Vec<f64> {
        match self {
            Prop::Static(v) => v.clone(),
            Prop::Keyed(keys) => {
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
                let first = cubic_bezier(key.ease[0], x);
                if let (Some((leave, enter)), [ax, ay, ..], [bx, by, ..]) =
                    (key.path, &key.s[..], &to.s[..])
                {
                    let p = along([*ax, *ay], leave, enter, [*bx, *by], first);
                    return vec![p.x, p.y];
                }
                key.s
                    .iter()
                    .zip(&to.s)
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
        }
    }

    /// 1 つ目の成分の、`frame` での値。
    pub(crate) fn scalar(&self, frame: f64) -> f64 {
        self.at(frame).first().copied().unwrap_or(0.)
    }
}

/// `from` から `to` への曲線の、長さの割合 `u` の点。
fn along(from: [f64; 2], leave: [f64; 2], enter: [f64; 2], to: [f64; 2], u: f64) -> Point {
    let at = |p: [f64; 2], d: [f64; 2]| Point::new(p[0] + d[0], p[1] + d[1]);
    let curve = CubicBez::new(
        at(from, [0.; 2]),
        at(from, leave),
        at(to, enter),
        at(to, [0.; 2]),
    );
    let length = curve.arclen(1e-2);
    if length <= 0. {
        return curve.p0;
    }
    curve.eval(curve.inv_arclen(length * u.clamp(0., 1.), 1e-2))
}

/// 数か数の配列を読む。
fn numbers(v: &Value) -> Result<Vec<f64>, Error> {
    match v {
        Value::Number(n) => Ok(vec![n.as_f64().unwrap_or(0.)]),
        Value::Array(a) => a
            .iter()
            .map(|n| n.as_f64().ok_or(Error::Format("数でない値")))
            .collect(),
        _ => Err(Error::Format("数でない値")),
    }
}

/// CSS の cubic-bezier と同じイージング。進み具合 `x`（0〜1）に対する値を返す。
/// 式は animato のものを使う（イージングの式を手で書かない。animation クレートの境界のテストを参照）。
pub(crate) fn cubic_bezier([x1, y1, x2, y2]: [f64; 4], x: f64) -> f64 {
    animato::easing::cubic_bezier(x as f32, x1 as f32, y1 as f32, x2 as f32, y2 as f32) as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn linear_keys_interpolate() {
        let p = Prop::parse(&json!({"a": 1, "k": [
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
        let p = Prop::parse(&json!({"a": 1, "k": [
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
        let p = Prop::parse(&json!({"a": 1, "k": [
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
        let p =
            Prop::parse(&json!({"a": 1, "k": [{"t": 0, "s": [0], "h": 1}, {"t": 10, "s": [1]}]}))
                .unwrap();
        assert_eq!(p.scalar(9.9), 0.);
        assert_eq!(p.scalar(10.), 1.);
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
}
