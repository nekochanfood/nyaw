//! Lottie の JSON から読む構造。対応しない機能は、黙って無視せず [`Error::Unsupported`] にする（描画が静かに崩れないように）。

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::Arc;

use kurbo::{Affine, BezPath, Point, Vec2};
use serde_json::Value;
use tiny_skia::BlendMode;

use crate::doc::{Cx, Doc, Scope};
use crate::effect::Effect;
use crate::expression::Expr;
use crate::image::{self, Picture};
use crate::matrix::Matrix;
use crate::scene;
use crate::style::Style;
use crate::text::{Fonts, Text};
use crate::value::{Prop, cubic_bezier, eases, nth, time};
use crate::{Error, Resource};

/// 位置。x と y（と z）を1つの値で持つか、別々の値で持つ。
#[derive(Clone, Debug)]
enum Position {
    Joined(Prop),
    Split(Vec<Prop>),
}

impl Position {
    fn at(&self, frame: f64) -> [f64; 3] {
        match self {
            Position::Joined(p) => {
                let p = p.at(frame);
                std::array::from_fn(|k| nth(&p, k, 0.))
            }
            Position::Split(axes) => {
                std::array::from_fn(|k| axes.get(k).map_or(0., |p| p.scalar(frame)))
            }
        }
    }

    /// 動いている向き（ラジアン）。止まっていれば0。
    fn heading(&self, frame: f64) -> f64 {
        let (prop, animated) = match self {
            Position::Joined(p) => (Some(p), p.animated()),
            Position::Split(axes) => (axes.first(), axes.iter().any(Prop::animated)),
        };
        if !animated {
            return 0.;
        }
        let keys = prop.map_or(&[][..], Prop::keys);
        // 動き始める前と止まった後は、その端での向きにする
        let (to, from) = match (keys.first(), keys.last()) {
            (Some(first), _) if frame <= first.t => (first.t + 0.01, first.t),
            (_, Some(last)) if frame >= last.t => (last.t, last.t - 0.05),
            _ => (frame, frame - 0.01),
        };
        let (a, b) = (self.at(to), self.at(from));
        (a[1] - b[1]).atan2(a[0] - b[0])
    }
}

/// 3次元の回転（度）。
#[derive(Clone, Debug)]
struct Turns {
    x: Prop,
    y: Prop,
    z: Prop,
    orientation: Prop,
}

/// 層とシェイプのグループが持つ変形（アンカー、位置、拡大率 %、歪みと回転 度）と不透明度（%）。
#[derive(Clone, Debug)]
pub(crate) struct Transform {
    anchor: Prop,
    position: Position,
    scale: Prop,
    /// 歪みの角度と、その軸の向き。
    skew: Option<(Prop, Prop)>,
    rotation: Prop,
    turns: Option<Box<Turns>>,
    pub(crate) opacity: Prop,
    /// 動いている向きに合わせて回す。
    auto_orient: bool,
}

impl Transform {
    pub(crate) fn parse(cx: Cx, v: &Value) -> Result<Self, Error> {
        let prop = |name: &str, default: &[f64]| match v.get(name) {
            Some(p) => Prop::parse(cx, p),
            None => Ok(Prop::fixed(default)),
        };
        let split = v
            .get("p")
            .filter(|p| p.get("s").and_then(Value::as_bool) == Some(true));
        let position = match split {
            Some(p) => {
                let mut axes = Vec::new();
                for name in ["x", "y", "z"] {
                    match p.get(name) {
                        Some(axis) => axes.push(Prop::parse(cx, axis)?),
                        None if name == "z" => {}
                        None => return Err(Error::Format("分けた位置に値がない")),
                    }
                }
                Position::Split(axes)
            }
            None => Position::Joined(prop("p", &[0., 0.])?),
        };
        let skew = match v.get("sk") {
            Some(_) => Some((prop("sk", &[0.])?, prop("sa", &[0.])?))
                .filter(|(sk, _)| !matches!(sk, Prop::Static(v) if nth(v, 0, 0.) == 0.)),
            None => None,
        };
        let turns = ["rx", "ry", "rz", "or"].iter().any(|n| v.get(n).is_some());
        let turns = match turns {
            true => Some(Box::new(Turns {
                x: prop("rx", &[0.])?,
                y: prop("ry", &[0.])?,
                z: prop("rz", &[0.])?,
                orientation: match v.get("or") {
                    Some(or) => Prop::turning(cx, or)?,
                    None => Prop::fixed([0., 0., 0.]),
                },
            })),
            false => None,
        };
        Ok(Transform {
            anchor: prop("a", &[0., 0.])?,
            position,
            scale: prop("s", &[100., 100.])?,
            skew,
            rotation: prop("r", &[0.])?,
            turns,
            opacity: prop("o", &[100.])?,
            auto_orient: false,
        })
    }

    /// 位置へ移し、回転し、歪ませ、拡大し、アンカーを原点へ寄せる変形。
    pub(crate) fn matrix(&self, frame: f64) -> Affine {
        if self.turns.is_some() {
            return self.space(frame).flat();
        }
        let a = self.anchor.point(frame).to_vec2();
        let [x, y, _] = self.position.at(frame);
        let mut turn = Affine::rotate(self.rotation.scalar(frame).to_radians());
        if self.auto_orient {
            turn = Affine::rotate(self.position.heading(frame)) * turn;
        }
        let s = self.scale.at(frame);
        let sx = nth(&s, 0, 100.);
        Affine::translate(Vec2::new(x, y))
            * turn
            * self.skew(frame)
            * Affine::scale_non_uniform(sx / 100., nth(&s, 1, sx) / 100.)
            * Affine::translate(-a)
    }

    fn skew(&self, frame: f64) -> Affine {
        let Some((skew, axis)) = &self.skew else {
            return Affine::IDENTITY;
        };
        skewed(skew.scalar(frame), axis.scalar(frame))
    }

