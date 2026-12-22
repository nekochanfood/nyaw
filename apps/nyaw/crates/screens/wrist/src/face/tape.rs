//! テープ: 警告テープのような面と、機器の刻印のような文字で組んだデジタル文字盤。時刻を中央に 1 行で置かず、時と分をずらして
//! 組む。小さく添える文字も、時差と週番号という本物の情報だけにする。

use design::font;
use gpui::{Div, FontWeight, prelude::*};

use super::{BASE, Face, Text, fade, lerp, mono_width};

/// 時を左上、分を右下にずらして置く。その間を、日付と秒を刷ったアクセントカラーのテープが縁から縁まで横切る。
/// AOD は時と分だけで、間を詰めて置く。通常の表示へ移るときは、テープが左から走り込み、時と分を上下へ押し広げる。
pub fn tape(f: &Face) -> Div {
    /// テープの幅の半分。
    const TAPE: f32 = 0.115;
    /// 時と分を左右へずらす量。
    const STAGGER: f32 = 0.17;
    /// 時差と週番号の、中心から文字の端までの距離。
    const BESIDE: f32 = 0.5;

    let (main, accent, dark) = (f.theme.neutral_text, f.theme.accent_solid, f.theme.card);
    let (run, words) = (f.phase(0.0, 0.7), f.phase(0.6, 1.0));
    let apart = lerp(0.28, 0.41, f.phase(0.0, 0.5));
    let tape = f.paint(move |pen| {
        if run > 0.0 {
            let edge = lerp(-1.0, 1.0, run);
            pen.shape(&[slab((-TAPE, TAPE), (-1.0, edge))], accent);
            // 日付と秒の間の、斜めの縞。
            for i in 0..4 {
                let (from, half) = (0.25 + i as f32 * 0.075, TAPE * 0.62);
                if from + 0.12 < edge {
                    let stripe = [
                        (from + 0.08, -half),
                        (from + 0.12, -half),
                        (from + 0.04, half),
                        (from, half),
                    ];
                    pen.shape(&[stripe.to_vec()], dark);
                }
            }
        }
    });
    let mut face = (f.frame().child(tape))
        .child(f.text(print(-STAGGER, -apart, 120.0, f.clock("%H"), main)))
        .child(f.text(print(STAGGER, apart, 120.0, f.clock("%M"), main)));
    if words > 0.0 {
        let ink = fade(f.theme.on_accent, words);
        let small = fade(main, 0.75 * words);
        let week = f.clock("W%V");
        face = face
            .child(f.text(print(-0.36, 0.0, 26.0, f.date.to_uppercase(), ink)))
            .child(f.text(print(0.79, 0.0, 30.0, f.clock("%S"), ink)))
            .child(f.mono(BESIDE, -0.21, 19.0, &f.clock("%:z"), small))
            .child(f.mono(-BESIDE - mono_width(&week, 19.0), 0.21, 19.0, &week, small));
    }
    face
}

/// 刻印の書体の文字。中央を、中心を原点とする位置（半径に対する割合で右と下が正）に置く。
fn print(x: f32, y: f32, size: f32, text: String, color: u32) -> Text {
    Text {
        font: font::engraved(),
        ..Text::new(text, size, FontWeight::NORMAL, color).at(x, y)
    }
}

type Point = (f32, f32);

/// 上端から下端まで（`rows`）、左端から右端まで（`ends`）の面。文字盤の縁からはみ出す分は、縁に沿って切る。
fn slab((top, bottom): (f32, f32), (from, to): (f32, f32)) -> Vec<Point> {
    // 縁の丸みが折れて見えない細かさ（実物の大きさで、1 段がおよそ 4 px）。
    let steps = ((bottom - top) * BASE / 8.0).ceil().max(1.0) as usize;
    let row = move |i: usize| {
        let y = lerp(top, bottom, i as f32 / steps as f32);
        (y, (1.0 - y * y).max(0.0).sqrt())
    };
    let left = (0..=steps)
        .map(row)
        .map(|(y, rim)| (from.clamp(-rim, rim), y));
    let right = (0..=steps)
        .rev()
        .map(row)
        .map(|(y, rim)| (to.clamp(-rim, rim), y));
    left.chain(right).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slabs_stay_on_the_dial() {
        for (x, y) in slab((-0.3, 0.9), (-1.0, 0.5)) {
            assert!(x.hypot(y) <= 1.0 + 1e-5 && x <= 0.5, "{x} {y}");
        }
        assert_eq!(
            slab((0.0, 0.01), (-0.2, 0.2))[0],
            (-0.2, 0.0),
            "縁の内側は四角いまま"
        );
    }
}
