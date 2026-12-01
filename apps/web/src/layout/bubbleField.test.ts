import { describe, expect, it } from "vitest";

import { type Body, type Point, stepBubbles, wave } from "@/layout/bubbleField";
import { BUBBLES } from "@/layout/Bubbles";

/** ロゴの座標の 1 を u px にして並べる */
const layout = (u: number): Body[] =>
  BUBBLES.map(([x, y, r]) => ({ x: x * u, y: y * u, r: r * u, dx: 0, dy: 0, vx: 0, vy: 0 }));

/** 丸どうしの隙間の最小値 */
const minGap = (bodies: Body[]) =>
  Math.min(
    ...bodies.flatMap((a, i) =>
      bodies
        .slice(i + 1)
        .map((b) => Math.hypot(b.x + b.dx - a.x - a.dx, b.y + b.dy - a.y - a.dy) - a.r - b.r),
    ),
  );

const FRAME = 1 / 60;

describe.each([
  ["狭い画面", 2.5],
  ["広い画面", 6],
])("背景の丸の動き（%s）", (_, u) => {
  it("ポインターを動かして何度も押しても重ならず、離すと元の位置に戻る", () => {
    const bodies = layout(u);
    let worst = Infinity;
    for (let frame = 0; frame < 900; frame++) {
      const pointer: Point = {
        x: ((frame * 7) % 360) * u,
        y: (75 + 90 * Math.sin(frame / 23)) * u,
      };
      if (frame % 20 === 0) {
        for (const body of bodies) {
          const kick = wave(body, pointer);
          body.vx += kick.vx;
          body.vy += kick.vy;
        }
      }
      stepBubbles(bodies, pointer, FRAME);
      worst = Math.min(worst, minGap(bodies));
    }
    // 繰り返しの回数の分だけ残る誤差は、見えない大きさにする
    expect(worst).toBeGreaterThan(-0.5);
    let moving = true;
    for (let frame = 0; frame < 300; frame++) moving = stepBubbles(bodies, null, FRAME);
    expect(moving).toBe(false);
    for (const body of bodies) expect(Math.hypot(body.dx, body.dy)).toBeLessThan(0.5);
  });

  it("ポインターの近くの丸は離れる向きに動く", () => {
    const bodies = layout(u);
    const [first] = bodies;
    const pointer = { x: first.x - first.r, y: first.y };
    for (let frame = 0; frame < 60; frame++) stepBubbles(bodies, pointer, FRAME);
    expect(first.dx).toBeGreaterThan(5);
  });
});
