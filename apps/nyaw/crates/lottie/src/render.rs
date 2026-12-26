//! 層を tiny-skia で描く。層のマスクと型（アルファマット）による切り抜きは、1 枚のマスクに掛け合わせて、描くときに渡す
//! （層ごとに別の画像へ描いて重ねるより速い）。別の画像に描くのは、型の層と、半透明か合成の種類が違う層だけ。

use std::collections::HashMap;

use kurbo::{Affine, Point, Shape, Size};
use tiny_skia::{
    BlendMode, Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Mask, MaskType,
    Paint, PathBuilder, Pixmap, PixmapPaint, RadialGradient, Shader, SpreadMode, StrokeDash,
    Transform,
};

use crate::model::{Cap, Join, Layer, LayerKind, Matte};
use crate::scene::{self, Brush, Op};
use crate::value::Prop;

pub(crate) struct Ctx<'a> {
    pub(crate) assets: &'a HashMap<String, Vec<Layer>>,
    pub(crate) frame_rate: f64,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

/// `layers` を奥から順に `target` へ描く。`base` は合成の座標から描く先の座標への変形、`clip` は親から受け継いだ切り抜き。
pub(crate) fn layers(
    ctx: &Ctx,
    layers: &[Layer],
    frame: f64,
    base: Affine,
    target: &mut Pixmap,
    clip: Option<&Mask>,
) {
    for i in (0..layers.len()).rev() {
        if !layers[i].is_matte {
            layer(ctx, layers, i, frame, base, target, clip);
        }
    }
}

/// `i` 番目の層を、マスク、型、不透明度を掛けて描く。
fn layer(
    ctx: &Ctx,
    layers: &[Layer],
    i: usize,
    frame: f64,
    base: Affine,
    target: &mut Pixmap,
    clip: Option<&Mask>,
) {
    let this = &layers[i];
    let opacity = this.transform.opacity(frame);
    if !this.visible(frame) || opacity <= 0. {
        return;
    }
    let m = base * world(layers, i, frame);
    let mut own = combine(masks(ctx, this, frame, m), clip);
    if let Some((kind, source)) = this.matte {
        let Some(mut alpha) = Pixmap::new(ctx.width, ctx.height) else {
            return;
        };
        layer(ctx, layers, source, frame, base, &mut alpha, None);
        let mut mask = Mask::from_pixmap(alpha.as_ref(), MaskType::Alpha);
        if kind == Matte::AlphaInverted {
            mask.invert();
        }
        own = combine(Some(mask), own.as_ref());
    }
    if opacity >= 1. && this.blend == BlendMode::SourceOver {
        return draw(ctx, this, frame, m, target, own.as_ref());
    }
    // 中の形の重なりが透けないよう、層をまとめて描いてから重ねる
    let Some(mut flat) = Pixmap::new(ctx.width, ctx.height) else {
        return;
    };
    draw(ctx, this, frame, m, &mut flat, None);
    let paint = PixmapPaint {
        opacity: opacity as f32,
        blend_mode: this.blend,
        ..Default::default()
    };
    let own = own.as_ref();
    target.draw_pixmap(0, 0, flat.as_ref(), &paint, Transform::identity(), own);
}

/// `i` 番目の層の座標から、合成の座標への変形（親の変形を含む）。
fn world(layers: &[Layer], i: usize, frame: f64) -> Affine {
    let local = |l: &Layer| l.transform.matrix(frame);
    std::iter::successors(layers[i].parent, |p| layers[*p].parent)
        .fold(local(&layers[i]), |m, p| local(&layers[p]) * m)
}

/// 層のマスク。`m` は層の座標から描く先の座標への変形。マスクがなければ `None`。
fn masks(ctx: &Ctx, layer: &Layer, frame: f64, m: Affine) -> Option<Mask> {
    let first = layer.masks.first()?;
    let mut mask = Mask::new(ctx.width, ctx.height)?;
    if first.subtract {
        mask.invert();
    }
    for shape in &layer.masks {
        let mut builder = PathBuilder::new();
        scene::push_skia(&mut builder, &(m * shape.path.at(frame).to_bez()));
        let Some(path) = builder.finish() else {
            continue;
        };
        if shape.subtract {
            let mut hole = Mask::new(ctx.width, ctx.height)?;
            hole.fill_path(&path, FillRule::Winding, true, Transform::identity());
            hole.invert();
            mask = combine(Some(hole), Some(&mask))?;
        } else {
            mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
        }
    }
    Some(mask)
}

/// 2 つの切り抜きを掛け合わせる（両方に入る範囲だけを残す）。
fn combine(a: Option<Mask>, b: Option<&Mask>) -> Option<Mask> {
    match (a, b) {
        (Some(mut a), Some(b)) => {
            for (x, y) in a.data_mut().iter_mut().zip(b.data()) {
                *x = ((*x as u16 * *y as u16 + 127) / 255) as u8;
            }
            Some(a)
        }
        (a, b) => a.or_else(|| b.cloned()),
    }
}

/// 合成の `frame` に、始まりが `start` のプリコンポの中で表示するフレーム。キーフレームの時刻は合成の時刻で書かれているので、
/// 始まりを引くのは、中の時計を進めるときだけになる。
fn inner_frame(frame_rate: f64, frame: f64, start: f64, stretch: f64, remap: Option<&Prop>) -> f64 {
    match remap {
        Some(seconds) => seconds.scalar(frame) * frame_rate,
        None => (frame - start) / stretch,
    }
}

