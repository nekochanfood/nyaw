//! 層を tiny-skia で描く。層のマスクと型（トラックマット）による切り抜きは、1枚のマスクに掛け合わせて、描くときに渡す
//! （層ごとに別の画像へ描いて重ねるより速い）。別の画像に描くのは、型の層と、まとめて透ける層や、合成の種類、エフェクト、
//! スタイル、奥行きを持つ層だけ。

use std::collections::HashMap;

use kurbo::{Affine, BezPath, Point, Rect, Shape, Size};
use tiny_skia::{
    BlendMode, Color, FillRule, FilterQuality, GradientStop, LineCap, LineJoin, LinearGradient,
    Mask, MaskType, Paint, PathBuilder, Pattern, Pixmap, RadialGradient, Shader, SpreadMode,
    StrokeDash, Transform,
};

use crate::blend;
use crate::effect;
use crate::image::Picture;
use crate::matrix::{Matrix, Projection};
use crate::model::{Blend, Cap, Comp, Join, Layer, LayerKind, MaskMode};
use crate::pixels::Plane;
use crate::scene::{self, Brush, Node, Op, Scene};
use crate::style::{self, Style};
use crate::text::{Letter, Outline, Text};
use crate::value::Prop;

/// 1回の線で分ける破線の数の上限。分けきれない数を書いた素材でも、止まるようにする。
const MOST_DASHES: f64 = 100_000.;

/// シャッターの開いている間の設定。
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shutter {
    /// 開いている長さと、開き始め（どちらも1フレームを360度とした角度）。
    pub(crate) angle: f64,
    pub(crate) phase: f64,
    /// 開いている間に描く回数。
    pub(crate) samples: u32,
}

#[derive(Clone, Copy)]
pub(crate) struct Ctx<'a> {
    pub(crate) assets: &'a HashMap<String, Comp>,
    pub(crate) frame_rate: f64,
    pub(crate) shutter: Option<Shutter>,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl Ctx<'_> {
    fn canvas(&self) -> Option<Pixmap> {
        Pixmap::new(self.width, self.height)
    }
}

/// `comp` の層を奥から順に `target` へ描く。`base` は合成の座標から描く先の座標への変形、`clip` は親から受け継いだ切り抜き。
pub(crate) fn layers(
    ctx: &Ctx,
    comp: &Comp,
    frame: f64,
    base: Affine,
    target: &mut Pixmap,
    clip: Option<&Mask>,
) {
    let mut order: Vec<usize> = (0..comp.layers.len())
        .rev()
        .filter(|n| !comp.layers[*n].is_matte)
        .collect();
    // カメラで見る層は、並びではなく奥行きの順に描く（続いて並んでいるものどうしだけ）
    if let Some(view) = camera(comp, frame) {
        let depth = |n: &usize| {
            let at = comp.layers[*n].transform.anchor_at(frame);
            space(&comp.layers, *n, frame).then(view.world).apply(at)[2]
        };
        for run in order.chunk_by_mut(|a, b| comp.layers[*a].spatial && comp.layers[*b].spatial) {
            run.sort_by(|a, b| depth(a).total_cmp(&depth(b)));
        }
    }
    for n in order {
        layer(ctx, comp, n, frame, base, target, clip);
    }
}

/// カメラから見た座標への変形と、画面までの距離。
struct View {
    world: Matrix,
    depth: f64,
}

/// `frame` で使うカメラ（いちばん手前に並んでいるもの）。
fn camera(comp: &Comp, frame: f64) -> Option<View> {
    let (n, depth, watching) = comp.layers.iter().enumerate().find_map(|(n, l)| {
        let LayerKind::Camera { depth, watching } = &l.kind else {
            return None;
        };
        l.visible(frame)
            .then(|| (n, depth.scalar(frame), *watching))
    })?;
    let camera = &comp.layers[n];
    // カメラの親の変形は、逆向きに掛ける
    let parents = match camera.parent {
        Some(parent) => space(&comp.layers, parent, frame).inverse()?,
        None => Matrix::IDENTITY,
    };
    let (w, h) = comp.size;
    let world = parents
        .then(camera.transform.view(frame, watching))
        .translate([w / 2., h / 2., depth]);
    (depth > 0.).then_some(View { world, depth })
}

/// `i` 番目の層の座標から、合成の座標への変形（親の変形を含む）。
fn world(layers: &[Layer], i: usize, frame: f64) -> Affine {
    let chain = || std::iter::successors(Some(i), |n| layers[*n].parent);
    if chain().any(|n| layers[n].transform.deep()) {
        return space(layers, i, frame).flat();
    }
    chain().fold(Affine::IDENTITY, |m, n| {
        layers[n].transform.matrix(frame) * m
    })
}

/// [`world`] に、奥行きを加えたもの。
fn space(layers: &[Layer], i: usize, frame: f64) -> Matrix {
    std::iter::successors(Some(i), |n| layers[*n].parent).fold(Matrix::IDENTITY, |m, n| {
        m.then(layers[n].transform.space(frame))
    })
}

/// 「変形」のエフェクトを合わせた変形と、不透明度。
fn local(layer: &Layer, frame: f64) -> (Affine, f64) {
    (layer.effects.iter())
        .filter_map(|e| e.transform(frame))
        .fold((Affine::IDENTITY, 1.), |(m, o), (next, opacity)| {
            (next * m, o * opacity)
        })
}

