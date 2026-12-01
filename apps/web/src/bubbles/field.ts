/*
  背景の丸が、ポインターとクリックに応える動きの計算（画面に触れるのは interaction.ts）。座標は丸の層の中の px。
  丸は置いた位置からのずれ（dx, dy）を持ち、行き過ぎないばね（臨界減衰）で行き先を追う。丸どうしは重ならない
*/

export interface Body {
  /** 置いた位置の中心と半径 */
  x: number;
  y: number;
  r: number;
  /** 置いた位置からのずれと、その速さ（px/s） */
  dx: number;
  dy: number;
  vx: number;
  vy: number;
}

export interface Point {
  x: number;
  y: number;
}

/** ポインターが丸を押しのける長さの上限 */
const PUSH = 28;
/** ポインターが効く、丸の縁からの距離 */
const REACH = 180;
/** ばねの硬さ（1/s）。大きいほど速く追う */
const STIFFNESS = 7;
/** 丸どうしの間に残す隙間 */
const GAP = 4;
/** クリックの波が丸を押す速さ（px/s）。押した位置のすぐ近くで、30px ほど動く */
const KICK = 600;
/** 波の強さが約 1/3 になる距離と、波が広がる速さ（px/s） */
const WAVE_FALLOFF = 500;
const WAVE_SPEED = 1600;

/** from から丸へ向かう向き（長さ 1）と距離 */
function away(body: Body, from: Point) {
  const x = body.x - from.x;
  const y = body.y - from.y;
  const distance = Math.hypot(x, y);
  return { x: distance ? x / distance : 0, y: distance ? y / distance : 0, distance };
}

/** from を押したとき、丸が受ける速さと、波が届くまでの時間（ms） */
export function wave(body: Body, from: Point) {
  const { x, y, distance } = away(body, from);
  const edge = Math.max(distance - body.r, 0);
  // 丸の中心の近くを押したときは、向きが定まらないので弱める
  const speed = KICK * Math.exp(-edge / WAVE_FALLOFF) * Math.min(distance / body.r, 1);
  return { delay: (edge / WAVE_SPEED) * 1000, vx: x * speed, vy: y * speed };
}

/** dt 秒だけ進める。まだ動いていれば true */
export function stepBubbles(bodies: Body[], pointer: Point | null, dt: number) {
  let moving = false;
  for (const body of bodies) {
    let tx = 0;
    let ty = 0;
    if (pointer) {
      const { x, y, distance } = away(body, pointer);
      const near = Math.max(1 - Math.max(distance - body.r, 0) / REACH, 0);
      // 中心を通るときに向きが急に反転しないよう、中心に近いほど弱める
      const push = PUSH * near ** 2 * Math.min(distance / body.r, 1);
      tx = x * push;
      ty = y * push;
    }
    body.vx += (STIFFNESS ** 2 * (tx - body.dx) - 2 * STIFFNESS * body.vx) * dt;
    body.vy += (STIFFNESS ** 2 * (ty - body.dy) - 2 * STIFFNESS * body.vy) * dt;
    body.dx += body.vx * dt;
    body.dy += body.vy * dt;
    if (Math.hypot(body.vx, body.vy) > 0.5 || Math.hypot(tx - body.dx, ty - body.dy) > 0.1) {
      moving = true;
    }
  }
  separate(bodies);
  return moving;
}

/** 近づきすぎた丸を、互いに半分ずつ離し、近づく向きの速さをそろえる。離した先で別の丸に近づくので、数回繰り返す */
function separate(bodies: Body[]) {
  for (let pass = 0; pass < 8; pass++) {
    for (let i = 0; i < bodies.length; i++) {
      for (let j = i + 1; j < bodies.length; j++) {
        const a = bodies[i];
        const b = bodies[j];
        const x = b.x + b.dx - a.x - a.dx;
        const y = b.y + b.dy - a.y - a.dy;
        const distance = Math.hypot(x, y);
        // 置いた位置がもともと GAP より近い組は、その間隔を保つ
        const need = Math.min(a.r + b.r + GAP, Math.hypot(b.x - a.x, b.y - a.y));
        if (distance >= need || !distance) continue;
        const nx = x / distance;
        const ny = y / distance;
        const half = (need - distance) / 2;
        a.dx -= nx * half;
        a.dy -= ny * half;
        b.dx += nx * half;
        b.dy += ny * half;
        const closing = Math.min((b.vx - a.vx) * nx + (b.vy - a.vy) * ny, 0) / 2;
        a.vx += nx * closing;
        a.vy += ny * closing;
        b.vx -= nx * closing;
        b.vy -= ny * closing;
      }
    }
  }
}
