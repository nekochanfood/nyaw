//! 背景の丸が、ポインターとクリックに応える動きの計算（ウェブサイトの `apps/web/src/bubbles/field.ts` の移植）。
//! 座標は丸の層（回転する前）の中の px。丸は置いた位置からのずれ（`dx`、`dy`）を持ち、行き過ぎないばね（臨界減衰）で
//! 行き先を追う。丸どうしは重ならない。

#[derive(Clone, Copy, Debug, Default)]
pub struct Body {
    /// 置いた位置の中心と半径。
    pub x: f32,
    pub y: f32,
    pub r: f32,
    /// 置いた位置からのずれと、その速さ（px/s）。
    pub dx: f32,
    pub dy: f32,
    pub vx: f32,
    pub vy: f32,
}

/// ポインターが丸を押しのける長さの上限。
const PUSH: f32 = 28.0;
/// ポインターが効く、丸の縁からの距離。
const REACH: f32 = 180.0;
/// ばねの硬さ（1/s）。大きいほど速く追う。
const STIFFNESS: f32 = 7.0;
/// 丸どうしの間に残す隙間。
const GAP: f32 = 4.0;
/// クリックの波が丸を押す速さ（px/s）。押した位置のすぐ近くで、30px ほど動く。
const KICK: f32 = 600.0;
/// 波の強さが約1/3になる距離と、波が広がる速さ（px/s）。
const WAVE_FALLOFF: f32 = 500.0;
const WAVE_SPEED: f32 = 1600.0;

/// `from` から丸へ向かう向き（長さ1）と距離。
fn away(body: &Body, from: (f32, f32)) -> (f32, f32, f32) {
    let (x, y) = (body.x - from.0, body.y - from.1);
    let distance = x.hypot(y);
    if distance > 0.0 {
        (x / distance, y / distance, distance)
    } else {
        (0.0, 0.0, 0.0)
    }
}

/// 丸が受ける波。
#[derive(Clone, Copy, Debug)]
pub struct Kick {
    /// 波が届くまでの時間（秒）。
    pub delay: f32,
    /// 加わる速さ（px/s）。
    pub vx: f32,
    pub vy: f32,
}

/// `from` を押したとき、丸が受ける波。
pub fn wave(body: &Body, from: (f32, f32)) -> Kick {
    let (x, y, distance) = away(body, from);
    let edge = (distance - body.r).max(0.0);
    // 丸の中心の近くを押したときは、向きが定まらないので弱める
    let speed = KICK * (-edge / WAVE_FALLOFF).exp() * (distance / body.r).min(1.0);
    Kick {
        delay: edge / WAVE_SPEED,
        vx: x * speed,
        vy: y * speed,
    }
}

/// `dt` 秒だけ進める。まだ動いていれば `true`。
pub fn step(bodies: &mut [Body], pointer: Option<(f32, f32)>, dt: f32) -> bool {
    let mut moving = false;
    for body in bodies.iter_mut() {
        let (mut tx, mut ty) = (0.0, 0.0);
        if let Some(pointer) = pointer {
            let (x, y, distance) = away(body, pointer);
            let near = (1.0 - (distance - body.r).max(0.0) / REACH).max(0.0);
            // 中心を通るときに向きが急に反転しないよう、中心に近いほど弱める
            let push = PUSH * near * near * (distance / body.r).min(1.0);
            (tx, ty) = (x * push, y * push);
        }
        body.vx += (STIFFNESS * STIFFNESS * (tx - body.dx) - 2.0 * STIFFNESS * body.vx) * dt;
        body.vy += (STIFFNESS * STIFFNESS * (ty - body.dy) - 2.0 * STIFFNESS * body.vy) * dt;
        body.dx += body.vx * dt;
        body.dy += body.vy * dt;
        if body.vx.hypot(body.vy) > 0.5 || (tx - body.dx).hypot(ty - body.dy) > 0.1 {
            moving = true;
        }
    }
    separate(bodies);
    moving
}

