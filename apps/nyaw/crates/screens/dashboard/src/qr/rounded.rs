//! 角丸やドットの QR 用。外周の角から変換を推定しにくいとき、
//! 3個の位置検出パターンの中心から各セルの中心を求める。
//! 斜めから撮ったときは位置合わせパターンを使って投影のずれも補う。
use super::Vec2;

#[derive(Clone, Copy)]
struct Finder {
    center: Vec2,
    pitch: f32,
    hits: usize,
}

// 位置検出パターンの中心を通る黒・白・黒・白・黒の比は 1:1:3:1:1。
// 輪郭が丸くても、中央の走査線ではこの比が保たれる。
fn scan(line: impl Iterator<Item = bool>, mut found: impl FnMut(f32, f32)) {
    let mut edges = [0usize; 6];
    let mut prev = false;
    for (i, dark) in line.chain([false]).enumerate() {
        if dark == prev {
            continue;
        }
        prev = dark;
        edges.rotate_left(1);
        edges[5] = i;
        if dark {
            continue;
        }
        let pitch = (i - edges[0]) as f32 / 7.0;
        if pitch >= 1.5
            && edges
                .windows(2)
                .zip([1., 1., 3., 1., 1.])
                .all(|(pair, ratio)| {
                    let length = (pair[1] - pair[0]) as f32;
                    (length - pitch * ratio).abs() <= pitch * 0.65
                })
        {
            found((edges[2] + edges[3]) as f32 * 0.5, pitch);
        }
    }
}

fn finders(gray: &[u8], w: usize, h: usize, threshold: u8) -> Vec<Finder> {
    // 横と縦の両方で比が合う中心を投票でまとめる。
    let mut horizontal = vec![0u16; w * h];
    let mut columns = vec![false; w];
    for (y, row) in gray.chunks_exact(w).enumerate() {
        scan(row.iter().map(|&v| v < threshold), |x, pitch| {
            let r = (pitch * 0.9) as usize;
            for col in (x as usize - r)..=(x as usize + r).min(w - 1) {
                horizontal[y * w + col] = (x * 2.) as u16;
                columns[col] = true;
            }
        });
    }
    let mut markers: Vec<Finder> = Vec::new();
    for (x, active) in columns.into_iter().enumerate() {
        if !active {
            continue;
        }
        scan(
            gray[x..].iter().step_by(w).map(|&v| v < threshold),
            |y, pitch| {
                let cx = horizontal[y as usize * w + x] as f32 * 0.5;
                if cx == 0. || (cx - x as f32).abs() > pitch {
                    return;
                }
                let center = Vec2::new(cx, y);
                if let Some(f) = markers
                    .iter_mut()
                    .find(|f| f.center.distance(center) < pitch)
                {
                    f.hits += 1;
                    f.center += (center - f.center) / f.hits as f32;
                    f.pitch += (pitch - f.pitch) / f.hits as f32;
                } else if markers.len() < 256 {
                    markers.push(Finder {
                        center,
                        pitch,
                        hits: 1,
                    });
                }
            },
        );
    }
    // 模様の多い写真でも、3点の組み合わせの探索と復号回数を制限する。
    markers.sort_by_key(|f| std::cmp::Reverse(f.hits));
    markers.truncate(24);
    markers
}

pub(super) fn recover(gray: &[u8], w: usize, h: usize, out: &mut Vec<(Vec2, String)>) {
    // ぼけた細いドットは明るめの閾値、隣同士がつながったセルは暗めの閾値で拾う。白黒を反転したコードも、反転した画像を
    // 同じ閾値で読む（淡いドットは反転しても同じ閾値でしか拾えない）。
    const THRESHOLDS: [u8; 4] = [150, 170, 210, 130];
    for threshold in THRESHOLDS {
        read(gray, w, h, threshold, out);
    }
    let inverted: Vec<u8> = gray.iter().map(|v| 255 - v).collect();
    for threshold in THRESHOLDS {
        read(&inverted, w, h, threshold, out);
    }
}