    /// [`Self::matrix`] に、奥行きを加えたもの。
    pub(crate) fn space(&self, frame: f64) -> Matrix {
        let triple = |v: Vec<f64>, d: f64| std::array::from_fn(|k| nth(&v, k, d));
        let [ax, ay, az]: [f64; 3] = triple(self.anchor.at(frame), 0.);
        let [sx, sy, sz]: [f64; 3] = triple(self.scale.at(frame), 100.);
        let mut m = Matrix::IDENTITY
            .translate([-ax, -ay, az])
            .scale([sx / 100., sy / 100., sz / 100.])
            .then(self.skew(frame).into());
        m = match &self.turns {
            Some(t) => {
                let [x, y, z] = [&t.x, &t.y, &t.z].map(|p| p.scalar(frame).to_radians());
                let o: [f64; 3] = triple(t.orientation.at(frame), 0.);
                let [ox, oy, oz] = o.map(f64::to_radians);
                m.rotate_z(-z)
                    .rotate_y(y)
                    .rotate_x(x)
                    .rotate_z(-oz)
                    .rotate_y(oy)
                    .rotate_x(ox)
            }
            None => m.rotate_z(-self.rotation.scalar(frame).to_radians()),
        };
        if self.auto_orient {
            m = m.rotate_z(-self.position.heading(frame));
        }
        let [x, y, z] = self.position.at(frame);
        m.translate([x, y, -z])
    }

    /// カメラの向き。世界の座標から、カメラを原点とする座標への変形。`self` はカメラの変形で、アンカーが注視点になる。
    pub(crate) fn view(&self, frame: f64, watching: bool) -> Matrix {
        let [x, y, z] = self.position.at(frame);
        let mut m = Matrix::IDENTITY.translate([-x, -y, z]);
        if watching {
            let a = self.anchor.at(frame);
            let [dx, dy, dz] = [x - nth(&a, 0, 0.), y - nth(&a, 1, 0.), z - nth(&a, 2, 0.)];
            if dx != 0. || dy != 0. || dz != 0. {
                m = m.rotate_y(dx.atan2(-dz)).rotate_x(-dy.atan2(dx.hypot(dz)));
            }
        }
        let Some(t) = &self.turns else {
            return m.rotate_z(self.rotation.scalar(frame).to_radians());
        };
        let [rx, ry, rz] = [&t.x, &t.y, &t.z].map(|p| p.scalar(frame).to_radians());
        let o = t.orientation.at(frame);
        let [ox, oy, oz] = [0, 1, 2].map(|k| nth(&o, k, 0.).to_radians());
        m.rotate_x(-rx)
            .rotate_y(-ry)
            .rotate_z(rz)
            .rotate_x(-ox)
            .rotate_y(-oy)
            .rotate_z(oz)
    }

    /// 奥行きのある回転を持つ。
    pub(crate) fn deep(&self) -> bool {
        self.turns.is_some()
    }

    /// 奥行きも含めたアンカー。
    pub(crate) fn anchor_at(&self, frame: f64) -> [f64; 3] {
        let a = self.anchor.at(frame);
        [nth(&a, 0, 0.), nth(&a, 1, 0.), -nth(&a, 2, 0.)]
    }

    /// 不透明度（0〜1）。
    pub(crate) fn opacity(&self, frame: f64) -> f64 {
        (self.opacity.scalar(frame) / 100.).clamp(0., 1.)
    }

    /// 拡大率と回転を `share` 倍だけ、位置とアンカーの周りに掛けた変形（リピーターの1つ分）。`share` は負にもなる。
    fn repeated(&self, frame: f64, share: f64) -> Affine {
        let a = self.anchor.point(frame).to_vec2();
        let [x, y, _] = self.position.at(frame);
        let s = self.scale.at(frame);
        let grow = |s: f64| {
            let (whole, rest) = (share.abs().trunc(), share.abs().fract());
            let grown = s.powf(whole) * (1. + (s - 1.) * rest);
            if share < 0. { 1. / grown } else { grown }
        };
        let sx = nth(&s, 0, 100.);
        Affine::translate(Vec2::new(x, y) * share)
            * Affine::translate(a)
            * Affine::scale_non_uniform(grow(sx / 100.), grow(nth(&s, 1, sx) / 100.))
            * Affine::rotate(self.rotation.scalar(frame).to_radians() * share)
            * Affine::translate(-a)
    }
}

/// 軸 `axis`（度）の向きに、`angle`（度）だけ歪ませる変形。
pub(crate) fn skewed(angle: f64, axis: f64) -> Affine {
    let axis = axis.to_radians();
    Affine::rotate(-axis)
        * Affine::skew(-angle.clamp(-89.9, 89.9).to_radians().tan(), 0.)
        * Affine::rotate(axis)
}

/// パスの形（頂点と、頂点からの相対の制御点）。
#[derive(Clone, Debug, Default)]
pub(crate) struct Shape {
    pub(crate) closed: bool,
    pub(crate) v: Vec<[f64; 2]>,
    pub(crate) i: Vec<[f64; 2]>,
    pub(crate) o: Vec<[f64; 2]>,
}

impl Shape {
    fn parse(v: &Value) -> Result<Self, Error> {
        let points = |name: &str| -> Result<Vec<[f64; 2]>, Error> {
            v.get(name)
                .and_then(Value::as_array)
                .ok_or(Error::Format("パスの頂点がない"))?
                .iter()
                .map(|p| {
                    match p
                        .as_array()
                        .map(|a| a.iter().filter_map(Value::as_f64).collect::<Vec<_>>())
                    {
                        Some(a) if a.len() >= 2 => Ok([a[0], a[1]]),
                        _ => Err(Error::Format("パスの頂点が数の組でない")),
                    }
                })
                .collect()
        };
        let shape = Shape {
            closed: v.get("c").and_then(Value::as_bool).unwrap_or(false),
            v: points("v")?,
            i: points("i")?,
            o: points("o")?,
        };
        if shape.i.len() != shape.v.len() || shape.o.len() != shape.v.len() {
            return Err(Error::Format("パスの頂点と制御点の数が違う"));
        }
        Ok(shape)
    }

