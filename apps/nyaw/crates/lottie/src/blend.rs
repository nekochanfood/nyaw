//! 色の重ね方の式。tiny-skia にない重ね方と、層のスタイルの中の重ね方に使う。

use tiny_skia::{BlendMode, Mask, Pixmap, PixmapPaint, Transform};

use crate::model::Blend;
use crate::pixels::{Plane, pack};

/// [`mix`] の式で重ねるもの。「ハードミックス」は tiny-skia になく、色相、彩度、カラー、輝度は、tiny-skia 0.11 の結果が
/// 暗い色で仕様（W3C の Compositing and Blending）と食い違う（範囲の外へ出た成分を戻す式で、最小値の代わりに最大値を調べている）。
pub(crate) fn by_formula(blend: Blend) -> bool {
    use BlendMode::{Color, Hue, Luminosity, Saturation};
    matches!(
        blend,
        Blend::HardMix | Blend::Mode(Hue | Saturation | Color | Luminosity)
    )
}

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
    // 灰色では、丸めの誤差だけで範囲を出ることがある。そのときは `l` との差が 0 なので、割らない
    c.map(|v| {
        let v = if low < 0. && low < l {
            l + (v - l) * l / (l - low)
        } else {
            v
        };
        if high > 1. && high > l {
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
    if let Blend::Mode(blend_mode) = blend
        && !by_formula(blend)
    {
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
        if s[3] <= 0. {
            continue;
        }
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

#[cfg(test)]
mod tests {
    use tiny_skia::{Color, PathBuilder, Rect};

    use super::*;

    const MODES: [BlendMode; 13] = [
        BlendMode::SourceOver,
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Overlay,
        BlendMode::Darken,
        BlendMode::Lighten,
        BlendMode::ColorDodge,
        BlendMode::ColorBurn,
        BlendMode::HardLight,
        BlendMode::SoftLight,
        BlendMode::Difference,
        BlendMode::Exclusion,
        BlendMode::Plus,
    ];

    fn filled(size: u32, [r, g, b]: [u8; 3], a: u8) -> Pixmap {
        let mut out = Pixmap::new(size, size).unwrap();
        out.fill(Color::from_rgba8(r, g, b, a));
        out
    }

    /// 1 画素の色（乗算済みの RGBA）。
    fn first(pixmap: &Pixmap) -> [u8; 4] {
        pixmap.data()[..4].try_into().unwrap()
    }

    /// 成分ごとに計算する式は、tiny-skia の結果と一致する。
    #[test]
    fn formulas_match_the_rasterizer() {
        const COLORS: [[u8; 3]; 7] = [
            [0, 0, 0],
            [255, 255, 255],
            [200, 100, 50],
            [30, 220, 120],
            [90, 60, 240],
            [128, 128, 128],
            [255, 0, 10],
        ];
        let mut wrong = Vec::new();
        for mode in MODES {
            for (below, above) in COLORS
                .iter()
                .flat_map(|b| COLORS.iter().map(move |s| (*b, *s)))
            {
                let mut target = filled(1, below, 255);
                draw(
                    &mut target,
                    &filled(1, above, 255),
                    (0, 0),
                    1.,
                    Blend::Mode(mode),
                    None,
                );
                let unit = |c: [u8; 3]| c.map(|v| f32::from(v) / 255.);
                let got = mix(Blend::Mode(mode), unit(below), unit(above));
                let near = (got.iter().zip(first(&target)))
                    .all(|(a, b)| (a * 255. - f32::from(b)).abs() <= 2.);
                if !near {
                    let got = got.map(|v| v * 255.);
                    wrong.push(format!(
                        "{mode:?} {below:?} {above:?}: {got:?} ≠ {target:?}",
                        target = first(&target)
                    ));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// 色相、彩度、カラー、輝度は、仕様のとおりに、明るさ（と彩度）をどちらかの色から受け継ぐ。
    #[test]
    fn tonal_modes_follow_the_specification() {
        use BlendMode::{Color, Hue, Luminosity, Saturation};
        let (brown, blue) = ([200, 100, 50], [90, 60, 240]);
        for (mode, below, above, want) in [
            // 黒と白には、色も彩度も付かない
            (Color, [0, 0, 0], brown, [0, 0, 0]),
            (Color, [255, 255, 255], brown, [255, 255, 255]),
            (Hue, [128, 128, 128], brown, [128, 128, 128]),
            (Saturation, brown, [128, 128, 128], [125, 125, 125]),
            (Luminosity, brown, [0, 0, 0], [0, 0, 0]),
            (Luminosity, [128, 128, 128], blue, [89, 89, 89]),
            // 明るさ 88.8 の青に、緑の色相と彩度を移す（はみ出した赤を 0 に戻す）
            (Color, blue, [30, 220, 120], [0, 138, 66]),
        ] {
            let mut target = filled(1, below, 255);
            draw(
                &mut target,
                &filled(1, above, 255),
                (0, 0),
                1.,
                Blend::Mode(mode),
                None,
            );
            let got = first(&target);
            let near = (got.iter().zip(want)).all(|(a, b)| a.abs_diff(b) <= 1);
            assert!(near, "{mode:?} {below:?} {above:?}: {got:?} ≠ {want:?}");
        }
    }

    /// 灰色どうしでも、計算できない値にならない。
    #[test]
    fn tonal_modes_are_finite_for_grays() {
        use BlendMode::{Color, Hue, Luminosity, Saturation};
        for (below, above) in (0..=255).flat_map(|b| (0..=255).map(move |s| (b as u8, s as u8))) {
            for (mode, want) in [
                (Hue, below),
                (Saturation, below),
                (Color, below),
                (Luminosity, above),
            ] {
                let unit = |v: u8| [f32::from(v) / 255.; 3];
                let got = mix(Blend::Mode(mode), unit(below), unit(above));
                let near = got
                    .iter()
                    .all(|v| (v * 255. - f32::from(want)).abs() < 0.01);
                assert!(near, "{mode:?} {below} {above}: {got:?}");
            }
        }
    }

    /// 「ハードミックス」は、成分ごとに 0 か 1 にする。
    #[test]
    fn hard_mix_makes_pure_colors() {
        assert_eq!(
            mix(Blend::HardMix, [0.2, 0.6, 0.9], [0.7, 0.5, 0.1]),
            [0., 1., 1.]
        );
        let mut target = filled(4, [51, 153, 229], 255);
        // 右下の 2×2 にだけ重ねる
        draw(
            &mut target,
            &filled(4, [178, 128, 26], 255),
            (2, 2),
            1.,
            Blend::HardMix,
            None,
        );
        let at = |x, y| {
            target
                .pixel(x, y)
                .map(|p| [p.red(), p.green(), p.blue(), p.alpha()])
        };
        assert_eq!(at(1, 1), Some([51, 153, 229, 255]));
        assert_eq!(at(3, 3), Some([0, 255, 255, 255]));
    }

    /// 透けた色どうしでは、重ね方の式は、両方がある所の割合だけ使う。
    #[test]
    fn hard_mix_respects_opacity_and_clips() {
        // 下に何もなければ、上の色のまま
        let mut target = filled(1, [0, 0, 0], 0);
        draw(
            &mut target,
            &filled(1, [178, 128, 26], 255),
            (0, 0),
            0.5,
            Blend::HardMix,
            None,
        );
        let near = |got: [u8; 4], want: [i32; 4]| {
            let same = got
                .iter()
                .zip(want)
                .all(|(a, b)| (i32::from(*a) - b).abs() <= 1);
            assert!(same, "{got:?} ≠ {want:?}");
        };
        near(first(&target), [89, 64, 13, 128]);
        // 半分の濃さで重ねると、元の色との中間になる
        let mut target = filled(1, [51, 153, 229], 255);
        draw(
            &mut target,
            &filled(1, [178, 128, 26], 255),
            (0, 0),
            0.5,
            Blend::HardMix,
            None,
        );
        near(first(&target), [25, 204, 242, 255]);
        // 切り抜きの外は変えない
        let mut target = filled(2, [51, 153, 229], 255);
        let mut clip = Mask::new(2, 2).unwrap();
        let left = PathBuilder::from_rect(Rect::from_xywh(0., 0., 1., 2.).unwrap());
        clip.fill_path(
            &left,
            tiny_skia::FillRule::Winding,
            false,
            Transform::identity(),
        );
        draw(
            &mut target,
            &filled(2, [178, 128, 26], 255),
            (0, 0),
            1.,
            Blend::HardMix,
            Some(&clip),
        );
        let red = |x| target.pixel(x, 0).unwrap().red();
        assert_eq!((red(0), red(1)), (0, 51));
    }
}
