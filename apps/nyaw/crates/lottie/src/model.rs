//! Lottie の JSON から読む構造。対応しない機能は、黙って無視せず [`Error::Unsupported`] にする（描画が静かに崩れないように）。

use std::collections::HashMap;

use kurbo::{Affine, BezPath, Point, Vec2};
use serde_json::Value;
use tiny_skia::BlendMode;

use crate::Error;
use crate::value::{Prop, cubic_bezier};

/// 位置。x と y を 1 つの値で持つか、別々の値で持つ。
#[derive(Clone, Debug)]
enum Position {
    Joined(Prop),
    Split(Prop, Prop),
}

/// 層とシェイプのグループが持つ変形（アンカー、位置、拡大率 %、回転 度）と不透明度（%）。
#[derive(Clone, Debug)]
pub(crate) struct Transform {
    anchor: Prop,
    position: Position,
    scale: Prop,
    rotation: Prop,
    opacity: Prop,
}

impl Transform {
    fn parse(v: &Value) -> Result<Self, Error> {
        let prop = |name: &str, default: Vec<f64>| match v.get(name) {
            Some(p) => Prop::parse(p),
            None => Ok(Prop::Static(default)),
        };
        if !matches!(prop("sk", vec![0.])?, Prop::Static(skew) if skew.iter().all(|s| *s == 0.)) {
            return Err(Error::Unsupported("変形の歪み".into()));
        }
        let split = v
            .get("p")
            .filter(|p| p.get("s").and_then(Value::as_bool) == Some(true));
        let position = match split {
            Some(p) => {
                let part = |name: &str| {
                    Prop::parse(p.get(name).ok_or(Error::Format("分けた位置に値がない"))?)
                };
                Position::Split(part("x")?, part("y")?)
            }
            None => Position::Joined(prop("p", vec![0., 0.])?),
        };
        Ok(Transform {
            anchor: prop("a", vec![0., 0.])?,
            position,
            scale: prop("s", vec![100., 100.])?,
            rotation: prop("r", vec![0.])?,
            opacity: prop("o", vec![100.])?,
        })
    }

    /// 位置へ移し、回転し、拡大し、アンカーを原点へ寄せる変形。
    pub(crate) fn matrix(&self, frame: f64) -> Affine {
        let a = self.anchor.at(frame);
        let p = match &self.position {
            Position::Joined(p) => p.at(frame),
            Position::Split(x, y) => vec![x.scalar(frame), y.scalar(frame)],
        };
        let s = self.scale.at(frame);
        let r = self.rotation.scalar(frame);
        Affine::translate(Vec2::new(p[0], p[1]))
            * Affine::rotate(r.to_radians())
            * Affine::scale_non_uniform(s[0] / 100., s.get(1).copied().unwrap_or(s[0]) / 100.)
            * Affine::translate(Vec2::new(-a[0], -a[1]))
    }

    /// 不透明度（0〜1）。
    pub(crate) fn opacity(&self, frame: f64) -> f64 {
        (self.opacity.scalar(frame) / 100.).clamp(0., 1.)
    }
}

/// パスの形（頂点と、頂点からの相対の制御点）。
#[derive(Clone, Debug)]
pub(crate) struct Shape {
    closed: bool,
    v: Vec<[f64; 2]>,
    i: Vec<[f64; 2]>,
    o: Vec<[f64; 2]>,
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
    Keyed(Vec<(f64, Shape, bool, [f64; 4])>),
}

impl ShapeProp {
    fn parse(v: &Value) -> Result<Self, Error> {
        let k = v.get("k").ok_or(Error::Format("パスに k がない"))?;
        if v.get("a").and_then(Value::as_i64) != Some(1) {
            return Ok(ShapeProp::Static(Shape::parse(k)?));
        }
        let keys = k
            .as_array()
            .ok_or(Error::Format("パスのキーフレームが配列でない"))?;
        let keys = keys
            .iter()
            .map(|key| {
                let t = key
                    .get("t")
                    .and_then(Value::as_f64)
                    .ok_or(Error::Format("キーフレームに t がない"))?;
                let s = key
                    .get("s")
                    .and_then(|s| s.get(0))
                    .ok_or(Error::Format("パスのキーフレームに s がない"))?;
                let axis = |name: &str, a: &str, d: f64| {
                    key.get(name)
                        .and_then(|e| e.get(a))
                        .and_then(|a| a.get(0).and_then(Value::as_f64).or(a.as_f64()))
                        .unwrap_or(d)
                };
                let ease = [
                    axis("o", "x", 0.),
                    axis("o", "y", 0.),
                    axis("i", "x", 1.),
                    axis("i", "y", 1.),
                ];
                Ok((
                    t,
                    Shape::parse(s)?,
                    key.get("h").and_then(Value::as_i64) == Some(1),
                    ease,
                ))
            })
            .collect::<Result<Vec<_>, Error>>()?;
        if keys.is_empty() {
            return Err(Error::Format("パスのキーフレームが空"));
        }
        Ok(ShapeProp::Keyed(keys))
    }