/// `i` 番目の層を、マスク、型、不透明度を掛けて描く。
fn layer(
    ctx: &Ctx,
    comp: &Comp,
    i: usize,
    frame: f64,
    base: Affine,
    target: &mut Pixmap,
    clip: Option<&Mask>,
) {
    if comp.layers[i].visible(frame) {
        shown(ctx, comp, i, frame, base, target, clip);
    }
}

/// [`layer`] のうち、表示されるとわかった後の部分。
fn shown(
    ctx: &Ctx,
    comp: &Comp,
    i: usize,
    frame: f64,
    base: Affine,
    target: &mut Pixmap,
    clip: Option<&Mask>,
) {
    let this = &comp.layers[i];
    if this.blank() {
        return;
    }
    let (own, faded) = local(this, frame);
    let opacity = this.transform.opacity(frame) * faded;
    if opacity <= 0. {
        return;
    }
    let deep = if this.spatial {
        camera(comp, frame)
    } else {
        None
    };
    let blurred = this.motion_blur && ctx.shutter.is_some();
    let plain = deep.is_none()
        && !blurred
        && this.styles.is_empty()
        && this.effects.iter().all(|e| e.transform(frame).is_some());
    let m = base * world(&comp.layers, i, frame) * own;
    let mut cut = match plain {
        true => combine(masks(ctx, this, frame, m), clip),
        false => clip.cloned(),
    };
    if let Some((kind, source)) = this.matte {
        let Some(mut alpha) = ctx.canvas() else {
            return;
        };
        if comp.layers[source].visible(frame) || kind.hidden && comp.layers[source].within(frame) {
            shown(ctx, comp, source, frame, base, &mut alpha, None);
        }
        let from = match kind.luma {
            true => MaskType::Luminance,
            false => MaskType::Alpha,
        };
        let mut mask = Mask::from_pixmap(alpha.as_ref(), from);
        if kind.inverted {
            mask.invert();
        }
        cut = combine(Some(mask), cut.as_ref());
    }
    if plain {
        if opacity >= 1. && this.blend == Blend::NORMAL {
            return draw(ctx, this, frame, m, target, cut.as_ref());
        }
        // 中の形の重なりが透けないよう、層をまとめて描いてから重ねる
        let Some(mut flat) = ctx.canvas() else {
            return;
        };
        draw(ctx, this, frame, m, &mut flat, None);
        return blend::draw(target, &flat, (0, 0), opacity, this.blend, cut.as_ref());
    }
    let pieces = match deep {
        Some(view) => projected(ctx, comp, i, frame, base, &view),
        None => {
            let place = |t: f64| base * world(&comp.layers, i, t) * local(this, t).0;
            isolated(ctx, comp, i, frame, base, &place)
        }
    };
    for piece in pieces {
        let Piece { pixels, at, blend } = &piece;
        blend::draw(target, pixels, *at, opacity, *blend, cut.as_ref());
    }
}

/// 別の画像に描いた層か、層に付く影など。
struct Piece {
    pixels: Pixmap,
    /// 描く先での、左上の位置。
    at: (i32, i32),
    blend: Blend,
}

/// 層を別の画像に描き、エフェクト、マスク、スタイルを掛ける。`place` は、層の座標から描く先の座標への、時刻ごとの変形。
/// 戻り値は奥から手前の順で、最後が層になる。画像は、描かれる範囲だけの大きさにする。
fn isolated(
    ctx: &Ctx,
    comp: &Comp,
    i: usize,
    frame: f64,
    base: Affine,
    place: &dyn Fn(f64) -> Affine,
) -> Vec<Piece> {
    let this = &comp.layers[i];
    let times = moments(ctx, this, frame);
    // 描く先の外にある内容も、にじんで入ってくるので、その分だけ広く描く。スタイルの長さは、合成の座標で書かれている
    let screen = Rect::new(0., 0., f64::from(ctx.width), f64::from(ctx.height));
    let most = screen.width().max(screen.height());
    let size = this.size.unwrap_or(comp.size);
    let spread = effects_spread(this, frame, size) * scene::scale(place(frame))
        + styles_spread(this, frame) * scene::scale(base);
    let spread = spread.ceil().clamp(0., most) + 1.;
    let mut area = screen.inflate(spread, spread);
    let own = extents(this, &times, place);
    if let Some(own) = own {
        area = area.intersect(own.inflate(spread, spread).expand());
    }
    let wide = Ctx {
        width: area.width() as u32,
        height: area.height() as u32,
        ..*ctx
    };
    let shift = Affine::translate(-area.origin().to_vec2());
    let shots =
        (times.iter()).filter_map(|t| shot(&wide, comp, i, *t, shift * place(*t), shift * base));
    let Some(mut whole) = average(shots) else {
        return Vec::new();
    };
    // 層の範囲に合わせるスタイルのために、描く先の外へ続く層は、小さく描いて範囲を調べる
    let cut = own.filter(|own| area.intersect(*own) != *own);
    let measured = (cut.filter(|_| this.styles.iter().any(Style::fits_layer))).and_then(|own| {
        const SMALL: f64 = 256.;
        let shrink = (SMALL / own.width().max(own.height())).min(1.);
        let small = Ctx {
            width: (own.width() * shrink).ceil() as u32 + 2,
            height: (own.height() * shrink).ceil() as u32 + 2,
            ..*ctx
        };
        let onto = Affine::translate((1., 1.))
            * Affine::scale(shrink)
            * Affine::translate(-own.origin().to_vec2());
        let pixels = shot(&small, comp, i, frame, onto * place(frame), onto * base)?;
        let drawn = Plane::new(&pixels).drawn()?;
        Some((shift * onto.inverse()).transform_rect_bbox(drawn))
    });
    let spot = style::Place {
        frame,
        transform: shift * base,
        whole: measured,
    };
    let at = (area.x0 as i32, area.y0 as i32);
    let mut pieces: Vec<Piece> = (this.styles.iter())
        .filter_map(|s| s.apply(&mut whole, &spot))
        .map(|(pixels, blend)| Piece { pixels, at, blend })
        .collect();
    // 縁取りなどは、層とまとめてから透けさせる（別々に透けさせると、重なった縁が濃くなる）
    while this.blend == Blend::NORMAL
        && let Some(under) = pieces.pop_if(|p| p.blend == Blend::NORMAL)
    {
        let top = std::mem::replace(&mut whole, under.pixels);
        blend::draw(&mut whole, &top, (0, 0), 1., Blend::NORMAL, None);
    }
    pieces.push(Piece {
        pixels: whole,
        at,
        blend: this.blend,
    });
    pieces
}