    pub(crate) fn to_bez(&self) -> BezPath {
        let mut path = BezPath::new();
        let Some(&first) = self.v.first() else {
            return path;
        };
        let pt = |p: [f64; 2]| Point::new(p[0], p[1]);
        let rel = |p: [f64; 2], d: [f64; 2]| Point::new(p[0] + d[0], p[1] + d[1]);
        path.move_to(pt(first));
        let n = self.v.len();
        let last = if self.closed { n } else { n - 1 };
        for k in 0..last {
            let (from, to) = (k, (k + 1) % n);
            path.curve_to(
                rel(self.v[from], self.o[from]),
                rel(self.v[to], self.i[to]),
                pt(self.v[to]),
            );
        }
        if self.closed {
            path.close_path();
        }
        path
    }

    fn lerp(&self, to: &Shape, u: f64) -> Shape {
        let mix = |a: &[[f64; 2]], b: &[[f64; 2]]| {
            a.iter()
                .zip(b)
                .map(|(a, b)| [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u])
                .collect()
        };
        Shape {
            closed: self.closed,
            v: mix(&self.v, &to.v),
            i: mix(&self.i, &to.i),
            o: mix(&self.o, &to.o),
        }
    }
}

/// 時間で変わるパスの形。キーフレームの間は、頂点の数が同じときだけ補間する（違えば前の形を保つ）。
#[derive(Clone, Debug)]
pub(crate) enum ShapeProp {
    Static(Shape),
    Keyed(Vec<ShapeKey>),
    Expr(Box<Expr>),
}

#[derive(Clone, Debug)]
pub(crate) struct ShapeKey {
    pub(crate) t: f64,
    s: Shape,
    hold: bool,
    ease: [f64; 4],
}

impl ShapeProp {
    pub(crate) fn parse(cx: Cx, v: &Value) -> Result<Self, Error> {
        let raw = Self::raw(v)?;
        match v.get("x").and_then(Value::as_str) {
            Some(source) => Ok(ShapeProp::Expr(Box::new(Expr::path(cx, v, source, raw)?))),
            None => Ok(raw),
        }
    }