    pub(crate) fn at(&self, frame: f64) -> Shape {
        match self {
            ShapeProp::Static(s) => s.clone(),
            ShapeProp::Keyed(keys) => {
                let next = keys.partition_point(|k| k.0 <= frame);
                if next == 0 {
                    return keys[0].1.clone();
                }
                let (t, from, hold, ease) = &keys[next - 1];
                match keys.get(next) {
                    Some((t2, to, _, _)) if !hold && to.v.len() == from.v.len() => {
                        from.lerp(to, cubic_bezier(*ease, (frame - t) / (t2 - t)))
                    }
                    _ => from.clone(),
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

/// 塗りと線の色。
#[derive(Clone, Debug)]
pub(crate) enum Color {
    Solid(Prop),
    Gradient {
        radial: bool,
        start: Prop,
        end: Prop,
        /// 色の数。[`Color::Gradient::stops`] の先頭から、位置と RGB の組がこの数だけ並び、残りは位置と不透明度の組。
        count: usize,
        stops: Prop,
        /// 円形のときの、明るい所を中心からずらす割合（%）と向き（度）。
        highlight: Prop,
        angle: Prop,
    },
}

/// シェイプレイヤーの中身の項目。
#[derive(Clone, Debug)]
pub(crate) enum Item {
    /// 変形は、項目の中の [`Item::Transform`]。
    Group {
        items: Vec<Item>,
    },
    Path(ShapeProp),
    Ellipse {
        center: Prop,
        size: Prop,
    },
    Rect {
        center: Prop,
        size: Prop,
        radius: Prop,
    },
    Fill {
        color: Color,
        opacity: Prop,
        even_odd: bool,
        class: Option<String>,
    },
    Stroke {
        color: Color,
        opacity: Prop,
        width: Prop,
        cap: Cap,
        join: Join,
        /// 線と間の長さ（交互）と、始まりのずれ。
        dash: Option<(Vec<Prop>, Prop)>,
        class: Option<String>,
    },
    Trim {
        start: Prop,
        end: Prop,
        offset: Prop,
    },
    /// グループの変形（グループの項目の最後に置かれる）。
    Transform(Transform),
}

fn items(list: &Value) -> Result<Vec<Item>, Error> {
    list.as_array()
        .ok_or(Error::Format("シェイプが配列でない"))?
        .iter()
        .filter(|v| !hidden(v))
        // パスの結合は、lottie-web と同じく何もしない（形を並べて塗るのと同じになる。型抜きや交差はしない）
        .filter(|v| v.get("ty").and_then(Value::as_str) != Some("mm"))
        .map(item)
        .collect()
}

/// 書き出し元で非表示にしてある。
fn hidden(v: &Value) -> bool {
    v.get("hd").and_then(Value::as_bool) == Some(true)
}

/// 塗りか線の色。`ty` は `fl`、`st`（単色）か `gf`、`gs`（グラデーション）。
fn color(v: &Value) -> Result<Color, Error> {
    let get = |v: &Value, name: &str| v.get(name).map(Prop::parse).transpose();
    let need = |v: &Value, name: &str| get(v, name)?.ok_or(Error::Format("色の値がない"));
    let Some(g) = v.get("g") else {
        return Ok(Color::Solid(need(v, "c")?));
    };
    let zero = || Prop::Static(vec![0.]);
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

fn dash(v: &Value) -> Result<Option<(Vec<Prop>, Prop)>, Error> {
    let Some(list) = v.get("d").and_then(Value::as_array) else {
        return Ok(None);
    };
    let (mut lengths, mut offset) = (Vec::new(), Prop::Static(vec![0.]));
    for part in list {
        let value = Prop::parse(part.get("v").ok_or(Error::Format("破線に値がない"))?)?;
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

fn item(v: &Value) -> Result<Item, Error> {
    let ty = v.get("ty").and_then(Value::as_str).unwrap_or("");
    let prop = |name: &str| {
        Prop::parse(
            v.get(name)
                .ok_or(Error::Format("シェイプの項目に値がない"))?,
        )
    };
    let class = v.get("cl").and_then(Value::as_str).map(str::to_owned);
    Ok(match ty {
        "gr" => Item::Group {
            items: items(v.get("it").ok_or(Error::Format("グループに it がない"))?)?,
        },
        "sh" => Item::Path(ShapeProp::parse(
            v.get("ks").ok_or(Error::Format("パスに ks がない"))?,
        )?),
        "el" => Item::Ellipse {
            center: prop("p")?,
            size: prop("s")?,
        },
        "rc" => Item::Rect {
            center: prop("p")?,
            size: prop("s")?,
            radius: match v.get("r") {
                Some(r) => Prop::parse(r)?,
                None => Prop::Static(vec![0.]),
            },
        },
        "fl" | "gf" => Item::Fill {
            color: color(v)?,
            opacity: prop("o")?,
            even_odd: v.get("r").and_then(Value::as_i64) == Some(2),
            class,
        },
        "st" | "gs" => Item::Stroke {
            color: color(v)?,
            opacity: prop("o")?,
            width: prop("w")?,
            cap: match v.get("lc").and_then(Value::as_i64) {
                Some(1) => Cap::Butt,
                Some(3) => Cap::Square,
                _ => Cap::Round,
            },
            join: match v.get("lj").and_then(Value::as_i64) {
                Some(1) => Join::Miter,
                Some(3) => Join::Bevel,
                _ => Join::Round,
            },
            dash: dash(v)?,
            class,
        },
        "tm" => {
            if v.get("m").and_then(Value::as_i64).is_some_and(|m| m != 1) {
                return Err(Error::Unsupported("トリムの「個別に」".into()));
            }
            Item::Trim {
                start: prop("s")?,
                end: prop("e")?,
                offset: prop("o")?,
            }
        }
        "tr" => Item::Transform(Transform::parse(v)?),
        other => return Err(Error::Unsupported(format!("シェイプの種類 {other}"))),
    })
}

/// 層のマスク。
#[derive(Clone, Debug)]
pub(crate) struct Mask {
    pub(crate) path: ShapeProp,
    /// 足さずに、それまでの範囲から引く。
    pub(crate) subtract: bool,
}

impl Mask {
    /// `n` はマスクの並びでの番号。使わないマスク（`mode` が `n`）は `None`。
    fn parse(n: usize, m: &Value) -> Result<Option<Self>, Error> {
        let plain = |name: &str, value: f64| match m.get(name).map(Prop::parse).transpose() {
            Ok(Some(Prop::Static(v))) => v.iter().all(|v| *v == value),
            Ok(None) => true,
            _ => false,
        };
        let subtract = match m.get("mode").and_then(Value::as_str) {
            Some("n") => return Ok(None),
            Some("a") => false,
            // 差は、1 つ目のマスクなら足すのと同じになる
            Some("f") if n == 0 => false,
            Some("s") => true,
            _ => return Err(Error::Unsupported("足す、引く以外のマスク".into())),
        };
        if m.get("inv").and_then(Value::as_bool) == Some(true) {
            return Err(Error::Unsupported("反転したマスク".into()));
        }
        if !plain("o", 100.) || !plain("x", 0.) {
            return Err(Error::Unsupported("マスクの不透明度と拡張".into()));
        }
        let path = ShapeProp::parse(m.get("pt").ok_or(Error::Format("マスクに pt がない"))?)?;
        Ok(Some(Mask { path, subtract }))
    }
}

#[derive(Clone, Debug)]
pub(crate) enum LayerKind {
    Shapes(Vec<Item>),
    Precomp {
        id: String,
        /// 中の時計の速さ（1 より大きいと遅い）。
        stretch: f64,
        /// 中の時刻（秒）。あれば、層の時刻と速さの代わりに使う。
        remap: Option<Prop>,
    },
}

/// 層の上に置く型（アルファマット）の種類。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Matte {
    Alpha,
    AlphaInverted,
}

#[derive(Clone, Debug)]
pub(crate) struct Layer {
    pub(crate) kind: LayerKind,
    pub(crate) transform: Transform,
    /// 変形を受け継ぐ層の、並びでの番号。
    pub(crate) parent: Option<usize>,
    pub(crate) blend: BlendMode,
    /// ほかの層の型（td）で、自分は描かない。
    pub(crate) is_matte: bool,
    /// 切り抜く型と、型にする層の並びでの番号。
    pub(crate) matte: Option<(Matte, usize)>,
    pub(crate) masks: Vec<Mask>,
    in_point: f64,
    out_point: f64,
    pub(crate) start: f64,
}

impl Layer {
    /// `index` は並びでの番号、`by_ind` は層の番号（`ind`）から並びでの番号を引く。
    fn parse(
        v: &Value,
        index: usize,
        by_ind: impl Fn(&Value) -> Option<usize>,
    ) -> Result<Self, Error> {
        let missing = || Error::Format("ほかの層を指す番号が正しくない");
        let refer = |name: &str| {
            v.get(name)
                .map(|ind| by_ind(ind).ok_or_else(missing))
                .transpose()
        };
        let kind = match v.get("ty").and_then(Value::as_i64) {
            Some(4) => LayerKind::Shapes(items(
                v.get("shapes")
                    .ok_or(Error::Format("シェイプレイヤーに shapes がない"))?,
            )?),
            // 何も描かず、変形だけをほかの層に渡す
            Some(3) => LayerKind::Shapes(Vec::new()),
            Some(1) => LayerKind::Shapes(solid(v)?),
            Some(0) => LayerKind::Precomp {
                id: v
                    .get("refId")
                    .and_then(Value::as_str)
                    .ok_or(Error::Format("プリコンポに refId がない"))?
                    .to_owned(),
                stretch: v
                    .get("sr")
                    .and_then(Value::as_f64)
                    .filter(|sr| *sr > 0.)
                    .unwrap_or(1.),
                remap: v.get("tm").map(Prop::parse).transpose()?,
            },
            Some(ty) => return Err(Error::Unsupported(format!("層の種類 {ty}"))),
            None => return Err(Error::Format("層に ty がない")),
        };
        let matte = match v.get("tt").and_then(Value::as_i64) {
            None | Some(0) => None,
            Some(tt @ (1 | 2)) => {
                let source = refer("tp")?.or(index.checked_sub(1)).ok_or_else(missing)?;
                Some((
                    if tt == 1 {
                        Matte::Alpha
                    } else {
                        Matte::AlphaInverted
                    },
                    source,
                ))
            }
            Some(tt) => return Err(Error::Unsupported(format!("型の種類 {tt}"))),
        };
        let mut set_matte = None;
        for effect in v.get("ef").and_then(Value::as_array).into_iter().flatten() {
            if effect.get("en").and_then(Value::as_i64) == Some(0) {
                continue;
            }
            let param = |n: usize| effect.get("ef")?.get(n)?.get("v")?.get("k");
            // 「マットを設定」のうち、アルファをそのまま使うものだけ
            if effect.get("ty").and_then(Value::as_i64) != Some(28)
                || matte.is_some()
                || set_matte.is_some()
                || param(1).and_then(Value::as_i64) != Some(4)
                || param(2).and_then(Value::as_i64) != Some(0)
            {
                let name = effect.get("nm").and_then(Value::as_str).unwrap_or("");
                return Err(Error::Unsupported(format!("エフェクト {name}")));
            }
            let source = param(0).and_then(&by_ind).ok_or_else(missing)?;
            // 自分を型にしても、見た目は変わらない
            set_matte = (source != index).then_some((Matte::Alpha, source));
        }
        let masks = match v.get("masksProperties").and_then(Value::as_array) {
            None => Vec::new(),
            Some(list) => list
                .iter()
                .enumerate()
                .filter_map(|(n, m)| Mask::parse(n, m).transpose())
                .collect::<Result<_, _>>()?,
        };
        let hidden = hidden(v);
        Ok(Layer {
            kind,
            transform: Transform::parse(v.get("ks").ok_or(Error::Format("層に ks がない"))?)?,
            parent: refer("parent")?,
            blend: blend(v)?,
            is_matte: v.get("td").and_then(Value::as_i64) == Some(1),
            matte: matte.or(set_matte),
            masks,
            in_point: v.get("ip").and_then(Value::as_f64).unwrap_or(f64::MIN),
            out_point: match hidden {
                true => f64::MIN,
                false => v.get("op").and_then(Value::as_f64).unwrap_or(f64::MAX),
            },
            start: v.get("st").and_then(Value::as_f64).unwrap_or(0.),
        })
    }

    /// `frame` で表示されるか。
    pub(crate) fn visible(&self, frame: f64) -> bool {
        (self.in_point..self.out_point).contains(&frame)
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
            center: Prop::Static(vec![w / 2., h / 2.]),
            size: Prop::Static(vec![w, h]),
            radius: Prop::Static(vec![0.]),
        },
        Item::Fill {
            color: Color::Solid(Prop::Static(vec![channel(16), channel(8), channel(0)])),
            opacity: Prop::Static(vec![100.]),
            even_odd: false,
            class: None,
        },
    ])
}

fn blend(v: &Value) -> Result<BlendMode, Error> {
    Ok(match v.get("bm").and_then(Value::as_i64).unwrap_or(0) {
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
        bm => return Err(Error::Unsupported(format!("合成の種類 {bm}"))),
    })
}

/// パスのうち、同じ合成のほかの層のパスを参照するもの（エクスプレッション）に、参照先のパスを写す。
/// ほかのエクスプレッションは評価せず、書き出したときの値のままにする。
fn link_paths(list: &mut [Value]) {
    // `var $bm_rt;\n$bm_rt = thisComp.layer('層').content('グループ').content('パス').path;`
    fn target(ks: &Value) -> Option<Vec<String>> {
        let (_, link) = ks.get("x")?.as_str()?.split_once("thisComp.layer('")?;
        let names = link.trim_end().strip_suffix("').path;")?;
        let names: Vec<_> = names.split("').content('").map(str::to_owned).collect();
        (names.len() > 1).then_some(names)
    }
    fn find(list: &[Value], names: &[String]) -> Option<Value> {
        let named = |list: &[Value], name: &str| {
            let found = list
                .iter()
                .find(|v| v.get("nm").and_then(Value::as_str) == Some(name));
            found.cloned()
        };
        let mut at = named(list, &names[0])?;
        for name in &names[1..] {
            let children = at.get("shapes").or(at.get("it"))?.as_array()?;
            at = named(children, name)?;
        }
        at.get("ks").cloned()
    }
    fn visit(items: &mut [Value], source: &[Value]) {
        for item in items {
            if let Some(children) = item.get_mut("it").and_then(Value::as_array_mut) {
                visit(children, source);
            } else if item.get("ty").and_then(Value::as_str) == Some("sh")
                && let Some(ks) = item.get_mut("ks")
            {
                // 参照先がさらに参照していることがある。輪になっていても止まるよう、辿る数を限る
                for _ in 0..8 {
                    let Some(found) = target(ks).and_then(|names| find(source, &names)) else {
                        break;
                    };
                    *ks = found;
                }
            }
        }
    }
    let source = list.to_vec();
    for layer in list {
        if let Some(shapes) = layer.get_mut("shapes").and_then(Value::as_array_mut) {
            visit(shapes, &source);
        }
    }
}

pub(crate) fn layers(list: &Value) -> Result<Vec<Layer>, Error> {
    let mut list = list
        .as_array()
        .ok_or(Error::Format("層が配列でない"))?
        .clone();
    link_paths(&mut list);
    let by_ind = |ind: &Value| {
        let ind = ind.as_i64()?;
        list.iter()
            .position(|l| l.get("ind").and_then(Value::as_i64) == Some(ind))
    };
    let layers: Vec<Layer> = list
        .iter()
        .enumerate()
        .map(|(n, v)| Layer::parse(v, n, by_ind))
        .collect::<Result<_, _>>()?;
    // 描くときは親と型を順に辿るので、輪になっていたら読まない
    let loops = |next: fn(&Layer) -> Option<usize>| {
        (0..layers.len()).any(|n| {
            std::iter::successors(Some(n), |n| next(&layers[*n]))
                .nth(layers.len())
                .is_some()
        })
    };
    if loops(|l| l.parent) || loops(|l| l.matte.map(|(_, source)| source)) {
        return Err(Error::Format("層の参照が輪になっている"));
    }
    Ok(layers)
}

pub(crate) fn assets(root: &Value) -> Result<HashMap<String, Vec<Layer>>, Error> {
    let mut map = HashMap::new();
    for asset in root
        .get("assets")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        // 画像などの層を持たない素材は使わない
        if let (Some(id), Some(list)) =
            (asset.get("id").and_then(Value::as_str), asset.get("layers"))
        {
            map.insert(id.to_owned(), layers(list)?);
        }
    }
    // プリコンポが自分を含んでいると、描き終わらない
    let children = |id: &String| {
        map.get(id)
            .into_iter()
            .flatten()
            .filter_map(|l| match &l.kind {
                LayerKind::Precomp { id, .. } => Some(id),
                _ => None,
            })
    };
    let mut open: Vec<&String> = map.keys().collect();
    // 中に開いていないプリコンポを含まないものから閉じていき、閉じられないものが残れば輪がある
    while !open.is_empty() {
        let rest: Vec<_> = (open.iter().copied())
            .filter(|id| children(id).any(|child| open.contains(&child)))
            .collect();
        if rest.len() == open.len() {
            return Err(Error::Format("プリコンポが自分を含んでいる"));
        }
        open = rest;
    }
    Ok(map)
}
