//! 色の重ね方の式。tiny-skia にない重ね方と、層のスタイルの中の重ね方に使う。

use tiny_skia::{BlendMode, Mask, Pixmap, PixmapPaint, Transform};

use crate::model::Blend;
use crate::pixels::{Plane, pack};

/// 色 `b`（下）に色 `s`（上）を重ねた色。どちらも乗算していない。
pub(crate) fn mix(blend: Blend, b: [f32; 3], s: [f32; 3]) -> [f32; 3] {
    let each = |f: &dyn Fn(f32, f32) -> f32| [0, 1, 2].map(|k| f(b[k], s[k]));
    let screen = |b: f32, s: f32| b + s - b * s;
    let hard = |b: f32, s: f32| match s <= 0.5 {
        true => b * 2. * s,
        false => screen(b, 2. * s - 1.),
    };
    let Blend::Mode(mode) = blend else {
        return each(&|b, s| f32::from(b + s >= 1.));
    };
    match mode {
        BlendMode::Multiply => each(&|b, s| b * s),
        BlendMode::Screen => each(&screen),
        BlendMode::Overlay => each(&|b, s| hard(s, b)),
        BlendMode::Darken => each(&f32::min),
        BlendMode::Lighten => each(&f32::max),
        BlendMode::ColorDodge => each(&|b, s| match () {
            _ if b <= 0. => 0.,
            _ if s >= 1. => 1.,
            _ => (b / (1. - s)).min(1.),
        }),
        BlendMode::ColorBurn => each(&|b, s| match () {
            _ if b >= 1. => 1.,
            _ if s <= 0. => 0.,
            _ => 1. - ((1. - b) / s).min(1.),
        }),
        BlendMode::HardLight => each(&hard),
        BlendMode::SoftLight => each(&|b, s| {
            if s <= 0.5 {
                return b - (1. - 2. * s) * b * (1. - b);
            }
            let d = match b <= 0.25 {
                true => ((16. * b - 12.) * b + 4.) * b,
                false => b.sqrt(),
            };
            b + (2. * s - 1.) * (d - b)
        }),
        BlendMode::Difference => each(&|b, s| (b - s).abs()),
        BlendMode::Exclusion => each(&|b, s| b + s - 2. * b * s),
        BlendMode::Plus => each(&|b, s| (b + s).min(1.)),
        BlendMode::Hue => tone(saturate(s, spread(b)), light(b)),
        BlendMode::Saturation => tone(saturate(b, spread(s)), light(b)),
        BlendMode::Color => tone(s, light(b)),
        BlendMode::Luminosity => tone(b, light(s)),
        _ => s,
    }
}

fn light([r, g, b]: [f32; 3]) -> f32 {
    0.3 * r + 0.59 * g + 0.11 * b
}

fn spread([r, g, b]: [f32; 3]) -> f32 {
    r.max(g).max(b) - r.min(g).min(b)
}

/// 色の幅（最大と最小の差）を `to` にする。
fn saturate(c: [f32; 3], to: f32) -> [f32; 3] {
    let (low, wide) = (c[0].min(c[1]).min(c[2]), spread(c));
    c.map(|v| if wide > 0. { (v - low) / wide * to } else { 0. })
}

/// 明るさを `to` にし、範囲をはみ出した成分を明るさの方へ寄せる。
fn tone(c: [f32; 3], to: f32) -> [f32; 3] {
    let shift = to - light(c);
    let c = c.map(|v| v + shift);
    let (l, low, high) = (light(c), c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    c.map(|v| {
        let v = if low < 0. {
            l + (v - l) * l / (l - low)
        } else {
            v
        };
        if high > 1. {
            l + (v - l) * (1. - l) / (high - l)
        } else {
            v
        }
    })
}

/// `target` の `(x, y)` に、`top` を重ねる。
pub(crate) fn draw(
    target: &mut Pixmap,
    top: &Pixmap,
    (x, y): (i32, i32),
    opacity: f64,
    blend: Blend,
    clip: Option<&Mask>,
) {
    if let Blend::Mode(blend_mode) = blend {
        let paint = PixmapPaint {
            opacity: opacity as f32,
            blend_mode,
            ..Default::default()
        };
        target.draw_pixmap(x, y, top.as_ref(), &paint, Transform::identity(), clip);
        return;
    }
    let (plane, width) = (Plane::new(top), target.width() as i32);
    for (n, out) in target.pixels_mut().iter_mut().enumerate() {
        let (px, py) = (n as i32 % width - x, n as i32 / width - y);
        if px < 0 || py < 0 || px >= plane.width as i32 || py >= plane.height as i32 {
            continue;
        }
        let share = opacity as f32 * clip.map_or(1., |m| f32::from(m.data()[n]) / 255.);
        let s = plane.data[py as usize * plane.width + px as usize].map(|v| v * share);
        let b = [out.red(), out.green(), out.blue(), out.alpha()].map(|v| f32::from(v) / 255.);
        let straight = |c: [f32; 4]| [0, 1, 2].map(|k| if c[3] > 0. { c[k] / c[3] } else { 0. });
        let mixed = mix(blend, straight(b), straight(s));
        let mut c = [0.; 4];
        (0..3).for_each(|k| {
            c[k] = s[k] * (1. - b[3]) + b[k] * (1. - s[3]) + mixed[k] * s[3] * b[3];
        });
        c[3] = s[3] + b[3] * (1. - s[3]);
        *out = pack(c);
    }
}