/// 描く時刻。シャッターが開いている間は、何度も描いて平均する。
fn moments(ctx: &Ctx, layer: &Layer, frame: f64) -> Vec<f64> {
    let Some(shutter) = ctx.shutter.filter(|_| layer.motion_blur) else {
        return vec![frame];
    };
    (0..shutter.samples)
        .map(|n| {
            let open = (f64::from(n) + 0.5) / f64::from(shutter.samples);
            frame + (shutter.phase + shutter.angle * open) / 360.
        })
        .collect()
}

/// 層を描き、エフェクトとマスクを掛けた画像。`m` は層の座標から、`base` は合成の座標から、描く先の座標への変形。
fn shot(ctx: &Ctx, comp: &Comp, i: usize, frame: f64, m: Affine, base: Affine) -> Option<Pixmap> {
    let this = &comp.layers[i];
    let mut pixmap = ctx.canvas()?;
    draw(ctx, this, frame, m, &mut pixmap, None);
    let spot = effect::Place {
        frame,
        time: frame / ctx.frame_rate,
        transform: m,
        size: this.size.unwrap_or(comp.size),
        masks: &this.masks,
        // ponytail: カメラで見る層では、参照する層を遠近なしで重ねる。組み合わせた素材が出たら、写像を渡す
        placed: &|n| {
            let mut out = ctx.canvas()?;
            if comp.layers[n].within(frame) {
                shown(ctx, comp, n, frame, base, &mut out, None);
            }
            Some(out)
        },
        content: &|n, fit| {
            let mut out = ctx.canvas()?;
            let source = &comp.layers[n];
            let m = fit(source.size.unwrap_or(comp.size));
            draw(ctx, source, frame, m, &mut out, None);
            Some(out)
        },
    };
    for effect in &this.effects {
        effect.apply(&mut pixmap, &spot);
    }
    if !this.effects.iter().any(|e| e.drops_masks(frame))
        && let Some(mask) = masks(ctx, this, frame, m)
    {
        pixmap.apply_mask(&mask);
    }
    Some(pixmap)
}

/// `times` のどれかで、エフェクトを掛ける前の内容が描かれる範囲。`place` は時刻ごとの変形。
fn extents(layer: &Layer, times: &[f64], place: &dyn Fn(f64) -> Affine) -> Option<Rect> {
    let all: Option<Vec<Rect>> = times.iter().map(|t| extent(layer, *t, place(*t))).collect();
    all?.into_iter().reduce(|a, b| a.union(b))
}

/// エフェクトを掛ける前の内容が描かれる範囲。`m` は層の座標から描く先の座標への変形。決められなければ `None`。
fn extent(layer: &Layer, frame: f64, m: Affine) -> Option<Rect> {
    // マスクの線を描くエフェクトは、内容の外にも描く
    if layer.effects.iter().any(|e| e.draws_masks()) {
        return None;
    }
    match (&layer.kind, layer.size) {
        (_, Some((w, h))) => Some(m.transform_rect_bbox(Rect::new(0., 0., w, h))),
        (LayerKind::Shapes(items), None) => {
            let scene = scene::build(items, frame, m);
            Some(bounds(&scene.nodes, &scene.paths).unwrap_or(Rect::ZERO))
        }
        (LayerKind::Text(text), None) => {
            let mut all: Option<Rect> = None;
            for letter in text.letters(frame, &layer.masks) {
                if matches!(letter.outline, Outline::Comp(_)) {
                    return None;
                }
                let place = m * letter.place;
                let scene = glyph_scene(&letter, frame, place, place * Affine::scale(letter.scale));
                let soft = 3. * letter.blur * scene::scale(place);
                if let Some(own) = bounds(&scene.nodes, &scene.paths) {
                    let own = own.inflate(soft, soft);
                    all = Some(all.map_or(own, |all| all.union(own)));
                }
            }
            Some(all.unwrap_or(Rect::ZERO))
        }
        _ => None,
    }
}

