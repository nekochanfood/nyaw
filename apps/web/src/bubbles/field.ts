/*
  背景の円がポインターとクリックに反応する物理計算（DOM 操作は `interaction.ts`）。座標は円レイヤー内の px。
  各円は基準位置からのオフセット（`dx`, `dy`）を持ち、臨界減衰ばねで目標位置へ追従する。円同士は重ならない
*/

export interface Body {
  /** 基準位置の中心座標と半径 */
  x: number;
  y: number;
  r: number;
  /** 基準位置からのオフセットと速度（px/s） */
  dx: number;
  dy: number;
  vx: number;
  vy: number;
}

export interface Point {
  x: number;
  y: number;
}

/** ポインターが円を押し出す距離の上限 */
const PUSH = 28;
/** ポインターの影響が及ぶ円周からの距離 */
const REACH = 180;
/** ばね定数（1/s）。大きいほど速く追従する */
const STIFFNESS = 7;
/** 円同士の間に保つ最小間隔 */
const GAP = 4;
/** クリック波紋が円に与える初速（px/s）。クリック位置近傍で約30px 移動する */
const KICK = 600;
/** 波の強度が約 1/3 へ減衰する距離と伝播速度（px/s） */
const WAVE_FALLOFF = 500;
const WAVE_SPEED = 1600;

/** `from` から円へ向かう単位方向ベクトル（長さ1）と距離 */
function away(body: Body, from: Point) {
  const x = body.x - from.x;
  const y = body.y - from.y;
  const distance = Math.hypot(x, y);
  return { x: distance ? x / distance : 0, y: distance ? y / distance : 0, distance };
}

/** `from` をクリックした際に円が受ける速度と波の到達遅延（ms） */
export function wave(body: Body, from: Point) {
  const { x, y, distance } = away(body, from);
  const edge = Math.max(distance - body.r, 0);
  // 円の中心付近をクリックした際は方向が不安定になるため減衰させる
  const speed = KICK * Math.exp(-edge / WAVE_FALLOFF) * Math.min(distance / body.r, 1);
  return { delay: (edge / WAVE_SPEED) * 1000, vx: x * speed, vy: y * speed };
}

/** `dt` 秒だけ状態を進める。まだ動作中なら `true` を返す */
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

/** 近接しすぎた円同士を半分ずつ引き離し、接近方向の相対速度を打ち消す。押し出し先で別の円と干渉するため複数回反復する */
function separate(bodies: Body[]) {
  for (let pass = 0; pass < 8; pass++) {
    for (let i = 0; i < bodies.length; i++) {
      for (let j = i + 1; j < bodies.length; j++) {
        const a = bodies[i];
        const b = bodies[j];
        const x = b.x + b.dx - a.x - a.dx;
        const y = b.y + b.dy - a.y - a.dy;
        const distance = Math.hypot(x, y);
        // 初期配置時点で `GAP` 未満のペアは元の間隔を維持する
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
