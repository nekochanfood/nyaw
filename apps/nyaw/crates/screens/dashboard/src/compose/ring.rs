//! 円に沿う並べ方: 文字盤の周りの上と下の弧に、ボタンを弧の中央から左右へ振り分けて置く。円から決まる計算は、
//! ここにだけ書く。ボタンは回さず、中心だけを円周に置く。

/// 弧の中央から端までに使う角度（rad、80°）。真横まで並べると上と下の弧のボタンが接するので、少し手前で止める。
const HALF_SPAN: f32 = 80.0 * std::f32::consts::PI / 180.0;

/// 半径 `radius` の円に、直径 `size` のボタンを隙間 `gap` で並べるときの、隣との角度の差（rad）。隣どうしの中心の
/// 距離（弦）が、直径と隙間の和になる角度にする。
fn step(radius: f32, size: f32, gap: f32) -> f32 {
    2.0 * ((size + gap) / (2.0 * radius)).min(1.0).asin()
}

/// 1 つの弧に並べられるボタンの数。
pub(crate) fn capacity(radius: f32, size: f32, gap: f32) -> usize {
    (2.0 * HALF_SPAN / step(radius, size, gap)).floor() as usize + 1
}

/// 1 つの弧に並べるボタン `list` を、弧に置くものと「…」の一覧にまとめるものに分ける。入りきらなければ、最後の 1 つ分を
/// 「…」のボタンに譲る（並べる数は `fits - 1`）。入りきれば、一覧は空。
pub(crate) fn fold<T>(mut list: Vec<T>, fits: usize) -> (Vec<T>, Vec<T>) {
    if list.len() <= fits {
        return (list, Vec::new());
    }
    let rest = list.split_off(fits.saturating_sub(1));
    (list, rest)
}

/// ボタンの中心（円の中心から見た位置。右と下が正）。`widths` は左から順の各ボタンが弧に取る幅（出きったら 1、
/// 出入りの途中は 0 から 1）で、隣のボタンはその分だけ押し広げられ、詰められる。`top` なら上の弧、そうでなければ
/// 下の弧に、左から右の順に返す。並び全体を弧の中央（真上か真下）にそろえる。
pub(crate) fn place(
    widths: &[f32],
    top: bool,
    radius: f32,
    size: f32,
    gap: f32,
) -> Vec<(f32, f32)> {
    let step = step(radius, size, gap);
    let total: f32 = widths.iter().sum();
    let mut before = 0.0;
    widths
        .iter()
        .map(|w| {
            let angle = (before + w / 2.0 - total / 2.0) * step;
            before += w;
            let (x, y) = (radius * angle.sin(), radius * angle.cos());
            if top { (x, -y) } else { (x, y) }
        })
        .collect()
}

/// 弧の上の `n` 個のボタンを時計回りに数えた順番（左から `i` 番目のもの）。上の弧は左から右、下の弧は右から左が
/// 時計回り。`before` はそれより前に数えたボタンの数（下の弧なら上の弧の数）。
pub(crate) fn clockwise(i: usize, n: usize, top: bool, before: usize) -> usize {
    before + if top { i } else { n - 1 - i }
}