fn effects_spread(layer: &Layer, frame: f64, size: (f64, f64)) -> f64 {
    (layer.effects.iter()).map(|e| e.spread(frame, size)).sum()
}

fn styles_spread(layer: &Layer, frame: f64) -> f64 {
    layer.styles.iter().map(|s| s.spread(frame)).sum()
}

/// 画像の平均。
fn average(mut shots: impl Iterator<Item = Pixmap>) -> Option<Pixmap> {
    let mut out = shots.next()?;
    let Some(second) = shots.next() else {
        return Some(out);
    };
    let (mut sum, mut count) = (Plane::new(&out), 1.);
    for shot in std::iter::once(second).chain(shots) {
        for (a, b) in sum.data.iter_mut().zip(Plane::new(&shot).data) {
            (0..4).for_each(|k| a[k] += b[k]);
        }
        count += 1.;
    }
    for c in &mut sum.data {
        *c = c.map(|v| v / count);
    }
    sum.write(&mut out);
    Some(out)
}

/// カメラで見た層。平らな画像に描いてから、遠近を付けて写す。
fn projected(
    ctx: &Ctx,
    comp: &Comp,
    i: usize,
    frame: f64,
    base: Affine,
    view: &View,
) -> Vec<Piece> {
    let this = &comp.layers[i];
    let (w, h) = comp.size;
    let through = |t: f64| {
        let world = space(&comp.layers, i, t).then(view.world);
        Projection::new(&world, view.depth, Point::new(w / 2., h / 2.)).then(base)
    };
    let projection = through(frame);
    let Some(back) = projection.inverse() else {
        return Vec::new();
    };
    // 画面に映る範囲を、層の座標で求める。視点の後ろまで続く面は、合成の4倍の広さまでで打ち切る
    const GRID: u32 = 16;
    let far = 4. * w.max(h).max(1.);
    let limit = Rect::new(-far, -far, far, far);
    let mut seen: Option<Rect> = None;
    for n in 0..(GRID + 1) * (GRID + 1) {
        let at = |k: u32, size: u32| f64::from(k) / f64::from(GRID) * f64::from(size);
        let (x, y) = (
            at(n % (GRID + 1), ctx.width),
            at(n / (GRID + 1), ctx.height),
        );
        if let Some(p) = back.apply(x, y) {
            let p = Rect::from_points(p, p).intersect(limit);
            let p = Rect::from_points(p.origin(), p.origin());
            seen = Some(seen.map_or(p, |s| s.union(p)));
        }
    }
    let Some(mut seen) = seen else {
        return Vec::new();
    };
    // 動いている間のぶれは、平らな画像の上での動きとして描く
    let own = |t: f64| local(this, t).0;
    let center = extent(this, frame, own(frame)).map_or(seen.center(), |r| r.center());
    let drift = |t: f64| {
        let a = through(t);
        let moved = |x: f64, y: f64| {
            let p = a.apply(center.x + x, center.y + y)?;
            back.apply(p.x, p.y)
        };
        let (o, x, y) = (moved(0., 0.)?, moved(1., 0.)?, moved(0., 1.)?);
        let m = Affine::new([x.x - o.x, x.y - o.y, y.x - o.x, y.y - o.y, o.x, o.y]);
        Some(m * Affine::translate(-center.to_vec2()))
    };
    let moved = |t: f64| match t == frame {
        true => own(t),
        false => drift(t).unwrap_or(Affine::IDENTITY) * own(t),
    };
    if let Some(all) = extents(this, &moments(ctx, this, frame), &moved) {
        let size = this.size.unwrap_or(comp.size);
        let spread = effects_spread(this, frame, size) + styles_spread(this, frame) + 1.;
        seen = seen.intersect(all.inflate(spread, spread));
    }
    if seen.width() <= 0. || seen.height() <= 0. {
        return Vec::new();
    }
    // 画面の2倍の細かさで描き、縮めながら写す
    let near = |p: Point| {
        let (a, b, c) = (
            projection.apply(p.x, p.y)?,
            projection.apply(p.x + 1., p.y)?,
            projection.apply(p.x, p.y + 1.)?,
        );
        Some(a.distance(b).max(a.distance(c)))
    };
    let corners = [
        seen.center(),
        Point::new(seen.x0, seen.y0),
        Point::new(seen.x1, seen.y0),
        Point::new(seen.x0, seen.y1),
        Point::new(seen.x1, seen.y1),
    ];
    let finest = corners.into_iter().filter_map(near).fold(0., f64::max);
    let (most_x, most_y) = (f64::from(ctx.width) * 3., f64::from(ctx.height) * 3.);
    let fine = (2. * finest)
        .min(most_x / seen.width())
        .min(most_y / seen.height());
    if fine <= 0. {
        return Vec::new();
    }
    let flat = Ctx {
        width: (seen.width() * fine).ceil() as u32 + 2,
        height: (seen.height() * fine).ceil() as u32 + 2,
        ..*ctx
    };
    let onto = Affine::translate((1., 1.))
        * Affine::scale(fine)
        * Affine::translate(-seen.origin().to_vec2());
    // 描く先での範囲。視点の後ろまで続く面なら、描く先の全体にする
    let screen = Rect::new(0., 0., f64::from(ctx.width), f64::from(ctx.height));
    let edges = corners.map(|p| projection.apply(p.x, p.y));
    let area = match edges.into_iter().collect::<Option<Vec<Point>>>() {
        Some(edges) => (edges.into_iter().map(|p| Rect::from_points(p, p)))
            .reduce(|a, b| a.union(b))
            .map_or(screen, |r| r.inflate(1., 1.).expand().intersect(screen)),
        None => screen,
    };
    let place = |t: f64| onto * moved(t);
    let mut pieces = isolated(&flat, comp, i, frame, onto, &place);
    for piece in &mut pieces {
        let source = Plane::new(&piece.pixels);
        let corner = Affine::translate((-f64::from(piece.at.0), -f64::from(piece.at.1)));
        let onto = corner * onto;
        let Some(mut out) = Pixmap::new(area.width() as u32, area.height() as u32) else {
            return Vec::new();
        };
        let mut plane = Plane::new(&out);
        plane.warp(|_, p| {
            let mut sum = [0.; 4];
            for (dx, dy) in [(-0.25, -0.25), (0.25, -0.25), (-0.25, 0.25), (0.25, 0.25)] {
                if let Some(at) = back.apply(area.x0 + p.x + dx, area.y0 + p.y + dy) {
                    let c = source.sample(onto * at);
                    (0..4).for_each(|k| sum[k] += c[k] / 4.);
                }
            }
            sum
        });
        plane.write(&mut out);
        (piece.pixels, piece.at) = (out, (area.x0 as i32, area.y0 as i32));
    }
    pieces
}