/// 近づきすぎた丸を、互いに半分ずつ離し、近づく向きの速さをそろえる。離した先で別の丸に近づくので、数回繰り返す。
fn separate(bodies: &mut [Body]) {
    for _ in 0..8 {
        for i in 0..bodies.len() {
            let (head, tail) = bodies.split_at_mut(i + 1);
            let a = &mut head[i];
            for b in tail {
                let x = b.x + b.dx - a.x - a.dx;
                let y = b.y + b.dy - a.y - a.dy;
                let distance = x.hypot(y);
                // 置いた位置がもともと GAP より近い組は、その間隔を保つ
                let need = (a.r + b.r + GAP).min((b.x - a.x).hypot(b.y - a.y));
                if distance >= need || distance <= 0.0 {
                    continue;
                }
                let (nx, ny) = (x / distance, y / distance);
                let half = (need - distance) / 2.0;
                a.dx -= nx * half;
                a.dy -= ny * half;
                b.dx += nx * half;
                b.dy += ny * half;
                let closing = ((b.vx - a.vx) * nx + (b.vy - a.vy) * ny).min(0.0) / 2.0;
                a.vx += nx * closing;
                a.vy += ny * closing;
                b.vx -= nx * closing;
                b.vy -= ny * closing;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bubbles::BUBBLES;

    const FRAME: f32 = 1.0 / 60.0;

    /// ロゴの座標の1を `u` px にして並べる。
    fn layout(u: f32) -> Vec<Body> {
        BUBBLES
            .iter()
            .map(|b| Body {
                x: b.x * u,
                y: b.y * u,
                r: b.r * u,
                ..Default::default()
            })
            .collect()
    }

    /// 丸どうしの隙間の最小値。
    fn min_gap(bodies: &[Body]) -> f32 {
        let mut min = f32::INFINITY;
        for (i, a) in bodies.iter().enumerate() {
            for b in &bodies[i + 1..] {
                let d = (b.x + b.dx - a.x - a.dx).hypot(b.y + b.dy - a.y - a.dy);
                min = min.min(d - a.r - b.r);
            }
        }
        min
    }

    #[test]
    fn they_never_overlap_and_return_when_left_alone() {
        for u in [2.5, 6.0] {
            let mut bodies = layout(u);
            let mut worst = f32::INFINITY;
            for frame in 0..900 {
                let pointer = (
                    ((frame * 7) % 360) as f32 * u,
                    (75.0 + 90.0 * (frame as f32 / 23.0).sin()) * u,
                );
                if frame % 20 == 0 {
                    for body in &mut bodies {
                        let kick = wave(body, pointer);
                        body.vx += kick.vx;
                        body.vy += kick.vy;
                    }
                }
                step(&mut bodies, Some(pointer), FRAME);
                worst = worst.min(min_gap(&bodies));
            }
            // 繰り返しの回数の分だけ残る誤差は、見えない大きさにする
            assert!(worst > -0.5, "{u}: {worst}");
            let mut moving = true;
            for _ in 0..300 {
                moving = step(&mut bodies, None, FRAME);
            }
            assert!(!moving, "{u}");
            assert!(bodies.iter().all(|b| b.dx.hypot(b.dy) < 0.5), "{u}");
        }
    }

    #[test]
    fn a_bubble_near_the_pointer_moves_away() {
        let mut bodies = layout(6.0);
        let pointer = (bodies[0].x - bodies[0].r, bodies[0].y);
        for _ in 0..60 {
            step(&mut bodies, Some(pointer), FRAME);
        }
        assert!(bodies[0].dx > 5.0, "{}", bodies[0].dx);
    }

    /// 近づきすぎた2つは半分ずつ離れて [`GAP`] だけ空き、近づく向きの速さがそろう。離れていく速さは変えない。
    #[test]
    fn overlapping_bubbles_part_evenly() {
        let pair = |va: f32, vb: f32| {
            [(0.0, 45.0, va), (100.0, -45.0, vb)].map(|(x, dx, vx)| Body {
                x,
                dx,
                vx,
                r: 10.0,
                ..Default::default()
            })
        };
        let mut meeting = pair(100.0, -60.0);
        separate(&mut meeting);
        assert!((min_gap(&meeting) - GAP).abs() < 0.01, "{meeting:?}");
        assert!((meeting[0].dx + meeting[1].dx).abs() < 0.01, "{meeting:?}");
        assert_eq!(meeting.map(|b| b.vx), [20.0, 20.0]);

        let mut parting = pair(-5.0, 5.0);
        separate(&mut parting);
        assert_eq!(parting.map(|b| b.vx), [-5.0, 5.0]);
    }

    /// 丸の中心の近くを押しても強く飛ばず、中心では動かない（向きが定まらないため）。
    #[test]
    fn pressing_near_the_center_barely_moves_a_bubble() {
        let body = layout(6.0)[0];
        let speed = |from_center: f32| {
            let kick = wave(&body, (body.x - body.r * from_center, body.y));
            kick.vx.hypot(kick.vy)
        };
        assert_eq!(speed(0.0), 0.0);
        assert!(speed(0.01) < KICK * 0.02, "{}", speed(0.01));
        assert!(speed(1.0) > KICK * 0.9, "{}", speed(1.0));

        let mut bodies = [body];
        step(&mut bodies, Some((body.x, body.y)), FRAME);
        assert_eq!((bodies[0].dx, bodies[0].dy), (0.0, 0.0));
    }
}