/// 層の中身を、切り抜き `clip` を掛けて描く。`m` は層の座標から描く先の座標への変形。
fn draw(ctx: &Ctx, layer: &Layer, frame: f64, m: Affine, target: &mut Pixmap, clip: Option<&Mask>) {
    match &layer.kind {
        LayerKind::Shapes(items) => {
            for op in scene::group(items, frame, m, &[]).0 {
                paint(&op, target, clip);
            }
        }
        // ponytail: プリコンポの範囲（w, h）で切り抜かない。nyaw のアニメーションは合成と同じ大きさのプリコンポしか使わない
        LayerKind::Precomp { id, stretch, remap } => {
            if let Some(children) = ctx.assets.get(id) {
                let inner =
                    inner_frame(ctx.frame_rate, frame, layer.start, *stretch, remap.as_ref());
                layers(ctx, children, inner, m, target, clip);
            }
        }
    }
}

fn paint(op: &Op, target: &mut Pixmap, clip: Option<&Mask>) {
    if op.brush.invisible() || op.paths.is_empty() {
        return;
    }
    // 拡大率が 0 の部品は、全部の点が重なる。端が butt の線は何も描かれず、tiny-skia は輪郭を作れないと警告するので足さない。
    let butt = matches!(op.paint, scene::Paint::Stroke { cap: Cap::Butt, .. });
    let mut builder = PathBuilder::new();
    for p in &op.paths {
        if !(butt && p.bounding_box().size() == Size::ZERO) {
            scene::push_skia(&mut builder, p);
        }
    }
    let Some(path) = builder.finish() else { return };
    let Some(shader) = shader(&op.brush) else {
        return;
    };
    let brush = Paint {
        shader,
        anti_alias: true,
        ..Default::default()
    };
    match &op.paint {
        scene::Paint::Fill { even_odd } => {
            let rule = if *even_odd {
                FillRule::EvenOdd
            } else {
                FillRule::Winding
            };
            target.fill_path(&path, &brush, rule, Transform::identity(), clip);
        }
        scene::Paint::Stroke {
            width,
            cap,
            join,
            dash,
        } => {
            if *width <= 0. {
                return;
            }
            let stroke = tiny_skia::Stroke {
                width: *width as f32,
                line_cap: match cap {
                    Cap::Butt => LineCap::Butt,
                    Cap::Round => LineCap::Round,
                    Cap::Square => LineCap::Square,
                },
                line_join: match join {
                    Join::Miter => LineJoin::Miter,
                    Join::Round => LineJoin::Round,
                    Join::Bevel => LineJoin::Bevel,
                },
                dash: dash.as_ref().and_then(|(lengths, offset)| {
                    let lengths = lengths.iter().map(|l| *l as f32).collect();
                    StrokeDash::new(lengths, *offset as f32)
                }),
                ..Default::default()
            };
            target.stroke_path(&path, &brush, &stroke, Transform::identity(), clip);
        }
    }
}

/// 塗る色。描けないグラデーション（大きさが 0 の形など）は `None`。
fn shader(brush: &Brush) -> Option<Shader<'static>> {
    let color = |c: &[f64; 4]| {
        let [r, g, b, a] = c.map(|c| (c.clamp(0., 1.) * 255.).round() as u8);
        Color::from_rgba8(r, g, b, a)
    };
    let (focus, start, end, stops, transform) = match brush {
        Brush::Solid(c) => return Some(Shader::SolidColor(color(c))),
        Brush::Gradient {
            focus,
            start,
            end,
            stops,
            transform,
        } => (focus, start, end, stops, transform),
    };
    let stops = (stops.iter())
        .map(|(at, c)| GradientStop::new(*at as f32, color(c)))
        .collect();
    let point = |p: &Point| tiny_skia::Point::from_xy(p.x as f32, p.y as f32);
    let [a, b, c, d, e, f] = transform.as_coeffs().map(|v| v as f32);
    let transform = Transform::from_row(a, b, c, d, e, f);
    let pad = SpreadMode::Pad;
    match focus {
        None => LinearGradient::new(point(start), point(end), stops, pad, transform),
        Some(focus) => {
            let radius = start.distance(*end) as f32;
            RadialGradient::new(
                point(focus),
                0.,
                point(start),
                radius,
                stops,
                pad,
                transform,
            )
        }
    }
}

/// 押した位置 `point`（合成の座標）にある、`cl` の付いた塗りか線を、手前から探す。
pub(crate) fn hit<'a>(
    assets: &'a HashMap<String, Vec<Layer>>,
    frame_rate: f64,
    layers: &'a [Layer],
    frame: f64,
    base: Affine,
    point: kurbo::Point,
) -> Option<String> {
    for (i, layer) in layers.iter().enumerate() {
        if layer.is_matte || !layer.visible(frame) {
            continue;
        }
        let m = base * world(layers, i, frame);
        let found = match &layer.kind {
            LayerKind::Shapes(items) => scene::group(items, frame, m, &[])
                .0
                .into_iter()
                .rev()
                .find(|op| op.class.is_some() && scene::contains(op, point))
                .and_then(|op| op.class),
            LayerKind::Precomp { id, stretch, remap } => assets.get(id).and_then(|children| {
                let inner = inner_frame(frame_rate, frame, layer.start, *stretch, remap.as_ref());
                hit(assets, frame_rate, children, inner, m, point)
            }),
        };
        if found.is_some() {
            return found;
        }
    }
    None
}