/// 閉じたパスで塗ったマスク。
fn filled(ctx: &Ctx, path: &BezPath) -> Option<Mask> {
    let mut mask = Mask::new(ctx.width, ctx.height)?;
    fill(&mut mask, path);
    Some(mask)
}

/// `transform` で動かしたパスを塗れるか。幅か高さが0の形（拡大率が0の部品など）は、tiny-skia が何も描かずに警告を出すので、
/// 塗る前に除く。しきい値は tiny-skia と同じ。
fn has_area(path: &tiny_skia::Path, transform: Transform) -> bool {
    const NEARLY_ZERO: f32 = 1. / 4096.;
    (path.bounds().transform(transform))
        .is_some_and(|b| b.width() > NEARLY_ZERO && b.height() > NEARLY_ZERO)
}

fn fill(mask: &mut Mask, path: &BezPath) {
    let mut builder = PathBuilder::new();
    scene::push_skia(&mut builder, path);
    if let Some(path) = builder
        .finish()
        .filter(|p| has_area(p, Transform::identity()))
    {
        mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
    }
}

/// 層のマスク。`m` は層の座標から描く先の座標への変形。マスクがなければ `None`。
fn masks(ctx: &Ctx, layer: &Layer, frame: f64, m: Affine) -> Option<Mask> {
    let mut used = (layer.masks.iter()).filter(|m| m.mode != MaskMode::None);
    let first = used.next()?;
    let mut total = Mask::new(ctx.width, ctx.height)?;
    // 引く、重なりだけを残すなどのマスクで始まるときは、層の全体から始める
    if matches!(
        first.mode,
        MaskMode::Subtract | MaskMode::Intersect | MaskMode::Darken
    ) {
        total.invert();
    }
    for shape in std::iter::once(first).chain(used) {
        let outline = shape.path.at(frame);
        // 閉じていない線は、範囲を持たない
        let path = match outline.closed {
            true => m * outline.to_bez(),
            false => BezPath::new(),
        };
        let opacity = (shape.opacity.scalar(frame) / 100.).clamp(0., 1.);
        let grow = shape.expansion.scalar(frame) * scene::scale(m);
        if shape.mode == MaskMode::Add && !shape.inverted && opacity >= 1. && grow == 0. {
            fill(&mut total, &path);
            continue;
        }
        let mut part = filled(ctx, &path)?;
        if grow != 0. {
            let band = scene::widen(&path, 2. * grow.abs(), Cap::Butt, Join::Miter, 4.);
            let band = filled(ctx, &band)?;
            for (a, b) in part.data_mut().iter_mut().zip(band.data()) {
                *a = if grow > 0. {
                    (*a).max(*b)
                } else {
                    (*a).min(255 - b)
                };
            }
        }
        if shape.inverted {
            part.invert();
        }
        let share = (opacity * 255.).round() as u8;
        for (a, b) in total.data_mut().iter_mut().zip(part.data()) {
            let b = times(*b, share);
            *a = match shape.mode {
                MaskMode::Add => 255 - times(255 - *a, 255 - b),
                MaskMode::Subtract => times(*a, 255 - b),
                MaskMode::Intersect => times(*a, b),
                MaskMode::Lighten => (*a).max(b),
                MaskMode::Darken => (*a).min(b),
                MaskMode::Difference => a.abs_diff(b),
                MaskMode::None => *a,
            };
        }
    }
    Some(total)
}

/// 0〜255を0〜1とみなした積。
fn times(a: u8, b: u8) -> u8 {
    ((u16::from(a) * u16::from(b) + 127) / 255) as u8
}