    /// エクスプレッションを見ずに読む。
    pub(crate) fn raw(v: &Value) -> Result<Self, Error> {
        let k = v.get("k").ok_or(Error::Format("パスに k がない"))?;
        let Some(list) = k.as_array() else {
            return Ok(ShapeProp::Static(Shape::parse(k)?));
        };
        let keys = (0..list.len())
            .map(|n| {
                let key = &list[n];
                // 古い書き出し元は、最後のキーフレームに時刻だけを書く
                let before = n.checked_sub(1).and_then(|p| list[p].get("e"));
                let s = key
                    .get("s")
                    .or(before)
                    .and_then(|s| s.get(0))
                    .ok_or(Error::Format("パスのキーフレームに s がない"))?;
                Ok(ShapeKey {
                    t: time(key)?,
                    s: Shape::parse(s)?,
                    hold: key.get("h").and_then(Value::as_i64) == Some(1),
                    ease: eases(key, 1)[0],
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        if keys.is_empty() {
            return Err(Error::Format("パスのキーフレームが空"));
        }
        Ok(ShapeProp::Keyed(keys))
    }

    /// 頂点の数の、いちばん大きいもの。エクスプレッションの結果はわからないので、0とする。
    pub(crate) fn len(&self) -> usize {
        match self {
            ShapeProp::Static(s) => s.v.len(),
            ShapeProp::Keyed(keys) => keys.iter().map(|k| k.s.v.len()).max().unwrap_or(0),
            ShapeProp::Expr(_) => 0,
        }
    }

    pub(crate) fn at(&self, frame: f64) -> Shape {
        match self {
            ShapeProp::Static(s) => s.clone(),
            ShapeProp::Expr(expr) => expr.shape(frame),
            ShapeProp::Keyed(keys) => {
                let next = keys.partition_point(|k| k.t <= frame);
                if next == 0 {
                    return keys[0].s.clone();
                }
                let key = &keys[next - 1];
                match keys.get(next) {
                    Some(to) if !key.hold && to.s.v.len() == key.s.v.len() => key.s.lerp(
                        &to.s,
                        cubic_bezier(key.ease, (frame - key.t) / (to.t - key.t)),
                    ),
                    _ => key.s.clone(),
                }
            }
        }
    }
}

/// 線の端と角。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Cap {
    Butt,
    Round,
    Square,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Join {
    Miter,
    Round,
    Bevel,
}

impl Join {
    fn parse(v: &Value) -> Self {
        match v.get("lj").and_then(Value::as_i64) {
            Some(1) => Join::Miter,
            Some(3) => Join::Bevel,
            _ => Join::Round,
        }
    }
}

/// 塗りと線の色。
#[derive(Clone, Debug)]
pub(crate) enum Color {
    Solid(Prop),
    Gradient {
        radial: bool,
        start: Prop,
        end: Prop,
        /// 色の数。[`Color::Gradient::stops`] の先頭から、位置と RGB の配列がこの数だけ並び、残りは位置と不透明度のペア。
        count: usize,
        stops: Prop,
        /// 円形のときの、明るい所を中心からずらす割合（%）と向き（度）。
        highlight: Prop,
        angle: Prop,
    },
}

/// 重ね方。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Blend {
    Mode(BlendMode),
    /// 成分ごとに、下と足して1以上なら1、それ以外は0にする（tiny-skia にない）。
    HardMix,
}

impl Blend {
    pub(crate) const NORMAL: Self = Blend::Mode(BlendMode::SourceOver);

    pub(crate) fn parse(v: &Value) -> Result<Self, Error> {
        Self::from_code(v.get("bm").and_then(Value::as_i64).unwrap_or(0))
            .ok_or_else(|| Error::Unsupported(format!("合成の種類 {}", v["bm"])))
    }

    pub(crate) fn from_code(code: i64) -> Option<Self> {
        Some(Blend::Mode(match code {
            0 => BlendMode::SourceOver,
            1 => BlendMode::Multiply,
            2 => BlendMode::Screen,
            3 => BlendMode::Overlay,
            4 => BlendMode::Darken,
            5 => BlendMode::Lighten,
            6 => BlendMode::ColorDodge,
            7 => BlendMode::ColorBurn,
            8 => BlendMode::HardLight,
            9 => BlendMode::SoftLight,
            10 => BlendMode::Difference,
            11 => BlendMode::Exclusion,
            12 => BlendMode::Hue,
            13 => BlendMode::Saturation,
            14 => BlendMode::Color,
            15 => BlendMode::Luminosity,
            16 => BlendMode::Plus,
            17 => return Some(Blend::HardMix),
            _ => return None,
        }))
    }
}

/// パスの結合の種類。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Merge {
    /// 形を変えずに、1つのパスにまとめる。
    Join,
    Add,
    Subtract,
    Intersect,
    Exclude,
}

/// シェイプレイヤーの内容の項目。
#[derive(Clone, Debug)]
pub(crate) enum Item {
    /// 変形は、項目の中の [`Item::Transform`]。
    Group {
        items: Vec<Item>,
        blend: Blend,
    },
    Path {
        shape: ShapeProp,
        reversed: bool,
    },
    Ellipse {
        center: Prop,
        size: Prop,
        reversed: bool,
    },
    Rect {
        center: Prop,
        size: Prop,
        radius: Prop,
        reversed: bool,
    },
    Star {
        center: Prop,
        points: Prop,
        rotation: Prop,
        outer: (Prop, Prop),
        /// 内側の半径と丸み（%）。なければ多角形。
        inner: Option<(Prop, Prop)>,
        reversed: bool,
    },
    Fill {
        color: Color,
        opacity: Prop,
        even_odd: bool,
        blend: Blend,
        class: Option<String>,
    },
    Stroke {
        color: Color,
        opacity: Prop,
        width: Prop,
        cap: Cap,
        join: Join,
        miter: Prop,
        /// 線と間の長さ（交互）と、始まりのずれ。
        dash: Option<(Vec<Prop>, Prop)>,
        blend: Blend,
        class: Option<String>,
    },
    Trim {
        start: Prop,
        end: Prop,
        offset: Prop,
        /// 掛かる形を1本につなげたものとして切る（「個別に」）。
        chained: bool,
    },
    Round(Prop),
    Pucker(Prop),
    ZigZag {
        amplitude: Prop,
        ridges: Prop,
        kind: Prop,
    },
    Offset {
        amount: Prop,
        join: Join,
        miter: Prop,
    },
    Twist {
        angle: Prop,
        center: Prop,
    },
    Merge(Merge),
    Repeat(Box<Repeat>),
    /// グループの変形（グループの項目の最後に置かれる）。
    Transform(Transform),
}

/// リピーター。
#[derive(Clone, Debug)]
pub(crate) struct Repeat {
    pub(crate) copies: Prop,
    offset: Prop,
    transform: Transform,
    /// 後の写しを手前に重ねる。
    pub(crate) above: bool,
    fade: (Prop, Prop),
}

impl Repeat {
    /// `n` 番目（全部で `count` 個）の写しの変形と不透明度（0〜1）。
    pub(crate) fn copy(&self, frame: f64, n: usize, count: usize) -> (Affine, f64) {
        let share = self.offset.scalar(frame) + n as f64;
        let u = n as f64 / (count.max(2) - 1) as f64;
        let (from, to) = (self.fade.0.scalar(frame), self.fade.1.scalar(frame));
        (
            self.transform.repeated(frame, share),
            ((from + (to - from) * u) / 100.).clamp(0., 1.),
        )
    }
}

pub(crate) fn items(cx: Cx, list: &Value) -> Result<Vec<Item>, Error> {
    let mut out = Vec::new();
    for v in list
        .as_array()
        .ok_or(Error::Format("シェイプが配列でない"))?
    {
        if !hidden(v) {
            out.extend(item(cx, v)?);
        }
    }
    Ok(out)
}

/// 書き出し元で非表示にしてある。
fn hidden(v: &Value) -> bool {
    v.get("hd").and_then(Value::as_bool) == Some(true)
}

/// 塗りか線の色。`ty` は `fl`、`st`（単色）か `gf`、`gs`（グラデーション）。
fn color(cx: Cx, v: &Value) -> Result<Color, Error> {
    let get = |v: &Value, name: &str| v.get(name).map(|p| Prop::parse(cx, p)).transpose();
    let need = |v: &Value, name: &str| get(v, name)?.ok_or(Error::Format("色の値がない"));
    let Some(g) = v.get("g") else {
        return Ok(Color::Solid(need(v, "c")?));
    };
    let zero = || Prop::fixed([0.]);
    Ok(Color::Gradient {
        radial: v.get("t").and_then(Value::as_i64) == Some(2),
        start: need(v, "s")?,
        end: need(v, "e")?,
        count: g.get("p").and_then(Value::as_u64).unwrap_or(0) as usize,
        stops: need(g, "k")?,
        highlight: get(v, "h")?.unwrap_or_else(zero),
        angle: get(v, "a")?.unwrap_or_else(zero),
    })
}

fn dash(cx: Cx, v: &Value) -> Result<Option<(Vec<Prop>, Prop)>, Error> {
    let Some(list) = v.get("d").and_then(Value::as_array) else {
        return Ok(None);
    };
    let (mut lengths, mut offset) = (Vec::new(), Prop::fixed([0.]));
    for part in list {
        let value = Prop::parse(cx, part.get("v").ok_or(Error::Format("破線に値がない"))?)?;
        match part.get("n").and_then(Value::as_str) {
            Some("o") => offset = value,
            _ => lengths.push(value),
        }
    }
    // 間の長さがなければ、線と同じ長さにする
    if lengths.len() % 2 == 1 {
        lengths.extend(lengths.clone());
    }
    Ok((!lengths.is_empty()).then_some((lengths, offset)))
}

/// 項目を読む。何も描かず、形も変えないものは `None`。
fn item(cx: Cx, v: &Value) -> Result<Option<Item>, Error> {
    let ty = v.get("ty").and_then(Value::as_str).unwrap_or("");
    let prop = |name: &str| {
        Prop::parse(
            cx,
            v.get(name)
                .ok_or(Error::Format("シェイプの項目に値がない"))?,
        )
    };
    let or = |name: &str, default: f64| match v.get(name) {
        Some(p) => Prop::parse(cx, p),
        None => Ok(Prop::fixed([default])),
    };
    let class = v.get("cl").and_then(Value::as_str).map(str::to_owned);
    let reversed = v.get("d").and_then(Value::as_i64) == Some(3);
    let blend = Blend::parse(v)?;
    Ok(Some(match ty {
        "gr" => Item::Group {
            items: items(
                cx,
                v.get("it").ok_or(Error::Format("グループに it がない"))?,
            )?,
            blend,
        },
        "sh" => Item::Path {
            shape: ShapeProp::parse(cx, v.get("ks").ok_or(Error::Format("パスに ks がない"))?)?,
            reversed,
        },
        "el" => Item::Ellipse {
            center: prop("p")?,
            size: prop("s")?,
            reversed,
        },
        "rc" => Item::Rect {
            center: prop("p")?,
            size: prop("s")?,
            radius: or("r", 0.)?,
            reversed,
        },
        "sr" => Item::Star {
            center: prop("p")?,
            points: prop("pt")?,
            rotation: or("r", 0.)?,
            outer: (prop("or")?, or("os", 0.)?),
            inner: match v.get("sy").and_then(Value::as_i64) {
                Some(2) => None,
                _ => Some((prop("ir")?, or("is", 0.)?)),
            },
            reversed,
        },
        "fl" | "gf" => Item::Fill {
            color: color(cx, v)?,
            opacity: or("o", 100.)?,
            even_odd: v.get("r").and_then(Value::as_i64) == Some(2),
            blend,
            class,
        },
        "st" | "gs" => Item::Stroke {
            color: color(cx, v)?,
            opacity: or("o", 100.)?,
            width: prop("w")?,
            cap: match v.get("lc").and_then(Value::as_i64) {
                Some(1) => Cap::Butt,
                Some(3) => Cap::Square,
                _ => Cap::Round,
            },
            join: Join::parse(v),
            miter: match v.get("ml2") {
                Some(_) => prop("ml2")?,
                None => or("ml", 4.)?,
            },
            dash: dash(cx, v)?,
            blend,
            class,
        },
        "tm" => Item::Trim {
            start: prop("s")?,
            end: prop("e")?,
            offset: or("o", 0.)?,
            chained: v.get("m").and_then(Value::as_i64) == Some(2),
        },
        "rd" => Item::Round(prop("r")?),
        "pb" => Item::Pucker(prop("a")?),
        "zz" => Item::ZigZag {
            amplitude: prop("s")?,
            ridges: prop("r")?,
            kind: or("pt", 1.)?,
        },
        "op" => Item::Offset {
            amount: prop("a")?,
            join: Join::parse(v),
            miter: or("ml", 4.)?,
        },
        "tw" => Item::Twist {
            angle: prop("a")?,
            center: match v.get("c") {
                Some(_) => prop("c")?,
                None => Prop::fixed([0., 0.]),
            },
        },
        "mm" => Item::Merge(match v.get("mm").and_then(Value::as_i64) {
            None | Some(1) => Merge::Join,
            Some(2) => Merge::Add,
            Some(3) => Merge::Subtract,
            Some(4) => Merge::Intersect,
            Some(5) => Merge::Exclude,
            Some(mm) => return Err(Error::Unsupported(format!("パスの結合の種類 {mm}"))),
        }),
        "rp" => {
            let tr = v.get("tr").ok_or(Error::Format("リピーターに変形がない"))?;
            let fade = |name: &str| match tr.get(name) {
                Some(p) => Prop::parse(cx, p),
                None => Ok(Prop::fixed([100.])),
            };
            Item::Repeat(Box::new(Repeat {
                copies: prop("c")?,
                offset: or("o", 0.)?,
                transform: Transform::parse(cx, tr)?,
                above: v.get("m").and_then(Value::as_i64) == Some(2),
                fade: (fade("so")?, fade("eo")?),
            }))
        }
        "tr" => Item::Transform(Transform::parse(cx, v)?),
        "no" => return Ok(None),
        other => return Err(Error::Unsupported(format!("シェイプの種類 {other}"))),
    }))
}

/// マスクを、それまでの範囲に重ねる方法。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum MaskMode {
    /// 使わない（文字を並べる線や、「線」のエフェクトが形だけを使う）。
    None,
    Add,
    Subtract,
    Intersect,
    Lighten,
    Darken,
    Difference,
}

/// 層のマスク。
#[derive(Clone, Debug)]
pub(crate) struct Mask {
    pub(crate) path: ShapeProp,
    pub(crate) mode: MaskMode,
    pub(crate) inverted: bool,
    pub(crate) opacity: Prop,
    /// 縁を外へ広げる長さ（負なら内へ縮める）。
    pub(crate) expansion: Prop,
}

impl Mask {
    fn parse(cx: Cx, m: &Value) -> Result<Self, Error> {
        let or = |name: &str, default: f64| match m.get(name) {
            Some(p) => Prop::parse(cx, p),
            None => Ok(Prop::fixed([default])),
        };
        let mode = m.get("mode").and_then(Value::as_str).unwrap_or("i");
        Ok(Mask {
            path: ShapeProp::parse(cx, m.get("pt").ok_or(Error::Format("マスクに pt がない"))?)?,
            mode: match mode {
                "n" => MaskMode::None,
                "a" => MaskMode::Add,
                "s" => MaskMode::Subtract,
                "i" => MaskMode::Intersect,
                "l" => MaskMode::Lighten,
                "d" => MaskMode::Darken,
                "f" => MaskMode::Difference,
                _ => return Err(Error::Unsupported(format!("マスクの種類 {mode}"))),
            },
            inverted: m.get("inv").and_then(Value::as_bool) == Some(true),
            opacity: or("o", 100.)?,
            expansion: or("x", 0.)?,
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) enum LayerKind {
    Shapes(Vec<Item>),
    Precomp {
        id: String,
        /// 中の時計の速さ（1より大きいと遅い）。
        stretch: f64,
        /// 中の時刻（秒）。あれば、層の時刻と速さの代わりに使う。
        remap: Option<Prop>,
    },
    Image(Arc<Picture>),
    Text(Box<Text>),
    /// 3次元の層を見る視点。値は、画面までの距離。
    Camera {
        depth: Prop,
        /// 注視点がある。
        watching: bool,
    },
}

/// 層の上に置く型（トラックマット）の種類。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Matte {
    pub(crate) luma: bool,
    pub(crate) inverted: bool,
    /// 非表示の層も型にする（「マットを設定」のエフェクト）。
    pub(crate) hidden: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Layer {
    pub(crate) kind: LayerKind,
    pub(crate) transform: Transform,
    /// 変形を受け継ぐ層の、並びでの番号。
    pub(crate) parent: Option<usize>,
    pub(crate) blend: Blend,
    /// ほかの層の型（td）で、自分は描かない。
    pub(crate) is_matte: bool,
    /// 切り抜く型と、型にする層の並びでの番号。
    pub(crate) matte: Option<(Matte, usize)>,
    pub(crate) masks: Vec<Mask>,
    pub(crate) effects: Vec<Effect>,
    pub(crate) styles: Vec<Style>,
    pub(crate) motion_blur: bool,
    /// カメラの影響を受ける。
    pub(crate) spatial: bool,
    /// 内容の範囲の大きさ（平面、画像、プリコンポ）。
    pub(crate) size: Option<(f64, f64)>,
    /// 書き出し元で非表示にしてある。
    hidden: bool,
    in_point: f64,
    out_point: f64,
    pub(crate) start: f64,
}

/// 読み込みの間だけ使う、素材の控え。
pub(crate) struct Reader<'a> {
    pub(crate) doc: &'a Arc<Doc>,
    pub(crate) load: &'a dyn Fn(Resource) -> Option<Vec<u8>>,
    pub(crate) pictures: HashMap<String, Arc<Picture>>,
    pub(crate) fonts: Arc<Fonts>,
}

impl Layer {
    /// `by_ind` は、層の番号（`ind`）から並びでの番号を引く。
    fn parse(
        reader: &mut Reader,
        scope: Scope,
        v: &Value,
        by_ind: impl Fn(&Value) -> Option<usize>,
    ) -> Result<Self, Error> {
        let doc = reader.doc.clone();
        let cx = Cx { doc: &doc, scope };
        let index = scope.layer;
        let missing = || Error::Format("ほかの層を指す番号が正しくない");
        let refer = |name: &str| {
            v.get(name)
                .map(|ind| by_ind(ind).ok_or_else(missing))
                .transpose()
        };
        let num = |name: &str| v.get(name).and_then(Value::as_f64);
        let (mut width, mut height) = (num("w"), num("h"));
        let ks = v.get("ks");
        let kind = match v.get("ty").and_then(Value::as_i64) {
            Some(4) => {
                let shapes = v.get("shapes");
                let shapes = shapes.ok_or(Error::Format("シェイプレイヤーに shapes がない"))?;
                let items = items(cx, shapes)?;
                if !scene::fits(&items) {
                    return Err(Error::Unsupported("描ききれない数の形".into()));
                }
                LayerKind::Shapes(items)
            }
            // 何も描かない層（変形だけをほかの層に渡すヌル、音声、データ）
            Some(3 | 6 | 15) => LayerKind::Shapes(Vec::new()),
            Some(1) => {
                (width, height) = (num("sw"), num("sh"));
                LayerKind::Shapes(solid(v)?)
            }
            Some(0) => LayerKind::Precomp {
                id: v
                    .get("refId")
                    .and_then(Value::as_str)
                    .ok_or(Error::Format("プリコンポに refId がない"))?
                    .to_owned(),
                stretch: num("sr").filter(|sr| *sr > 0.).unwrap_or(1.),
                remap: v.get("tm").map(|p| Prop::parse(cx, p)).transpose()?,
            },
            Some(2) => {
                let id = v
                    .get("refId")
                    .and_then(Value::as_str)
                    .ok_or(Error::Format("画像の層に refId がない"))?;
                let picture = picture(reader, id)?;
                (width, height) = (Some(picture.size.width), Some(picture.size.height));
                LayerKind::Image(picture)
            }
            Some(5) => LayerKind::Text(Box::new(Text::parse(
                cx,
                v.get("t").ok_or(Error::Format("テキストの層に t がない"))?,
                reader.fonts.clone(),
            )?)),
            Some(13) => LayerKind::Camera {
                depth: Prop::parse(cx, v.get("pe").ok_or(Error::Format("カメラに pe がない"))?)?,
                watching: ks.is_some_and(|ks| ks.get("a").is_some()),
            },
            Some(ty) => return Err(Error::Unsupported(format!("層の種類 {ty}"))),
            None => return Err(Error::Format("層に ty がない")),
        };
        let mut matte = match v.get("tt").and_then(Value::as_i64) {
            None | Some(0) => None,
            Some(tt @ 1..=4) => {
                let source = refer("tp")?.or(index.checked_sub(1)).ok_or_else(missing)?;
                let kind = Matte {
                    luma: tt > 2,
                    inverted: tt % 2 == 0,
                    hidden: false,
                };
                Some((kind, source))
            }
            Some(tt) => return Err(Error::Unsupported(format!("型の種類 {tt}"))),
        };
        let mut effects = Vec::new();
        for effect in v.get("ef").and_then(Value::as_array).into_iter().flatten() {
            let Some(effect) = Effect::parse(cx, effect, &by_ind)? else {
                continue;
            };
            // アルファをそのまま使う「マットを設定」は、型と同じ描き方で済む
            match effect.source {
                // 自分のアルファは、もう掛かっている
                None if effect.plain_matte() => {}
                Some(source) if effect.plain_matte() && matte.is_none() => {
                    let kind = Matte {
                        luma: false,
                        inverted: false,
                        hidden: true,
                    };
                    matte = Some((kind, source));
                }
                _ => effects.push(effect),
            }
        }
        let list = |name: &str| v.get(name).and_then(Value::as_array).into_iter().flatten();
        let mut transform = match ks {
            Some(ks) => Transform::parse(cx, ks)?,
            // 音声とデータの層は変形を持たない
            None if matches!(v["ty"].as_i64(), Some(6 | 15)) => Transform::parse(cx, &Value::Null)?,
            None => return Err(Error::Format("層に ks がない")),
        };
        let mut styles: Vec<Style> = list("sy")
            .filter_map(|s| Style::parse(cx, s).transpose())
            .collect::<Result<_, _>>()?;
        styles.sort_by_key(Style::rank);
        transform.auto_orient = v.get("ao").and_then(Value::as_i64) == Some(1);
        Ok(Layer {
            kind,
            transform,
            parent: refer("parent")?,
            blend: Blend::parse(v)?,
            is_matte: v.get("td").and_then(Value::as_i64).unwrap_or(0) != 0,
            matte,
            masks: list("masksProperties")
                .map(|m| Mask::parse(cx, m))
                .collect::<Result<_, _>>()?,
            effects,
            styles,
            motion_blur: v.get("mb").and_then(Value::as_bool) == Some(true),
            spatial: v.get("ddd").and_then(Value::as_i64) == Some(1),
            size: width.zip(height),
            in_point: num("ip").unwrap_or(f64::MIN),
            out_point: num("op").unwrap_or(f64::MAX),
            hidden: hidden(v),
            start: num("st").unwrap_or(0.),
        })
    }

    /// `frame` で表示されるか。
    pub(crate) fn visible(&self, frame: f64) -> bool {
        !self.hidden && self.within(frame)
    }

    /// `frame` が、表示の始まりと終わりの間にあるか（非表示にしてあっても、エフェクトの型には使われる）。
    pub(crate) fn within(&self, frame: f64) -> bool {
        (self.in_point..self.out_point).contains(&frame)
    }

    /// 何も描かない（ヌルとカメラ）。エフェクトは、内容がなくても描くことがある。
    pub(crate) fn blank(&self) -> bool {
        match &self.kind {
            LayerKind::Camera { .. } => true,
            LayerKind::Shapes(items) => items.is_empty() && self.effects.is_empty(),
            _ => false,
        }
    }

    /// 中で描く合成と、それを描く回数。
    fn comps(&self) -> Vec<(&str, f64)> {
        match &self.kind {
            LayerKind::Precomp { id, .. } => vec![(id.as_str(), 1.)],
            LayerKind::Text(text) => text.comps(),
            _ => Vec::new(),
        }
    }

    /// 描くときにピクセルを読む、ほかの層の番号。
    fn sources(&self) -> impl Iterator<Item = usize> {
        let matte = self.matte.map(|(_, source)| source);
        matte
            .into_iter()
            .chain(self.effects.iter().filter_map(|e| e.source))
    }
}

/// 平面の層を、同じ大きさの矩形の塗りにする。
fn solid(v: &Value) -> Result<Vec<Item>, Error> {
    let num = |name: &str| {
        v.get(name)
            .and_then(Value::as_f64)
            .ok_or(Error::Format("平面の層に大きさがない"))
    };
    let (w, h) = (num("sw")?, num("sh")?);
    let hex = v.get("sc").and_then(Value::as_str).unwrap_or_default();
    let rgb = u32::from_str_radix(hex.trim_start_matches('#'), 16)
        .map_err(|_| Error::Format("平面の層の色が正しくない"))?;
    let channel = |shift: u32| f64::from((rgb >> shift) & 0xff) / 255.;
    Ok(vec![
        Item::Rect {
            center: Prop::fixed([w / 2., h / 2.]),
            size: Prop::fixed([w, h]),
            radius: Prop::fixed([0.]),
            reversed: false,
        },
        Item::Fill {
            color: Color::Solid(Prop::fixed([channel(16), channel(8), channel(0)])),
            opacity: Prop::fixed([100.]),
            even_odd: false,
            blend: Blend::NORMAL,
            class: None,
        },
    ])
}

/// 画像の素材 `id`。
fn picture(reader: &mut Reader, id: &str) -> Result<Arc<Picture>, Error> {
    if let Some(found) = reader.pictures.get(id) {
        return Ok(found.clone());
    }
    let asset = (reader.doc.json.get("assets").and_then(Value::as_array))
        .and_then(|list| {
            list.iter()
                .find(|a| a.get("id").and_then(Value::as_str) == Some(id))
        })
        .ok_or(Error::Format("画像の素材がない"))?;
    let picture = Arc::new(image::read(asset, reader.load)?);
    reader.pictures.insert(id.to_owned(), picture.clone());
    Ok(picture)
}

/// 層の並び。
#[derive(Debug, Default)]
pub(crate) struct Comp {
    pub(crate) layers: Vec<Layer>,
    /// 大きさ。
    pub(crate) size: (f64, f64),
}

/// `comp` の層を読む。
pub(crate) fn comp(reader: &mut Reader, comp: Option<usize>) -> Result<Comp, Error> {
    let doc = reader.doc.clone();
    let json = doc.comp(comp).ok_or(Error::Format("素材がない"))?;
    let list = json
        .get("layers")
        .and_then(Value::as_array)
        .ok_or(Error::Format("層が配列でない"))?;
    // 0を足して、-0を0と同じキーにする
    let key = |ind: &Value| ind.as_f64().map(|ind| (ind + 0.).to_bits());
    let mut numbers = HashMap::new();
    for (n, layer) in list.iter().enumerate() {
        if let Some(ind) = layer.get("ind").and_then(key) {
            // 番号が重なっていたら、先の層を指す
            numbers.entry(ind).or_insert(n);
        }
    }
    let by_ind = |ind: &Value| numbers.get(&key(ind)?).copied();
    let layers: Vec<Layer> = list
        .iter()
        .enumerate()
        .map(|(layer, v)| Layer::parse(reader, Scope { comp, layer }, v, by_ind))
        .collect::<Result<_, _>>()?;
    // 描くときは親を順に辿るので、循環していたら読まない
    let order = ordered(0..layers.len(), |n| layers[n].parent.into_iter().collect())
        .ok_or(Error::Format("層の参照が輪になっている"))?;
    // 層ごとに、いちばん上の親までの変形を掛ける
    const MOST_STEPS: usize = 1_000_000;
    let mut steps = vec![0; layers.len()];
    for n in order {
        steps[n] = 1 + layers[n].parent.map_or(0, |p| steps[p]);
    }
    if steps.iter().sum::<usize>() > MOST_STEPS {
        return Err(Error::Unsupported("描ききれない長さの親の連なり".into()));
    }
    let whole = |name: &str| {
        let own = json.get(name).and_then(Value::as_f64);
        own.or(doc.json.get(name).and_then(Value::as_f64))
            .unwrap_or(0.)
    };
    Ok(Comp {
        layers,
        size: (whole("w"), whole("h")),
    })
}

/// `all` と、そこから `next` で辿れるものを、辿る先が先になる順に並べる。循環があれば `None`。
fn ordered<T: Copy + Eq + Hash>(
    all: impl IntoIterator<Item = T>,
    next: impl Fn(T) -> Vec<T>,
) -> Option<Vec<T>> {
    let mut out = Vec::new();
    // 値は、辿り終えたかどうか
    let mut seen: HashMap<T, bool> = HashMap::new();
    for first in all {
        // 辿っている途中のものと、そこからまだ辿っていないもの
        let mut open = Vec::new();
        let mut found = Some(first);
        loop {
            match found.map(|n| (n, seen.get(&n))) {
                Some((_, Some(false))) => return None,
                Some((n, None)) => {
                    seen.insert(n, false);
                    open.push((n, next(n)));
                }
                Some((_, Some(true))) | None => {}
            }
            let Some((n, rest)) = open.last_mut() else {
                break;
            };
            found = rest.pop();
            if found.is_none() {
                seen.insert(*n, true);
                out.push(*n);
                open.pop();
            }
        }
    }
    Some(out)
}

pub(crate) fn assets(reader: &mut Reader) -> Result<HashMap<String, Comp>, Error> {
    let doc = reader.doc.clone();
    let list = doc.json.get("assets").and_then(Value::as_array);
    let mut map = HashMap::new();
    for (n, asset) in list.into_iter().flatten().enumerate() {
        // 画像は、使う層を読むときに読む
        if let (Some(id), Some(_)) = (asset.get("id").and_then(Value::as_str), asset.get("layers"))
        {
            map.insert(id.to_owned(), comp(reader, Some(n))?);
        }
    }
    Ok(map)
}

/// 層を辿って描くときの、描く層の数と、入れ子の深さ。
#[derive(Clone, Copy, Default)]
struct Load {
    layers: f64,
    depth: usize,
}

/// 描き終わらない素材を断る。プリコンポと型は、使う所ごとに描くので、参照を重ねると描く層の数が倍々に増える。
pub(crate) fn drawable(
    root: &Comp,
    assets: &HashMap<String, Comp>,
    samples: u32,
) -> Result<(), Error> {
    const MOST: f64 = 100_000.;
    /// 描く処理の再帰で、スタックを使い切らない深さ。
    const DEEPEST: usize = 100;
    let within = |id: &str| -> Vec<&str> {
        let layers = assets.get(id).map_or(&[][..], |c| &c.layers);
        let ids = layers.iter().flat_map(Layer::comps).map(|(id, _)| id);
        // 使う側の名前ではなく、素材の側の名前を返す
        ids.filter_map(|id| assets.get_key_value(id).map(|(id, _)| id.as_str()))
            .collect()
    };
    let order = ordered(assets.keys().map(String::as_str), within)
        .ok_or(Error::Format("プリコンポが自分を含んでいる"))?;
    let mut loads: HashMap<&str, Load> = HashMap::new();
    let weigh = |comp: &Comp, loads: &HashMap<&str, Load>| -> Result<Load, Error> {
        let layers = &comp.layers;
        let order = ordered(0..layers.len(), |n| layers[n].sources().collect())
            .ok_or(Error::Format("層の参照が輪になっている"))?;
        let mut own = vec![Load::default(); layers.len()];
        let mut whole = Load::default();
        for n in order {
            let inner = (layers[n].comps().into_iter())
                .filter_map(|(id, times)| Some((*loads.get(id)?, times)))
                .chain(layers[n].sources().map(|source| (own[source], 1.)));
            let mut load = Load {
                layers: 1.,
                depth: 0,
            };
            for (inner, times) in inner {
                load.layers += inner.layers * times;
                load.depth = load.depth.max(inner.depth);
            }
            // モーションブラーは、シャッターが開いている間に何度も描く
            if layers[n].motion_blur {
                load.layers *= f64::from(samples);
            }
            // 層の範囲を調べるために、もう1回描くことがある
            if layers[n].styles.iter().any(Style::fits_layer) {
                load.layers *= 2.;
            }
            load.depth += 1;
            if load.layers > MOST || load.depth > DEEPEST {
                return Err(Error::Unsupported("描ききれない数の層".into()));
            }
            own[n] = load;
            whole.layers += load.layers;
            whole.depth = whole.depth.max(load.depth);
        }
        Ok(whole)
    };
    for id in order {
        let load = weigh(&assets[id], &loads)?;
        loads.insert(id, load);
    }
    if weigh(root, &loads)?.layers > MOST {
        return Err(Error::Unsupported("描ききれない数の層".into()));
    }
    Ok(())
}
