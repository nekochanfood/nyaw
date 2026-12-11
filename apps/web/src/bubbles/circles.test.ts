import { describe, expect, it } from "vitest";

import { BUBBLES, CENTER, fromCenter, INTRO_ORDER, TALL_BUBBLES } from "@/bubbles/circles";

describe("背景の丸", () => {
  // 丸は層ごと一緒に回って送られるので、置いた位置で離れていれば重ならない。縦長の画面では x と y を入れ替えるだけ
  it("重ならない", () => {
    const touching = (list: readonly (readonly [number, number, number, ...unknown[]])[]) =>
      list.flatMap(([x, y, r], i) =>
        list
          .slice(i + 1)
          .filter(([a, b, q]) => Math.hypot(a - x, b - y) <= r + q)
          .map((other) => `${x},${y} と ${other[0]},${other[1]}`),
      );
    expect(touching(BUBBLES)).toEqual([]);
    expect(touching([...BUBBLES.filter((bubble) => bubble[4]), ...TALL_BUBBLES])).toEqual([]);
  });

  // 縦長の画面では x と y を入れ替えるので、ロゴの y の向きがカードの左右になる。カードの半分の幅は、ロゴの
  // 高さの半分（CENTER.y）
  it("縦長の画面だけの丸は、置いた向きではカードの外にある", () => {
    for (const [, y, r] of TALL_BUBBLES) {
      expect(Math.abs(y - CENTER.y) - r).toBeGreaterThan(CENTER.y);
    }
  });

  // 内側の丸が先に動けば、イントロの途中で丸どうしが置いた位置より近づくことはない
  it("イントロは中央に近い丸から順に入る", () => {
    const distances = BUBBLES.map(fromCenter);
    const inOrder = [...distances.keys()].sort((a, b) => INTRO_ORDER[a] - INTRO_ORDER[b]);
    expect(inOrder.map((i) => distances[i])).toEqual([...distances].sort((a, b) => a - b));
  });
});