/// 2つの切り抜きを掛け合わせる（両方に入る範囲だけを残す）。
fn combine(a: Option<Mask>, b: Option<&Mask>) -> Option<Mask> {
    match (a, b) {
        (Some(mut a), Some(b)) => {
            for (x, y) in a.data_mut().iter_mut().zip(b.data()) {
                *x = times(*x, *y);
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

/// 層の内容を、切り抜き `clip` を掛けて描く。`m` は層の座標から描く先の座標への変形。
fn draw(ctx: &Ctx, layer: &Layer, frame: f64, m: Affine, target: &mut Pixmap, clip: Option<&Mask>) {
    match &layer.kind {
        LayerKind::Shapes(items) => {
            let scene = scene::build(items, frame, m);
            nodes(&scene.nodes, &scene.paths, (0, 0), target, clip);
        }
        LayerKind::Precomp { id, stretch, remap } => {
            let Some(children) = ctx.assets.get(id) else {
                return;
            };
            let inner = inner_frame(ctx.frame_rate, frame, layer.start, *stretch, remap.as_ref());
            // プリコンポの範囲で切り抜く。描く先を覆っていれば、切り抜かなくても同じになる
            let edge = layer.size.map(|(w, h)| Rect::new(0., 0., w, h));
            let edge = edge.filter(|edge| !covers(*edge, m, ctx));
            let cut = edge.and_then(|edge| combine(filled(ctx, &(m * edge.to_path(0.1))), clip));
            layers(ctx, children, inner, m, target, cut.as_ref().or(clip));
        }
        LayerKind::Image(picture) => picture_at(picture, m, target, clip),
        LayerKind::Text(text) => letters(ctx, text, layer, frame, m, target, clip),
        LayerKind::Camera { .. } => {}
    }
}

/// 変形した矩形が、描く先の全体を覆う。
fn covers(edge: Rect, m: Affine, ctx: &Ctx) -> bool {
    if m.determinant() == 0. {
        return false;
    }
    let back = m.inverse();
    let (w, h) = (f64::from(ctx.width), f64::from(ctx.height));
    // 割り切れない拡大率の誤差は、ピクセルの1/100まで許す
    let edge = edge.inflate(0.01 / scene::scale(m), 0.01 / scene::scale(m));
    [(0., 0.), (w, 0.), (0., h), (w, h)]
        .iter()
        .all(|(x, y)| edge.contains(back * Point::new(*x, *y)))
}

/// 画像を、素材の大きさの範囲に描く。
fn picture_at(picture: &Picture, m: Affine, target: &mut Pixmap, clip: Option<&Mask>) {
    let size = picture.size;
    let (w, h) = (
        f64::from(picture.pixels.width()),
        f64::from(picture.pixels.height()),
    );
    let cover = (size.width / w).max(size.height / h);
    let mut fit =
        m * Affine::translate((
            (size.width - w * cover) / 2.,
            (size.height - h * cover) / 2.,
        )) * Affine::scale(cover);
    // 半分より小さく縮めるときは、先にピクセルを平均しておく（飛び飛びのピクセルを拾わないように）
    let every = (1. / scene::scale(fit).max(1e-3)).floor().min(w.min(h)) as u32;
    let small = (every > 1).then(|| picture.shrunk(every)).flatten();
    if small.is_some() {
        fit *= Affine::scale(every.into());
    }
    let pixels = small.as_deref().unwrap_or(&picture.pixels);
    let paint = Paint {
        shader: Pattern::new(
            pixels.as_ref(),
            SpreadMode::Pad,
            FilterQuality::Bilinear,
            1.,
            skia(fit),
        ),
        anti_alias: true,
        ..Default::default()
    };
    let mut builder = PathBuilder::new();
    let edge = Rect::from_origin_size(Point::ZERO, size).to_path(0.1);
    scene::push_skia(&mut builder, &(m * edge));
    if let Some(path) = builder
        .finish()
        .filter(|p| has_area(p, Transform::identity()))
    {
        target.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            clip,
        );
    }
}

/// 文字を1つずつ描く。
fn letters(
    ctx: &Ctx,
    text: &Text,
    layer: &Layer,
    frame: f64,
    m: Affine,
    target: &mut Pixmap,
    clip: Option<&Mask>,
) {
    for letter in text.letters(frame, &layer.masks) {
        let place = m * letter.place;
        let glyph = place * Affine::scale(letter.scale);
        if let Outline::Comp(comp) = &letter.outline {
            let Some(children) = ctx.assets.get(&comp.id) else {
                continue;
            };
            let glyph = glyph * comp.transform.matrix(frame);
            let inner = (frame - comp.start) / comp.stretch;
            if letter.opacity >= 1. {
                layers(ctx, children, inner, glyph, target, clip);
            } else if let Some(mut flat) = ctx.canvas() {
                layers(ctx, children, inner, glyph, &mut flat, None);
                blend::draw(target, &flat, (0, 0), letter.opacity, Blend::NORMAL, clip);
            }
            continue;
        }
        let scene = glyph_scene(&letter, frame, place, glyph);
        nodes(&scene.nodes, &scene.paths, (0, 0), target, clip);
    }
}

/// 1文字の塗りと線。
pub(crate) fn glyph_scene(letter: &Letter, frame: f64, place: Affine, glyph: Affine) -> Scene {
    let mut scene = match &letter.outline {
        Outline::Items(items) => scene::build(items, frame, glyph),
        Outline::Path(path) => Scene {
            paths: vec![glyph * path.clone()],
            nodes: Vec::new(),
            open: vec![0],
        },
        Outline::Comp(_) => Scene::default(),
    };
    let op = |color, paint| {
        Node::Paint(Op {
            paths: scene.open.clone(),
            paint,
            brush: Brush::Solid(color),
            transform: place,
            blend: Blend::NORMAL,
            class: None,
        })
    };
    let fill = letter
        .fill
        .map(|c| op(c, scene::Paint::Fill { even_odd: false }));
    let stroke = letter.stroke.map(|(c, width)| {
        let paint = scene::Paint::Stroke {
            width,
            cap: Cap::Butt,
            join: Join::Round,
            miter: 4.,
            dash: None,
        };
        op(c, paint)
    });
    let mut own: Vec<Node> = fill.into_iter().chain(stroke).collect();
    if !letter.stroke_over {
        own.reverse();
    }
    scene.nodes.extend(own);
    if letter.opacity < 1. || letter.blur > 0. {
        scene.nodes = vec![Node::Group {
            nodes: scene.nodes,
            opacity: letter.opacity,
            blend: Blend::NORMAL,
            blur: letter.blur * scene::scale(place),
        }];
    }
    scene
}

/// `list` を奥から順に描く。`origin` は、`target` の左上の、描く先の座標での位置。
fn nodes(
    list: &[Node],
    paths: &[BezPath],
    origin: (i32, i32),
    target: &mut Pixmap,
    clip: Option<&Mask>,
) {
    for node in list {
        match node {
            Node::Paint(op) if !blend::by_formula(op.blend) => {
                paint_at(op, paths, origin, target, clip);
            }
            // tiny-skia に任せられない重ね方は、別の画像に描いてから重ねる
            Node::Paint(op) => {
                let blend = op.blend;
                let op = Op {
                    blend: Blend::NORMAL,
                    ..op.clone()
                };
                let node = [Node::Paint(op)];
                together(&node, paths, origin, target, clip, 1., blend, 0.);
            }
            Node::Group {
                nodes,
                opacity,
                blend,
                blur,
            } => together(nodes, paths, origin, target, clip, *opacity, *blend, *blur),
        }
    }
}

/// `list` が描かれる範囲。何も描かなければ `None`。
fn bounds(list: &[Node], paths: &[BezPath]) -> Option<Rect> {
    let mut ops = Vec::new();
    Node::ops(list, &mut ops);
    ops.into_iter()
        .flat_map(|op| {
            let reach = match op.paint {
                scene::Paint::Fill { .. } => 0.,
                // 角の先は、太さの半分に限界の比を掛けた所まで伸びる
                scene::Paint::Stroke { width, miter, .. } => {
                    let [a, b, c, d, ..] = op.transform.as_coeffs();
                    width * a.hypot(b).max(c.hypot(d)) / 2. * miter.max(1.5)
                }
            };
            (op.paths.iter().map(|n| &paths[*n]))
                .filter(|p| !p.elements().is_empty())
                .map(move |p| p.bounding_box().inflate(reach, reach))
        })
        .reduce(|a, b| a.union(b))
}

/// `list` を別の画像に描き、ぼかし、不透明度、重ね方をまとめて掛ける。画像は、描かれる範囲だけの大きさにする。
#[allow(clippy::too_many_arguments)]
fn together(
    list: &[Node],
    paths: &[BezPath],
    origin: (i32, i32),
    target: &mut Pixmap,
    clip: Option<&Mask>,
    opacity: f64,
    blend: Blend,
    blur: f64,
) {
    let blur = blur.min(f64::from(target.width().max(target.height())));
    let soft = blur * 3. + 1.;
    let screen = Rect::from_origin_size(
        (f64::from(origin.0), f64::from(origin.1)),
        (f64::from(target.width()), f64::from(target.height())),
    );
    let Some(bounds) = bounds(list, paths) else {
        return;
    };
    let seen = bounds
        .inflate(soft, soft)
        .intersect(screen.inflate(soft, soft))
        .expand();
    let (width, height) = (seen.width() as u32, seen.height() as u32);
    let Some(mut flat) = Pixmap::new(width, height) else {
        return;
    };
    let at = (seen.x0 as i32, seen.y0 as i32);
    nodes(list, paths, at, &mut flat, None);
    if blur > 0. {
        let mut plane = Plane::new(&flat);
        plane.blur((blur, 0.).into(), (0., blur).into());
        plane.write(&mut flat);
    }
    let at = (at.0 - origin.0, at.1 - origin.1);
    blend::draw(target, &flat, at, opacity, blend, clip);
}

pub(crate) fn paint(op: &Op, paths: &[BezPath], target: &mut Pixmap, clip: Option<&Mask>) {
    paint_at(op, paths, (0, 0), target, clip);
}

fn paint_at(
    op: &Op,
    paths: &[BezPath],
    origin: (i32, i32),
    target: &mut Pixmap,
    clip: Option<&Mask>,
) {
    if op.brush.invisible() || op.paths.is_empty() {
        return;
    }
    // 縦横で違う拡大率や歪みのある線は、太さも同じように変わるので、変形する前の座標で太らせる
    let bent = matches!(op.paint, scene::Paint::Stroke { .. }) && !even(op.transform);
    if bent && op.transform.determinant() == 0. {
        return;
    }
    let back = if bent {
        op.transform.inverse()
    } else {
        Affine::IDENTITY
    };
    // 拡大率が0の部品は、全部の点が重なる。端が butt の線は何も描かれず、tiny-skia は輪郭を作れないと警告するので足さない。
    let butt = matches!(op.paint, scene::Paint::Stroke { cap: Cap::Butt, .. });
    let mut builder = PathBuilder::new();
    for p in op.paths.iter().map(|n| &paths[*n]) {
        if butt && p.bounding_box().size() == Size::ZERO {
            continue;
        }
        if bent {
            scene::push_skia(&mut builder, &(back * p.clone()));
        } else {
            scene::push_skia(&mut builder, p);
        }
    }
    let Some(path) = builder.finish() else { return };
    let inner = if bent { Affine::IDENTITY } else { op.transform };
    let Some(shader) = shader(&op.brush, inner) else {
        return;
    };
    let brush = Paint {
        shader,
        anti_alias: true,
        blend_mode: match op.blend {
            Blend::Mode(mode) => mode,
            Blend::HardMix => BlendMode::SourceOver,
        },
        ..Default::default()
    };
    let shift = Transform::from_translate(-origin.0 as f32, -origin.1 as f32);
    match &op.paint {
        scene::Paint::Fill { even_odd } => {
            let rule = if *even_odd {
                FillRule::EvenOdd
            } else {
                FillRule::Winding
            };
            if has_area(&path, shift) {
                target.fill_path(&path, &brush, rule, shift, clip);
            }
        }
        scene::Paint::Stroke {
            width,
            cap,
            join,
            miter,
            dash,
        } => {
            let grown = if bent { 1. } else { scene::scale(op.transform) };
            let width = width * grown;
            if width <= 0. {
                return;
            }
            let stroke = tiny_skia::Stroke {
                width: width as f32,
                miter_limit: miter.max(1.) as f32,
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
                    // 細かすぎる破線は、実線と判別が付かず、分けきれない
                    let turn: f64 = lengths.iter().sum::<f64>() * grown;
                    let long: f64 = (op.paths.iter()).map(|n| paths[*n].perimeter(1.)).sum();
                    if long / turn > MOST_DASHES {
                        return None;
                    }
                    let lengths = lengths.iter().map(|l| (l * grown) as f32).collect();
                    StrokeDash::new(lengths, (offset * grown) as f32)
                }),
            };
            let place = if bent {
                shift.pre_concat(skia(op.transform))
            } else {
                shift
            };
            target.stroke_path(&path, &brush, &stroke, place, clip);
        }
    }
}

/// 円を円に写す変形（拡大率が縦横で同じで、歪みがない）。大きさをピクセルに丸めたときの、1%ほどの比のずれは同じとみなす。
fn even(m: Affine) -> bool {
    const SLACK: f64 = 0.02;
    let [a, b, c, d, ..] = m.as_coeffs();
    let (x, y) = (a * a + b * b, c * c + d * d);
    (x - y).abs() <= SLACK * x.max(y) && (a * c + b * d).abs() <= SLACK * x.max(y)
}

fn skia(m: Affine) -> Transform {
    let [a, b, c, d, e, f] = m.as_coeffs().map(|v| v as f32);
    Transform::from_row(a, b, c, d, e, f)
}

/// 塗る色。`transform` は、グラデーションの点の座標から描く先の座標への変形。描けないグラデーション（大きさが0の形など）は
/// `None`。
fn shader(brush: &Brush, transform: Affine) -> Option<Shader<'static>> {
    let color = |c: &[f64; 4]| {
        let [r, g, b, a] = c.map(|c| (c.clamp(0., 1.) * 255.).round() as u8);
        Color::from_rgba8(r, g, b, a)
    };
    let (focus, start, end, stops) = match brush {
        Brush::Solid(c) => return Some(Shader::SolidColor(color(c))),
        Brush::Gradient {
            focus,
            start,
            end,
            stops,
        } => (focus, start, end, stops),
    };
    let stops = (stops.iter())
        .map(|(at, c)| GradientStop::new(*at as f32, color(c)))
        .collect();
    let point = |p: &Point| tiny_skia::Point::from_xy(p.x as f32, p.y as f32);
    let (transform, pad) = (skia(transform), SpreadMode::Pad);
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
pub(crate) fn hit(
    assets: &HashMap<String, Comp>,
    frame_rate: f64,
    comp: &Comp,
    frame: f64,
    base: Affine,
    point: Point,
) -> Option<String> {
    for (i, layer) in comp.layers.iter().enumerate() {
        if layer.is_matte || !layer.visible(frame) {
            continue;
        }
        let m = base * world(&comp.layers, i, frame) * local(layer, frame).0;
        let found = match &layer.kind {
            LayerKind::Shapes(items) => {
                let scene = scene::build(items, frame, m);
                let mut ops = Vec::new();
                Node::ops(&scene.nodes, &mut ops);
                (ops.into_iter().rev())
                    .find(|op| op.class.is_some() && scene::contains(&scene, op, point))
                    .and_then(|op| op.class.clone())
            }
            LayerKind::Precomp { id, stretch, remap } => assets.get(id).and_then(|children| {
                let inner = inner_frame(frame_rate, frame, layer.start, *stretch, remap.as_ref());
                hit(assets, frame_rate, children, inner, m, point)
            }),
            LayerKind::Image(_) | LayerKind::Text(_) | LayerKind::Camera { .. } => None,
        };
        if found.is_some() {
            return found;
        }
    }
    None
}