/// 位置 `at`（円の中心から見たボタンの中心）のボタンから開くポップオーバーの中心。円の中心からボタンへ向かう向き
/// （放射状の向き）に、ボタンの縁から `clearance` 離して、ポップオーバー（半分の大きさ `half`）の縁が来るように置く。
pub(crate) fn popover_at(at: (f32, f32), half: (f32, f32), clearance: f32) -> (f32, f32) {
    let len = (at.0 * at.0 + at.1 * at.1).sqrt().max(f32::EPSILON);
    let (dx, dy) = (at.0 / len, at.1 / len);
    // その向きで、ポップオーバーの中心から縁までの距離。
    let reach = dx.abs() * half.0 + dy.abs() * half.1;
    let d = clearance + reach;
    (at.0 + dx * d, at.1 + dy * d)
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: f32 = 189.0;
    const SIZE: f32 = 54.0;
    const GAP: f32 = 8.0;

    /// 入りきれば一覧は空。入りきらなければ、「…」の分を 1 つ空けて、あふれた分を順に一覧へ回す。
    #[test]
    fn overflow_leaves_room_for_the_more_button() {
        assert_eq!(fold(vec![1, 2, 3], 3), (vec![1, 2, 3], vec![]));
        assert_eq!(fold(vec![1, 2, 3, 4], 3), (vec![1, 2], vec![3, 4]));
    }

    /// どのボタンも円周の上にあり、上の弧は円の中心より上、下の弧は下にある。左から右の順に並ぶ。
    #[test]
    fn buttons_sit_on_the_circle_in_order() {
        for top in [true, false] {
            let at = place(&[1.0; 5], top, R, SIZE, GAP);
            for &(x, y) in &at {
                assert!(((x * x + y * y).sqrt() - R).abs() < 1e-3);
                assert!(if top { y < 0.0 } else { y > 0.0 });
            }
            assert!(at.windows(2).all(|w| w[0].0 < w[1].0), "{at:?}");
        }
    }

    /// 隣どうしは、直径と隙間の和だけ離れる（重ならない）。弧の中央を挟んで左右対称に並ぶ。
    #[test]
    fn neighbours_keep_the_gap_and_are_symmetric() {
        let at = place(&[1.0; 4], true, R, SIZE, GAP);
        for w in at.windows(2) {
            let d = ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt();
            assert!((d - (SIZE + GAP)).abs() < 1e-3, "{d}");
        }
        assert!((at[0].0 + at[3].0).abs() < 1e-3 && (at[0].1 - at[3].1).abs() < 1e-3);
        assert_eq!(
            place(&[1.0], false, R, SIZE, GAP),
            vec![(0.0, R)],
            "1 つなら真下"
        );
    }

    /// 並べられる数だけ並べても、端のボタンは真横の手前に収まる。
    #[test]
    fn a_full_arc_stays_short_of_the_sides() {
        let n = capacity(R, SIZE, GAP);
        assert!(n >= 6, "{n}");
        let at = place(&vec![1.0; n], true, R, SIZE, GAP);
        let edge = at[0].1;
        assert!(edge < -R * HALF_SPAN.cos() + 1e-3, "{edge}");
    }

    /// 出入りの途中のボタン（幅 0）は隣と同じ所にいて、隣は詰まって弧の中央にそろう。
    #[test]
    fn a_growing_button_pushes_its_neighbours_apart() {
        let at = place(&[1.0, 0.0, 1.0], true, R, SIZE, GAP);
        let two = place(&[1.0, 1.0], true, R, SIZE, GAP);
        assert!((at[0].0 - two[0].0).abs() < 1e-3 && (at[2].0 - two[1].0).abs() < 1e-3);
        assert!(at[1].0.abs() < 1e-3, "真ん中: {:?}", at[1]);
    }

    /// 時計回りは、上の弧を左から右、続けて下の弧を右から左。
    #[test]
    fn clockwise_runs_over_the_top_then_back_along_the_bottom() {
        let top: Vec<_> = (0..3).map(|i| clockwise(i, 3, true, 0)).collect();
        let bottom: Vec<_> = (0..2).map(|i| clockwise(i, 2, false, 3)).collect();
        assert_eq!((top, bottom), (vec![0, 1, 2], vec![4, 3]));
    }

    /// ポップオーバーは放射状の向きに、縁をボタンから離して置く: 真上のボタンなら真上に、真右なら真右に。
    #[test]
    fn popovers_open_outwards_from_their_button() {
        let (half, clear) = ((100.0, 40.0), 10.0);
        let up = popover_at((0.0, -R), half, clear);
        assert!(
            up.0.abs() < 1e-3 && (up.1 + R + clear + 40.0).abs() < 1e-3,
            "{up:?}"
        );
        let right = popover_at((R, 0.0), half, clear);
        assert!((right.0 - (R + clear + 100.0)).abs() < 1e-3 && right.1.abs() < 1e-3);
    }
}