fn read(gray: &[u8], w: usize, h: usize, threshold: u8, out: &mut Vec<(Vec2, String)>) {
    let markers = finders(gray, w, h, threshold);

    let mut attempts = 0;
    for a in &markers {
        for b in &markers {
            let u = b.center - a.center;
            if u.length() < 10. * a.pitch || (a.pitch - b.pitch).abs() > a.pitch * 0.5 {
                continue;
            }
            for c in &markers {
                let v = c.center - a.center;
                let ratio = v.length() / u.length();
                if (a.pitch - c.pitch).abs() > a.pitch * 0.5
                    || !(0.66..1.52).contains(&ratio)
                    || u.perp_dot(v) < 0.96 * u.length() * v.length()
                {
                    continue;
                }
                let center = a.center + (u + v) * 0.5;
                // 同じ位置で復号済みなら飛ばす。別の場所にある同じ内容の QR は残す。
                if out
                    .iter()
                    .any(|(pos, _)| pos.distance(center) < 0.2 * u.length())
                {
                    continue;
                }
                // 一辺17 + 4 * version セル。両端のマーカーの中心は外周から3.5セル。
                let pitch = (a.pitch + b.pitch + c.pitch) / 3.;
                let span = (u.length() + v.length()) / (2. * pitch);
                let version = ((span - 10.) / 4.).round() as i32;
                for ver in [version, version - 1, version + 1] {
                    if !(1..=40).contains(&ver) {
                        continue;
                    }
                    attempts += 1;
                    if attempts > 64 {
                        return;
                    }
                    let size = (17 + 4 * ver) as usize;
                    if let Some(text) = decode_grid(size, a.center, u, v, |p| {
                        p.x >= 0.
                            && p.y >= 0.
                            && p.x < w as f32
                            && p.y < h as f32
                            && gray[p.y as usize * w + p.x as usize] < threshold
                    }) {
                        out.push((center, text));
                        break;
                    }
                }
            }
        }
    }
}

// 3個のマーカーの中心を固定したまま、横・縦の奥行きの変化を探す。
// 右下の位置合わせパターン（外周と中央が黒）と、タイミングパターンの
// 白黒の交互配置に合う候補に限って全セルを読み、誤り訂正まで行う。
pub(super) fn decode_grid(
    size: usize,
    origin: Vec2,
    u: Vec2,
    v: Vec2,
    dark: impl Fn(Vec2) -> bool,
) -> Option<String> {
    let span = (size - 7) as f32;
    let sample = |k: f32, l: f32, x: usize, y: usize| {
        let s = (x as f32 - 3.) / span;
        let t = (y as f32 - 3.) / span;
        dark(origin + (u * s * (1. + k) + v * t * (1. + l)) / (1. + k * s + l * t))
    };
    let decode = |k, l| {
        let bits = rqrr::SimpleGrid::from_func(size, |x, y| sample(k, l, x, y));
        rqrr::Grid::new(bits).decode().ok().map(|(_, text)| text)
    };
    let flat = decode(0., 0.);
    if flat.is_some() || size == 21 {
        return flat;
    }
    let mut candidates = Vec::new();
    for i in -4..=4 {
        for j in -4..=4 {
            if i == 0 && j == 0 {
                continue;
            }
            let k = i as f32 * 0.025;
            let l = j as f32 * 0.025;
            let mut errors = 0;
            for y in 0usize..5 {
                for x in 0usize..5 {
                    let expected = x.abs_diff(2).max(y.abs_diff(2)) != 1;
                    errors += usize::from(sample(k, l, size - 9 + x, size - 9 + y) != expected);
                }
            }
            if errors > 7 {
                continue;
            }
            for n in 8..size - 8 {
                errors += usize::from(sample(k, l, n, 6) != (n % 2 == 0));
                errors += usize::from(sample(k, l, 6, n) != (n % 2 == 0));
            }
            if errors <= (25 + 2 * (size - 16)) / 4 {
                candidates.push((errors, i * i + j * j, i, j));
            }
        }
    }
    candidates.sort_unstable();
    candidates
        .into_iter()
        .take(4)
        .find_map(|(_, _, i, j)| decode(i as f32 * 0.025, j as f32 * 0.025))
}
